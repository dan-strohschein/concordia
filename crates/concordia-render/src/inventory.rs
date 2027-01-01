//! The renderer's shader inventory (M19 19.2, the survey's discovery rule): every compile request
//! a game can make, listed from the project without playing it, for the cook and the
//! `*_compile_for_metal_and_vulkan` tests.
//!
//! The fixed list is every entry point of the render shaders (their `[shader(..)]` attributes)
//! plus the define variants the passes compile; materials and effects add the requests their
//! shapes and kernels need, built by the same functions the renderer compiles through.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use concordia_assets::{AssetKind, AssetRef, AssetSource, Material, MaterialDomain};
use concordia_material::ClosureBudget;
use concordia_shaders::{CompileRequest, ShaderError, ShaderRoots, Stage, Target};
use concordia_sparx::Effect;
use concordia_sparx::codegen::{EmitterSource, KernelInputs, KernelStore, assemble, layout_for};
use concordia_sparx::module_import::ProjectModule;

use crate::RenderError;
use crate::pipelines::{
    PREPASS_NORMALS_ENTRIES, generated_module, include_dirs, render_request, shader_dir,
};
use crate::post::grade::TonemapFeatures;
use crate::shadow_layer::CasterKind;
use crate::shape::{PassDrives, ProgramShape, ShaderShape};

/// Entry points only an editor view compiles, left out of a game's list (the survey's
/// editor-only views; `overlay`, `grid` and `hzb_view` compile at start, so they stay).
const EDITOR_ONLY: [(&str, &str); 2] =
    [("gi_view.slang", "gi_view"), ("dof.slang", "dof_coc_view")];

/// The shader roots of the renderer's requests: the built-ins, the render, material,
/// material-graph and BVH shaders, and the project DDC's generated material modules and Sparx
/// kernels (`ddc`).
pub fn shader_roots(ddc: &Path) -> Result<ShaderRoots, ShaderError> {
    ShaderRoots::new()
        .with("builtin", concordia_shaders::builtin_dir())?
        .with("render", shader_dir())?
        .with("material", concordia_material::shader_dir())?
        .with("material-graph", concordia_material_graph::shader_dir())?
        .with("bvh", concordia_bvh::shader_dir())?
        .with("material-shaders", material_shader_dir(ddc))?
        .with("sparx-kernels", KernelStore::in_ddc_root(ddc).dir())
}

/// Where the renderer writes generated material modules in the DDC at `ddc`.
pub fn material_shader_dir(ddc: &Path) -> PathBuf {
    ddc.join("material-shaders")
}

/// A material the cook reaches, and whether an effect's particles draw with it.
#[derive(Debug, Clone)]
pub struct ReachedMaterial {
    /// Its reference (for messages).
    pub reference: AssetRef,
    /// The material, its parent applied.
    pub material: Material,
    /// Whether particles draw with it (`sparx_sprite_fs`).
    pub on_particles: bool,
}

/// An effect the cook reaches: its path, the effect and the kernel inputs its modules resolve to.
#[derive(Debug, Clone)]
pub struct ReachedEffect {
    /// The effect's path.
    pub path: String,
    /// The effect.
    pub effect: Effect,
    /// Built-ins plus the project modules it names.
    pub inputs: KernelInputs,
}

/// The materials and effects among `assets` (references with their artifact kinds, as a cook
/// reaches them), loaded from `source` as the renderer loads them: each effect with the project
/// modules its stacks name, and every material its renderers draw with marked `on_particles`
/// (loaded too when `assets` doesn't list it). An effect's path is its reference, as at run time.
pub fn reached_from(
    source: &mut dyn AssetSource,
    assets: &[(AssetRef, AssetKind)],
) -> Result<(Vec<ReachedMaterial>, Vec<ReachedEffect>), RenderError> {
    reached_with(source, assets, &[])
}

