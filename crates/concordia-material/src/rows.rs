//! Material programs as shader rows (ADR-0068; read by `shaders/material.slang`'s
//! `closure_factors`, the renderer's `forward.slang` and the GPU path tracer): a header row (closures,
//! ops, flags, mask cutoff), one row per op (kind, slab index or mix texture, parameter, mix UV
//! entry), then [`CLOSURE_ROWS`] rows per closure, then the UV entries (M5 5.0): two rows per
//! distinct non-default texture transform, `[m00, m01, m02, set]` and `[m10, m11, m12, 0]` with
//! uv' = M · (u, v, 1). Slots name their entry by its row (from the material's first), or
//! [`NO_UV`]. Rows are `uint4`; floats are stored as their bits.

use concordia_assets::{
    AlphaMode, AssetRef, LightDiffuse, LightModel, LightSpecular, Material, MaterialNode,
    NormalBlend, ProjectionSpace, Slab, TextureUv, Triplanar, UvSet,
};

use crate::{ClosureBudget, MaterialProgram, Op};

/// The texture index meaning "no texture" (the factor alone applies).
pub const NO_TEXTURE: u32 = u32::MAX;
/// A texture index's flag (M21 21.81): the slot reads its nearest texel (`TextureFilter::Nearest`;
/// shaders sample `SAMPLER_NEAREST_REPEAT` and mask it off).
pub const TEXTURE_NEAREST: u32 = 1 << 31;

/// `index` (a bindless index or [`NO_TEXTURE`]) flagged with how `uv` filters it.
pub fn slot_index(index: u32, uv: &TextureUv) -> u32 {
    match index != NO_TEXTURE && uv.nearest() {
        true => index | TEXTURE_NEAREST,
        false => index,
    }
}

/// One `uint4` row.
pub type Row = [u32; 4];

/// Header flag: unlit.
pub const FLAG_UNLIT: u32 = 1;
/// Header flag: alpha-tested.
pub const FLAG_MASK: u32 = 2;
/// Header flag: translucent, blended over what is behind (any translucent alpha mode).
pub const FLAG_BLEND: u32 = 4;
/// Header flag: premultiplied, so coverage doesn't scale the shading (with `FLAG_BLEND`).
pub const FLAG_PREMUL: u32 = 8;
/// Header flag: additive, so the fog adds no light of its own (with `FLAG_BLEND`).
pub const FLAG_ADDITIVE: u32 = 16;
/// Header flag: modulating, so the colour multiplies what is behind (with `FLAG_BLEND`,
/// `FLAG_PREMUL` and `FLAG_UNLIT`: shaded unlit, not scaled by coverage).
pub const FLAG_MODULATE: u32 = 32;
/// Header flag: not fogged (M21 21.48; Unreal's "Apply Fogging" off, Godot's `fog_disabled`).
pub const FLAG_NO_FOG: u32 = 64;
/// Header flag: receives no shadows (M21 21.48; Godot's `shadows_disabled`).
pub const FLAG_NO_SHADOWS: u32 = 128;
/// Header flag: no ambient, environment or GI light (M21 21.85; Godot's `ambient_light_disabled`).
pub const FLAG_NO_AMBIENT: u32 = 256;

/// Op: push a slab.
pub const OP_SLAB: u32 = 0;
/// Op: layer the top two.
pub const OP_VERTICAL: u32 = 1;
/// Op: mix the top two.
pub const OP_HORIZONTAL: u32 = 2;
/// Op: scale the top by coverage.
pub const OP_COVERAGE: u32 = 3;

/// Feature bits (`Closure::features` in `material.slang`).
pub const FEATURE_HAZE: u32 = 1;
/// Fuzz (sheen).
pub const FEATURE_FUZZ: u32 = 2;
/// Subsurface wrap.
pub const FEATURE_SUBSURFACE: u32 = 4;
/// Thin film.
pub const FEATURE_THIN_FILM: u32 = 8;
/// Custom lighting (M21 21.16): rows 4–6 hold the light model ([`light_words`]) instead of haze,
/// film, fuzz and mean free path.
pub const FEATURE_LIGHT: u32 = 16;

