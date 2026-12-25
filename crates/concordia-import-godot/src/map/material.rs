//! Materials: `StandardMaterial3D` and `ORMMaterial3D` as PBR inputs (lowered to Substrate
//! slabs), `ShaderMaterial` as a stand-in guessed from its uniform names; textures become image
//! assets. What doesn't map is reported against the material.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{ChannelMap, ChannelSource, DepthWrite};
use concordia_interchange::{
    IxAlphaMode, IxAsset, IxAssetKind, IxBakedTexture, IxClearcoat, IxDiffuse, IxFallback, IxId,
    IxMaterial, IxMeshRef, IxPbr, IxRim, IxTexture, IxTextureFilter, IxTextureRef, IxTextureUsage,
    IxTriplanar, IxUvTransform, ReportCategory, ReportEntry, Severity, SourceRef,
};

use super::instance_uniform::{COLOURISH, InstanceUniform, instance_uniforms, linear};
use super::mappers::DecalTextures;
use super::model_scene::MODEL_MATERIAL;
use super::render_mode;
use super::scene::entry;
use super::shader_material::{self, ShaderSource};
use super::value::{
    FILTER_LINEAR_MIPMAPS, file_asset, file_id, number, texture_filter, texture_filter_note,
};
use super::view::{MapContext, Resolved, ResourceView, SpriteTexture};
use super::world::gradient_texture;
use crate::res_path::ResPath;
use crate::shader::translate::{AlphaUse, Nearest, Outcome, Translation};
use crate::text::GodotVariant;

/// The report feature of a material's proximity fade.
const PROXIMITY_FADE: &str = "proximity_fade";

/// Makes the proximity-fade entry of each material only particles draw Info (M21 21.76): Sparx's
/// soft fade covers it there; a material a mesh draws (in `meshes`) stays Approximated.
pub(crate) fn fade_drawn_by_particles(
    entries: &mut [ReportEntry],
    meshes: &BTreeSet<&str>,
    particles: &BTreeSet<&str>,
) {
    for e in entries.iter_mut().filter(|e| e.feature == PROXIMITY_FADE) {
        let id = e.source_ref.object.as_str();
        if particles.contains(id) && !meshes.contains(id) {
            e.severity = Severity::Info;
            e.message = "only particles draw it, and they fade near surfaces as it asks (Sparx's \
                         soft fade, M21 21.73)"
                .to_owned();
        }
    }
}

/// The id of Godot's default material, which a mesh surface without a material draws (M21
/// 21.122); the document carries it when a mesh names it.
pub(crate) const GODOT_DEFAULT_MATERIAL: &str = "godot:default_material";

/// Godot's default material: grey, not a default `StandardMaterial3D`'s white. Godot's docs
/// don't give its values; they are fitted to the Mac's round 4B measurement (a unit sphere's
/// centre 0.555 of a default `StandardMaterial3D`'s on every channel), roughness 0.8 assumed.
fn godot_default_material() -> IxMaterial {
    IxMaterial {
        id: IxId::new(GODOT_DEFAULT_MATERIAL),
        name: "godot_default".to_owned(),
        model: Some(IxPbr {
            base_color: [0.55, 0.55, 0.55, 1.0],
            metallic: 0.0,
            roughness: 0.8,
            diffuse: IxDiffuse::Burley,
            ..IxPbr::default()
        }),
        fallback: None,
        source_shader: "default".to_owned(),
        parent: None,
        from_model: None,
        slang: None,
        instance_parameters: Vec::new(),
    }
}

/// Image files a texture may name.
const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "tga", "bmp", "exr", "hdr"];

/// What materials add to the document.
#[derive(Debug, Default)]
pub(crate) struct Materials {
    /// The materials, by id.
    pub materials: BTreeMap<String, IxMaterial>,
    /// Their textures, by id.
    pub textures: BTreeMap<String, IxTexture>,
    /// The textures' images.
    pub assets: Vec<IxAsset>,
    /// Textures baked from gradient resources, by id (M21 21.70).
    pub baked: BTreeMap<String, IxBakedTexture>,
    /// Report entries.
    pub entries: Vec<ReportEntry>,
    /// Shaders translated so far, by id (each translated and reported once).
    shaders: BTreeMap<String, Translation>,
}

impl Materials {
    /// Maps the material `id` (`godot:res://file` or `godot:res://file::sub_id`) if it resolves.
    pub(crate) fn add(&mut self, id: &str, ctx: &MapContext<'_>) {
        if self.materials.contains_key(id) {
            return;
        }
        if id == GODOT_DEFAULT_MATERIAL {
            self.materials
                .insert(id.to_owned(), godot_default_material());
            return;
        }
        let Some(view) = view_of(id, ctx) else {
            return;
        };
        let material = match view.type_name {
            "StandardMaterial3D" | "ORMMaterial3D" => self.standard(&view, ctx),
            "ShaderMaterial" => self.shader(&view, ctx),
            "FogMaterial" => fog_material(&view),
            MODEL_MATERIAL => model_material(&view),
            _ => return,
        };
        self.materials.insert(id.to_owned(), material);
    }

    fn standard(&mut self, view: &ResourceView<'_>, ctx: &MapContext<'_>) -> IxMaterial {
        let mut m = Reader::new(self, view, ctx);
        let pbr = m.pbr();
        m.unread();
        IxMaterial {
            id: view.id(),
            name: name(view),
            model: Some(pbr),
            fallback: None,
            source_shader: view.type_name.to_owned(),
            parent: None,
            from_model: None,
            slang: None,
            instance_parameters: Vec::new(),
        }
    }

