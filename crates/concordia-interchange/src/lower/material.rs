//! Materials to Substrate (D2, ADR-0068): the PBR inputs become one slab; a clear coat becomes
//! a coat slab layered over it. Out-of-range values are clamped and reported. A material with
//! translated Slang (since 1.16) keeps that slab and drives it from a `.slang` file written beside
//! it, one per source shader, with its stand-in graph.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{
    AlphaMode, AssetRef, FaceCull, Fuzz, LightDiffuse, LightModel, Material, MaterialNode,
    NormalBlend, ProjectionSpace, Rim, Slab, SlangMaterial, Triplanar, write_material,
};
use concordia_core::id::AssetId;
use concordia_import_model::TextureUsage;
use concordia_material_graph::ParamValue;

use super::assets::Assets;
use super::ctx::{Ctx, entry, source};
use super::instance_params::{Declared, declared_by, instance_graph};
use super::names::unique_slugs;
use super::{CoverageOutcome, PlannedAsset, PlannedContent, PlannedFile};
use crate::model::{IxAlphaMode, IxDiffuse, IxDocument, IxMaterial, IxPbr, IxSlang, IxTriplanar};
use crate::report::{ReportCategory, Severity};

/// The slab a material's PBR inputs lower to (translated Slang drives it by this name).
pub const BASE_SLAB: &str = "base";

/// The lowered materials: files, what meshes reference by source id, and the per-instance
/// parameters each declares (M21 21.10).
pub(crate) struct Materials {
    pub files: Vec<PlannedFile>,
    pub ids: BTreeMap<String, AssetRef>,
    pub declared: Declared,
}