/// Custom-lit diffuse kinds (`light_words`' first word, low four bits; `material.slang`'s
/// `LIGHT_*`): Lambert, Wrap, Toon, Ramp, Function, None, Standard, Burley.
pub const LIGHT_DIFFUSE_KINDS: [&str; 8] = [
    "Lambert", "Wrap", "Toon", "Ramp", "Function", "None", "Standard", "Burley",
];
/// Custom-lit specular kinds (the first word's bits 4–7): Ggx, Toon, Function, None.
pub const LIGHT_SPECULAR_KINDS: [&str; 4] = ["Ggx", "Toon", "Function", "None"];
/// The first word's flag: the light model has a rim term.
pub const LIGHT_RIM: u32 = 256;

/// Rows per closure.
pub const CLOSURE_ROWS: usize = 10;

/// A slot reading `uv0` untransformed (no UV entry).
pub const NO_UV: u32 = u32::MAX;
/// Triplanar flag: the slab projects its textures.
pub const TRIPLANAR_ON: u32 = 1;
/// Triplanar flag: in object space (else world).
pub const TRIPLANAR_OBJECT: u32 = 2;
/// Triplanar flag: reoriented normal blend (else whiteout).
pub const TRIPLANAR_RNM: u32 = 4;
/// The most ops a program may have (the shader's loop bound).
pub const MAX_OPS: usize = 64;

/// The rows of `program` (compiled from `material`), given a texture's bindless index.
pub fn material_rows(
    material: &Material,
    program: &MaterialProgram,
    texture: &dyn Fn(&AssetRef) -> Option<u32>,
) -> Result<Vec<Row>, String> {
    let (closures, ops) = (program.closures(), program.ops().len());
    if closures > usize::from(ClosureBudget::MAX) {
        return Err(format!(
            "{closures} closures, more than the shader's {}",
            ClosureBudget::MAX
        ));
    }
    if ops > MAX_OPS {
        return Err(format!(
            "{ops} operations, more than the shader's {MAX_OPS}"
        ));
    }
    let index = |r: &Option<AssetRef>| r.as_ref().and_then(texture).unwrap_or(NO_TEXTURE);
    let (flags, cutoff) = flags(material);
    let shader = shader_rows(program, texture);
    debug_assert_eq!(
        shader_section(program).map_or(0, |s| s.end - s.emission),
        shader.len()
    );
    let first_uv = 1 + ops + closures * CLOSURE_ROWS + shader.len();
    let mut rows = Vec::with_capacity(first_uv);
    rows.push([closures as u32, ops as u32, flags, cutoff.to_bits()]);
    let mut uvs = UvEntries::new(first_uv);
    rows.extend(program.ops().iter().map(|op| op_row(op, &index, &mut uvs)));
    for (_, slab) in program.slabs() {
        rows.extend(closure_rows(slab, &index, &mut uvs));
    }
    rows.extend(shader);
    rows.extend(uvs.rows);
    Ok(rows)
}

/// Where a shader graph's rows sit among a material's rows (from its first), as
/// [`material_rows`] writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderSection {
    /// The first closure's emission before strength (one row per closure).
    pub emission: usize,
    /// The graph's textures, four per row.
    pub textures: usize,
    /// Its literal slots, one per row; with a World Position Offset, its bound follows them
    /// (M21 21.13).
    pub slots: usize,
    /// The row after the section.
    pub end: usize,
}

/// The shader section of `program`'s rows, if it has a shader graph.
pub fn shader_section(program: &MaterialProgram) -> Option<ShaderSection> {
    let shader = program.shader()?;
    let emission = 1 + program.ops().len() + program.closures() * CLOSURE_ROWS;
    let textures = emission + program.closures();
    let slots = textures + shader.textures().len().div_ceil(4);
    Some(ShaderSection {
        emission,
        textures,
        slots,
        end: slots + shader.slots().len() + usize::from(program.displacement().is_some()),
    })
}