    fn shader(&mut self, view: &ResourceView<'_>, ctx: &MapContext<'_>) -> IxMaterial {
        let resolved = view.resource("shader", ctx);
        let shader = match &resolved {
            Some(Resolved::External { path, .. }) => path.to_string(),
            Some(Resolved::Internal { file, resource }) => format!("{file}::{}", resource.id),
            None => "no shader".to_owned(),
        };
        let source = resolved.as_ref().and_then(|r| ShaderSource::of(r, ctx));
        self.shader_of(view, ctx, view.id(), &shader, resolved.as_ref(), source)
    }

    /// A `ShaderMaterial` (`view`, under `id`) drawn with the shader `source`, named `shader` in
    /// reports: translated to Slang, else a stand-in guessed from its uniforms.
    fn shader_of(
        &mut self,
        view: &ResourceView<'_>,
        ctx: &MapContext<'_>,
        id: IxId,
        shader: &str,
        resolved: Option<&Resolved<'_>>,
        source: Option<ShaderSource>,
    ) -> IxMaterial {
        let mut m = Reader::new(self, view, ctx);
        let (nearest, guessed, unguessed) = m.nearest();
        let translation = source
            .as_ref()
            .map(|s| m.out.translation(s, ctx, &nearest_of(&nearest)));
        let modes = translation
            .as_ref()
            .map(|t| t.render_modes.clone())
            .unwrap_or_default();
        let source_shader = format!("ShaderMaterial:{shader}");
        // The shader it instances (M21 21.61; `material.shader.resource_path`).
        let parent = (resolved.is_some() || source.is_some()).then(|| shader.to_owned());
        let material = |model, fallback, slang| IxMaterial {
            id: id.clone(),
            name: name(view),
            model,
            fallback,
            source_shader: source_shader.clone(),
            parent: parent.clone(),
            from_model: None,
            slang,
            instance_parameters: Vec::new(),
        };
        match (translation.map(|t| t.outcome), &source) {
            (Some(Outcome::Slang(s)), Some(source)) => {
                let mut pbr = shader_material::slab(s.alpha);
                // A spatial shader's default diffuse is Burley too (M21 21.110).
                if s.domain.shader_domain() == concordia_material_graph::ShaderDomain::Surface {
                    pbr.diffuse = IxDiffuse::Burley;
                }
                // A canvas item's render modes are noted by the translator (M21 21.59).
                if s.domain.shader_domain() != concordia_material_graph::ShaderDomain::Ui {
                    m.shader_render_modes(&modes, &mut pbr);
                }
                shader_material::settle_alpha(s.alpha, &mut pbr);
                let slang = shader_material::slang_of(source, &s, view, ctx, m.out);
                material(Some(pbr), None, Some(slang))
            }
            (Some(Outcome::Plain), _) => {
                let mut pbr = shader_material::slab(AlphaUse::Opaque);
                pbr.diffuse = IxDiffuse::Burley;
                m.shader_render_modes(&modes, &mut pbr);
                material(Some(pbr), None, None)
            }
            (outcome, _) => {
                let mut nearest = nearest;
                let modes = match source.as_ref() {
                    Some(s) if modes.is_empty() => crate::shader::render_modes(&s.code),
                    _ => modes,
                };
                m.shader_render_modes(&modes, &mut nearest);
                let why = match outcome {
                    Some(Outcome::Untranslated(u)) => {
                        format!(" (not translated: line {}: {})", u.at.line, u.message)
                    }
                    _ => shader_material::unread_reason(resolved, ctx),
                };
                let reason = format!(
                    "custom shader {shader}{why}: the stand-in is guessed from its uniforms ({}); \
                     not guessed: {}",
                    list(&guessed),
                    list(&unguessed)
                );
                let instance_parameters = source
                    .as_ref()
                    .map(|s| instance_uniforms(&s.code))
                    .unwrap_or_default()
                    .iter()
                    .map(InstanceUniform::parameter)
                    .collect();
                let fallback = IxFallback {
                    reason,
                    nearest,
                    instance_parameters,
                };
                material(None, Some(fallback), None)
            }
        }
    }

    /// The material a script makes from the `.gdshader` at `path` (M21 21.45: `ShaderMaterial.new()`
    /// with `shader = preload(path)`), mapped as a `ShaderMaterial` naming it with no values set,
    /// under the shader's own id so scripts resolve it by the shader's path.
    pub(crate) fn shader_file(&mut self, path: &ResPath, ctx: &MapContext<'_>) {
        let id = file_id(path);
        if self.materials.contains_key(id.as_str()) {
            return;
        }
        let text = format!(
            "[gd_resource type=\"ShaderMaterial\" load_steps=2 format=3]\n\n\
             [ext_resource type=\"Shader\" path=\"{path}\" id=\"1\"]\n\n\
             [resource]\nshader = ExtResource(\"1\")\n"
        );
        let Ok(doc) = crate::document::ResourceDocument::parse(&text) else {
            return;
        };
        let Some(main) = doc.resource.as_ref() else {
            return;
        };
        let view = ResourceView {
            file: path,
            doc: &doc,
            sub_id: None,
            type_name: "ShaderMaterial",
            properties: &main.properties,
        };
        let material = self.shader(&view, ctx);
        self.materials.insert(id.to_string(), material);
    }

