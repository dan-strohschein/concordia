//! `ShaderMaterial` (M21 21.14b): its shader translated to a Slang material (`crate::shader`),
//! once per shader, with the translation's notes reported against the shader's lines; the
//! material's `shader_parameter/*` values become the Slang parameters' values and textures.

use std::collections::BTreeMap;

use concordia_assets::ChannelMap;
use concordia_interchange::{
    IxAlphaMode, IxBakedTexture, IxId, IxParamTexture, IxPbr, IxSlang, IxTextureRef,
    IxTextureUsage, IxUvTransform, ReportCategory, ReportEntry, Severity, SourceRef,
};
use concordia_material_graph::ParamValue;

use super::material::Materials;
use super::scene::entry;
use super::view::{MapContext, Resolved, ResourceView};
use super::world::gradient_texture;
use crate::res_path::ResPath;
use crate::shader::translate::{
    self, AlphaUse, Nearest, NoteKind, Outcome, TexUsage, Translation, UniformKind, material_values,
};
use crate::shader::visual::{self, GraphNote};
use crate::text::GodotVariant;

/// A VisualShader node's own texture.
pub(crate) enum NodeTexture {
    /// An image file.
    File(ResPath),
    /// A gradient texture, baked (M21 21.70; its usage is set where the uniform's hint is known).
    Baked(IxBakedTexture),
}

/// A shader to translate: its id, display file and code.
pub(crate) struct ShaderSource {
    /// `godot:res://file` or `godot:res://file::sub_id`.
    pub id: String,
    /// The `res://` file (the shader, or the scene holding it).
    pub file: String,
    /// The code.
    pub code: String,
    /// A VisualShader's node textures by sampler uniform (M21 21.65).
    pub textures: Vec<(String, NodeTexture)>,
    /// A VisualShader's nodes that stood in, and textures it couldn't import (M21 21.65).
    pub graph_notes: Vec<GraphNote>,
}

impl ShaderSource {
    /// The shader a material's `shader` property names, with its code.
    pub(crate) fn of(shader: &Resolved<'_>, ctx: &MapContext<'_>) -> Option<Self> {
        let (id, file) = match shader {
            Resolved::External { path, .. } => (format!("godot:{path}"), path.to_string()),
            Resolved::Internal { file, resource } => {
                (format!("godot:{file}::{}", resource.id), file.to_string())
            }
        };
        let code = match ctx.load(shader) {
            Some(view) => match view.get("code") {
                Some(GodotVariant::String(code)) => code.clone(),
                _ if view.type_name == "VisualShader" => return Self::visual(id, file, &view, ctx),
                _ => return None,
            },
            None => match shader {
                Resolved::External { path, .. } => {
                    std::fs::read_to_string(path.to_fs(ctx.root)).ok()?
                }
                Resolved::Internal { .. } => return None,
            },
        };
        Some(Self::code(id, file, code))
    }

    /// A shader of `code` alone.
    pub(crate) fn code(id: String, file: String, code: String) -> Self {
        Self {
            id,
            file,
            code,
            textures: Vec::new(),
            graph_notes: Vec::new(),
        }
    }

    /// A VisualShader's graph generated as code (M21 21.65), its node textures resolved.
    fn visual(
        id: String,
        file: String,
        view: &ResourceView<'_>,
        ctx: &MapContext<'_>,
    ) -> Option<Self> {
        let generated = visual::generate(view.doc, view.properties).ok()?;
        let mut source = Self::code(id, file, generated.code);
        source.graph_notes = generated.notes;
        for (uniform, r) in generated.textures {
            let resolved = super::view::resolve(view.doc, view.file, &r, ctx);
            if let Some(t) = resolved
                .as_ref()
                .and_then(|r| baked_gradient(r, ctx, TexUsage::Data))
            {
                source.textures.push((uniform, NodeTexture::Baked(t)));
                continue;
            }
            match resolved {
                Some(Resolved::External { path, .. }) => {
                    source.textures.push((uniform, NodeTexture::File(path)));
                }
                other => source.graph_notes.push(GraphNote {
                    at: uniform.clone(),
                    class: "VisualShaderNodeTexture".to_owned(),
                    message: match other {
                        Some(Resolved::Internal { resource, .. }) => format!(
                            "its texture is an embedded {} (not an image file); {uniform} reads its default",
                            resource.type_name
                        ),
                        _ => format!("its texture doesn't resolve; {uniform} reads its default"),
                    },
                }),
            }
        }
        Some(source)
    }

