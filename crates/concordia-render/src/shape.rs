//! A program's shape (ops, slab order, features, layering): what a forward pipeline variant fixes at
//! compile time, so the shader's closure interpreter unrolls into registers (ADR-0068). Values
//! (colors, mix amounts, textures) stay in the material rows, so materials of one shape share it.
//! A shader graph's part also specializes the passes that run its mask ([`PassDrives`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_material::rows::{DRIVE_FIELDS, FEATURE_LIGHT, drive_uses};
use concordia_material::{MaterialProgram, Op};

use crate::material_rows::{OP_COVERAGE, OP_HORIZONTAL, OP_SLAB, OP_VERTICAL, features};

/// The shape of a program with more than one op (one-slab programs use the base shader).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ProgramShape {
    /// Per op: its kind and, for a slab, its closure index.
    ops: Vec<(u32, u32)>,
    /// Per closure: its feature bits.
    features: Vec<u32>,
    /// Whether a vertical layer needs light-side transmittance.
    layered: bool,
    /// The shader graph's code and where its drives land (ADR-0386).
    shader: Option<ShaderShape>,
}

/// A shader graph's part of a shape: its generated code (named by its hash) and, per drive use,
/// (drive, closure or op, field code).
#[derive(Clone, Debug)]
pub(crate) struct ShaderShape {
    hash: [u8; 32],
    code: Arc<str>,
    apply: Vec<(u32, u32, u32)>,
    /// Per drive: whether it changes between frames on a still surface (follows from the code).
    per_frame: Arc<[bool]>,
    /// The vertex-stage drive (World Position Offset, M21 21.13), if any: every pass that
    /// places the material's vertices runs it (follows from the code).
    wpo: Option<usize>,
    /// The Pixel Depth Offset drive (M21 21.71), if any: every pass writing the material's depth
    /// runs it and writes the pushed depth (follows from the code).
    pdo: Option<usize>,
    /// The material's own fog drive (M21 21.78), if any: only the forward pass reads it.
    fog: Option<usize>,
    /// Whether it has a light function (`shader_light`, M21 21.16; follows from the code).
    light: bool,
}

/// Which drives a pass other than the forward pass reads (ADR-0386): it runs the material's
/// graph with only those in its drive table, so the rest are dead code there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum PassDrives {
    /// Mask tests (the depth prepass, cut-out casters): alpha, mixes and coverages.
    Mask,
    /// Blended casters' transmittance: the mask's and the tint (colour, metallic, transmittance).
    Tint,
    /// The camera prepass's normals target: the mask's, normals and roughness.
    Normals,
}

impl PassDrives {
    /// Whether the pass reads drive field `field` (a `DRIVE_FIELDS` name).
    fn reads(self, field: &str) -> bool {
        let extra: &[&str] = match self {
            Self::Mask => &[],
            Self::Tint => &["metallic", "transmittance"],
            Self::Normals => &["normal", "roughness"],
        };
        matches!(field, "base_color" | "mix" | "coverage") || extra.contains(&field)
    }
}

impl ShaderShape {
    fn key(&self) -> (&[u8; 32], &[(u32, u32, u32)]) {
        (&self.hash, &self.apply)
    }