/// [`reached_from`], with the effects `described` by scripts too (M19 19.5): each a name for
/// messages and the effect's artifact.
pub fn reached_with(
    source: &mut dyn AssetSource,
    assets: &[(AssetRef, AssetKind)],
    described: &[(String, &[u8])],
) -> Result<(Vec<ReachedMaterial>, Vec<ReachedEffect>), RenderError> {
    let fail = |r: &AssetRef| {
        let reference = r.to_string();
        move |message: String| RenderError::Asset { reference, message }
    };
    let mut artifacts: Vec<(String, Vec<u8>)> = Vec::new();
    for (reference, _) in assets.iter().filter(|(_, k)| *k == AssetKind::VfxEffect) {
        let bytes = source
            .artifact(reference, AssetKind::VfxEffect)
            .map_err(fail(reference))?;
        artifacts.push((reference.to_string(), bytes));
    }
    artifacts.extend(
        described
            .iter()
            .map(|(n, bytes)| (n.clone(), bytes.to_vec())),
    );
    let mut effects = Vec::new();
    let mut particle_materials = BTreeSet::new();
    for (path, bytes) in artifacts {
        let effect: Effect = postcard::from_bytes(&bytes).map_err(|e| RenderError::Asset {
            reference: path.clone(),
            message: e.to_string(),
        })?;
        let mut modules = BTreeMap::new();
        for module in crate::assets::effect_modules(&effect) {
            let bytes = source
                .artifact(&module, AssetKind::VfxModule)
                .map_err(fail(&module))?;
            let code: ProjectModule =
                postcard::from_bytes(&bytes).map_err(|e| fail(&module)(e.to_string()))?;
            modules.insert(module, code);
        }
        particle_materials.extend(crate::assets::effect_materials(&effect));
        let inputs = crate::sparx::effects::kernel_inputs(&effect, &modules);
        effects.push(ReachedEffect {
            path,
            effect,
            inputs,
        });
    }
    let mut references: BTreeSet<AssetRef> = assets
        .iter()
        .filter(|(_, k)| *k == AssetKind::Material)
        .map(|(r, _)| r.clone())
        .collect();
    references.extend(particle_materials.iter().cloned());
    let mut materials = Vec::new();
    for reference in references {
        let material = source.material(&reference).map_err(fail(&reference))?;
        materials.push(ReachedMaterial {
            on_particles: particle_materials.contains(&reference),
            reference,
            material,
        });
    }
    Ok((materials, effects))
}

/// Every request the renderer can make for `target` in a project with DDC `ddc` and closure
/// budget `budget`, drawing `materials` and `effects`: the fixed list, then each material's and
/// each distinct emitter stack's. Generated sources are written to the DDC (as the renderer
/// does), so the requests compile. Requests come once each, in a stable order.
pub fn requests(
    target: Target,
    ddc: &Path,
    budget: ClosureBudget,
    (materials, effects): (&[ReachedMaterial], &[ReachedEffect]),
) -> Result<Vec<CompileRequest>, RenderError> {
    let mut out = fixed_requests(target)?;
    for m in materials {
        out.extend(material_requests(m, budget, target, ddc)?);
    }
    let store = KernelStore::in_ddc_root(ddc);
    let mut stacks = BTreeSet::new();
    for e in effects {
        out.extend(effect_requests(e, target, &store, &mut stacks)?);
    }
    unique(out, ddc)
}

/// The engine's own requests for `target`, independent of the project: every render shader
/// entry (less test harnesses and editor-only views) with the variants its passes compile.
pub fn fixed_requests(target: Target) -> Result<Vec<CompileRequest>, RenderError> {
    let mut out = Vec::new();
    for (file, entry, stage) in render_entries()? {
        if entry.ends_with("_check") || EDITOR_ONLY.contains(&(file.as_str(), entry.as_str())) {
            continue;
        }
        for defines in variants(&file, &entry) {
            out.push(render_request(
                (&file, &entry, stage),
                target,
                defines,
                include_dirs(),
            ));
        }
    }
    Ok(out)
}