    /// The file stem (the `.slang` file's name).
    pub(crate) fn stem(&self) -> String {
        let file = self.file.rsplit('/').next().unwrap_or(&self.file);
        let stem = file.split('.').next().unwrap_or(file);
        match self.id.split_once("::") {
            Some((_, sub)) => format!("{stem}-{sub}"),
            None => stem.to_owned(),
        }
    }
}

/// Why a shader has no code to translate (a visual shader's node graph, or an unreadable file),
/// for the stand-in's reason.
pub(crate) fn unread_reason(shader: Option<&Resolved<'_>>, ctx: &MapContext<'_>) -> String {
    match shader.and_then(|r| ctx.load(r)).map(|v| v.type_name) {
        Some("VisualShader") => {
            let why = shader
                .and_then(|r| ctx.load(r))
                .and_then(|v| visual::generate(v.doc, v.properties).err())
                .map_or_else(|| "its graph can't be read".to_owned(), |e| e.to_string());
            format!(" (a VisualShader node graph that isn't generated: {why})")
        }
        Some(_) => " (the Shader has no code)".to_owned(),
        None if shader.is_some() => " (the shader file can't be read)".to_owned(),
        None => String::new(),
    }
}

/// Translates `source` (includes read under `ctx.root`).
pub(crate) fn translate_shader(
    source: &ShaderSource,
    ctx: &MapContext<'_>,
    nearest: &Nearest,
) -> Translation {
    let root = ctx.root;
    let load = |res: &str| {
        let path = ResPath::new(res).ok()?;
        std::fs::read_to_string(path.to_fs(root)).ok()
    };
    translate::translate_with(&source.code, &source.file, &load, nearest, ctx.set_uniforms)
}

/// The report entries of a translation's notes (and of its failure), at the shader's lines.
pub(crate) fn report(source: &ShaderSource, t: &Translation) -> Vec<ReportEntry> {
    let at = |file: u16, line: u32| SourceRef {
        file: t
            .files
            .get(usize::from(file))
            .cloned()
            .unwrap_or_else(|| source.file.clone()),
        object: source.id.clone(),
        property_path: format!("line {line}"),
    };
    let mut out: Vec<ReportEntry> = t
        .notes
        .iter()
        .map(|n| {
            let message = match n.step {
                Some(step) => format!("{} (planned: {step})", n.message),
                None => n.message.clone(),
            };
            let e = entry(severity(n.kind), ReportCategory::Material, at(n.at.file, n.at.line), &n.feature, message);
            match n.kind {
                NoteKind::NeedsAgent => e.with_hint(
                    "material_get",
                    serde_json::json!({ "shader": source.id, "line": n.at.line, "planned": n.step }),
                ),
                _ => e,
            }
        })
        .collect();
    out.extend(source.graph_notes.iter().map(|n| graph_entry(source, n)));
    if let Outcome::Untranslated(u) = &t.outcome {
        out.push(
            entry(
                Severity::NeedsAgent,
                ReportCategory::Material,
                at(u.at.file, u.at.line),
                "shader_translation",
                format!("not translated to Slang: {} ({}); materials using it keep a stand-in", u.message, u.feature),
            )
            .with_fallback("a stand-in slab from the uniforms' names")
            .with_hint(
                "material_get",
                serde_json::json!({ "shader": source.id, "line": u.at.line, "construct": u.feature }),
            ),
        );
    }
    out
}