    /// The material a script makes from shader code it holds in a constant (M21 21.55:
    /// `Shader.new()` with `code = NAME`), mapped as a `ShaderMaterial` with no values set under
    /// `godot:res://<script>#<NAME>`, so scripts resolve it by `res://<script>#<NAME>`.
    pub(crate) fn shader_code(
        &mut self,
        script: &ResPath,
        name: &str,
        code: &str,
        ctx: &MapContext<'_>,
    ) {
        let id = script_shader_id(script, name);
        if self.materials.contains_key(id.as_str()) {
            return;
        }
        let text = format!(
            "[gd_resource type=\"ShaderMaterial\" format=3]\n\n[resource]\nresource_name = \"{name}\"\n"
        );
        let Ok(doc) = crate::document::ResourceDocument::parse(&text) else {
            return;
        };
        let Some(main) = doc.resource.as_ref() else {
            return;
        };
        let view = ResourceView {
            file: script,
            doc: &doc,
            sub_id: None,
            type_name: "ShaderMaterial",
            properties: &main.properties,
        };
        let source = ShaderSource::code(
            format!("{}::{name}", file_id(script)),
            script.to_string(),
            code.to_owned(),
        );
        let label = format!("{script}#{name}");
        let material = self.shader_of(&view, ctx, id.clone(), &label, None, Some(source));
        self.materials.insert(id.to_string(), material);
        let at = SourceRef {
            file: file_id(script).to_string(),
            object: id.to_string(),
            property_path: String::new(),
        };
        self.entries.push(entry(
            Severity::Info,
            ReportCategory::Material,
            at,
            "script_shader_code",
            format!(
                "the shader code in {script}'s constant {name} (built with Shader.new()) is a \
                 material; scripts resolve it by path (asset_ref(\"{label}\"))"
            ),
        ));
    }

    /// The material a `Decal`'s textures make (M21 21.18): white, its albedo's alpha as
    /// coverage, its ORM as occlusion, roughness and metallic, emissive when it has an emission
    /// texture, every slot read through the project's decal `filter` (M21 21.123). Interchange
    /// lowers it in the Decal domain.
    pub(crate) fn decal(&mut self, d: &DecalTextures, filter: IxTextureFilter) {
        if self.materials.contains_key(d.id.as_str()) {
            return;
        }
        let mut slot = |k: usize| {
            let path = d.slots[k].clone()?;
            let slot = self.image_ref(&path, &d.id)?;
            Some(IxTextureRef { filter, ..slot })
        };
        let [albedo, normal, orm, emission] = [0, 1, 2, 3].map(&mut slot);
        let pbr = IxPbr {
            base_color: [1.0; 4],
            base_color_texture: albedo,
            metallic: 1.0,
            roughness: 1.0,
            metallic_roughness_texture: orm.clone(),
            occlusion_texture: orm,
            normal_texture: normal,
            emissive: if emission.is_some() {
                [1.0; 3]
            } else {
                [0.0; 3]
            },
            emissive_texture: emission,
            ..IxPbr::default()
        };
        let name = d
            .slots
            .iter()
            .flatten()
            .next()
            .map_or("decal".to_owned(), |p| {
                let file = p
                    .relative()
                    .rsplit('/')
                    .next()
                    .unwrap_or("decal")
                    .to_owned();
                format!("decal-{}", file.split('.').next().unwrap_or("decal"))
            });
        let material = IxMaterial {
            id: d.id.clone(),
            name,
            model: Some(pbr),
            fallback: None,
            source_shader: "Decal".to_owned(),
            parent: None,
            from_model: None,
            slang: None,
            instance_parameters: Vec::new(),
        };
        self.materials.insert(d.id.to_string(), material);
    }

    /// The engine's textured sprite material for a particle texture drawn without a material
    /// (M21 21.47): white, unlit, blended, the image as its colour and coverage; the particles'
    /// own blend and shading override it. Niagara's default sprite material with its texture.
    pub(crate) fn sprite_texture(&mut self, t: &SpriteTexture) {
        if self.materials.contains_key(t.id.as_str()) {
            return;
        }
        let pbr = IxPbr {
            base_color: [1.0; 4],
            base_color_texture: self.image_ref(&t.path, &t.id),
            alpha_mode: IxAlphaMode::Blend,
            unlit: true,
            ..IxPbr::default()
        };
        let file = t.path.relative().rsplit('/').next().unwrap_or("sprite");
        let material = IxMaterial {
            id: t.id.clone(),
            name: format!("sprite-{}", file.split('.').next().unwrap_or("sprite")),
            model: Some(pbr),
            fallback: None,
            source_shader: "ParticleSprite".to_owned(),
            parent: None,
            from_model: None,
            slang: None,
            instance_parameters: Vec::new(),
        };
        self.materials.insert(t.id.to_string(), material);
    }

    /// The image file `path` as a texture slot of material `owner`; `None` (reported Dropped)
    /// when it isn't an image.
    fn image_ref(&mut self, path: &ResPath, owner: &IxId) -> Option<IxTextureRef> {
        let r = Resolved::External {
            path: path.clone(),
            type_name: "Texture2D",
        };
        match self.texture(&r) {
            Ok(texture) => Some(IxTextureRef {
                texture,
                uv_set: 0,
                transform: IxUvTransform::default(),
                channels: ChannelMap::IDENTITY,
                filter: IxTextureFilter::Default,
            }),
            Err(why) => {
                let at = SourceRef {
                    file: path.to_string(),
                    object: owner.to_string(),
                    property_path: String::new(),
                };
                let e = entry(
                    Severity::Dropped,
                    ReportCategory::Material,
                    at,
                    "texture",
                    why,
                );
                self.entries.push(e);
                None
            }
        }
    }