/// The define sets one entry compiles with (one, empty, for most).
fn variants(file: &str, entry: &str) -> Vec<BTreeMap<String, String>> {
    let on = |name: &str| BTreeMap::from([(name.to_owned(), "1".to_owned())]);
    match (file, entry) {
        ("tonemap.slang", "tonemap_post") => TonemapFeatures::played()
            .filter(|f| !f.is_empty())
            .map(TonemapFeatures::defines)
            .collect(),
        // Probes trace in software, or with ray queries where the device has them.
        ("gi_update.slang", "gi_trace") => vec![BTreeMap::new(), on("GI_RAY_QUERY")],
        ("trace_hw.slang", "trace_hw") => vec![on("TRACE_RAY_QUERY")],
        // The cards' rays past the clipmap: the far field, or ray queries.
        ("card_radiosity.slang", "card_gather")
        | ("card_loose.slang", "card_loose")
        | ("card_light.slang", "card_light") => {
            vec![BTreeMap::new(), on("TRACE_RAY_QUERY")]
        }
        _ => vec![BTreeMap::new()],
    }
}

/// Every `[shader("stage")]` entry of the render shaders, by file name.
fn render_entries() -> Result<Vec<(String, String, Stage)>, RenderError> {
    let dir = shader_dir();
    let fail = |e: std::io::Error| RenderError::Shader(format!("{}: {e}", dir.display()));
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(fail)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "slang"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).map_err(fail)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with("_check.slang") {
            continue;
        }
        out.extend(
            entries(&text)
                .map_err(|m| RenderError::Shader(format!("{}: {m}", path.display())))?
                .into_iter()
                .map(|(entry, stage)| (name.to_string(), entry, stage)),
        );
    }
    Ok(out)
}

/// The entry points a Slang file marks `[shader("stage")]`, with the name on the next line that
/// isn't another attribute.
fn entries(text: &str) -> Result<Vec<(String, Stage)>, String> {
    let mut out = Vec::new();
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let Some(stage) = line
            .strip_prefix("[shader(\"")
            .and_then(|r| r.split_once('"'))
            .map(|(s, _)| s)
        else {
            continue;
        };
        let stage = stage_of(stage)?;
        let signature = lines
            .by_ref()
            .find(|l| !l.starts_with('['))
            .ok_or("an entry attribute ends the file")?;
        let name = signature
            .split('(')
            .next()
            .and_then(|head| head.split_whitespace().last())
            .ok_or_else(|| format!("no entry name in {signature:?}"))?;
        out.push((name.to_owned(), stage));
    }
    Ok(out)
}

fn stage_of(name: &str) -> Result<Stage, String> {
    Ok(match name {
        "compute" => Stage::Compute,
        "vertex" => Stage::Vertex,
        "fragment" => Stage::Fragment,
        "mesh" => Stage::Mesh,
        "amplification" => Stage::Amplification,
        other => return Err(format!("unknown stage {other:?}")),
    })
}

/// The requests `reached` adds under `budget`: its shape's forward, capture, vertex, prepass and
/// mask stages for a surface; its domain's stage for a sky, fog volume, UI or post-process
/// material; the particles' fragment when an effect draws with it. Nothing for a one-slab
/// material without a graph (the base shaders are in the fixed list) or a decal.
pub fn material_requests(
    reached: &ReachedMaterial,
    budget: ClosureBudget,
    target: Target,
    ddc: &Path,
) -> Result<Vec<CompileRequest>, RenderError> {
    let fitted = crate::programs::fit(&reached.reference, &reached.material, budget)?;
    let Some(shape) = fitted.shape.as_ref() else {
        return Ok(Vec::new());
    };
    let at = Requests {
        target,
        dir: material_shader_dir(ddc),
    };
    let mut out = match reached.material.domain {
        MaterialDomain::Surface => at.surface(shape, &fitted.material)?,
        MaterialDomain::Decal => Vec::new(),
        MaterialDomain::Sky => at.domain(("sky.slang", "sky_material_fs"), shape, [])?,
        MaterialDomain::Fog => {
            let density = crate::fog::media::density_drive(&fitted.program, shape.shader());
            let defines = density.map(|d| ("FOG_DENSITY_DRIVE".to_owned(), d.to_string()));
            at.domain(("fog_volumes.slang", "fog_volume_media"), shape, defines)?
        }
        MaterialDomain::Ui | MaterialDomain::PostProcess => {
            at.domain(("draw_target.slang", "draw_target_fs"), shape, [])?
        }
    };
    if reached.on_particles && shape.shader().is_some() {
        out.extend(at.domain(("sparx_draw.slang", "sparx_sprite_fs"), shape, [])?);
    }
    Ok(out)
}