fn severity(kind: NoteKind) -> Severity {
    match kind {
        NoteKind::Info => Severity::Info,
        NoteKind::Approximated => Severity::Approximated,
        NoteKind::Dropped => Severity::Dropped,
        NoteKind::NeedsAgent => Severity::NeedsAgent,
    }
}

/// A translated material's slab: Godot's defaults, the render modes, and its alpha use.
pub(crate) fn slab(alpha: AlphaUse) -> IxPbr {
    let mut pbr = IxPbr {
        metallic: 0.0,
        ..IxPbr::default()
    };
    pbr.alpha_mode = match alpha {
        AlphaUse::Opaque => IxAlphaMode::Opaque,
        AlphaUse::Blend => IxAlphaMode::Blend,
        AlphaUse::Mask => IxAlphaMode::Mask { cutoff: 0.5 },
    };
    pbr
}

/// A cut-out (`discard`, alpha scissor) stays a mask whatever blend the render modes chose.
pub(crate) fn settle_alpha(alpha: AlphaUse, pbr: &mut IxPbr) {
    if alpha == AlphaUse::Mask {
        pbr.alpha_mode = IxAlphaMode::Mask { cutoff: 0.5 };
    }
}

/// The gradient texture `r` names, baked for `usage` (`None`: not a gradient texture; M21 21.70).
fn baked_gradient(
    r: &Resolved<'_>,
    ctx: &MapContext<'_>,
    usage: TexUsage,
) -> Option<IxBakedTexture> {
    gradient_texture::bake_resolved(r, ctx, ix_usage(usage))
}

/// The material's Slang: the shader's code and stand-in, with this material's values.
pub(crate) fn slang_of(
    source: &ShaderSource,
    shader: &translate::SlangShader,
    view: &ResourceView<'_>,
    ctx: &MapContext<'_>,
    out: &mut Materials,
) -> IxSlang {
    let mut parameters = BTreeMap::new();
    let mut textures = BTreeMap::new();
    let mut values = BTreeMap::new();
    // A VisualShader node's own texture (M21 21.65); a material's value replaces it below.
    for (uniform, node) in &source.textures {
        if let Some(UniformKind::Texture { param, usage, .. }) =
            shader.params.uniforms.get(uniform).map(|i| &i.kind)
        {
            let id = match node {
                NodeTexture::File(path) => out
                    .texture(&Resolved::External {
                        path: path.clone(),
                        type_name: "Texture2D",
                    })
                    .ok(),
                NodeTexture::Baked(t) => Some(out.baked(IxBakedTexture {
                    rgba: Some(ix_usage(*usage)),
                    ..t.clone()
                })),
            };
            if let Some(id) = id {
                textures.insert(param.clone(), param_texture(id, *usage));
            }
        }
    }
    for p in view.properties {
        let Some(uniform) = p.key.strip_prefix("shader_parameter/") else {
            continue;
        };
        let Some(info) = shader.params.uniforms.get(uniform) else {
            continue;
        };
        match (&info.kind, &p.value) {
            (UniformKind::Texture { param, usage, .. }, GodotVariant::Resource(r)) => {
                let resolved = super::view::resolve(view.doc, view.file, r, ctx);
                let id = match resolved
                    .as_ref()
                    .and_then(|r| baked_gradient(r, ctx, *usage))
                {
                    Some(t) => Some(out.baked(t)),
                    None => resolved.as_ref().and_then(|r| out.texture(r).ok()),
                };
                if let Some(id) = id {
                    textures.insert(param.clone(), param_texture(id, *usage));
                }
            }
            (UniformKind::Value { .. }, value) => {
                let set = components(value);
                for (name, v) in material_values(info, &set).unwrap_or_default() {
                    parameters.insert(name, v);
                }
                if set.iter().all(|c| c.is_finite()) {
                    values.insert(uniform.to_owned(), set);
                }
            }
            _ => {}
        }
    }
    IxSlang {
        shader: IxId::new(&source.id),
        name: source.stem(),
        code: shader.code.clone(),
        graph: shader.graph.clone(),
        stand_in: shader.stand_in.clone(),
        parameters: parameters
            .into_iter()
            .filter(|(_, v): &(String, ParamValue)| v.is_finite())
            .collect(),
        textures,
        max_world_position_offset: shader.material_bound(&values),
        ui: matches!(
            shader.domain,
            concordia_assets::MaterialDomain::Ui | concordia_assets::MaterialDomain::PostProcess
        ),
        post_process: shader.domain == concordia_assets::MaterialDomain::PostProcess,
        // Godot's 2D canvas draws over the tonemapped screen (M21 21.86).
        after_tonemapping: shader.domain == concordia_assets::MaterialDomain::PostProcess,
    }
}