    /// The translation of `source`, translated (and its notes reported) the first time.
    fn translation(
        &mut self,
        source: &ShaderSource,
        ctx: &MapContext<'_>,
        nearest: &Nearest,
    ) -> Translation {
        if let Some(t) = self.shaders.get(&source.id) {
            return t.clone();
        }
        let t = shader_material::translate_shader(source, ctx, nearest);
        self.entries.extend(shader_material::report(source, &t));
        self.shaders.insert(source.id.clone(), t.clone());
        t
    }

    /// The texture `r` names, as an image asset and texture; `None` (reported) otherwise.
    pub(crate) fn texture(&mut self, r: &Resolved<'_>) -> Result<IxId, String> {
        let path = match r {
            Resolved::External { path, .. } => path,
            Resolved::Internal { resource, .. } => {
                return Err(format!(
                    "{} (an embedded texture) is not an image file",
                    resource.type_name
                ));
            }
        };
        let ext = path
            .relative()
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase());
        if !ext.is_some_and(|e| IMAGES.contains(&e.as_str())) {
            return Err(format!("{path} is not an image file"));
        }
        let asset = file_id(path);
        let id = IxId::new(format!("{asset}#texture"));
        if !self.textures.contains_key(id.as_str()) {
            self.assets.push(file_asset(path, IxAssetKind::Image));
            self.textures.insert(
                id.to_string(),
                IxTexture {
                    id: id.clone(),
                    asset,
                },
            );
        }
        Ok(id)
    }
}

impl Materials {
    /// The texture of baked texture `t` (the first bake of a resource is kept).
    pub(crate) fn baked(&mut self, t: IxBakedTexture) -> IxId {
        let id = IxId::new(format!("{}#texture", t.id));
        self.textures
            .entry(id.to_string())
            .or_insert_with(|| IxTexture {
                id: id.clone(),
                asset: t.id.clone(),
            });
        self.baked.entry(t.id.to_string()).or_insert(t);
        id
    }
}

/// The `instance uniform`s of the shader material `id` names (none for other materials;
/// M21 21.10).
pub(crate) fn material_instance_uniforms(id: &str, ctx: &MapContext<'_>) -> Vec<InstanceUniform> {
    let Some(view) = view_of(id, ctx).filter(|v| v.type_name == "ShaderMaterial") else {
        return Vec::new();
    };
    view.resource("shader", ctx)
        .and_then(|r| ShaderSource::of(&r, ctx))
        .map(|s| instance_uniforms(&s.code))
        .unwrap_or_default()
}

/// The stand-in constants of the uniforms' guess.
fn nearest_of(pbr: &IxPbr) -> Nearest {
    Nearest {
        base_color: pbr.base_color,
        metallic: pbr.metallic,
        roughness: pbr.roughness,
        emissive: pbr.emissive,
    }
}

/// A `FogMaterial` (M21 21.17): its albedo and emission on the slab (interchange lowers it in
/// the Fog domain); its density and edge fade go to the volume (`fog_volume` mapper).
fn fog_material(view: &ResourceView<'_>) -> IxMaterial {
    let color = |key: &str, default: [f64; 4]| -> [f64; 4] {
        match view.get(key) {
            Some(crate::text::GodotVariant::Color(c)) if c.iter().all(|x| x.is_finite()) => *c,
            _ => default,
        }
    };
    let lin = |c: [f64; 4]| [0, 1, 2].map(|i| super::value::srgb_to_linear(c[i]) as f32);
    let [r, g, b] = lin(color("albedo", [1.0; 4]));
    let pbr = IxPbr {
        base_color: [r, g, b, 1.0],
        emissive: lin(color("emission", [0.0, 0.0, 0.0, 1.0])),
        ..IxPbr::default()
    };
    IxMaterial {
        id: view.id(),
        name: name(view),
        model: Some(pbr),
        fallback: None,
        source_shader: "FogMaterial".to_owned(),
        parent: None,
        from_model: None,
        slang: None,
        instance_parameters: Vec::new(),
    }
}

/// A material a model file carries (M21 21.73): drawn as the model's `material/<name>` sub-asset,
/// as Godot draws a model surface's imported material (Unreal: the mesh's own material slot).
fn model_material(view: &ResourceView<'_>) -> IxMaterial {
    let sub = view.sub_id.unwrap_or_default();
    IxMaterial {
        id: view.id(),
        name: name(view),
        model: None,
        fallback: None,
        source_shader: MODEL_MATERIAL.to_owned(),
        parent: None,
        from_model: Some(IxMeshRef {
            asset: file_id(view.file),
            sub_path: sub.to_owned(),
        }),
        slang: None,
        instance_parameters: Vec::new(),
    }
}

/// How a `BaseMaterial3D` texture slot is read: colour (albedo, emission), normal or data.
fn slot_usage(key: &str) -> IxTextureUsage {
    match key {
        "albedo_texture" | "emission_texture" => IxTextureUsage::Color,
        "normal_texture" => IxTextureUsage::Normal,
        _ => IxTextureUsage::Data,
    }
}

/// The material `id` names: a resource file's main resource or a scene's sub-resource.
fn view_of<'a>(id: &str, ctx: &MapContext<'a>) -> Option<ResourceView<'a>> {
    let rest = id.strip_prefix("godot:")?;
    let (file, sub) = match rest.split_once("::") {
        Some((f, s)) => (f, Some(s)),
        None => (rest, None),
    };
    let path = ResPath::new(file).ok()?;
    match sub {
        None => ctx.load(&Resolved::External {
            path,
            type_name: "Material",
        }),
        Some(sub) => {
            let (file, doc) = ctx
                .library
                .scenes
                .get_key_value(&path)
                .or_else(|| ctx.resources.get_key_value(&path))?;
            ctx.load(&Resolved::Internal {
                file,
                resource: doc.sub_resource(sub)?,
            })
        }
    }
}