/// A shader graph's rows (ADR-0386), after the closures: per closure its emission before
/// strength and the strength; the graph's textures, four per row; its literal slots; with a World
/// Position Offset, its bound.
fn shader_rows(program: &MaterialProgram, texture: &dyn Fn(&AssetRef) -> Option<u32>) -> Vec<Row> {
    let Some(shader) = program.shader() else {
        return Vec::new();
    };
    let bits = |v: [f32; 4]| v.map(f32::to_bits);
    let mut rows: Vec<Row> = program
        .slabs()
        .iter()
        .map(|(_, s)| {
            bits([
                s.emissive[0],
                s.emissive[1],
                s.emissive[2],
                s.emissive_strength,
            ])
        })
        .collect();
    let indices: Vec<u32> = shader
        .textures()
        .iter()
        .map(|t| {
            t.parse::<AssetRef>()
                .ok()
                .as_ref()
                .and_then(texture)
                .unwrap_or(NO_TEXTURE)
        })
        .collect();
    rows.extend(
        indices
            .chunks(4)
            .map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or(NO_TEXTURE))),
    );
    rows.extend(shader.slots().iter().map(|s| bits(*s)));
    // The World Position Offset's bound, the slot after the literals (`SHADER_WPO_BOUND`).
    if let Some(bound) = program.offset_clamp() {
        rows.push(bits([bound, 0.0, 0.0, 0.0]));
    }
    rows
}

/// Field codes of a shader graph's drive targets (`material.slang`'s `DRIVE_*`), by index.
pub const DRIVE_FIELDS: [&str; 11] = [
    "base_color",
    "metallic",
    "roughness",
    "specular",
    "occlusion",
    "normal",
    "emissive",
    "emissive_strength",
    "transmittance",
    "mix",
    "coverage",
];

/// One place a drive lands (ADR-0386): its value, the closure (or, for `mix` and `coverage`, the
/// op) it sets, and the field's code in [`DRIVE_FIELDS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DriveUse {
    /// The drive's index in `ShaderProgram::drives`.
    pub drive: u32,
    /// The closure's index, or the op's for `mix` and `coverage`.
    pub at: u32,
    /// The field's code.
    pub field: u32,
}

/// Every use of `program`'s drives, in drive order (a node used twice is driven twice; none
/// without a shader graph), as `MaterialProgram::driven` applies them.
pub fn drive_uses(program: &MaterialProgram) -> Vec<DriveUse> {
    let Some(shader) = program.shader() else {
        return Vec::new();
    };
    let mut uses = Vec::new();
    for (d, drive) in shader.drives().iter().enumerate() {
        let Some((node, field)) = drive.target.rsplit_once('.') else {
            continue;
        };
        let Some(code) = DRIVE_FIELDS.iter().position(|f| *f == field) else {
            continue;
        };
        let names: Vec<&str> = match field {
            "mix" | "coverage" => program.op_nodes().iter().map(String::as_str).collect(),
            _ => program.slabs().iter().map(|(n, _)| n.as_str()).collect(),
        };
        uses.extend(
            names
                .iter()
                .enumerate()
                .filter(|(_, name)| **name == node)
                .map(|(at, _)| DriveUse {
                    drive: d as u32,
                    at: at as u32,
                    field: code as u32,
                }),
        );
    }
    uses
}

/// The distinct non-default UV transforms, as rows placed from `first`.
struct UvEntries {
    first: usize,
    seen: Vec<TextureUv>,
    rows: Vec<Row>,
}