/// Builds material requests for one target, writing generated modules under `dir`.
struct Requests {
    target: Target,
    dir: PathBuf,
}

impl Requests {
    /// A surface's stages, as `Pipelines` compiles them.
    fn surface(
        &self,
        shape: &ProgramShape,
        material: &Material,
    ) -> Result<Vec<CompileRequest>, RenderError> {
        let mut out = Vec::new();
        for entry in ["fs", "card_capture_fs"] {
            out.push(self.shaped(entry, shape)?);
        }
        let Some(shader) = shape.shader() else {
            return Ok(out);
        };
        if let Some(vertex) = shader.vertex() {
            out.push(self.pass(("vs", Stage::Vertex), &vertex)?);
        }
        if let Some(part) = shape.pass(PassDrives::Normals) {
            for entry in PREPASS_NORMALS_ENTRIES {
                out.push(self.pass((entry, Stage::Fragment), &part)?);
            }
        }
        let kind = CasterKind::of_material(material);
        let runs = shape.displaces() || shape.offsets_depth();
        let passes = [false, true]
            .into_iter()
            .filter_map(|pages| kind.and_then(|k| k.mask_pass(pages)))
            .chain(
                (kind == Some(CasterKind::Cutout) || runs)
                    .then_some(crate::pipelines::MaskPass::Cutout),
            );
        for pass in passes {
            let Some(part) = shape.pass(pass.drives()) else {
                continue;
            };
            let (vs, fs) = pass.entries();
            out.push(self.pass((vs, Stage::Vertex), &part)?);
            out.push(self.pass((fs, Stage::Fragment), &part)?);
        }
        Ok(out)
    }

    /// `forward.slang`'s fragment `entry` specialized to `shape` (`compile_fragment`).
    fn shaped(&self, entry: &str, shape: &ProgramShape) -> Result<CompileRequest, RenderError> {
        let mut dirs = include_dirs();
        if let Some(shader) = shape.shader() {
            dirs.push(self.generated(shader)?);
        }
        Ok(render_request(
            ("forward.slang", entry, Stage::Fragment),
            self.target,
            shape.defines(),
            dirs,
        ))
    }

    /// `forward.slang`'s `entry` specialized to a graph's pass shape (`pass_stage`).
    fn pass(
        &self,
        (entry, stage): (&str, Stage),
        part: &ShaderShape,
    ) -> Result<CompileRequest, RenderError> {
        let mut dirs = include_dirs();
        dirs.push(self.generated(part)?);
        Ok(render_request(
            ("forward.slang", entry, stage),
            self.target,
            part.defines(),
            dirs,
        ))
    }