    /// The code's file name stem (its hash, hex).
    pub(crate) fn name(&self) -> String {
        self.hash.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The generated module (`shader_graph.slang`).
    pub(crate) fn code(&self) -> &str {
        &self.code
    }

    /// Whether the graph offsets vertices (World Position Offset, M21 21.13).
    pub(crate) fn displaces(&self) -> bool {
        self.wpo.is_some()
    }

    /// Whether the graph pushes its pixels' depth (Pixel Depth Offset, M21 21.71).
    pub(crate) fn offsets_depth(&self) -> bool {
        self.pdo.is_some()
    }

    /// The part the forward vertex stage runs: the offset alone (`None`: it offsets nothing).
    pub(crate) fn vertex(&self) -> Option<Self> {
        self.wpo.map(|_| Self {
            apply: Vec::new(),
            ..self.clone()
        })
    }

    /// `SHAPE_SHADER` and the drive table: what specializes a pass other than the forward pass
    /// (no light function: those passes light nothing).
    pub(crate) fn defines(&self) -> BTreeMap<String, String> {
        shader_defines(self)
            .into_iter()
            .filter(|(k, _)| k != "SHAPE_LIGHT_FN" && k != "SHAPE_FOG")
            .collect()
    }

    /// Whether a drive in the table changes between frames on a still surface (its cached
    /// shadows must be redrawn every frame).
    pub(crate) fn per_frame(&self) -> bool {
        let moving = |d: usize| self.per_frame.get(d).copied().unwrap_or(false);
        self.wpo.is_some_and(moving) || self.apply.iter().any(|(d, ..)| moving(*d as usize))
    }

    /// The part `pass` reads: the drive uses of the fields it reads, and any offset (`None`
    /// without either).
    fn for_pass(&self, pass: PassDrives) -> Option<Self> {
        let apply: Vec<(u32, u32, u32)> = self
            .apply
            .iter()
            .copied()
            .filter(|(_, _, f)| DRIVE_FIELDS.get(*f as usize).is_some_and(|f| pass.reads(f)))
            .collect();
        (!apply.is_empty() || self.displaces() || self.offsets_depth()).then(|| Self {
            apply,
            ..self.clone()
        })
    }
}

impl PartialEq for ShaderShape {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}
impl Eq for ShaderShape {}
impl PartialOrd for ShaderShape {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for ShaderShape {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}
impl std::hash::Hash for ShaderShape {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl ShaderShape {
    /// The shader part of `program`'s shape, if it has a shader graph.
    fn of(program: &MaterialProgram) -> Option<Self> {
        let shader = program.shader()?;
        let apply = drive_uses(program)
            .into_iter()
            .map(|u| (u.drive, u.at, u.field))
            .collect();
        // Named by the code itself, so a changed emitter or library never reuses an old file.
        let code = concordia_material_graph::emit_slang(shader);
        Some(Self {
            hash: *blake3::hash(code.as_bytes()).as_bytes(),
            code: code.into(),
            apply,
            per_frame: (0..shader.drives().len())
                .map(|d| shader.per_frame(d))
                .collect(),
            wpo: shader.vertex_drive(),
            pdo: shader.depth_drive(),
            fog: shader.fog_drive(),
            light: shader.lights(),
        })
    }
}

impl ProgramShape {
    /// The shape of `program`, or `None` for a one-op program without a shader graph or a
    /// custom-lit slab (M21 21.16).
    pub(crate) fn of(program: &MaterialProgram) -> Option<Self> {
        let shader = ShaderShape::of(program);
        (program.ops().len() > 1 || shader.is_some() || program.custom_lit()).then(|| Self {
            ops: program.ops().iter().map(op_kind).collect(),
            features: program.slabs().iter().map(|(_, s)| features(s)).collect(),
            layered: program.ops().contains(&Op::Vertical),
            shader,
        })
    }

    /// The shader graph's part, if any.
    pub(crate) fn shader(&self) -> Option<&ShaderShape> {
        self.shader.as_ref()
    }

    /// Whether its graph offsets vertices (World Position Offset, M21 21.13).
    pub(crate) fn displaces(&self) -> bool {
        self.shader.as_ref().is_some_and(ShaderShape::displaces)
    }

    /// Whether its graph writes its pixels' depth (Pixel Depth Offset, M21 21.71): its depth passes
    /// run the material, as a World Position Offset's do.
    pub(crate) fn offsets_depth(&self) -> bool {
        self.shader.as_ref().is_some_and(ShaderShape::offsets_depth)
    }

    /// The shader graph's part `pass` reads, if any (`None`: the pass keeps its base shader).
    pub(crate) fn pass(&self, pass: PassDrives) -> Option<ShaderShape> {
        self.shader.as_ref()?.for_pass(pass)
    }