impl UvEntries {
    fn new(first: usize) -> Self {
        Self {
            first,
            seen: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// The row of `uv`'s entry (added on first use), or [`NO_UV`] for the default (the filter
    /// rides on the texture index, [`slot_index`]).
    fn entry(&mut self, uv: &TextureUv) -> u32 {
        let uv = &uv.transform();
        if uv.is_default() {
            return NO_UV;
        }
        let at = match self.seen.iter().position(|s| s == uv) {
            Some(at) => at,
            None => {
                self.seen.push(*uv);
                self.rows.extend(uv_rows(uv));
                self.seen.len() - 1
            }
        };
        (self.first + at * 2) as u32
    }
}

/// A transform's two rows: the 2×3 matrix (`uv::uv_matrix`) and the set.
fn uv_rows(uv: &TextureUv) -> [Row; 2] {
    let [r0, r1] = crate::uv::uv_matrix(uv);
    let set = match uv.set {
        UvSet::Uv0 => 0,
        UvSet::Uv1 => 1,
    };
    [
        [r0[0].to_bits(), r0[1].to_bits(), r0[2].to_bits(), set],
        [r1[0].to_bits(), r1[1].to_bits(), r1[2].to_bits(), 0],
    ]
}

/// A slab's triplanar row words: flags, scale and sharpness (all 0 without projection).
fn triplanar_words(triplanar: Option<&Triplanar>) -> [u32; 3] {
    let Some(t) = triplanar else {
        return [0; 3];
    };
    let mut flags = TRIPLANAR_ON;
    if t.space == ProjectionSpace::Object {
        flags |= TRIPLANAR_OBJECT;
    }
    if t.normal_blend == NormalBlend::Reoriented {
        flags |= TRIPLANAR_RNM;
    }
    [flags, t.scale.to_bits(), t.sharpness.to_bits()]
}

/// Shader flags and the mask cutoff.
fn flags(material: &Material) -> (u32, f32) {
    let mut flags = if material.unlit { FLAG_UNLIT } else { 0 };
    let mut cutoff = 0.0;
    match material.alpha_mode {
        AlphaMode::Opaque => {}
        AlphaMode::Mask { cutoff: c } => {
            flags |= FLAG_MASK;
            cutoff = c;
        }
        AlphaMode::Blend => flags |= FLAG_BLEND,
        AlphaMode::Additive => flags |= FLAG_BLEND | FLAG_ADDITIVE,
        AlphaMode::Premultiplied => flags |= FLAG_BLEND | FLAG_PREMUL,
        AlphaMode::Modulate => flags |= FLAG_BLEND | FLAG_PREMUL | FLAG_MODULATE | FLAG_UNLIT,
    }
    if !material.fog {
        flags |= FLAG_NO_FOG;
    }
    if !material.receive_shadows {
        flags |= FLAG_NO_SHADOWS;
    }
    if !material.ambient {
        flags |= FLAG_NO_AMBIENT;
    }
    // A translucent material's depth pre-pass keeps its opaque-enough pixels (M21 21.50).
    if material.depth_prepass() {
        cutoff = concordia_assets::PREPASS_ALPHA;
    }
    (flags, cutoff)
}

fn op_row(op: &Op, texture: &dyn Fn(&Option<AssetRef>) -> u32, uvs: &mut UvEntries) -> Row {
    match op {
        Op::Slab(i) => [OP_SLAB, *i as u32, 0, 0],
        Op::Vertical => [OP_VERTICAL, 0, 0, 0],
        Op::Horizontal {
            mix,
            mix_texture,
            mix_uv,
        } => [
            OP_HORIZONTAL,
            slot_index(texture(mix_texture), mix_uv),
            mix.to_bits(),
            uvs.entry(mix_uv),
        ],
        Op::Coverage { coverage } => [OP_COVERAGE, 0, coverage.to_bits(), 0],
    }
}

/// A slab's rows: base color; emission and metallic; transmittance and specular; roughness,
/// normal scale, occlusion strength and features; haze and film; fuzz; mean free path and the
/// emissive texture; the other four textures; their UV entries; the emissive UV entry and the
/// triplanar flags, scale and sharpness.
fn closure_rows(
    slab: &Slab,
    texture: &dyn Fn(&Option<AssetRef>) -> u32,
    uvs: &mut UvEntries,
) -> [Row; CLOSURE_ROWS] {
    let bits = |v: [f32; 4]| v.map(f32::to_bits);
    let e = slab.emissive.map(|c| c * slab.emissive_strength);
    let [t0, t1, t2] = slab.transmittance;
    let (haze_r, haze_w) = slab.haze.map_or((0.0, 0.0), |h| (h.roughness, h.weight));
    let (film_d, film_ior) = slab
        .thin_film
        .map_or((0.0, 1.0), |f| (f.thickness_nm, f.ior));
    let ([f0, f1, f2], fuzz_r) = slab
        .fuzz
        .map_or(([0.0; 3], 0.0), |f| (f.color, f.roughness));
    let [m0, m1, m2] = slab.subsurface.map_or([0.0; 3], |s| s.mean_free_path);
    let mut scalars = bits([
        slab.roughness,
        slab.normal_scale,
        slab.occlusion_strength,
        0.0,
    ]);
    scalars[3] = features(slab);
    let mut mfp = bits([m0, m1, m2, 0.0]);
    let mut features_rows = [
        bits([haze_r, haze_w, film_d, film_ior]),
        bits([f0, f1, f2, fuzz_r]),
    ];
    if let Some(model) = &slab.light {
        let ramp = model.ramp().cloned();
        let w = light_words(model, texture(&ramp));
        features_rows = [[w[0], w[1], w[2], w[3]], [w[4], w[5], w[6], w[7]]];
        mfp = [w[8], w[9], w[10], 0];
    }
    mfp[3] = slot_index(texture(&slab.emissive_texture), &slab.emissive_uv);
    let tri = triplanar_words(slab.triplanar.as_ref());
    let [features4, features5] = features_rows;
    [
        bits(slab.base_color),
        bits([e[0], e[1], e[2], slab.metallic]),
        bits([t0, t1, t2, slab.specular]),
        scalars,
        features4,
        features5,
        mfp,
        [
            slot_index(texture(&slab.base_color_texture), &slab.base_color_uv),
            slot_index(
                texture(&slab.metallic_roughness_texture),
                &slab.metallic_roughness_uv,
            ),
            slot_index(texture(&slab.normal_texture), &slab.normal_uv),
            slot_index(texture(&slab.occlusion_texture), &slab.occlusion_uv),
        ],
        [
            uvs.entry(&slab.base_color_uv),
            uvs.entry(&slab.metallic_roughness_uv),
            uvs.entry(&slab.normal_uv),
            uvs.entry(&slab.occlusion_uv),
        ],
        [uvs.entry(&slab.emissive_uv), tri[0], tri[1], tri[2]],
    ]
}

/// A custom-lit slab's light model as eleven words (rows 4, 5 and 6's xyz; M21 21.16): kinds
/// (diffuse | specular << 4 | [`LIGHT_RIM`]), wrap, bands, diffuse smoothness; the ramp's
/// texture index, highlight size and smoothness, rim strength; rim power and tint, 0.
pub fn light_words(model: &LightModel, ramp: u32) -> [u32; 11] {
    let (diffuse, wrap, bands, smooth) = match &model.diffuse {
        LightDiffuse::Lambert => (0, 0.0, 0.0, 0.0),
        LightDiffuse::Wrap { wrap } => (1, *wrap, 0.0, 0.0),
        LightDiffuse::Toon { bands, smoothness } => (2, 0.0, *bands as f32, *smoothness),
        LightDiffuse::Ramp { .. } => (3, 0.0, 0.0, 0.0),
        LightDiffuse::Function => (4, 0.0, 0.0, 0.0),
        LightDiffuse::None => (5, 0.0, 0.0, 0.0),
        LightDiffuse::Standard => (6, 0.0, 0.0, 0.0),
        LightDiffuse::Burley => (7, 0.0, 0.0, 0.0),
    };
    let (specular, size, highlight) = match &model.specular {
        LightSpecular::Ggx => (0, 0.0, 0.0),
        LightSpecular::Toon { size, smoothness } => (1, *size, *smoothness),
        LightSpecular::Function => (2, 0.0, 0.0),
        LightSpecular::None => (3, 0.0, 0.0),
    };
    let rim = model.rim.unwrap_or(concordia_assets::Rim {
        strength: 0.0,
        ..Default::default()
    });
    let flags = diffuse | specular << 4 | if model.rim.is_some() { LIGHT_RIM } else { 0 };
    let f = f32::to_bits;
    [
        flags,
        f(wrap),
        f(bands),
        f(smooth),
        ramp,
        f(size),
        f(highlight),
        f(rim.strength),
        f(rim.power),
        f(rim.tint),
        0,
    ]
}

/// The optional features a slab has, as shader bits.
pub fn features(slab: &Slab) -> u32 {
    [
        (slab.haze.is_some(), FEATURE_HAZE),
        (slab.fuzz.is_some(), FEATURE_FUZZ),
        (slab.subsurface.is_some(), FEATURE_SUBSURFACE),
        (slab.thin_film.is_some(), FEATURE_THIN_FILM),
        (slab.light.is_some(), FEATURE_LIGHT),
    ]
    .into_iter()
    .filter(|(has, _)| *has)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// Textures a material references (every slab's, every mix texture, its shader graph's and its
/// Slang parameters').
pub fn material_textures(material: &Material) -> Vec<AssetRef> {
    let shader = material
        .shader
        .iter()
        .flat_map(|g| g.nodes.values())
        .flat_map(|n| {
            n.inputs.values().filter_map(|i| match i {
                concordia_graph::Input::Value(concordia_graph::Literal::Text(t)) => t.parse().ok(),
                _ => None,
            })
        });
    let mut out: Vec<AssetRef> = material
        .nodes
        .values()
        .flat_map(|node| match node {
            MaterialNode::Slab(s) => vec![
                &s.base_color_texture,
                &s.metallic_roughness_texture,
                &s.normal_texture,
                &s.occlusion_texture,
                &s.emissive_texture,
            ],
            MaterialNode::Horizontal { mix_texture, .. } => vec![mix_texture],
            MaterialNode::Vertical { .. } | MaterialNode::Coverage { .. } => Vec::new(),
        })
        .flatten()
        .cloned()
        .collect();
    out.extend(material.nodes.values().filter_map(|node| match node {
        MaterialNode::Slab(s) => s.light.as_ref()?.ramp().cloned(),
        _ => None,
    }));
    out.extend(shader);
    // A Slang material's texture parameters (M21 21.59): its stand-in may not sample them.
    let slang = material.slang.iter().flat_map(|s| s.values().into_values());
    out.extend(slang.filter_map(|v| match v {
        concordia_material_graph::ParamValue::Texture(t) => t.parse().ok(),
        _ => None,
    }));
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use concordia_assets::{Fuzz, Haze, Subsurface, ThinFilm};

    use super::*;

    fn tex(name: &str) -> AssetRef {
        format!("builtin:texture/{name}").parse().unwrap()
    }

    fn layered() -> Material {
        let coat = Slab {
            roughness: 0.1,
            transmittance: [1.0, 0.9, 0.8],
            haze: Some(Haze {
                roughness: 0.6,
                weight: 0.25,
            }),
            thin_film: Some(ThinFilm {
                thickness_nm: 300.0,
                ior: 1.4,
            }),
            ..Slab::default()
        };
        let base = Slab {
            base_color: [0.6, 0.1, 0.05, 0.9],
            base_color_texture: Some(tex("white")),
            normal_texture: Some(tex("normal_flat")),
            emissive: [0.5, 0.25, 0.0],
            emissive_strength: 2.0,
            emissive_texture: Some(tex("black")),
            fuzz: Some(Fuzz {
                color: [0.3, 0.2, 0.1],
                roughness: 0.4,
            }),
            subsurface: Some(Subsurface {
                mean_free_path: [0.01, 0.005, 0.002],
            }),
            ..Slab::default()
        };
        Material {
            nodes: BTreeMap::from([
                ("coat".into(), MaterialNode::Slab(coat)),
                ("base".into(), MaterialNode::Slab(base)),
                (
                    "v".into(),
                    MaterialNode::Vertical {
                        top: "coat".into(),
                        bottom: "base".into(),
                    },
                ),
                (
                    "c".into(),
                    MaterialNode::Coverage {
                        node: "v".into(),
                        coverage: 0.75,
                    },
                ),
            ]),
            root: "c".into(),
            alpha_mode: AlphaMode::Mask { cutoff: 0.4 },
            ..Material::default()
        }
    }

    fn rows(material: &Material) -> Vec<Row> {
        let program = MaterialProgram::compile(material).unwrap();
        let texture = |r: &AssetRef| match r.to_string().as_str() {
            "builtin:texture/white" => Some(10),
            "builtin:texture/normal_flat" => Some(11),
            "builtin:texture/black" => Some(12),
            _ => None,
        };
        material_rows(material, &program, &texture).unwrap()
    }

    fn f(bits: u32) -> f32 {
        f32::from_bits(bits)
    }

    #[test]
    fn the_header_counts_closures_and_ops_and_holds_flags_and_cutoff() {
        let rows = rows(&layered());
        assert_eq!(rows.len(), 1 + 4 + 2 * CLOSURE_ROWS);
        assert_eq!(rows[0][..3], [2, 4, FLAG_MASK]);
        assert_eq!(f(rows[0][3]), 0.4);
    }

    #[test]
    fn each_alpha_mode_sets_its_flags_and_modulate_shades_unlit() {
        let with = |alpha_mode| {
            flags(&Material {
                alpha_mode,
                ..Material::default()
            })
            .0
        };
        assert_eq!(with(AlphaMode::Opaque), 0);
        assert_eq!(with(AlphaMode::Blend), FLAG_BLEND);
        assert_eq!(with(AlphaMode::Additive), FLAG_BLEND | FLAG_ADDITIVE);
        assert_eq!(with(AlphaMode::Premultiplied), FLAG_BLEND | FLAG_PREMUL);
        assert_eq!(
            with(AlphaMode::Modulate),
            FLAG_BLEND | FLAG_PREMUL | FLAG_MODULATE | FLAG_UNLIT,
            "blended, not scaled by coverage, unlit"
        );
    }

    #[test]
    fn ops_follow_the_header_in_postfix_order() {
        let rows = rows(&layered());
        assert_eq!(rows[1], [OP_SLAB, 0, 0, 0]);
        assert_eq!(rows[2], [OP_SLAB, 1, 0, 0]);
        assert_eq!(rows[3], [OP_VERTICAL, 0, 0, 0]);
        assert_eq!(rows[4][..2], [OP_COVERAGE, 0]);
        assert_eq!(f(rows[4][2]), 0.75);
    }

    #[test]
    fn closure_rows_hold_every_slab_field_and_texture() {
        let rows = rows(&layered());
        let coat = &rows[5..5 + CLOSURE_ROWS];
        assert_eq!(
            coat[2].map(f),
            [1.0, 0.9, 0.8, 0.5],
            "transmittance, specular"
        );
        assert_eq!(
            coat[3][..3].iter().map(|b| f(*b)).collect::<Vec<_>>(),
            [0.1, 1.0, 1.0]
        );
        assert_eq!(coat[3][3], FEATURE_HAZE | FEATURE_THIN_FILM);
        assert_eq!(coat[4].map(f), [0.6, 0.25, 300.0, 1.4], "haze, film");
        assert_eq!(coat[7], [NO_TEXTURE; 4]);
        let base = &rows[5 + CLOSURE_ROWS..];
        assert_eq!(base[0].map(f), [0.6, 0.1, 0.05, 0.9]);
        assert_eq!(
            base[1].map(f),
            [1.0, 0.5, 0.0, 0.0],
            "emission × strength, metallic"
        );
        assert_eq!(base[3][3], FEATURE_FUZZ | FEATURE_SUBSURFACE);
        assert_eq!(base[5].map(f), [0.3, 0.2, 0.1, 0.4], "fuzz");
        assert_eq!(
            base[6][..3].iter().map(|b| f(*b)).collect::<Vec<_>>(),
            [0.01, 0.005, 0.002]
        );
        assert_eq!(base[6][3], 12, "emissive texture");
        assert_eq!(base[7], [10, NO_TEXTURE, 11, NO_TEXTURE]);
    }

    #[test]
    fn a_horizontal_mix_carries_its_texture_and_blend_sets_its_flag() {
        let m = Material {
            nodes: BTreeMap::from([
                ("a".into(), MaterialNode::Slab(Slab::default())),
                ("b".into(), MaterialNode::Slab(Slab::default())),
                (
                    "h".into(),
                    MaterialNode::Horizontal {
                        a: "a".into(),
                        b: "b".into(),
                        mix: 0.3,
                        mix_texture: Some(tex("white")),
                        mix_uv: Default::default(),
                    },
                ),
            ]),
            root: "h".into(),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..Material::default()
        };
        let rows = rows(&m);
        assert_eq!(rows[0][2], FLAG_BLEND | FLAG_UNLIT);
        assert_eq!(rows[3][..2], [OP_HORIZONTAL, 10]);
        assert_eq!(f(rows[3][2]), 0.3);
        assert_eq!(material_textures(&m).len(), 1);
    }

    #[test]
    fn drive_uses_and_the_shader_section_follow_the_program() {
        let m = concordia_assets::read_material(
            r#"(
            nodes: {
                "base": Slab(()),
                "dust": Slab(()),
                "h": Horizontal(a: "base", b: "dust", mix: 0.5),
            },
            root: "h",
            shader: (
                nodes: { "n": (op: "noise.value", inputs: { "scale": Value(Float(2.0)) }) },
                drives: { "dust.roughness": Link("n", "out"), "h.mix": Link("n", "out") },
            ),
        )"#,
        )
        .unwrap();
        let program = MaterialProgram::compile(&m).unwrap();
        let use_of = |drive, at, field: &str| DriveUse {
            drive,
            at,
            field: DRIVE_FIELDS.iter().position(|f| *f == field).unwrap() as u32,
        };
        assert_eq!(
            drive_uses(&program),
            [use_of(0, 1, "roughness"), use_of(1, 2, "mix")]
        );
        assert!(drive_uses(&MaterialProgram::compile(&layered()).unwrap()).is_empty());
        let section = shader_section(&program).unwrap();
        let rows = material_rows(&m, &program, &|_| None).unwrap();
        assert_eq!(section.emission, 1 + 3 + 2 * CLOSURE_ROWS);
        assert_eq!(section.textures, section.emission + 2);
        assert_eq!(section.slots, section.textures, "no textures");
        let slots = program.shader().unwrap().slots();
        assert_eq!(section.end, section.slots + slots.len());
        assert_eq!(rows[section.slots], slots[0].map(f32::to_bits));
        assert_eq!(
            shader_section(&MaterialProgram::compile(&layered()).unwrap()),
            None
        );
    }

    #[test]
    fn programs_too_long_for_the_shader_are_refused() {
        let mut nodes = BTreeMap::from([("s".to_owned(), MaterialNode::Slab(Slab::default()))]);
        let mut below = "s".to_owned();
        for i in 0..MAX_OPS {
            let name = format!("c{i}");
            nodes.insert(
                name.clone(),
                MaterialNode::Coverage {
                    node: below,
                    coverage: 1.0,
                },
            );
            below = name;
        }
        let m = Material {
            nodes,
            root: below,
            ..Material::default()
        };
        let program = MaterialProgram::compile(&m).unwrap();
        let err = material_rows(&m, &program, &|_| None).unwrap_err();
        assert!(err.contains("65 operations"), "{err}");
    }

    /// M21 21.48, 21.85: fog, shadow receiving and ambient off set their header flags; the
    /// defaults set none.
    #[test]
    fn fog_and_shadow_receiving_flags() {
        let all = FLAG_NO_FOG | FLAG_NO_SHADOWS | FLAG_NO_AMBIENT;
        assert_eq!(flags(&Material::default()).0 & all, 0);
        let off = Material {
            fog: false,
            receive_shadows: false,
            ambient: false,
            alpha_mode: AlphaMode::Blend,
            ..Material::default()
        };
        assert_eq!(flags(&off).0, FLAG_BLEND | all);
    }
}