    /// A domain stage running the material's graph plus `defines` (`material_stage`); none
    /// without a graph (the plain entry is in the fixed list).
    fn domain(
        &self,
        (file, entry): (&str, &str),
        shape: &ProgramShape,
        defines: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Vec<CompileRequest>, RenderError> {
        let Some(shader) = shape.shader() else {
            return Ok(Vec::new());
        };
        let stage = match file {
            "fog_volumes.slang" => Stage::Compute,
            _ => Stage::Fragment,
        };
        let mut defines: BTreeMap<String, String> = defines.into_iter().collect();
        defines.extend(shader.defines());
        let mut dirs = include_dirs();
        dirs.push(self.generated(shader)?);
        Ok(vec![render_request(
            (file, entry, stage),
            self.target,
            defines,
            dirs,
        )])
    }

    fn generated(&self, shader: &ShaderShape) -> Result<PathBuf, RenderError> {
        generated_module(&self.dir, &shader.name(), shader.code())
    }
}

/// The two kernel requests of each emitter of `reached` whose stack isn't in `seen` yet; the
/// kernels' sources are written to `store`.
pub fn effect_requests(
    reached: &ReachedEffect,
    target: Target,
    store: &KernelStore,
    seen: &mut BTreeSet<String>,
) -> Result<Vec<CompileRequest>, RenderError> {
    let fail = |d: Vec<concordia_sparx::VfxDiagnostic>| {
        let text: Vec<String> = d
            .iter()
            .map(|d| format!("{}: {}", d.path, d.message))
            .collect();
        RenderError::Sparx(format!("{}: {}", reached.path, text.join("; ")))
    };
    let mut out = Vec::new();
    for emitter in reached.effect.emitters.keys() {
        let source = EmitterSource {
            effect_path: &reached.path,
            effect: &reached.effect,
            emitter,
        };
        let layout = layout_for(&source, &reached.inputs).map_err(fail)?;
        let kernels = assemble(&source, &layout, &reached.inputs).map_err(fail)?;
        if !seen.insert(kernels.key.clone()) {
            continue;
        }
        for kernel in [&kernels.spawn, &kernels.update] {
            store.ensure(kernel).map_err(|e| {
                RenderError::Shader(format!("{}: {e}", store.path(kernel).display()))
            })?;
        }
        out.extend(crate::sparx::kernel_requests(&kernels, target, store));
    }
    Ok(out)
}

/// `requests` once each (by logical key), in order.
fn unique(requests: Vec<CompileRequest>, ddc: &Path) -> Result<Vec<CompileRequest>, RenderError> {
    let roots = shader_roots(ddc).map_err(|e| RenderError::Shader(e.to_string()))?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for r in requests {
        let key = roots
            .key(&r)
            .map_err(|e| RenderError::Shader(e.to_string()))?;
        if seen.insert(key) {
            out.push(r);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use concordia_assets::read_material;

    use super::*;

    fn budget() -> ClosureBudget {
        ClosureBudget::new(ClosureBudget::MAX).unwrap()
    }

    fn listed(target: Target) -> Vec<CompileRequest> {
        fixed_requests(target).unwrap()
    }

    fn count(list: &[CompileRequest], file: &str, entry: &str) -> usize {
        list.iter()
            .filter(|r| r.path.ends_with(file) && r.entry == entry)
            .count()
    }

    /// Noise into a blend's mix: a shader-graph surface (ADR-0386).
    const DRIVEN: &str = r#"(
        nodes: { "base": Slab(()), "dust": Slab(()), "h": Horizontal(a: "base", b: "dust", mix: 0.5) },
        root: "h",
        shader: (
            nodes: { "n": (op: "noise.value", inputs: {"scale": Value(Float(2.0))}) },
            drives: { "dust.roughness": Link("n", "out"), "h.mix": Link("n", "out") },
        ),
    )"#;

    fn reached(text: &str) -> ReachedMaterial {
        ReachedMaterial {
            reference: "builtin:material/test".parse().unwrap(),
            material: read_material(text).unwrap(),
            on_particles: false,
        }
    }

    /// The fixed list holds every game entry of the render shaders on both targets, with the
    /// tonemap family, GI's ray-query form and the hardware tracer's define; no test harness or
    /// editor-only view; and every request has a path-free key.
    #[test]
    fn the_fixed_list_covers_every_entry_for_both_targets() {
        let ddc = tempfile::tempdir().unwrap();
        let roots = shader_roots(ddc.path()).unwrap();
        let entries = render_entries().unwrap();
        for target in [Target::Msl, Target::SpirV] {
            let list = listed(target);
            assert!(list.iter().all(|r| r.target == target));
            for (file, entry, _) in &entries {
                let editor = EDITOR_ONLY.contains(&(file.as_str(), entry.as_str()));
                let want = !(entry.ends_with("_check") || editor);
                assert_eq!(count(&list, file, entry) > 0, want, "{file} {entry}");
            }
            assert_eq!(count(&list, "tonemap.slang", "tonemap"), 1);
            assert_eq!(count(&list, "tonemap.slang", "tonemap_post"), 31);
            assert!(
                list.iter()
                    .all(|r| !r.defines.contains_key("TONEMAP_BLOOM_VIEW")),
                "the bloom view is the editor's"
            );
            assert_eq!(count(&list, "gi_update.slang", "gi_trace"), 2);
            let hw: Vec<_> = list.iter().filter(|r| r.entry == "trace_hw").collect();
            assert_eq!(hw.len(), 1);
            assert!(hw[0].defines.contains_key("TRACE_RAY_QUERY"));
            assert!(count(&list, "meshlet.slang", "meshlet_mesh") == 1);
            let keys: BTreeSet<_> = list.iter().map(|r| roots.key(r).unwrap()).collect();
            assert_eq!(keys.len(), list.len(), "each request once");
            println!("{target:?}: {} fixed requests", list.len());
        }
    }

    /// Every `"file.slang", "entry"` the renderer's code compiles is an entry of the fixed list
    /// (or a test harness), so the list and the compile sites can't drift apart unseen.
    #[test]
    fn every_compile_site_names_a_listed_entry() {
        let list = listed(Target::SpirV);
        let names: BTreeSet<(String, String)> = list
            .iter()
            .map(|r| {
                let file = r.path.file_name().unwrap().to_string_lossy().to_string();
                (file, r.entry.clone())
            })
            .collect();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        let mut sites = 0;
        for path in rust_files(&src) {
            // Inside `src` only: the checkout's own folder may be called anything.
            let name = path.strip_prefix(&src).unwrap().to_string_lossy();
            if name.contains("test")
                || name.ends_with("_check.rs")
                || name.ends_with("inventory.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (file, entry) in literal_pairs(&text) {
                if entry.ends_with("_check") || file.ends_with("_check.slang") {
                    continue;
                }
                let editor = EDITOR_ONLY.contains(&(file.as_str(), entry.as_str()));
                sites += 1;
                if !editor && !names.contains(&(file.clone(), entry.clone())) {
                    missing.push(format!("{}: {file} {entry}", path.display()));
                }
            }
        }
        assert!(sites > 40, "{sites} compile sites found");
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    fn rust_files(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(rust_files(&p));
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
        out
    }

    /// `"<file>.slang", "<entry>"` pairs on one line.
    fn literal_pairs(text: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for line in text.lines() {
            let mut rest = line;
            while let Some(at) = rest.find(".slang\"") {
                let head = &rest[..at];
                let Some(open) = head.rfind('"') else { break };
                let file = format!("{}.slang", &head[open + 1..]);
                let tail = &rest[at + ".slang\"".len()..];
                let entry = tail
                    .trim_start()
                    .strip_prefix(',')
                    .map(str::trim_start)
                    .and_then(|t| t.strip_prefix('"'))
                    .and_then(|t| t.split_once('"'))
                    .map(|(e, _)| e.to_owned());
                if let Some(entry) = entry.filter(|e| !e.is_empty() && !e.contains(' ')) {
                    out.push((file, entry));
                }
                rest = tail;
            }
        }
        out
    }

    /// A shader-graph surface lists its forward and capture fragments with its graph's module
    /// (written into the DDC, named by its hash) and no absolute path in its keys; a one-slab
    /// material without a graph lists nothing.
    #[test]
    fn a_shader_graph_material_is_listed() {
        let ddc = tempfile::tempdir().unwrap();
        let roots = shader_roots(ddc.path()).unwrap();
        let list =
            material_requests(&reached(DRIVEN), budget(), Target::SpirV, ddc.path()).unwrap();
        let entries: BTreeSet<&str> = list.iter().map(|r| r.entry.as_str()).collect();
        for e in ["fs", "card_capture_fs"] {
            assert!(entries.contains(e), "{e} in {entries:?}");
        }
        for r in &list {
            assert_eq!(r.defines.get("SHAPE_SHADER").map(String::as_str), Some("1"));
            let module = r.include_dirs.last().unwrap();
            assert!(
                module.join("shader_graph.slang").is_file(),
                "{}",
                module.display()
            );
            let key = roots.key(r).unwrap();
            assert!(
                key.modules.last().unwrap().starts_with("material-shaders:"),
                "{key}"
            );
        }
        let plain = material_requests(
            &reached("(nodes: { \"s\": Slab(()) }, root: \"s\")"),
            budget(),
            Target::SpirV,
            ddc.path(),
        )
        .unwrap();
        assert!(plain.is_empty(), "{plain:?}");
        let mut particles = reached(DRIVEN);
        particles.on_particles = true;
        let with = material_requests(&particles, budget(), Target::Msl, ddc.path()).unwrap();
        assert_eq!(
            with.iter().filter(|r| r.entry == "sparx_sprite_fs").count(),
            1
        );
    }

    /// Effects add two kernels per distinct emitter stack: the same effect twice adds two.
    #[test]
    fn an_effect_adds_its_two_kernels_once() {
        let ddc = tempfile::tempdir().unwrap();
        let effect = concordia_sparx::read_effect(include_str!(
            "../../concordia-sparx/tests/fixtures/puff.vfx.ron"
        ))
        .unwrap();
        let reached = ReachedEffect {
            path: "fx/puff.vfx.ron".into(),
            effect,
            inputs: KernelInputs::builtins(),
        };
        let both = [reached.clone(), reached];
        let all = requests(Target::SpirV, ddc.path(), budget(), (&[], &both)).unwrap();
        let fixed = listed(Target::SpirV).len();
        assert_eq!(all.len(), fixed + 2);
        let kernels: Vec<_> = all[fixed..].iter().collect();
        assert_eq!(kernels[0].entry, "sparx_spawn");
        assert_eq!(kernels[1].entry, "sparx_update");
        assert!(
            kernels.iter().all(|k| k.path.is_file()),
            "kernel sources are written"
        );
        let roots = shader_roots(ddc.path()).unwrap();
        assert!(
            roots
                .key(kernels[0])
                .unwrap()
                .file
                .starts_with("sparx-kernels:")
        );
    }

    /// The whole fixed list compiles for Metal and to SPIR-V the Vulkan backend accepts (the
    /// cook compiles exactly this list; 19.2).
    #[test]
    fn fixed_list_compiles_for_metal_and_vulkan() {
        use concordia_shaders::{ShaderCode, ShaderCompiler};
        let compiler = concordia_testkit::shaders::shader_compiler();
        let all: Vec<CompileRequest> = [Target::Msl, Target::SpirV]
            .into_iter()
            .flat_map(listed)
            .collect();
        let refused = std::sync::Mutex::new(Vec::new());
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(r) = all.get(i) else { break };
                        let what = format!(
                            "{} {} {:?} {:?}",
                            r.path.display(),
                            r.entry,
                            r.target,
                            r.defines
                        );
                        let checked =
                            compiler
                                .compile(r)
                                .map_err(|e| e.to_string())
                                .and_then(|m| match &m.code {
                                    ShaderCode::SpirV(w) => {
                                        concordia_rhi_vulkan::check_spirv_module(w)
                                            .map_err(|e| e.to_string())
                                    }
                                    ShaderCode::Msl(msl) => {
                                        concordia_shaders::check_metal_stage_in(msl)
                                            .map_err(|e| e.to_string())
                                    }
                                });
                        if let Err(e) = checked {
                            refused.lock().unwrap().push(format!("{what}: {e}"));
                        }
                    }
                });
            }
        });
        let refused = refused.into_inner().unwrap();
        assert!(refused.is_empty(), "{}", refused.join("\n"));
    }
}