    /// The preprocessor defines that specialize `forward.slang`'s `fs` to this shape.
    pub(crate) fn defines(&self) -> BTreeMap<String, String> {
        [
            ("SHAPE_OPS", self.ops.len().to_string()),
            ("SHAPE_KINDS", list(self.ops.iter().map(|o| o.0))),
            ("SHAPE_SLABS", list(self.ops.iter().map(|o| o.1))),
            ("SHAPE_CLOSURES", self.features.len().to_string()),
            ("SHAPE_FEATURES", list(self.features.iter().copied())),
            ("SHAPE_LAYERED", u32::from(self.layered).to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .chain(
            self.custom_lit()
                .then(|| ("SHAPE_LIGHT".to_owned(), "1".to_owned())),
        )
        .chain(
            self.shader
                .iter()
                .flat_map(shader_defines)
                // A light function runs only inside custom-lit closures' light loops.
                .filter(|(k, _)| k != "SHAPE_LIGHT_FN" || self.custom_lit()),
        )
        .collect()
    }

    /// Whether a closure is custom-lit (M21 21.16): its light loops apply each light per closure.
    pub(crate) fn custom_lit(&self) -> bool {
        self.features.iter().any(|f| f & FEATURE_LIGHT != 0)
    }
}

/// `SHAPE_SHADER` and the drive table (one entry at least: Slang has no empty arrays), and
/// `SHAPE_WPO` when the graph offsets vertices, `SHAPE_PDO` (its drive) when it offsets depth,
/// `SHAPE_FOG` (its drive) when it gives its own fog (the forward pass alone reads it).
fn shader_defines(s: &ShaderShape) -> Vec<(String, String)> {
    let table: Vec<(u32, u32, u32)> = match s.apply.is_empty() {
        true => vec![(0, u32::MAX, u32::MAX)],
        false => s.apply.clone(),
    };
    [
        ("SHAPE_SHADER", "1".to_owned()),
        ("SHAPE_DRIVE_USES", table.len().to_string()),
        ("SHAPE_DRIVE_SRC", list(table.iter().map(|t| t.0))),
        ("SHAPE_DRIVE_DST", list(table.iter().map(|t| t.1))),
        ("SHAPE_DRIVE_FIELD", list(table.iter().map(|t| t.2))),
    ]
    .into_iter()
    .chain(s.displaces().then(|| ("SHAPE_WPO", "1".to_owned())))
    .chain(s.pdo.map(|d| ("SHAPE_PDO", d.to_string())))
    .chain(s.fog.map(|d| ("SHAPE_FOG", d.to_string())))
    .chain(s.light.then(|| ("SHAPE_LIGHT_FN", "1".to_owned())))
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn op_kind(op: &Op) -> (u32, u32) {
    match op {
        Op::Slab(i) => (OP_SLAB, *i as u32),
        Op::Vertical => (OP_VERTICAL, 0),
        Op::Horizontal { .. } => (OP_HORIZONTAL, 0),
        Op::Coverage { .. } => (OP_COVERAGE, 0),
    }
}

fn list(values: impl Iterator<Item = u32>) -> String {
    values.map(|v| v.to_string()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use concordia_assets::{Fuzz, Material, MaterialNode, SURFACE, Slab, read_material};
    use concordia_shaders::ShaderCode;

    use super::*;

    const CLEAR_COAT: &str = r#"(
        nodes: {
            "base": Slab((base_color: (1.0, 1.0, 1.0, 1.0), roughness: 0.6)),
            "coat": Slab((base_color: (0.0, 0.0, 0.0, 1.0), roughness: 0.1, transmittance: (1.0, 1.0, 1.0))),
            "coated": Vertical(top: "coat", bottom: "base"),
        },
        root: "coated",
    )"#;

    fn shape(material: &Material) -> Option<ProgramShape> {
        ProgramShape::of(&MaterialProgram::compile(material).unwrap())
    }

    fn mixed(dust: Slab, mix: f32) -> Material {
        let mut m = Material::default();
        m.nodes.insert("dust".into(), MaterialNode::Slab(dust));
        m.nodes.insert(
            "h".into(),
            MaterialNode::Horizontal {
                a: SURFACE.into(),
                b: "dust".into(),
                mix,
                mix_texture: None,
                mix_uv: Default::default(),
            },
        );
        m.root = "h".into();
        m
    }

    /// Noise into the dust layer's roughness and the blend's mix, at `scale`.
    fn driven(scale: f32) -> Material {
        read_material(&format!(
            r#"(
            nodes: {{
                "base": Slab(()),
                "dust": Slab(()),
                "h": Horizontal(a: "base", b: "dust", mix: 0.5),
            }},
            root: "h",
            shader: (
                nodes: {{ "n": (op: "noise.value", inputs: {{"scale": Value(Float({scale:?}))}}) }},
                drives: {{ "dust.roughness": Link("n", "out"), "h.mix": Link("n", "out") }},
            ),
        )"#
        ))
        .unwrap()
    }

    #[test]
    fn a_shader_graph_maps_its_drives_to_closures_and_ops() {
        let s = shape(&driven(2.0)).unwrap();
        let defines = s.defines();
        assert_eq!(defines["SHAPE_SHADER"], "1");
        assert_eq!(defines["SHAPE_DRIVE_USES"], "2");
        // Drives in target order: dust.roughness (closure 1, field 2), h.mix (op 2, field 9).
        assert_eq!(defines["SHAPE_DRIVE_SRC"], "0, 1");
        assert_eq!(defines["SHAPE_DRIVE_DST"], "1, 2");
        assert_eq!(defines["SHAPE_DRIVE_FIELD"], "2, 9");
        assert_eq!(shape(&driven(7.5)), Some(s.clone()), "values are data");
        let code = s.shader().unwrap().code();
        assert!(code.contains("shader_run"), "{code}");
        let mut graph = driven(2.0).shader.unwrap();
        graph.drives = [(
            "surface.roughness".to_owned(),
            graph.drives["h.mix"].clone(),
        )]
        .into();
        let one = Material {
            shader: Some(graph),
            ..Material::from_slab(Slab::default())
        };
        assert!(
            shape(&one).is_some(),
            "one slab with a graph still needs its variant"
        );
    }

    /// One slab with every closure field driven (normal, emission, occlusion, colour, finish).
    const EVERY_FIELD: &str = r#"(
        nodes: { "surface": Slab(()) },
        root: "surface",
        alpha_mode: Mask(cutoff: 0.5),
        shader: (
            nodes: {
                "n": (op: "noise.fbm"),
                "rim": (op: "view.fresnel"),
                "c": (op: "const.vec3", inputs: {"value": Value(Vec3((0.2, 0.4, 0.9)))}),
            },
            drives: {
                "surface.base_color": Link("c", "out"),
                "surface.metallic": Link("n", "out"),
                "surface.roughness": Link("rim", "out"),
                "surface.specular": Link("n", "out"),
                "surface.occlusion": Link("n", "out"),
                "surface.normal": Link("c", "out"),
                "surface.emissive": Link("c", "out"),
                "surface.emissive_strength": Link("rim", "out"),
                "surface.transmittance": Link("c", "out"),
            },
        ),
    )"#;

    /// `tests/materials.rs`'s driven material (noise mix, a Fresnel rim's emission, a noise tint):
    /// its graph keeps the shader context in a function variable, which Vulkan's pointer rule
    /// checks.
    const RIM_AND_TINT: &str = r#"(
        nodes: {
            "a": Slab((base_color: (0.9, 0.2, 0.1, 1.0))),
            "b": Slab((base_color: (0.1, 0.3, 0.9, 1.0))),
            "mix": Horizontal(a: "a", b: "b", mix: 0.5),
        },
        root: "mix",
        unlit: true,
        shader: (
            nodes: {
                "n": (op: "noise.fbm", inputs: {"scale": Value(Float(0.8))}),
                "rim": (op: "view.fresnel", inputs: {"exponent": Value(Float(2.0))}),
                "glow": (op: "math.mul", inputs: {"a": Link("rim", "out"), "b": Value(Vec3((0.2, 0.6, 1.0)))}),
                "v": (op: "noise.value", inputs: {"scale": Value(Float(2.0))}),
                "tint": (op: "math.lerp", inputs: {"a": Value(Vec3((0.1, 0.3, 0.9))), "b": Value(Vec3((0.9, 0.9, 0.2))), "t": Link("v", "out")}),
            },
            drives: {
                "mix.mix": Link("n", "out"),
                "a.emissive": Link("glow", "out"),
                "b.base_color": Link("tint", "out"),
            },
        ),
    )"#;

