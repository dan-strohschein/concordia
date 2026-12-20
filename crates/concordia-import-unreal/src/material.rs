//! Unreal materials → PBR inputs, as ordered rules (ADR-0124):
//! 1. a material instance's parameters override its parents' (the chain is walked to the root);
//! 2. the root inputs are traced through constants, parameters, texture samples, component
//!    masks, multiplies by constants, `TextureCoordinate` tiling and `OneMinus`;
//! 3. a graph that doesn't trace uses the material the glTF exporter baked into the mesh's GLB,
//!    reported `Approximated`;
//! 4. otherwise a fallback, reported `NeedsAgent`.
//!
//! DirectX normal maps (`TC_NORMALMAP`, normal samplers) get their green inverted.

use std::collections::BTreeMap;

use concordia_assets::{ChannelMap, ChannelSource};
use concordia_interchange::{
    IxAlphaMode, IxFallback, IxId, IxMaterial, IxMeshRef, IxPbr, IxTexture, IxTextureRef,
    IxUvTransform, ReportCategory, Severity,
};
use serde_json::Value;

use crate::bundle::Bundle;
use crate::engine_ref;
use crate::report::{At, Report};
use crate::sidecar::{Expression, ExpressionLink, MaterialGraph, Parameters};

const C: ReportCategory = ReportCategory::Material;

/// A material resolved through its instance chain: the root graph, merged parameters and
/// properties (instances' overrides applied).
pub(crate) struct Resolved<'b> {
    /// The root material's graph.
    pub graph: &'b MaterialGraph,
    /// Parameter values, nearest instance first.
    pub params: Parameters,
    /// Blend mode, two-sided, shading model.
    pub blend_mode: String,
    pub two_sided: bool,
    pub shading_model: String,
    pub mask_clip: f64,
    /// The root material's object path.
    pub root: String,
}

/// Walks `path`'s instance chain.
pub(crate) fn resolve<'b>(bundle: &'b Bundle, path: &str) -> Result<Resolved<'b>, String> {
    let mut chain = Vec::new();
    let mut at = path.to_owned();
    loop {
        if chain.len() > 32
            || chain
                .iter()
                .any(|m: &&crate::sidecar::MaterialFile| m.object_path == at)
        {
            return Err(format!("the instance chain of {path} loops"));
        }
        let file = bundle
            .materials
            .get(&at)
            .ok_or_else(|| match bundle.skipped(&at) {
                Some(why) => format!("{at} was not exported: {why}"),
                None => format!("{at} is not in the bundle"),
            })?;
        chain.push(file);
        match &file.parent {
            Some(parent) => at = parent.clone(),
            None => break,
        }
    }
    let root = chain.last().copied().ok_or("empty chain")?;
    let graph = root
        .graph
        .as_ref()
        .ok_or_else(|| format!("{} has no graph", root.object_path))?;
    let mut params = Parameters::default();
    for m in chain.iter().rev() {
        let p = &m.parameters;
        params.scalars.extend(p.scalars.clone());
        params.vectors.extend(p.vectors.clone());
        params.textures.extend(p.textures.clone());
        params.static_switches.extend(p.static_switches.clone());
    }
    let prop = |key: &str| -> Option<&Value> {
        chain.iter().find_map(|m| {
            let over = m
                .properties
                .get(&format!("base_property_overrides_override_{key}"));
            match over {
                Some(Value::Bool(true)) => {
                    m.properties.get(&format!("base_property_overrides_{key}"))
                }
                Some(_) => None,
                None => m.properties.get(key),
            }
        })
    };
    Ok(Resolved {
        graph,
        blend_mode: prop("blend_mode")
            .and_then(Value::as_str)
            .unwrap_or("BLEND_OPAQUE")
            .to_owned(),
        two_sided: prop("two_sided").and_then(Value::as_bool).unwrap_or(false),
        shading_model: root
            .properties
            .get("shading_model")
            .and_then(Value::as_str)
            .unwrap_or("MSM_DEFAULT_LIT")
            .to_owned(),
        mask_clip: root
            .properties
            .get("opacity_mask_clip_value")
            .and_then(Value::as_f64)
            .unwrap_or(0.3333),
        root: root.object_path.clone(),
        params,
    })
}