/// The id of the material a script's shader-code constant `name` makes (M21 21.55).
pub(crate) fn script_shader_id(script: &ResPath, name: &str) -> IxId {
    IxId::new(format!("{}#{name}", file_id(script)))
}

fn name(view: &ResourceView<'_>) -> String {
    match (view.get("resource_name"), view.sub_id) {
        (Some(GodotVariant::String(n)), _) if !n.is_empty() => n.clone(),
        (_, Some(sub)) => sub.to_owned(),
        (_, None) => {
            let file = view.file.relative();
            let stem = file.rsplit('/').next().unwrap_or(file);
            stem.split('.').next().unwrap_or(stem).to_owned()
        }
    }
}

fn list(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}

/// Godot's texture channel enum: R, G, B, A, grayscale (read as R).
fn channel(value: Option<&GodotVariant>) -> ChannelSource {
    match value {
        Some(GodotVariant::Int(1)) => ChannelSource::G,
        Some(GodotVariant::Int(2)) => ChannelSource::B,
        Some(GodotVariant::Int(3)) => ChannelSource::A,
        _ => ChannelSource::R,
    }
}

/// Reads one material's properties, remembering which it used.
struct Reader<'m, 'v, 'a> {
    out: &'m mut Materials,
    view: &'v ResourceView<'a>,
    ctx: &'v MapContext<'a>,
    read: BTreeSet<&'static str>,
}

impl<'m, 'v, 'a> Reader<'m, 'v, 'a> {
    fn new(out: &'m mut Materials, view: &'v ResourceView<'a>, ctx: &'v MapContext<'a>) -> Self {
        let read = BTreeSet::from(["resource_name", "resource_local_to_scene"]);
        Self {
            out,
            view,
            ctx,
            read,
        }
    }