fn param_texture(texture: IxId, usage: TexUsage) -> IxParamTexture {
    IxParamTexture {
        texture: IxTextureRef {
            texture,
            uv_set: 0,
            transform: IxUvTransform::IDENTITY,
            channels: ChannelMap::IDENTITY,
            filter: concordia_interchange::IxTextureFilter::Default,
        },
        usage: ix_usage(usage),
    }
}

/// The interchange usage of a uniform's texture hint.
fn ix_usage(usage: TexUsage) -> IxTextureUsage {
    match usage {
        TexUsage::Color => IxTextureUsage::Color,
        TexUsage::Data => IxTextureUsage::Data,
        TexUsage::Normal => IxTextureUsage::Normal,
    }
}

/// A saved value's numbers, flat (arrays element by element).
fn components(v: &GodotVariant) -> Vec<f64> {
    use GodotVariant as V;
    match v {
        V::Bool(b) => vec![f64::from(u8::from(*b))],
        V::Int(i) => vec![*i as f64],
        V::Float(f) => vec![*f],
        V::Vector2(a) => a.to_vec(),
        V::Vector3(a) => a.to_vec(),
        V::Vector4(a) | V::Color(a) | V::Quaternion(a) | V::Plane(a) => a.to_vec(),
        V::Vector2i(a) => a.iter().map(|x| f64::from(*x)).collect(),
        V::Vector3i(a) => a.iter().map(|x| f64::from(*x)).collect(),
        V::Vector4i(a) => a.iter().map(|x| f64::from(*x)).collect(),
        V::Basis(a) => a.to_vec(),
        V::Projection(a) => a.to_vec(),
        V::Array(items) | V::TypedArray { items, .. } => {
            items.iter().flat_map(components).collect()
        }
        V::PackedInt32Array(a) => a.iter().map(|x| f64::from(*x)).collect(),
        V::PackedInt64Array(a) => a.iter().map(|x| *x as f64).collect(),
        V::PackedFloat32Array(a) => a.iter().map(|x| f64::from(*x)).collect(),
        V::PackedFloat64Array(a) => a.clone(),
        V::PackedVector2Array(a) => a.iter().flatten().copied().collect(),
        V::PackedVector3Array(a) => a.iter().flatten().copied().collect(),
        V::PackedVector4Array(a) | V::PackedColorArray(a) => a.iter().flatten().copied().collect(),
        _ => Vec::new(),
    }
}

/// The report entry of a VisualShader node that stood in (M21 21.65).
fn graph_entry(source: &ShaderSource, n: &GraphNote) -> ReportEntry {
    let at = SourceRef {
        file: source.file.clone(),
        object: source.id.clone(),
        property_path: n.at.clone(),
    };
    entry(
        Severity::NeedsAgent,
        ReportCategory::Material,
        at,
        "visual_shader_node",
        format!("{}: {}", n.class, n.message),
    )
    .with_fallback("zeros in its place")
    .with_hint(
        "material_get",
        serde_json::json!({ "shader": source.id, "node": n.at }),
    )
}