/// A traced value: a constant, or a texture's channels scaled by a factor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Traced {
    /// RGBA.
    Const([f64; 4]),
    /// A texture read.
    Tex(TexRead),
}

/// A texture read: which texture, which of its channels feed the value's components, the UV
/// set and tiling, a per-component inversion and a factor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TexRead {
    /// A reference (object path, or `engine_ref:`).
    pub texture: String,
    /// The value's components, as source channels.
    pub channels: Vec<ChannelSource>,
    /// `1 - x` per component.
    pub invert: Vec<bool>,
    /// Multiplier.
    pub factor: [f64; 4],
    /// UV set.
    pub uv_set: u32,
    /// Tiling.
    pub tiling: [f64; 2],
    /// Sampled as a normal map.
    pub normal_sampler: bool,
}

/// Why a graph doesn't trace.
pub(crate) type Untraced = String;

/// Traces expression outputs, with the material's parameters.
pub(crate) struct Tracer<'g> {
    exprs: BTreeMap<&'g str, &'g Expression>,
    params: &'g Parameters,
}

/// Expression classes the rules trace (without `MaterialExpression`).
const TRACED: [&str; 12] = [
    "Constant",
    "Constant2Vector",
    "Constant3Vector",
    "Constant4Vector",
    "ScalarParameter",
    "VectorParameter",
    "TextureSample",
    "TextureSampleParameter2D",
    "ComponentMask",
    "Multiply",
    "OneMinus",
    "TextureCoordinate",
];

const RGBA: [ChannelSource; 4] = [
    ChannelSource::R,
    ChannelSource::G,
    ChannelSource::B,
    ChannelSource::A,
];

fn num(e: &Expression, key: &str) -> Option<f64> {
    e.properties.get(key).and_then(Value::as_f64)
}

fn vec4(v: Option<&Value>) -> Option<[f64; 4]> {
    let a = v?.as_array()?;
    let mut out = [0.0, 0.0, 0.0, 1.0];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64()?;
    }
    Some(out)
}

impl<'g> Tracer<'g> {
    pub fn new(graph: &'g MaterialGraph, params: &'g Parameters) -> Self {
        Self {
            exprs: graph
                .expressions
                .iter()
                .map(|e| (e.id.as_str(), e))
                .collect(),
            params,
        }
    }