    fn get(&mut self, key: &'static str) -> Option<&'a GodotVariant> {
        self.read.insert(key);
        self.view.get(key)
    }

    fn num(&mut self, key: &'static str, default: f64) -> f64 {
        self.get(key).and_then(number).unwrap_or(default)
    }

    fn flag(&mut self, key: &'static str) -> bool {
        matches!(self.get(key), Some(GodotVariant::Bool(true)))
    }

    fn int(&mut self, key: &'static str) -> i64 {
        self.int_or(key, 0)
    }

    fn int_or(&mut self, key: &'static str, default: i64) -> i64 {
        match self.get(key) {
            Some(GodotVariant::Int(i)) => *i,
            _ => default,
        }
    }

    fn color(&mut self, key: &'static str, default: [f64; 4]) -> [f64; 4] {
        match self.get(key) {
            Some(GodotVariant::Color(c)) => *c,
            _ => default,
        }
    }

    fn vec2(&mut self, key: &'static str, default: f64) -> [f32; 2] {
        match self.get(key) {
            Some(GodotVariant::Vector3(v)) => [v[0] as f32, v[1] as f32],
            _ => [default as f32; 2],
        }
    }

    fn report(&mut self, severity: Severity, property: &str, feature: &str, message: String) {
        let at = SourceRef {
            file: file_id(self.view.file).to_string(),
            object: self.view.id().to_string(),
            property_path: property.to_owned(),
        };
        self.out.entries.push(entry(
            severity,
            ReportCategory::Material,
            at,
            feature,
            message,
        ));
    }

    /// The texture `key` names, with UV set and transform.
    fn texture(
        &mut self,
        key: &'static str,
        uv2: bool,
        transforms: &[IxUvTransform; 2],
    ) -> Option<IxTextureRef> {
        self.read.insert(key);
        let r = self.view.resource(key, self.ctx);
        let r = match r {
            Some(r) => r,
            None if matches!(self.view.get(key), None | Some(GodotVariant::Nil)) => return None,
            None => {
                self.report(
                    Severity::Dropped,
                    key,
                    "texture",
                    format!("{key} names no texture"),
                );
                return None;
            }
        };
        let baked = gradient_texture::bake_resolved(&r, self.ctx, slot_usage(key));
        let texture = match baked {
            Some(t) => Ok(self.out.baked(t)),
            None => self.out.texture(&r),
        };
        match texture {
            Ok(texture) => Some(IxTextureRef {
                texture,
                uv_set: u32::from(uv2),
                transform: transforms[usize::from(uv2)],
                channels: ChannelMap::IDENTITY,
                filter: IxTextureFilter::Default,
            }),
            Err(why) => {
                self.report(Severity::Dropped, key, "texture", why);
                None
            }
        }
    }

    fn uv(&mut self, scale: &'static str, offset: &'static str) -> IxUvTransform {
        IxUvTransform {
            offset: self.vec2(offset, 0.0),
            rotation: 0.0,
            scale: self.vec2(scale, 1.0),
        }
    }

    fn pbr(&mut self) -> IxPbr {
        let mut uvs = [
            self.uv("uv1_scale", "uv1_offset"),
            self.uv("uv2_scale", "uv2_offset"),
        ];
        if self.flag("uv1_triplanar") {
            // Godot projects `position * uv1_scale + uv1_offset`: the scale is the projection's.
            uvs[0].scale = [1.0; 2];
        }
        if self.flag("uv2_triplanar") {
            self.report(
                Severity::Approximated,
                "uv2_triplanar",
                "uv2_triplanar",
                "slabs project one way (UV1's); UV2 textures read the mesh's second UV set"
                    .to_owned(),
            );
        }
        let albedo = self.color("albedo_color", [1.0; 4]);
        let mut pbr = IxPbr {
            base_color: linear(albedo),
            base_color_texture: self.texture("albedo_texture", false, &uvs),
            metallic: self.num("metallic", 0.0) as f32,
            specular: self.num("metallic_specular", 0.5).clamp(0.0, 1.0) as f32,
            roughness: self.num("roughness", 1.0) as f32,
            // Godot's default `diffuse_mode` (M21 21.110); `diffuse_lambert` overrides it.
            diffuse: IxDiffuse::Burley,
            ..IxPbr::default()
        };
        if self.view.type_name == "ORMMaterial3D" {
            let orm = self.texture("orm_texture", false, &uvs);
            pbr.metallic_roughness_texture = orm.clone();
            pbr.occlusion_texture = orm;
        } else {
            pbr.metallic_roughness_texture = self.metal_rough(&uvs);
            if self.flag("ao_enabled") {
                let uv2 = self.flag("ao_on_uv2");
                pbr.occlusion_texture = self.texture("ao_texture", uv2, &uvs).map(|mut t| {
                    t.channels.swizzle[0] = channel(self.get("ao_texture_channel"));
                    t
                });
            }
        }
        self.read.insert("ao_light_affect");
        if self.flag("normal_enabled") {
            pbr.normal_texture = self.texture("normal_texture", false, &uvs);
            pbr.normal_scale = self.num("normal_scale", 1.0) as f32;
        }
        self.read.extend(["normal_texture", "normal_scale"]);
        self.emission(&mut pbr, &uvs);
        self.surface(&mut pbr, &uvs);
        self.triplanar(&mut pbr);
        self.texture_filter(&mut pbr);
        pbr
    }

    /// `texture_filter` (M21 21.81) on every texture slot: nearest (0, 2, 4) and linear without
    /// mipmaps (1) as the engine's nearest and linear filters; nearest without mipmaps reads the
    /// nearest mip and anisotropy isn't kept (Info).
    fn texture_filter(&mut self, pbr: &mut IxPbr) {
        let f = self.int_or("texture_filter", FILTER_LINEAR_MIPMAPS);
        let filter = texture_filter(f);
        if let Some(why) = texture_filter_note(f) {
            self.report(Severity::Info, "texture_filter", "texture_filter", why);
        }
        let slots = [
            &mut pbr.base_color_texture,
            &mut pbr.metallic_roughness_texture,
            &mut pbr.normal_texture,
            &mut pbr.occlusion_texture,
            &mut pbr.emissive_texture,
        ];
        let sheen = pbr.sheen.as_mut().map(|s| &mut s.texture);
        let rim = pbr.rim.as_mut().map(|r| &mut r.texture);
        for slot in slots.into_iter().chain(sheen).chain(rim).flatten() {
            slot.filter = filter;
        }
    }

    /// Separate metallic and roughness textures as one metallic (B) roughness (G) texture.
    fn metal_rough(&mut self, uvs: &[IxUvTransform; 2]) -> Option<IxTextureRef> {
        let metal = self.texture("metallic_texture", false, uvs);
        let rough = self.texture("roughness_texture", false, uvs);
        let metal_ch = channel(self.get("metallic_texture_channel"));
        let rough_ch = channel(self.get("roughness_texture_channel"));
        let swizzle = |mut t: IxTextureRef, rough: ChannelSource, metal: ChannelSource| {
            t.channels.swizzle[1] = rough;
            t.channels.swizzle[2] = metal;
            t
        };
        match (metal, rough) {
            (None, None) => None,
            (Some(m), None) => Some(swizzle(m, ChannelSource::One, metal_ch)),
            (None, Some(r)) => Some(swizzle(r, rough_ch, ChannelSource::One)),
            (Some(m), Some(r)) if m.texture == r.texture => Some(swizzle(m, rough_ch, metal_ch)),
            (Some(_), Some(r)) => {
                self.report(
                    Severity::Approximated,
                    "metallic_texture",
                    "metallic_texture",
                    "metallic and roughness are in different images; the roughness image is \
                     kept and metallic uses its value alone (pack them into one image, as an \
                     ORM texture does)"
                        .to_owned(),
                );
                Some(swizzle(r, rough_ch, ChannelSource::One))
            }
        }
    }

    fn emission(&mut self, pbr: &mut IxPbr, uvs: &[IxUvTransform; 2]) {
        if !self.flag("emission_enabled") {
            self.read
                .extend(["emission", "emission_energy_multiplier", "emission_texture"]);
            return;
        }
        let c = linear(self.color("emission", [0.0, 0.0, 0.0, 1.0]));
        pbr.emissive = [c[0], c[1], c[2]];
        pbr.emissive_strength = self.num("emission_energy_multiplier", 1.0) as f32;
        let uv2 = self.flag("emission_on_uv2");
        pbr.emissive_texture = self.texture("emission_texture", uv2, uvs);
        let adds = self.int("emission_operator") == 0;
        if pbr.emissive_texture.is_some() && adds && pbr.emissive == [0.0; 3] {
            // Godot adds the texture to the colour: black + texture is the texture (M21 21.73).
            pbr.emissive = [1.0; 3];
        } else if pbr.emissive_texture.is_some() && adds {
            self.report(
                Severity::Approximated,
                "emission_operator",
                "emission_operator",
                "Godot adds the emission texture to the colour; the slab multiplies them"
                    .to_owned(),
            );
        }
    }

    /// Transparency, culling and shading.
    fn surface(&mut self, pbr: &mut IxPbr, uvs: &[IxUvTransform; 2]) {
        let cutoff = self.num("alpha_scissor_threshold", 0.5) as f32;
        pbr.alpha_mode = match self.int("transparency") {
            0 => IxAlphaMode::Opaque,
            1 => IxAlphaMode::Blend,
            2 => IxAlphaMode::Mask { cutoff },
            3 => {
                self.report(
                    Severity::Approximated,
                    "transparency",
                    "transparency",
                    "alpha hash is alpha-tested at 0.5".to_owned(),
                );
                IxAlphaMode::Mask { cutoff: 0.5 }
            }
            // Depth pre-pass transparency (M21 21.50).
            _ => {
                pbr.depth_write = DepthWrite::Prepass;
                IxAlphaMode::Blend
            }
        };
        self.read.insert("alpha_hash_scale");
        self.render_state(pbr);
        let shading = self.get("shading_mode").map_or(1, |v| match v {
            GodotVariant::Int(i) => *i,
            _ => 1,
        });
        pbr.unlit = shading == 0;
        if shading == 2 {
            self.report(
                Severity::Approximated,
                "shading_mode",
                "shading_mode",
                "per-vertex shading is shaded per pixel".to_owned(),
            );
        }
        if self.flag("clearcoat_enabled") {
            pbr.clearcoat = Some(IxClearcoat {
                factor: self.num("clearcoat", 1.0) as f32,
                roughness: self.num("clearcoat_roughness", 0.5) as f32,
            });
        }
        self.read.extend(["clearcoat", "clearcoat_roughness"]);
        if self.flag("rim_enabled") {
            pbr.rim = Some(self.rim(pbr, uvs));
        }
        self.read.extend(["rim", "rim_tint"]);
        if self.flag("proximity_fade_enabled") {
            self.report(
                Severity::Approximated,
                "proximity_fade_enabled",
                PROXIMITY_FADE,
                "particles drawing it fade near surfaces (Sparx's soft fade, M21 21.73); a mesh \
                 draws it without the fade"
                    .to_owned(),
            );
        }
        self.read.insert("proximity_fade_distance");
        self.billboard();
    }

    /// `billboard_mode` and `billboard_keep_scale` (M21 21.111): `BILLBOARD_PARTICLES` (3) is the
    /// particles' own facing, which Sparx's sprites draw (camera-facing, turned by each particle's
    /// angle, at its scale); a billboarded mesh (1, 2) is not kept.
    fn billboard(&mut self) {
        let mode = self.int("billboard_mode");
        let keep = self.flag("billboard_keep_scale");
        let (severity, message) = match mode {
            0 => return,
            3 => (
                Severity::Info,
                format!(
                    "particle billboarding: particles drawing it are camera-facing sprites, turned \
                     by each particle's angle{}",
                    if keep { ", at its scale" } else { "" }
                ),
            ),
            m => (
                Severity::Dropped,
                format!(
                    "billboard_mode {m} (a camera-facing mesh) is not kept; the mesh draws unturned"
                ),
            ),
        };
        self.report(severity, "billboard_mode", "billboard_mode", message);
    }

    /// Blend mode, culling, depth, fog, shadow receiving, diffuse and ambient (`blend_mode`,
    /// `cull_mode`, `depth_draw_mode`, `no_depth_test`, `disable_fog`, `disable_receive_shadows`,
    /// `diffuse_mode`, `disable_ambient_light`), mapped as their shader render modes are.
    fn render_state(&mut self, pbr: &mut IxPbr) {
        let modes = [
            (
                "blend_mode",
                render_mode::blend_mode(self.int("blend_mode")),
            ),
            ("cull_mode", render_mode::cull_mode(self.int("cull_mode"))),
            (
                "depth_draw_mode",
                render_mode::depth_draw_mode(self.int("depth_draw_mode")),
            ),
            (
                "no_depth_test",
                self.flag("no_depth_test").then_some("depth_test_disabled"),
            ),
            (
                "disable_fog",
                self.flag("disable_fog").then_some("fog_disabled"),
            ),
            (
                "disable_receive_shadows",
                self.flag("disable_receive_shadows")
                    .then_some("shadows_disabled"),
            ),
            (
                "specular_mode",
                render_mode::specular_mode(self.int("specular_mode")),
            ),
            (
                "diffuse_mode",
                render_mode::diffuse_mode(self.int("diffuse_mode")),
            ),
            (
                "disable_ambient_light",
                self.flag("disable_ambient_light")
                    .then_some("ambient_light_disabled"),
            ),
        ];
        for (property, mode) in modes {
            if let Some(mode) = mode {
                self.render_mode(property, mode, pbr);
            }
        }
    }

    /// Applies one render mode, reporting a blend the engine lacks, or a mode it doesn't keep,
    /// against `property`.
    fn render_mode(&mut self, property: &str, mode: &str, pbr: &mut IxPbr) {
        match render_mode::apply(mode, pbr) {
            render_mode::Applied::Unsupported => self.report(
                Severity::Approximated,
                property,
                "blend_mode",
                format!(
                    "{mode} has no engine blend mode; the surface blends as its transparency says"
                ),
            ),
            render_mode::Applied::Other if !render_mode::is_translated(mode) => {
                let (severity, message) = render_mode::unkept(mode);
                self.report(severity, property, "render_mode", message);
            }
            _ => {}
        }
    }

    /// A shader's render modes that set the surface's blend, cull, depth and shading.
    fn shader_render_modes(&mut self, modes: &[String], pbr: &mut IxPbr) {
        for mode in modes {
            self.render_mode("shader", mode, pbr);
        }
    }

    fn triplanar(&mut self, pbr: &mut IxPbr) {
        if self.flag("uv1_triplanar") {
            let scale = match self.view.get("uv1_scale") {
                Some(GodotVariant::Vector3(v)) => v.map(|x| x as f32),
                _ => [1.0; 3],
            };
            pbr.triplanar = Some(IxTriplanar {
                world_space: self.flag("uv1_world_triplanar"),
                scale,
                sharpness: self.num("uv1_triplanar_sharpness", 1.0) as f32,
            });
        }
        self.read
            .extend(["uv1_world_triplanar", "uv1_triplanar_sharpness"]);
    }

    /// Nearest PBR inputs from shader uniform names, and which names were used.
    fn nearest(&mut self) -> (IxPbr, Vec<String>, Vec<String>) {
        let mut pbr = IxPbr {
            metallic: 0.0,
            ..IxPbr::default()
        };
        let (mut guessed, mut unguessed) = (Vec::new(), Vec::new());
        let identity = [IxUvTransform::IDENTITY; 2];
        self.read.extend(["shader", "render_priority"]);
        let properties = self.view.properties;
        for p in properties {
            let Some(uniform) = p.key.strip_prefix("shader_parameter/") else {
                continue;
            };
            let lower = uniform.to_ascii_lowercase();
            let colourish = COLOURISH.iter().any(|w| lower.contains(w));
            let used = match &p.value {
                GodotVariant::Color(c) if lower.contains("emissi") => {
                    let l = linear(*c);
                    pbr.emissive = [l[0], l[1], l[2]];
                    true
                }
                GodotVariant::Color(c) if colourish => {
                    pbr.base_color = linear(*c);
                    true
                }
                GodotVariant::Resource(r)
                    if colourish || lower == "texture" || lower.contains("normal") =>
                {
                    let resolved = super::view::resolve(self.view.doc, self.view.file, r, self.ctx);
                    let texture = resolved.and_then(|r| self.out.texture(&r).ok());
                    let slot = if lower.contains("normal") {
                        &mut pbr.normal_texture
                    } else {
                        &mut pbr.base_color_texture
                    };
                    *slot = texture.map(|texture| IxTextureRef {
                        texture,
                        uv_set: 0,
                        transform: identity[0],
                        channels: ChannelMap::IDENTITY,
                        filter: IxTextureFilter::Default,
                    });
                    slot.is_some()
                }
                v if lower.contains("metal") => {
                    number(v).map(|n| pbr.metallic = n as f32).is_some()
                }
                v if lower.contains("rough") => {
                    number(v).map(|n| pbr.roughness = n as f32).is_some()
                }
                _ => false,
            };
            match used {
                true => guessed.push(uniform.to_owned()),
                false => unguessed.push(uniform.to_owned()),
            }
        }
        (pbr, guessed, unguessed)
    }

    /// Rim lighting (M21 21.78, 21.85, 21.103, 21.119) as a per-light rim term: `rim` × white
    /// tinted toward the albedo by `rim_tint` × [`rim_curve`] on the lit side, Godot 4.6's
    /// measured rim (not scaled by N·L; wider and brighter when rougher). `rim_texture`'s red
    /// channel masks its amount (M21 21.81); its green (the tint) isn't kept, reported. The
    /// surface keeps its own diffuse (M21 21.100).
    fn rim(&mut self, pbr: &IxPbr, uvs: &[IxUvTransform; 2]) -> IxRim {
        let rim = self.num("rim", 1.0).clamp(0.0, 1.0) as f32;
        let tint = self.num("rim_tint", 0.5).clamp(0.0, 1.0) as f32;
        let texture = self.texture("rim_texture", false, uvs);
        let (severity, masked) = match texture.is_some() {
            true => (
                Severity::Approximated,
                "; rim_texture's red channel masks it, its green (the tint) is not kept",
            ),
            false => (Severity::Info, ""),
        };
        self.report(
            severity,
            "rim",
            "rim",
            format!(
                "rim lighting is a rim term per light over the surface's own diffuse, of the same \
                 strength and tint (0 the light's colour, 1 the albedo), lit by lights only, its \
                 curve Godot 4.6's measured rim (within 3.5% of its peak at roughness 0.05 to \
                 1){masked}"
            ),
        );
        let (strength, power) = rim_curve(pbr.roughness);
        IxRim {
            strength: rim * strength,
            tint,
            power,
            texture,
        }
    }

    /// Reports every property the material has that was not read.
    fn unread(&mut self) {
        let unread: Vec<String> = self
            .view
            .properties
            .iter()
            .filter(|p| !self.read.contains(p.key.as_str()))
            .map(|p| p.key.clone())
            .collect();
        for key in unread {
            self.report(
                Severity::Dropped,
                &key,
                "material_property",
                format!("{key} has no Substrate slab equivalent yet; it is not kept"),
            );
        }
    }
}

/// Godot's rim curve at `roughness` as the rim term's (strength, power), π × (1 − N·V)^p with
/// p = 16 × (1 − roughness) (M21 21.119; 21.103's fit was to a skewed measurement): Godot 4.6.3's
/// rim (1, tint 0.5) on a white sphere seen as a parallel view, lit head-on and 45° aside, at
/// roughness 0.05 to 1, relative to a Lambert diffuse of N·L. At roughness 1 it is a flat π.
fn rim_curve(roughness: f32) -> (f32, f32) {
    (
        std::f32::consts::PI,
        16.0 * (1.0 - roughness.clamp(0.0, 1.0)),
    )
}