/// Lowers every material in the document.
pub(crate) fn lower_materials(
    doc: &IxDocument,
    assets: &mut Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> Materials {
    let names = unique_slugs(doc.materials.iter().map(|m| m.name.as_str()));
    let mut out = Materials {
        files: Vec::new(),
        ids: BTreeMap::new(),
        declared: Declared::new(),
    };
    let mut shaders = SlangFiles::new(doc, ctx);
    let decals = super::decal::decal_materials(doc);
    let domains = super::domains::domain_materials(doc);
    for (m, name) in doc.materials.iter().zip(names) {
        if let Some(model) = &m.from_model {
            if let Some(r) = model_material(m, model, assets, ctx) {
                out.ids.insert(m.id.as_str().to_owned(), r);
            }
            continue;
        }
        let Ok(id) = ctx.id::<AssetId>("material", m.id.as_str()) else {
            continue;
        };
        let (mut material, mut declared) = material(m, assets, ctx);
        if let Some(slang) = &m.slang {
            let file = shaders.file(slang, &mut out.files);
            attach_slang(m, slang, file, &mut material, assets, ctx);
            declared = declared_by(&material);
        }
        material.parent = m.parent.clone();
        if decals.contains(m.id.as_str()) {
            super::decal::as_decal(m.id.as_str(), &mut material, ctx);
            declared.clear();
        } else if let Some(domain) = domains
            .get(m.id.as_str())
            .copied()
            .or_else(|| ui_shader(m))
            .or_else(|| super::domains::fitting_domain(&material))
        {
            super::domains::as_domain(m.id.as_str(), &mut material, domain, ctx);
        }
        if after_tonemapping(m, &material) {
            material.blendable_location = concordia_assets::BlendableLocation::AfterTonemapping;
        }
        if !declared.is_empty() {
            out.declared.insert(m.id.as_str().to_owned(), declared);
        }
        let text = write_material(&material).unwrap_or_else(|e| {
            ctx.report(entry(
                Severity::Blocked,
                ReportCategory::Material,
                source("", m.id.as_str(), ""),
                "invalid",
                format!("the lowered material is invalid ({e}); the default slab is used"),
            ));
            write_material(&Material::from_slab(Slab::default())).unwrap_or_default()
        });
        out.files.push(PlannedFile {
            path: format!("{}/materials/{name}.material.ron", ctx.opts.dest),
            content: PlannedContent::Text(text),
            asset: Some(PlannedAsset { id, settings: None }),
            origin: Some(m.id.as_str().to_owned()),
        });
        out.ids
            .insert(m.id.as_str().to_owned(), AssetRef::Asset { id, sub: None });
    }
    out
}

/// A material a model asset carries (since 1.5): referenced as the model's sub-asset, no file.
fn model_material(
    m: &IxMaterial,
    model: &crate::model::IxMeshRef,
    assets: &Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> Option<AssetRef> {
    let at = source("", m.id.as_str(), "");
    let Some(id) = assets.plain(ctx, model.asset.as_str()) else {
        ctx.report(entry(
            Severity::Dropped,
            ReportCategory::Material,
            source("", m.id.as_str(), "from_model"),
            "from_model",
            format!("model asset {} is not in the document", model.asset),
        ));
        ctx.cover(at, CoverageOutcome::Reported);
        return None;
    };
    ctx.cover(at, CoverageOutcome::Mapped);
    let sub = (!model.sub_path.is_empty()).then(|| model.sub_path.clone());
    Some(AssetRef::Asset { id, sub })
}

/// One material: its PBR inputs, its fallback's (with its per-instance parameters), or the
/// default slab; and the per-instance parameters it declares.
fn material(
    m: &IxMaterial,
    assets: &mut Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> (Material, BTreeSet<String>) {
    let at = source("", m.id.as_str(), "");
    let (pbr, outcome) = match (&m.model, &m.fallback) {
        (Some(pbr), _) => (pbr.clone(), CoverageOutcome::Mapped),
        (None, Some(fallback)) => {
            ctx.report(
                entry(
                    Severity::NeedsAgent,
                    ReportCategory::Material,
                    at.clone(),
                    "custom_shader",
                    format!(
                        "{} can't be expressed as Substrate ({}); a stand-in slab from its \
                         nearest PBR inputs is used",
                        shader(m),
                        fallback.reason
                    ),
                )
                .with_fallback("nearest PBR inputs")
                .with_hint("material_get", serde_json::json!({ "material": m.id })),
            );
            (fallback.nearest.clone(), CoverageOutcome::Reported)
        }
        (None, None) => {
            ctx.report(
                entry(
                    Severity::NeedsAgent,
                    ReportCategory::Material,
                    at.clone(),
                    "no_inputs",
                    format!("{} has neither PBR inputs nor a fallback", shader(m)),
                )
                .with_fallback("the default slab"),
            );
            (IxPbr::default(), CoverageOutcome::Reported)
        }
    };
    ctx.cover(at, outcome);
    let mut material = substrate(m.id.as_str(), &pbr, assets, ctx);
    let params: Vec<_> = m
        .fallback
        .iter()
        .flat_map(|f| &f.instance_parameters)
        .chain(&m.instance_parameters)
        .cloned()
        .collect();
    if params.is_empty() {
        return (material, BTreeSet::new());
    }
    let (graph, declared) = instance_graph(m.id.as_str(), &params, BASE_SLAB, ctx);
    material.shader = graph;
    (material, declared)
}

fn shader(m: &IxMaterial) -> String {
    match m.source_shader.is_empty() {
        true => format!("material {}", m.id),
        false => format!("material {} ({})", m.id, m.source_shader),
    }
}

/// An unlit material's base colour above 1 (M21 21.66; an unshaded HDR albedo) moved into its
/// emission, read through the base texture, so the drawn colour (base plus emission) is the whole
/// of it (Unreal: an Unlit material's Emissive Color takes HDR). `None` when nothing is above 1,
/// the material is lit (the base colour is a reflectance), or it already emits.
fn unlit_overflow(id: &str, pbr: &IxPbr, ctx: &mut Ctx<'_>) -> Option<IxPbr> {
    let rgb = &pbr.base_color[..3];
    let emits = pbr.emissive_texture.is_some()
        || (pbr.emissive_strength != 0.0 && pbr.emissive.iter().any(|e| *e != 0.0));
    if !pbr.unlit || emits || !rgb.iter().any(|c| c.is_finite() && *c > 1.0) {
        return None;
    }
    let mut out = pbr.clone();
    for i in 0..3 {
        let c = pbr.base_color[i];
        out.base_color[i] = c.min(1.0);
        out.emissive[i] = if c.is_finite() {
            (c - 1.0).max(0.0)
        } else {
            0.0
        };
    }
    out.emissive_strength = 1.0;
    out.emissive_texture = pbr.base_color_texture.clone();
    ctx.report(entry(
        Severity::Info,
        ReportCategory::Material,
        source("", id, "base_color"),
        "unlit_overflow",
        format!(
            "unlit base_color {:?} is above 1: the excess {:?} is emitted (an unlit surface \
             draws base plus emission)",
            &pbr.base_color[..3],
            out.emissive
        ),
    ));
    Some(out)
}

/// The Substrate form of `pbr`.
fn substrate(id: &str, pbr: &IxPbr, assets: &mut Assets<'_>, ctx: &mut Ctx<'_>) -> Material {
    let lifted = unlit_overflow(id, pbr, ctx);
    let pbr = lifted.as_ref().unwrap_or(pbr);
    let at = source("", id, "");
    let mut clamp = |field: &str, v: f32, min: f32, max: f32| {
        ctx.clamp(
            ReportCategory::Material,
            &at,
            field,
            f64::from(v),
            (f64::from(min), f64::from(max)),
        )
    };
    let mut base = Slab {
        base_color: std::array::from_fn(|i| {
            clamp(&format!("base_color[{i}]"), pbr.base_color[i], 0.0, 1.0)
        }),
        metallic: clamp("metallic", pbr.metallic, 0.0, 1.0),
        specular: clamp("specular", pbr.specular, 0.0, 1.0),
        roughness: clamp("roughness", pbr.roughness, 0.0, 1.0),
        normal_scale: clamp("normal_scale", pbr.normal_scale, 0.0, 10.0),
        occlusion_strength: clamp("occlusion_strength", pbr.occlusion_strength, 0.0, 1.0),
        emissive: std::array::from_fn(|i| {
            clamp(&format!("emissive[{i}]"), pbr.emissive[i], 0.0, f32::MAX)
        }),
        emissive_strength: clamp("emissive_strength", pbr.emissive_strength, 0.0, 1.0e6),
        ..Slab::default()
    };
    base.fuzz = pbr.sheen.as_ref().map(|sheen| Fuzz {
        color: std::array::from_fn(|i| {
            clamp(&format!("sheen.color[{i}]"), sheen.color[i], 0.0, 1.0)
        }),
        roughness: clamp("sheen.roughness", sheen.roughness, 0.0, 1.0),
    });
    textures(id, pbr, &mut base, assets, ctx);
    if pbr.transmission > 0.0 {
        ctx.report(
            entry(
                Severity::Approximated,
                ReportCategory::Material,
                source("", id, "transmission"),
                "transmission",
                format!(
                    "transmission {} has no Substrate slab equivalent yet; the surface is opaque",
                    pbr.transmission
                ),
            )
            .with_fallback("opaque"),
        );
    }
    base.triplanar = pbr.triplanar.as_ref().map(|t| triplanar(id, t, ctx));
    light_model(id, pbr, &mut base, ctx);
    let alpha_mode = alpha(id, pbr.alpha_mode, ctx);
    let mut nodes = BTreeMap::new();
    let surface = surface_mask(id, pbr, &mut base, &mut nodes, assets, ctx);
    nodes.insert(BASE_SLAB.to_owned(), MaterialNode::Slab(base));
    let root = match &pbr.clearcoat {
        Some(coat) if coat.factor > 0.0 => {
            let at = source("", id, "");
            let mut clamp = |field: &str, v: f32, min: f32, max: f32| {
                ctx.clamp(
                    ReportCategory::Material,
                    &at,
                    field,
                    f64::from(v),
                    (f64::from(min), f64::from(max)),
                )
            };
            let factor = clamp("clearcoat.factor", coat.factor, 0.0, 1.0);
            let roughness = clamp("clearcoat.roughness", coat.roughness, 0.0, 1.0);
            add_coat(&mut nodes, factor, roughness, &surface)
        }
        _ => surface,
    };
    Material {
        domain: Default::default(),
        nodes,
        root,
        alpha_mode,
        cull: pbr
            .cull
            .unwrap_or(FaceCull::from_double_sided(pbr.double_sided)),
        depth_test: pbr.depth_test,
        depth_write: pbr.depth_write,
        unlit: pbr.unlit,
        fog: pbr.fog,
        receive_shadows: pbr.receive_shadows,
        ambient: pbr.ambient,
        max_world_position_offset: Material::DEFAULT_MAX_WORLD_POSITION_OFFSET,
        shader: None,
        slang: None,
        parent: None,
        blendable_location: Default::default(),
    }
}

/// The slab's triplanar projection (M5 5.0); the slab has one scale, so a scale that differs
/// per axis becomes their mean, reported.
fn triplanar(id: &str, t: &IxTriplanar, ctx: &mut Ctx<'_>) -> Triplanar {
    let at = source("", id, "triplanar");
    let mean = t.scale.iter().sum::<f32>() / 3.0;
    if t.scale.iter().any(|s| (s - mean).abs() > 1e-6) {
        ctx.report(
            entry(
                Severity::Approximated,
                ReportCategory::Material,
                at.clone(),
                "triplanar_scale",
                format!(
                    "slab projection has one scale; {:?} per axis becomes {mean}",
                    t.scale
                ),
            )
            .with_fallback("the mean scale"),
        );
    }
    let mut clamp = |field: &str, v: f32, min: f32, max: f32| {
        ctx.clamp(
            ReportCategory::Material,
            &at,
            field,
            f64::from(v),
            (f64::from(min), f64::from(max)),
        )
    };
    Triplanar {
        space: match t.world_space {
            true => ProjectionSpace::World,
            false => ProjectionSpace::Object,
        },
        scale: clamp("triplanar.scale", mean, 0.0001, 10000.0),
        sharpness: clamp("triplanar.sharpness", t.sharpness, 0.0, 64.0),
        normal_blend: NormalBlend::default(),
    }
}

/// The node the surface is (M21 21.81, 21.85): the base slab, or with a sheen or rim mask
/// (Godot's `rim_texture`) the base without its fuzz or rim mixed with its copy by the mask's
/// red channel (both are linear in their amount, so the mix scales them by the mask).
fn surface_mask(
    id: &str,
    pbr: &IxPbr,
    base: &mut Slab,
    nodes: &mut BTreeMap<String, MaterialNode>,
    assets: &mut Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> String {
    let rim = base.light.as_ref().is_some_and(|l| l.rim.is_some());
    let (slot, property, names): (_, _, [&str; 2]) = match (&pbr.rim, &pbr.sheen) {
        (Some(r), _) if rim => (r.texture.as_ref(), "rim.texture", [RIM_SLAB, RIM_MIX]),
        (_, Some(s)) if base.fuzz.is_some() => {
            (s.texture.as_ref(), "sheen.texture", [SHEEN_SLAB, SHEEN_MIX])
        }
        _ => return BASE_SLAB.to_owned(),
    };
    let Some(slot) = slot else {
        return BASE_SLAB.to_owned();
    };
    let at = source("", id, property);
    let Some(mask) = assets.texture(ctx, &at, slot, TextureUsage::Data) else {
        return BASE_SLAB.to_owned();
    };
    let mix_uv = super::assets::slot_uv(ctx, &at, slot);
    nodes.insert(names[0].to_owned(), MaterialNode::Slab(base.clone()));
    base.fuzz = None;
    if let Some(light) = &mut base.light {
        light.rim = None;
    }
    nodes.insert(
        names[1].to_owned(),
        MaterialNode::Horizontal {
            a: BASE_SLAB.into(),
            b: names[0].into(),
            mix: 1.0,
            mix_texture: Some(mask),
            mix_uv,
        },
    );
    names[1].to_owned()
}

/// The slab with a masked sheen or rim, and the mix of it over the base (M21 21.81, 21.85).
const SHEEN_SLAB: &str = "sheen";
const SHEEN_MIX: &str = "sheen_masked";
const RIM_SLAB: &str = "rim";
const RIM_MIX: &str = "rim_masked";

/// A clear dielectric slab covering `factor` of `bottom`; returns the new root.
fn add_coat(
    nodes: &mut BTreeMap<String, MaterialNode>,
    factor: f32,
    roughness: f32,
    bottom: &str,
) -> String {
    let coat = Slab {
        base_color: [0.0, 0.0, 0.0, 1.0],
        roughness,
        transmittance: [1.0; 3],
        ..Slab::default()
    };
    nodes.insert("coat".into(), MaterialNode::Slab(coat));
    nodes.insert(
        "coat_cover".into(),
        MaterialNode::Coverage {
            node: "coat".into(),
            coverage: factor,
        },
    );
    nodes.insert(
        "coated".into(),
        MaterialNode::Vertical {
            top: "coat_cover".into(),
            bottom: bottom.into(),
        },
    );
    "coated".into()
}

fn textures(id: &str, pbr: &IxPbr, slab: &mut Slab, assets: &mut Assets<'_>, ctx: &mut Ctx<'_>) {
    let mut slot = |name: &str, r: &Option<crate::model::IxTextureRef>, usage| {
        let at = source("", id, name);
        let r = r.as_ref()?;
        let texture = assets.texture(ctx, &at, r, usage)?;
        Some((texture, super::assets::slot_uv(ctx, &at, r)))
    };
    let base = slot(
        "base_color_texture",
        &pbr.base_color_texture,
        TextureUsage::Color,
    );
    let mr = slot(
        "metallic_roughness_texture",
        &pbr.metallic_roughness_texture,
        TextureUsage::Data,
    );
    let normal = slot("normal_texture", &pbr.normal_texture, TextureUsage::Normal);
    let occlusion = slot(
        "occlusion_texture",
        &pbr.occlusion_texture,
        TextureUsage::Data,
    );
    let emissive = slot(
        "emissive_texture",
        &pbr.emissive_texture,
        TextureUsage::Color,
    );
    (slab.base_color_texture, slab.base_color_uv) = split(base);
    (slab.metallic_roughness_texture, slab.metallic_roughness_uv) = split(mr);
    (slab.normal_texture, slab.normal_uv) = split(normal);
    (slab.occlusion_texture, slab.occlusion_uv) = split(occlusion);
    (slab.emissive_texture, slab.emissive_uv) = split(emissive);
}

/// A lowered slot as the slab's texture and UV fields (the default UVs when it is empty).
fn split(
    slot: Option<(concordia_assets::AssetRef, concordia_assets::TextureUv)>,
) -> (
    Option<concordia_assets::AssetRef>,
    concordia_assets::TextureUv,
) {
    slot.map_or_else(Default::default, |(t, uv)| (Some(t), uv))
}

pub(crate) fn alpha(id: &str, mode: IxAlphaMode, ctx: &mut Ctx<'_>) -> AlphaMode {
    match mode {
        IxAlphaMode::Opaque => AlphaMode::Opaque,
        IxAlphaMode::Blend => AlphaMode::Blend,
        IxAlphaMode::Additive => AlphaMode::Additive,
        IxAlphaMode::Premultiplied => AlphaMode::Premultiplied,
        IxAlphaMode::Modulate => AlphaMode::Modulate,
        IxAlphaMode::Mask { cutoff } => AlphaMode::Mask {
            cutoff: ctx.clamp(
                ReportCategory::Material,
                &source("", id, ""),
                "alpha_mode.cutoff",
                f64::from(cutoff),
                (0.0, 1.0),
            ),
        },
    }
}

/// The `.slang` files of the document's translated shaders: one per shader, named uniquely, each
/// planned once.
struct SlangFiles {
    names: BTreeMap<String, String>,
    planned: std::collections::BTreeSet<String>,
    dest: String,
}

impl SlangFiles {
    fn new(doc: &IxDocument, ctx: &Ctx<'_>) -> Self {
        let mut shaders: Vec<(&str, &str)> = Vec::new();
        for s in doc.materials.iter().filter_map(|m| m.slang.as_ref()) {
            if !shaders.iter().any(|(id, _)| *id == s.shader.as_str()) {
                shaders.push((s.shader.as_str(), s.name.as_str()));
            }
        }
        let slugs = unique_slugs(shaders.iter().map(|(_, n)| *n));
        Self {
            names: shaders
                .iter()
                .zip(slugs)
                .map(|((id, _), slug)| ((*id).to_owned(), format!("{slug}.slang")))
                .collect(),
            planned: Default::default(),
            dest: ctx.opts.dest.clone(),
        }
    }

    /// The file `slang`'s shader is written to (beside the materials), planned the first time.
    fn file(&mut self, slang: &IxSlang, files: &mut Vec<PlannedFile>) -> String {
        let name = self
            .names
            .get(slang.shader.as_str())
            .cloned()
            .unwrap_or_else(|| "shader.slang".to_owned());
        if self.planned.insert(name.clone()) {
            files.push(PlannedFile {
                path: format!("{}/materials/{name}", self.dest),
                content: PlannedContent::Text(slang.code.clone()),
                asset: None,
                origin: Some(slang.shader.as_str().to_owned()),
            });
        }
        name
    }
}

/// Makes `material` the Slang material `slang` names: its stand-in graph, and this material's
/// parameter values and textures.
fn attach_slang(
    m: &IxMaterial,
    slang: &IxSlang,
    file: String,
    material: &mut Material,
    assets: &mut Assets<'_>,
    ctx: &mut Ctx<'_>,
) {
    let mut parameters = slang.parameters.clone();
    for (name, t) in &slang.textures {
        let at = source("", m.id.as_str(), &format!("slang.textures.{name}"));
        if let Some(r) = assets.texture(ctx, &at, &t.texture, t.usage.decode()) {
            parameters.insert(name.clone(), ParamValue::Texture(r.to_string()));
        }
    }
    for p in &m.instance_parameters {
        ctx.report(
            entry(
                Severity::Dropped,
                ReportCategory::Material,
                source("", m.id.as_str(), &p.name),
                "instance_parameter",
                format!(
                    "per-instance parameter {:?} can't be added to translated Slang (its code \
                     declares the parameters); instances' values for it are ignored",
                    p.name
                ),
            )
            .with_fallback("the material's value"),
        );
    }
    material.shader = Some(slang.graph.clone());
    material.slang = Some(SlangMaterial {
        file,
        parameters,
        stand_in: slang.stand_in.clone(),
        module: None,
    });
    // The material's own, tighter World Position Offset bound (M21 21.81; the code's stays the
    // ceiling, `Material::displacement`).
    if let Some(bound) = slang
        .max_world_position_offset
        .filter(|b| b.is_finite() && *b > 0.0)
    {
        material.max_world_position_offset = bound;
    }
    custom_lit_by(material);
}

/// Plain Lambert diffuse and rim lighting (since 1.58, M21 21.85): the slab custom-lit by its
/// diffuse (plain Lambert, albedo / π × N·L not reduced by the specular's energy; or with a rim on
/// a standard surface its own energy-sharing diffuse, M21 21.100), its own GGX lobe and the rim
/// added per light (`custom_light`). A sheen keeps the standard slab (a custom-lit slab has
/// no fuzz), reported; a `light()` replaces the model.
fn light_model(id: &str, pbr: &IxPbr, base: &mut Slab, ctx: &mut Ctx<'_>) {
    if pbr.unlit || (pbr.diffuse == IxDiffuse::Standard && pbr.rim.is_none()) {
        return;
    }
    if base.fuzz.is_some() {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Material,
            source("", id, "diffuse"),
            "diffuse",
            "Lambert or Burley diffuse and rim with a sheen keep the standard slab (its diffuse \
             shares energy with the specular lobe; no rim)"
                .to_owned(),
        ));
        return;
    }
    let at = source("", id, "rim");
    let rim = pbr.rim.as_ref().map(|r| {
        let mut clamp = |field: &str, v: f32, min: f32, max: f32| {
            ctx.clamp(
                ReportCategory::Material,
                &at,
                field,
                f64::from(v),
                (f64::from(min), f64::from(max)),
            )
        };
        Rim {
            strength: clamp("rim.strength", r.strength, 0.0, 64.0),
            power: clamp("rim.power", r.power, 0.01, 64.0),
            tint: clamp("rim.tint", r.tint, 0.0, 1.0),
        }
    });
    let diffuse = match pbr.diffuse {
        IxDiffuse::Lambert => LightDiffuse::Lambert,
        IxDiffuse::Standard => LightDiffuse::Standard,
        IxDiffuse::Burley => LightDiffuse::Burley,
    };
    base.light = Some(LightModel {
        diffuse,
        rim,
        ..LightModel::default()
    });
}

/// A translated `light()` (M21 21.16): a Slang material driving the light function makes its
/// base slab custom-lit by it, each term it doesn't write dark (Godot's `light()` replaces
/// lighting).
fn custom_lit_by(material: &mut Material) {
    let targets = material.shader.iter().flat_map(|g| g.drives.keys());
    let Some(model) = LightModel::by_function(targets.map(String::as_str)) else {
        return;
    };
    if let Some(MaterialNode::Slab(slab)) = material.nodes.get_mut(BASE_SLAB) {
        slab.light = Some(model);
    }
}

/// Whether `m`'s post-process pass runs after tone mapping (since 1.59, M21 21.86).
fn after_tonemapping(m: &IxMaterial, material: &Material) -> bool {
    material.domain == concordia_assets::MaterialDomain::PostProcess
        && m.slang.as_ref().is_some_and(|s| s.after_tonemapping)
}

/// The Ui domain for a material whose shader draws UI (since 1.46: a `canvas_item` shader), the
/// PostProcess domain when it reads the screen behind it (since 1.47).
fn ui_shader(m: &IxMaterial) -> Option<concordia_assets::MaterialDomain> {
    use concordia_assets::MaterialDomain;
    let s = m.slang.as_ref().filter(|s| s.ui)?;
    Some(match s.post_process {
        true => MaterialDomain::PostProcess,
        false => MaterialDomain::Ui,
    })
}