    /// The expression `id`, if the graph has it.
    pub fn expression(&self, id: &str) -> Option<&'g Expression> {
        self.exprs.get(id).copied()
    }

    /// The value at `link`.
    pub fn trace(&self, link: &ExpressionLink) -> Result<Traced, Untraced> {
        self.trace_depth(link, 0)
    }

    fn trace_depth(&self, link: &ExpressionLink, depth: u32) -> Result<Traced, Untraced> {
        if depth > 64 {
            return Err("the graph is too deep (or loops)".into());
        }
        let e = self
            .expression(&link.expression)
            .ok_or_else(|| format!("missing expression {}", link.expression))?;
        let input = |name: &str| e.inputs.get(name).map(|l| self.trace_depth(l, depth + 1));
        let class = e
            .class
            .strip_prefix("MaterialExpression")
            .unwrap_or(&e.class);
        let out = match class {
            "Constant" => Traced::Const([num(e, "r").unwrap_or(0.0); 4]),
            "Constant2Vector" => Traced::Const([
                num(e, "r").unwrap_or(0.0),
                num(e, "g").unwrap_or(0.0),
                0.0,
                1.0,
            ]),
            "Constant3Vector" | "Constant4Vector" => {
                Traced::Const(vec4(e.properties.get("constant")).unwrap_or([0.0, 0.0, 0.0, 1.0]))
            }
            "ScalarParameter" => {
                let name = e.properties.get("parameter_name").and_then(Value::as_str);
                let v = name
                    .and_then(|n| self.params.scalars.get(n).copied())
                    .or(num(e, "default_value"))
                    .unwrap_or(0.0);
                Traced::Const([v; 4])
            }
            "VectorParameter" => {
                let name = e.properties.get("parameter_name").and_then(Value::as_str);
                let v = name
                    .and_then(|n| self.params.vectors.get(n).copied())
                    .or(vec4(e.properties.get("default_value")))
                    .unwrap_or([0.0, 0.0, 0.0, 1.0]);
                Traced::Const(v)
            }
            "TextureSample" | "TextureSampleParameter2D" => self.texture(e)?,
            "ComponentMask" => {
                let flags = ["r", "g", "b", "a"].map(|k| {
                    e.properties
                        .get(k)
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                });
                let v = input("Input").ok_or("ComponentMask has no input")??;
                mask(v, flags)?
            }
            "Multiply" => {
                let a = input("A")
                    .transpose()?
                    .unwrap_or(Traced::Const([num(e, "const_a").unwrap_or(0.0); 4]));
                let b = input("B")
                    .transpose()?
                    .unwrap_or(Traced::Const([num(e, "const_b").unwrap_or(1.0); 4]));
                multiply(a, b)?
            }
            "OneMinus" => one_minus(input("Input").ok_or("OneMinus has no input")??)?,
            _ => return Err(self.unsupported(e)),
        };
        Ok(select_output(out, e, link.output))
    }

    /// The classes no rule traces, at and below `e` (sorted, for the fallback's reason).
    fn unsupported(&self, e: &Expression) -> String {
        let mut seen = std::collections::BTreeSet::new();
        let mut classes = std::collections::BTreeSet::new();
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if !seen.insert(x.id.as_str()) {
                continue;
            }
            if !TRACED.contains(
                &x.class
                    .strip_prefix("MaterialExpression")
                    .unwrap_or(&x.class),
            ) {
                classes.insert(x.class.as_str());
            }
            stack.extend(
                x.inputs
                    .values()
                    .filter_map(|l| self.expression(&l.expression)),
            );
        }
        classes.into_iter().collect::<Vec<_>>().join(", ")
    }

    fn texture(&self, e: &Expression) -> Result<Traced, Untraced> {
        let name = e.properties.get("parameter_name").and_then(Value::as_str);
        let texture = name
            .and_then(|n| self.params.textures.get(n).cloned())
            .or_else(|| {
                e.properties
                    .get("texture")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .ok_or("a texture sample has no texture")?;
        let (uv_set, tiling) = match e.inputs.get("Coordinates") {
            None => (0, [1.0, 1.0]),
            Some(link) => {
                let c = self
                    .expression(&link.expression)
                    .filter(|c| c.class == "MaterialExpressionTextureCoordinate")
                    .ok_or_else(|| {
                        format!(
                            "texture coordinates from {} (only TextureCoordinate traces)",
                            link.expression
                        )
                    })?;
                (
                    num(c, "coordinate_index").unwrap_or(0.0) as u32,
                    [
                        num(c, "u_tiling").unwrap_or(1.0),
                        num(c, "v_tiling").unwrap_or(1.0),
                    ],
                )
            }
        };
        Ok(Traced::Tex(TexRead {
            texture,
            channels: RGBA.to_vec(),
            invert: vec![false; 4],
            factor: [1.0; 4],
            uv_set,
            tiling,
            normal_sampler: e.properties.get("sampler_type").and_then(Value::as_str)
                == Some("SAMPLERTYPE_NORMAL"),
        }))
    }
}

/// A sample's output pin: RGB, R, G, B, A or RGBA (other expressions' outputs pass through).
fn select_output(v: Traced, e: &Expression, output: usize) -> Traced {
    let name = e.outputs.get(output).map(String::as_str).unwrap_or("");
    let flags = match name {
        "R" => [true, false, false, false],
        "G" => [false, true, false, false],
        "B" => [false, false, true, false],
        "A" => [false, false, false, true],
        "RGB" | "XYZ" => [true, true, true, false],
        _ => return v,
    };
    mask(v, flags).unwrap_or_else(|_| unreachable!("masks of known flags never fail"))
}

fn mask(v: Traced, flags: [bool; 4]) -> Result<Traced, Untraced> {
    let keep: Vec<usize> = (0..4).filter(|&i| flags[i]).collect();
    if keep.is_empty() {
        return Err("a component mask keeps nothing".into());
    }
    Ok(match v {
        Traced::Const(c) => {
            let mut out = [0.0, 0.0, 0.0, 1.0];
            for (o, &i) in out.iter_mut().zip(&keep) {
                *o = c[i];
            }
            Traced::Const(out)
        }
        Traced::Tex(mut t) => {
            t.channels = pick(&t.channels, &keep);
            t.invert = pick(&t.invert, &keep);
            let mut f = [1.0; 4];
            for (o, &i) in f.iter_mut().zip(&keep) {
                *o = t.factor[i];
            }
            t.factor = f;
            Traced::Tex(t)
        }
    })
}

/// The entries of `v` at `keep`.
fn pick<T: Copy>(v: &[T], keep: &[usize]) -> Vec<T> {
    keep.iter().filter_map(|&i| v.get(i).copied()).collect()
}

/// A scalar broadcasts; otherwise per component.
fn mul4(a: [f64; 4], b: [f64; 4], a_scalar: bool, b_scalar: bool) -> [f64; 4] {
    let at = |v: [f64; 4], s: bool, i: usize| if s { v[0] } else { v[i] };
    [0, 1, 2, 3].map(|i| at(a, a_scalar, i) * at(b, b_scalar, i))
}

fn multiply(a: Traced, b: Traced) -> Result<Traced, Untraced> {
    match (a, b) {
        (Traced::Const(x), Traced::Const(y)) => Ok(Traced::Const(mul4(x, y, false, false))),
        (Traced::Tex(mut t), Traced::Const(c)) | (Traced::Const(c), Traced::Tex(mut t)) => {
            if t.invert.iter().any(|&i| i) {
                return Err("a multiply of an inverted texture".into());
            }
            t.factor = mul4(t.factor, c, false, false);
            Ok(Traced::Tex(t))
        }
        (Traced::Tex(_), Traced::Tex(_)) => {
            Err("MaterialExpressionMultiply of two textures".into())
        }
    }
}

fn one_minus(v: Traced) -> Result<Traced, Untraced> {
    match v {
        Traced::Const(c) => Ok(Traced::Const([1.0 - c[0], 1.0 - c[1], 1.0 - c[2], c[3]])),
        Traced::Tex(mut t) if t.factor.iter().all(|&f| f == 1.0) => {
            t.invert.iter_mut().for_each(|i| *i = !*i);
            Ok(Traced::Tex(t))
        }
        Traced::Tex(_) => Err("OneMinus of a scaled texture".into()),
    }
}

/// Textures materials use, collected for the document.
#[derive(Debug, Default)]
pub(crate) struct Textures {
    pub textures: BTreeMap<String, IxTexture>,
}

/// The texture id of a texture object path.
pub(crate) fn texture_id(path: &str) -> IxId {
    IxId::new(format!("unreal:{path}#texture"))
}

/// What mapping a material needs besides the bundle.
pub(crate) struct MaterialCx<'a, 'b> {
    pub bundle: &'b Bundle,
    pub report: &'a mut Report,
    pub textures: &'a mut Textures,
    pub at: At,
}

impl MaterialCx<'_, '_> {
    /// A texture slot for a traced read; engine textures are left empty (the engine's default).
    pub fn slot(&mut self, t: &TexRead, normal: bool) -> Option<IxTextureRef> {
        if let Some(path) = engine_ref::engine_path(&t.texture) {
            engine_ref::report(
                self.report,
                &self.at,
                path,
                "the engine's default for the slot",
            );
            return None;
        }
        let Some(info) = self.bundle.textures.get(&t.texture) else {
            let why = self
                .bundle
                .skipped(&t.texture)
                .unwrap_or("it is not in the bundle");
            self.report.add(
                Severity::Dropped,
                ReportCategory::Texture,
                &self.at,
                "texture",
                format!(
                    "texture {} is missing ({why}); the slot is empty",
                    t.texture
                ),
            );
            return None;
        };
        let id = texture_id(&t.texture);
        self.textures
            .textures
            .entry(t.texture.clone())
            .or_insert(IxTexture {
                id: id.clone(),
                asset: IxId::new(format!("unreal:{}", info.object_path)),
            });
        let mut channels = ChannelMap::IDENTITY;
        if normal && (info.is_normal_map() || t.normal_sampler) {
            channels.invert[1] = true;
        }
        Some(IxTextureRef {
            texture: id,
            uv_set: t.uv_set,
            transform: IxUvTransform {
                scale: t.tiling.map(|v| v as f32),
                ..IxUvTransform::IDENTITY
            },
            channels,
            filter: info.filter(),
        })
    }
}

/// Root inputs this mapping reads.
const ROOT_INPUTS: [&str; 8] = [
    "BaseColor",
    "Metallic",
    "Roughness",
    "Specular",
    "Normal",
    "EmissiveColor",
    "AmbientOcclusion",
    "Opacity",
];

/// Traces every root input into PBR inputs (rules 1 and 2).
pub(crate) fn trace_pbr(r: &Resolved<'_>, cx: &mut MaterialCx<'_, '_>) -> Result<IxPbr, Untraced> {
    let tracer = Tracer::new(r.graph, &r.params);
    let mut traced = BTreeMap::new();
    for (input, link) in &r.graph.root {
        let read = ROOT_INPUTS.contains(&input.as_str()) || input == "OpacityMask";
        if !read {
            cx.report.add(
                Severity::Dropped,
                C,
                &cx.at.with(input),
                "root_input",
                dropped_input(input),
            );
            continue;
        }
        traced.insert(input.as_str(), tracer.trace(link)?);
    }
    Ok(assign(&traced, r, cx))
}

/// Why root input `input` is dropped: World Position Offset (M21 21.13) has an engine
/// equivalent, but expression graphs aren't translated into shader graphs.
fn dropped_input(input: &str) -> String {
    match input {
        "WorldPositionOffset" => "root input WorldPositionOffset is not imported: expression \
            graphs aren't translated into shader graphs; author it as the material's \
            `vertex.world_position_offset` drive"
            .to_owned(),
        _ => format!("root input {input} has no PBR equivalent"),
    }
}

fn scalar(v: &Traced) -> Option<f32> {
    match v {
        Traced::Const(c) => Some(c[0] as f32),
        Traced::Tex(_) => None,
    }
}

fn assign(traced: &BTreeMap<&str, Traced>, r: &Resolved<'_>, cx: &mut MaterialCx<'_, '_>) -> IxPbr {
    let mut pbr = IxPbr {
        metallic: 0.0,
        roughness: 0.5,
        ..IxPbr::default()
    };
    match traced.get("BaseColor") {
        Some(Traced::Const(c)) => pbr.base_color = [c[0], c[1], c[2], 1.0].map(|v| v as f32),
        Some(Traced::Tex(t)) => {
            pbr.base_color = [t.factor[0], t.factor[1], t.factor[2], 1.0].map(|v| v as f32);
            pbr.base_color_texture = cx.slot(t, false).map(|mut s| {
                s.channels = spread(t);
                s
            });
        }
        None => {}
    }
    metal_rough(
        &mut pbr,
        traced.get("Metallic"),
        traced.get("Roughness"),
        cx,
    );
    if let Some(Traced::Tex(t)) = traced.get("Normal") {
        pbr.normal_texture = cx.slot(t, true);
    }
    match traced.get("EmissiveColor") {
        Some(Traced::Const(c)) => pbr.emissive = [c[0], c[1], c[2]].map(|v| v as f32),
        Some(Traced::Tex(t)) => {
            pbr.emissive = [t.factor[0], t.factor[1], t.factor[2]].map(|v| v as f32);
            pbr.emissive_texture = cx.slot(t, false);
        }
        None => {}
    }
    if let Some(Traced::Tex(t)) = traced.get("AmbientOcclusion") {
        pbr.occlusion_texture = cx.slot(t, false).map(|mut s| {
            s.channels = spread(t);
            s
        });
    }
    if traced.contains_key("Specular") {
        cx.report.add(
            Severity::Approximated,
            C,
            &cx.at.with("Specular"),
            "specular",
            "Unreal's Specular input is not carried; the default dielectric specular is used",
        );
    }
    surface(&mut pbr, traced, r, cx);
    pbr
}

/// A texture's channels as a colour: one channel fills R, G and B.
fn spread(t: &TexRead) -> ChannelMap {
    let mut m = ChannelMap::IDENTITY;
    let n = t.channels.len();
    for i in 0..3 {
        let src = i.min(n.saturating_sub(1));
        m.swizzle[i] = t.channels.get(src).copied().unwrap_or(ChannelSource::One);
        m.invert[i] = t.invert.get(src).copied().unwrap_or(false);
    }
    m
}

/// Metallic (B) and roughness (G) share one texture: each traced channel goes to its slot.
fn metal_rough(
    pbr: &mut IxPbr,
    metallic: Option<&Traced>,
    roughness: Option<&Traced>,
    cx: &mut MaterialCx<'_, '_>,
) {
    pbr.metallic = metallic.and_then(scalar).unwrap_or(0.0);
    pbr.roughness = roughness.and_then(scalar).unwrap_or(0.5);
    let tex = |v: Option<&Traced>| match v {
        Some(Traced::Tex(t)) => Some(t.clone()),
        _ => None,
    };
    let (m, r) = (tex(metallic), tex(roughness));
    let Some(base) = r.clone().or_else(|| m.clone()) else {
        return;
    };
    let mut map = ChannelMap::IDENTITY;
    map.swizzle[1] = ChannelSource::One;
    map.swizzle[2] = ChannelSource::One;
    let mut place = |t: &TexRead, slot: usize, factor: &mut f32| {
        map.swizzle[slot] = t.channels[0];
        map.invert[slot] = t.invert[0];
        *factor = t.factor[0] as f32;
    };
    if let Some(t) = &r {
        place(t, 1, &mut pbr.roughness);
    }
    if let Some(t) = &m {
        let same = r
            .as_ref()
            .is_none_or(|r| r.texture == t.texture && r.tiling == t.tiling && r.uv_set == t.uv_set);
        match same {
            true => place(t, 2, &mut pbr.metallic),
            false => cx.report.add(
                Severity::Approximated,
                C,
                &cx.at.with("Metallic"),
                "metallic_texture",
                format!(
                    "metallic reads {} and roughness {}; a slab has one metallic-roughness texture, so metallic is {}",
                    t.texture, base.texture, pbr.metallic
                ),
            ),
        }
    }
    pbr.metallic_roughness_texture = cx.slot(&base, false).map(|mut s| {
        s.channels = map;
        s
    });
}

/// Blend mode, two-sided, shading model and opacity.
fn surface(
    pbr: &mut IxPbr,
    traced: &BTreeMap<&str, Traced>,
    r: &Resolved<'_>,
    cx: &mut MaterialCx<'_, '_>,
) {
    pbr.double_sided = r.two_sided;
    let opacity = match r.blend_mode.as_str() {
        "BLEND_MASKED" => {
            pbr.alpha_mode = IxAlphaMode::Mask {
                cutoff: r.mask_clip as f32,
            };
            traced.get("OpacityMask")
        }
        "BLEND_TRANSLUCENT" | "BLEND_ADDITIVE" | "BLEND_MODULATE" | "BLEND_ALPHA_COMPOSITE" => {
            pbr.alpha_mode = match r.blend_mode.as_str() {
                "BLEND_ADDITIVE" => IxAlphaMode::Additive,
                "BLEND_ALPHA_COMPOSITE" => IxAlphaMode::Premultiplied,
                "BLEND_MODULATE" => IxAlphaMode::Modulate,
                _ => IxAlphaMode::Blend,
            };
            traced.get("Opacity")
        }
        _ => None,
    };
    match opacity {
        Some(Traced::Const(c)) => pbr.base_color[3] = c[0] as f32,
        Some(Traced::Tex(t)) => cx.report.add(
            Severity::Approximated,
            C,
            &cx.at.with("Opacity"),
            "opacity_texture",
            format!(
                "opacity reads {}; the base colour's alpha is used instead",
                t.texture
            ),
        ),
        None => {}
    }
    match r.shading_model.as_str() {
        "MSM_DEFAULT_LIT" => {}
        "MSM_UNLIT" => pbr.unlit = true,
        other => cx.report.add(
            Severity::Approximated,
            C,
            &cx.at.with("shading_model"),
            "shading_model",
            format!("shading model {other} is drawn default-lit"),
        ),
    }
}

/// How a mesh's material maps: its id and, if new, the material.
pub(crate) fn map_material(
    path: &str,
    baked: Option<IxMeshRef>,
    cx: &mut MaterialCx<'_, '_>,
) -> IxMaterial {
    let name = path.rsplit('.').next().unwrap_or(path).to_owned();
    let resolved = match resolve(cx.bundle, path) {
        Ok(r) => r,
        Err(why) => return fallback(path, &name, why, IxPbr::default(), "", cx),
    };
    let shader = match resolved.root == path {
        true => "Material".to_owned(),
        false => format!("MaterialInstance:{}", resolved.root),
    };
    match trace_pbr(&resolved, cx) {
        Ok(pbr) => IxMaterial {
            id: IxId::new(format!("unreal:{path}")),
            name,
            model: Some(pbr),
            fallback: None,
            source_shader: shader,
            // The instance's parent (M21 21.61; `UMaterialInstance::Parent`).
            parent: cx.bundle.materials.get(path).and_then(|f| f.parent.clone()),
            from_model: None,
            slang: None,
            instance_parameters: Vec::new(),
        },
        Err(why) => match baked {
            Some(mesh) => {
                cx.report.add(
                    Severity::Approximated,
                    C,
                    &cx.at,
                    "baked",
                    format!(
                        "{path} doesn't trace ({why}); the texture the glTF exporter baked for {} is used",
                        mesh.sub_path
                    ),
                );
                IxMaterial {
                    id: baked_id(path, &mesh),
                    name,
                    model: None,
                    fallback: None,
                    source_shader: shader,
                    parent: None,
                    from_model: Some(mesh),
                    slang: None,
                    instance_parameters: Vec::new(),
                }
            }
            None => fallback(path, &name, why, IxPbr::default(), &shader, cx),
        },
    }
}

/// The id of a material baked into one mesh's GLB.
pub(crate) fn baked_id(path: &str, mesh: &IxMeshRef) -> IxId {
    IxId::new(format!("unreal:{path}#baked:{}", mesh.asset))
}

fn fallback(
    path: &str,
    name: &str,
    why: String,
    nearest: IxPbr,
    shader: &str,
    cx: &mut MaterialCx<'_, '_>,
) -> IxMaterial {
    cx.report.add(
        Severity::NeedsAgent,
        C,
        &cx.at,
        "material_graph",
        format!("{path} doesn't map to PBR inputs ({why}) and no baked texture exists; a stand-in is used"),
    );
    IxMaterial {
        id: IxId::new(format!("unreal:{path}")),
        name: name.to_owned(),
        model: None,
        fallback: Some(IxFallback {
            reason: format!("{path}: {why}"),
            nearest,
            instance_parameters: Vec::new(),
        }),
        source_shader: shader.to_owned(),
        parent: None,
        from_model: None,
        slang: None,
        instance_parameters: Vec::new(),
    }
}