    /// A coat over a driven base: the layered variant with drives.
    fn coated_driven() -> Material {
        let mut m = read_material(CLEAR_COAT).unwrap();
        let mut graph = driven(1.0).shader.unwrap();
        graph.drives = [("base.roughness".to_owned(), graph.drives["h.mix"].clone())].into();
        m.shader = Some(graph);
        m
    }

    /// Every shaped variant with a graph compiles for Metal, and to SPIR-V the Vulkan backend
    /// accepts (checked without a device, so a Mac catches what Linux would refuse).
    #[test]
    fn shader_graph_variants_compile_for_metal_and_vulkan() {
        use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target};
        let compiler = concordia_testkit::shaders::shader_compiler();
        let materials = [
            ("blend", driven(2.0)),
            ("rim and tint", read_material(RIM_AND_TINT).unwrap()),
            ("every field", read_material(EVERY_FIELD).unwrap()),
            ("coated", coated_driven()),
        ];
        let mut refused = Vec::new();
        for (name, material) in materials {
            let shape = shape(&material).unwrap();
            let graph = shape.shader().unwrap();
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("shader_graph.slang"), graph.code()).unwrap();
            let mut dirs = crate::pipelines::include_dirs();
            dirs.push(dir.path().to_path_buf());
            for entry in ["fs", "card_capture_fs"] {
                for target in [Target::Msl, Target::SpirV] {
                    let request = CompileRequest {
                        path: crate::shader_dir().join("forward.slang"),
                        entry: entry.into(),
                        stage: Stage::Fragment,
                        target,
                        defines: shape.defines(),
                        include_dirs: dirs.clone(),
                    };
                    let what = format!("{name} {entry} {target:?}");
                    match compiler.compile(&request).map_err(|e| e.to_string()) {
                        Err(e) => refused.push(format!("{what}: {e}")),
                        Ok(module) => {
                            if let Err(log) = backend_accepts(&module.code) {
                                refused.push(format!("{what}: {log}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(refused.is_empty(), "{}", refused.join("\n"));
    }

    /// Two slabs in a blend under a coverage, with every kind of field driven.
    const EVERY_KIND: &str = r#"(
        nodes: {
            "base": Slab(()),
            "dust": Slab(()),
            "h": Horizontal(a: "base", b: "dust", mix: 0.5),
            "cov": Coverage(node: "h", coverage: 0.8),
        },
        root: "cov",
        alpha_mode: Mask(cutoff: 0.5),
        shader: (
            nodes: {
                "n": (op: "noise.value"),
                "c": (op: "const.vec3", inputs: {"value": Value(Vec3((0.2, 0.4, 0.9)))}),
            },
            drives: {
                "base.base_color": Link("n", "out"),
                "base.emissive": Link("c", "out"),
                "base.metallic": Link("n", "out"),
                "base.normal": Link("c", "out"),
                "base.roughness": Link("n", "out"),
                "base.transmittance": Link("c", "out"),
                "dust.specular": Link("n", "out"),
                "h.mix": Link("n", "out"),
                "cov.coverage": Link("n", "out"),
            },
        ),
    )"#;

    /// A masked slab cut by a checker on its UVs, panned by `pan` (none: still).
    fn checker_cut(pan: Option<&str>) -> Material {
        let uv = match pan {
            Some(speed) => format!(
                r#""pan": (op: "uv.pan", inputs: {{"speed": Value(Vec2(({speed})))}}),
                "cells": (op: "pattern.checker", inputs: {{"uv": Link("pan", "out"), "scale": Value(Float(2.0))}}),"#
            ),
            None => r#""cells": (op: "pattern.checker", inputs: {"scale": Value(Float(2.0))}),"#
                .to_owned(),
        };
        read_material(&format!(
            r#"(
            nodes: {{ "surface": Slab(()) }},
            root: "surface",
            alpha_mode: Mask(cutoff: 0.5),
            shader: (
                nodes: {{ {uv} "glow": (op: "input.time_sine") }},
                drives: {{ "surface.base_color": Link("cells", "out"), "surface.emissive": Link("glow", "out") }},
            ),
        )"#
        ))
        .unwrap()
    }

    /// The field codes a pass's drive table holds, sorted.
    fn fields(pass: &ShaderShape) -> Vec<u32> {
        let mut f: Vec<u32> = pass.defines()["SHAPE_DRIVE_FIELD"]
            .split(", ")
            .map(|x| x.parse().unwrap())
            .collect();
        f.sort_unstable();
        f.dedup();
        f
    }

    /// Mask tests read alpha, mixes and coverages; blended casters also their tint (colour,
    /// metallic, transmittance); the prepass's normals target also normals and roughness. Each
    /// pass runs the same generated module, and only the drive table (no interpreter shape).
    #[test]
    fn each_pass_keeps_only_the_drives_it_reads() {
        let full = shape(&read_material(EVERY_KIND).unwrap()).unwrap();
        let code = |f: &str| DRIVE_FIELDS.iter().position(|x| *x == f).unwrap() as u32;
        let want = |list: &[&str]| {
            let mut v: Vec<u32> = list.iter().map(|f| code(f)).collect();
            v.sort_unstable();
            v
        };
        let mask = full.pass(PassDrives::Mask).unwrap();
        assert_eq!(fields(&mask), want(&["base_color", "mix", "coverage"]));
        let tint = full.pass(PassDrives::Tint).unwrap();
        assert_eq!(
            fields(&tint),
            want(&["base_color", "metallic", "transmittance", "mix", "coverage"])
        );
        let normals = full.pass(PassDrives::Normals).unwrap();
        assert_eq!(
            fields(&normals),
            want(&["base_color", "roughness", "normal", "mix", "coverage"])
        );
        for pass in [&mask, &tint, &normals] {
            assert_eq!(pass.name(), full.shader().unwrap().name(), "one module");
            let defines = pass.defines();
            assert_eq!(defines["SHAPE_SHADER"], "1");
            assert!(!defines.contains_key("SHAPE_OPS"), "{defines:?}");
            assert!(!pass.per_frame(), "noise and constants are still");
        }
        assert_ne!(mask, tint, "other tables, other variants");
    }

    /// Without a graph, or with drives no pass reads, the passes keep their base shaders.
    #[test]
    fn passes_without_drives_they_read_keep_their_base_shaders() {
        let coat = shape(&read_material(CLEAR_COAT).unwrap()).unwrap();
        for pass in [PassDrives::Mask, PassDrives::Tint, PassDrives::Normals] {
            assert_eq!(coat.pass(pass), None, "no graph: {pass:?}");
        }
        let mut glow = read_material(RIM_AND_TINT).unwrap();
        let graph = glow.shader.as_mut().unwrap();
        graph.drives.retain(|target, _| target == "a.emissive");
        let glow = shape(&glow).unwrap();
        for pass in [PassDrives::Mask, PassDrives::Tint, PassDrives::Normals] {
            assert_eq!(glow.pass(pass), None, "emission alone: {pass:?}");
        }
    }

    /// A pass whose drives reach the time changes every frame (its cached shadows redraw);
    /// time elsewhere in the graph (the emission here) does not count.
    #[test]
    fn a_pass_reading_the_time_is_per_frame() {
        let still = shape(&checker_cut(None)).unwrap();
        assert!(!still.pass(PassDrives::Mask).unwrap().per_frame());
        let panned = shape(&checker_cut(Some("0.5, 0.0"))).unwrap();
        assert!(panned.pass(PassDrives::Mask).unwrap().per_frame());
        assert!(panned.pass(PassDrives::Normals).unwrap().per_frame());
    }

    /// Every pass variant (casters, pages, the prepass's normals) compiles for Metal and to
    /// SPIR-V the Vulkan backend accepts, vertex and fragment stages alike.
    #[test]
    fn pass_variants_compile_for_metal_and_vulkan() {
        use crate::pipelines::MaskPass;
        use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target};
        let compiler = concordia_testkit::shaders::shader_compiler();
        let mut stages: Vec<(PassDrives, &str, Stage)> = MaskPass::ALL
            .iter()
            .flat_map(|p| {
                let (vs, fs) = p.entries();
                [
                    (p.drives(), vs, Stage::Vertex),
                    (p.drives(), fs, Stage::Fragment),
                ]
            })
            .collect();
        for fs in crate::pipelines::PREPASS_NORMALS_ENTRIES {
            stages.push((PassDrives::Normals, fs, Stage::Fragment));
        }
        let materials = [
            ("every kind", read_material(EVERY_KIND).unwrap()),
            ("panned checker", checker_cut(Some("0.5, 0.0"))),
            ("depth offset", depth_offset()),
        ];
        let mut refused = Vec::new();
        for (name, material) in materials {
            let full = shape(&material).unwrap();
            for (drives, entry, stage) in &stages {
                let pass = full.pass(*drives).unwrap();
                let dir = tempfile::tempdir().unwrap();
                std::fs::write(dir.path().join("shader_graph.slang"), pass.code()).unwrap();
                let mut dirs = crate::pipelines::include_dirs();
                dirs.push(dir.path().to_path_buf());
                for target in [Target::Msl, Target::SpirV] {
                    let request = CompileRequest {
                        path: crate::shader_dir().join("forward.slang"),
                        entry: (*entry).into(),
                        stage: *stage,
                        target,
                        defines: pass.defines(),
                        include_dirs: dirs.clone(),
                    };
                    let what = format!("{name} {entry} {target:?}");
                    match compiler.compile(&request).map_err(|e| e.to_string()) {
                        Err(e) => refused.push(format!("{what}: {e}")),
                        Ok(module) => {
                            if let Err(log) = backend_accepts(&module.code) {
                                refused.push(format!("{what}: {log}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(refused.is_empty(), "{}", refused.join("\n"));
    }

    /// A masked slab whose Pixel Depth Offset follows a noise (M21 21.71).
    fn depth_offset() -> Material {
        read_material(
            r#"(
            nodes: { "surface": Slab(()) },
            root: "surface",
            alpha_mode: Mask(cutoff: 0.5),
            shader: (
                nodes: { "n": (op: "noise.value") },
                drives: { "pixel.depth_offset": Link("n", "out") },
            ),
        )"#,
        )
        .unwrap()
    }

    /// A Pixel Depth Offset joins every pass's part with `SHAPE_PDO` naming its drive (each pass
    /// writes the material's depth); the forward fragment shader of its shape compiles to SPIR-V
    /// the Vulkan backend accepts and for Metal (M21 21.71).
    #[test]
    fn every_pass_keeps_the_depth_offset() {
        use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target};
        let full = shape(&depth_offset()).unwrap();
        assert!(full.offsets_depth() && !full.displaces());
        assert_eq!(full.defines()["SHAPE_PDO"], "0");
        for pass in [PassDrives::Mask, PassDrives::Tint, PassDrives::Normals] {
            let p = full
                .pass(pass)
                .expect("the depth offset keeps the pass shaped");
            assert_eq!(p.defines()["SHAPE_PDO"], "0", "{pass:?}");
        }
        let compiler = concordia_testkit::shaders::shader_compiler();
        let shader = full.shader().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("shader_graph.slang"), shader.code()).unwrap();
        let mut dirs = crate::pipelines::include_dirs();
        dirs.push(dir.path().to_path_buf());
        for target in [Target::Msl, Target::SpirV] {
            let module = compiler
                .compile(&CompileRequest {
                    path: crate::shader_dir().join("forward.slang"),
                    entry: "fs".into(),
                    stage: Stage::Fragment,
                    target,
                    defines: full.defines(),
                    include_dirs: dirs.clone(),
                })
                .unwrap_or_else(|e| panic!("fs {target:?}: {e}"));
            backend_accepts(&module.code).unwrap_or_else(|e| panic!("fs {target:?}: {e}"));
        }
    }

    /// What the backends would refuse of `code` without a device: SPIR-V the Vulkan validator
    /// rejects, or MSL with `[[stage_in]]` on a pointer (Apple's compiler refuses it, M21 21.120).
    fn backend_accepts(code: &ShaderCode) -> Result<(), String> {
        match code {
            ShaderCode::SpirV(words) => {
                concordia_rhi_vulkan::check_spirv_module(words).map_err(|e| e.to_string())
            }
            ShaderCode::Msl(msl) => {
                concordia_shaders::check_metal_stage_in(msl).map_err(|e| e.to_string())
            }
        }
    }

    /// A masked slab whose top sways along x over time (World Position Offset, M21 21.13), its
    /// roughness from noise; `swaying` false offsets by the object position only (still).
    fn displaced(swaying: bool) -> Material {
        let wave = match swaying {
            true => r#""wave": (op: "input.time_sine"),"#,
            false => r#""wave": (op: "input.object_random"),"#,
        };
        read_material(&format!(
            r#"(
            nodes: {{ "surface": Slab(()) }},
            root: "surface",
            alpha_mode: Mask(cutoff: 0.5),
            shader: (
                nodes: {{
                    {wave}
                    "nrm": (op: "input.normal"),
                    "off": (op: "math.mul", inputs: {{"a": Link("wave", "out"), "b": Link("nrm", "out")}}),
                    "n": (op: "noise.value"),
                }},
                drives: {{
                    "vertex.world_position_offset": Link("off", "out"),
                    "surface.roughness": Link("n", "out"),
                }},
            ),
        )"#
        ))
        .unwrap()
    }

    /// An offset joins every pass's part (each pass places the vertices), with `SHAPE_WPO`; the
    /// forward vertex stage's part is the offset alone; a time-varying offset is per-frame.
    #[test]
    fn every_pass_keeps_the_offset() {
        let full = shape(&displaced(true)).unwrap();
        assert!(full.displaces());
        assert_eq!(full.defines()["SHAPE_WPO"], "1");
        for pass in [PassDrives::Mask, PassDrives::Tint, PassDrives::Normals] {
            let p = full.pass(pass).expect("the offset keeps the pass shaped");
            assert_eq!(p.defines()["SHAPE_WPO"], "1", "{pass:?}");
            assert!(p.per_frame(), "{pass:?}: the sway moves its shadow");
        }
        let vertex = full.shader().unwrap().vertex().unwrap();
        assert_eq!(vertex.defines()["SHAPE_DRIVE_USES"], "1", "no drive uses");
        assert_eq!(vertex.defines()["SHAPE_DRIVE_SRC"], "0");
        assert!(vertex.per_frame());
        let still = shape(&displaced(false)).unwrap();
        assert!(!still.shader().unwrap().vertex().unwrap().per_frame());
        assert!(!still.pass(PassDrives::Mask).unwrap().per_frame());
        let plain = shape(&checker_cut(None)).unwrap();
        assert!(!plain.displaces());
        assert!(plain.shader().unwrap().vertex().is_none());
        assert!(!plain.defines().contains_key("SHAPE_WPO"));
    }

    /// The offset's vertex stages (forward, cascade casters, VSM pages) compile for Metal and to
    /// SPIR-V the Vulkan backend accepts.
    #[test]
    fn offset_vertex_stages_compile_for_metal_and_vulkan() {
        use crate::pipelines::MaskPass;
        use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target};
        let compiler = concordia_testkit::shaders::shader_compiler();
        let full = shape(&displaced(true)).unwrap();
        let mut stages: Vec<(ShaderShape, &str, Stage)> = vec![(
            full.shader().unwrap().vertex().unwrap(),
            "vs",
            Stage::Vertex,
        )];
        for p in MaskPass::ALL {
            let (vs, fs) = p.entries();
            let part = full.pass(p.drives()).unwrap();
            stages.push((part.clone(), vs, Stage::Vertex));
            stages.push((part, fs, Stage::Fragment));
        }
        let mut refused = Vec::new();
        for (part, entry, stage) in stages {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("shader_graph.slang"), part.code()).unwrap();
            let mut dirs = crate::pipelines::include_dirs();
            dirs.push(dir.path().to_path_buf());
            for target in [Target::Msl, Target::SpirV] {
                let request = CompileRequest {
                    path: crate::shader_dir().join("forward.slang"),
                    entry: entry.into(),
                    stage,
                    target,
                    defines: part.defines(),
                    include_dirs: dirs.clone(),
                };
                match compiler.compile(&request) {
                    Err(e) => refused.push(format!("{entry} {target:?}: {e}")),
                    Ok(module) => {
                        if let Err(log) = backend_accepts(&module.code) {
                            refused.push(format!("{entry} {target:?}: {log}"));
                        }
                    }
                }
            }
        }
        assert!(refused.is_empty(), "{}", refused.join("\n"));
    }

    #[test]
    fn one_slab_programs_use_the_base_shader() {
        assert_eq!(shape(&Material::default()), None);
        let fuzzy = Material::from_slab(Slab {
            fuzz: Some(Fuzz {
                color: [0.5; 3],
                roughness: 0.5,
            }),
            ..Slab::default()
        });
        assert_eq!(shape(&fuzzy), None, "features alone don't need a variant");
    }

    #[test]
    fn a_shape_defines_its_ops_slabs_features_and_layering() {
        let coat = shape(&read_material(CLEAR_COAT).unwrap()).unwrap();
        assert_eq!(
            coat.defines(),
            BTreeMap::from(
                [
                    ("SHAPE_OPS", "3"),
                    ("SHAPE_KINDS", "0, 0, 1"),
                    ("SHAPE_SLABS", "0, 1, 0"),
                    ("SHAPE_CLOSURES", "2"),
                    ("SHAPE_FEATURES", "0, 0"),
                    ("SHAPE_LAYERED", "1"),
                ]
                .map(|(k, v)| (k.to_string(), v.to_string()))
            )
        );
        let dusty = shape(&mixed(
            Slab {
                fuzz: Some(Fuzz {
                    color: [0.5; 3],
                    roughness: 0.8,
                }),
                ..Slab::default()
            },
            0.3,
        ))
        .unwrap()
        .defines();
        assert_eq!(dusty["SHAPE_KINDS"], "0, 0, 2");
        assert_eq!(dusty["SHAPE_FEATURES"], "0, 2");
        assert_eq!(dusty["SHAPE_LAYERED"], "0", "a mix does not layer");
    }

    /// Values live in the rows, so materials that differ only in values share one variant.
    #[test]
    fn materials_differing_only_in_values_share_a_shape() {
        let a = mixed(Slab::default(), 0.3);
        let b = mixed(
            Slab {
                base_color: [0.2, 0.3, 0.4, 1.0],
                roughness: 0.9,
                ..Slab::default()
            },
            0.8,
        );
        assert_eq!(shape(&a), shape(&b));
        let fuzzy = mixed(
            Slab {
                fuzz: Some(Fuzz {
                    color: [0.5; 3],
                    roughness: 0.8,
                }),
                ..Slab::default()
            },
            0.3,
        );
        assert_ne!(shape(&a), shape(&fuzzy), "features are part of the shape");
        assert_ne!(shape(&a), shape(&read_material(CLEAR_COAT).unwrap()));
    }

    /// Custom lighting (M21 21.16) costs nothing where it isn't used: a plain or graph-driven
    /// material keeps exactly its earlier shape and defines (no `SHAPE_LIGHT*`, so the forward
    /// shader compiles byte for byte as before); a custom-lit slab gets a shape of its own.
    #[test]
    fn custom_lighting_adds_no_shader_work_where_unused() {
        let light = |d: &BTreeMap<String, String>| d.keys().any(|k| k.starts_with("SHAPE_LIGHT"));
        assert!(
            shape(&Material::default()).is_none(),
            "one plain slab: the base shader"
        );
        for m in [read_material(CLEAR_COAT).unwrap(), driven(2.0)] {
            let s = shape(&m).unwrap();
            assert!(!light(&s.defines()), "{:?}", s.defines());
            assert!(!s.custom_lit());
            let code = s.shader().map(ShaderShape::code).unwrap_or_default();
            assert!(!code.contains("shader_light"), "no light stage emitted");
        }
        let toon = read_material(
            r#"(nodes: { "s": Slab((light: Some((diffuse: Toon(bands: 3, smoothness: 0.1))))) }, root: "s")"#,
        )
        .unwrap();
        let s = shape(&toon).expect("a custom-lit slab has a shape");
        assert_eq!(
            s.defines().get("SHAPE_LIGHT").map(String::as_str),
            Some("1")
        );
        assert!(
            !s.defines().contains_key("SHAPE_LIGHT_FN"),
            "no light function"
        );
        let function = read_material(
            r#"(
            nodes: { "s": Slab((light: Some((diffuse: Function)))) },
            root: "s",
            shader: (nodes: { "c": (op: "light.color") }, drives: { "light.diffuse": Link("c", "out") }),
        )"#,
        )
        .unwrap();
        let s = shape(&function).unwrap();
        assert!(
            s.defines().contains_key("SHAPE_LIGHT_FN"),
            "{:?}",
            s.defines()
        );
        assert!(s.shader().unwrap().code().contains("void shader_light<"));
    }
}
