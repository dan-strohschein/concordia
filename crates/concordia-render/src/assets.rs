//! Where the renderer gets CPU asset data: the project's `AssetDb`, or in-memory assets.

use crate::representation::cheap_kind;
use std::collections::BTreeMap;

use concordia_assets::{AssetRef, Builtin, BuiltinAsset, LutData, Material, MeshData, TextureData};
use concordia_core::id::AssetId;
use concordia_sparx::Effect;
use concordia_sparx::format::RendererDesc;
use concordia_sparx::module_import::ProjectModule;

pub use concordia_assets::AssetSource;

/// Assets held in memory (tests, procedural content), plus the built-ins.
#[derive(Debug, Clone, Default)]
pub struct MemoryAssets {
    meshes: BTreeMap<AssetRef, MeshData>,
    materials: BTreeMap<AssetRef, Material>,
    textures: BTreeMap<AssetRef, TextureData>,
    /// Sparx effects (`.vfx.ron`, M11 11.8).
    effects: BTreeMap<AssetRef, Effect>,
    /// Sparx project modules the effects use.
    vfx_modules: BTreeMap<AssetRef, ProjectModule>,
    /// 3D colour LUTs cameras grade with (M16 16.3b).
    luts: BTreeMap<AssetRef, LutData>,
}

/// The asset id under which in-memory assets live (sub-paths `<kind>/<name>`).
const MEMORY_ASSET: &str = "0193a1c2-7e40-7000-8000-00006d656d6f";

fn memory_ref(kind: &str, name: &str) -> AssetRef {
    let id: AssetId = MEMORY_ASSET
        .parse()
        .unwrap_or_else(|_| unreachable!("constant is a valid v7 id"));
    AssetRef::Asset {
        id,
        sub: Some(format!("{kind}/{name}")),
    }
}

impl MemoryAssets {
    /// Stores a mesh and returns its reference.
    pub fn insert_mesh(&mut self, name: &str, mesh: MeshData) -> AssetRef {
        let r = memory_ref("mesh", name);
        self.meshes.insert(r.clone(), mesh);
        r
    }

    /// Stores a material and returns its reference.
    pub fn insert_material(&mut self, name: &str, material: Material) -> AssetRef {
        let r = memory_ref("material", name);
        self.materials.insert(r.clone(), material);
        r
    }

    /// The reference [`MemoryAssets::insert_material`] and friends give a `kind` named `name`.
    pub fn reference(kind: &str, name: &str) -> AssetRef {
        memory_ref(kind, name)
    }

    /// Stores a texture and returns its reference.
    pub fn insert_texture(&mut self, name: &str, texture: TextureData) -> AssetRef {
        let r = memory_ref("texture", name);
        self.textures.insert(r.clone(), texture);
        r
    }

    /// Stores a Sparx effect and returns its reference.
    pub fn insert_effect(&mut self, name: &str, effect: Effect) -> AssetRef {
        let r = memory_ref("vfx", name);
        self.effects.insert(r.clone(), effect);
        r
    }

    /// Stores a Sparx project module and returns its reference (`asset:<id>#vfxmod/<name>`).
    pub fn insert_vfx_module(&mut self, name: &str, module: ProjectModule) -> AssetRef {
        let r = memory_ref("vfxmod", name);
        self.vfx_modules.insert(r.clone(), module);
        r
    }

    /// Stores a 3D colour LUT and returns its reference.
    pub fn insert_lut(&mut self, name: &str, lut: LutData) -> AssetRef {
        let r = memory_ref("lut", name);
        self.luts.insert(r.clone(), lut);
        r
    }

    /// Whether any asset under `reference` is stored.
    pub fn contains(&self, reference: &AssetRef) -> bool {
        self.meshes.contains_key(reference)
            || self.materials.contains_key(reference)
            || self.textures.contains_key(reference)
            || self.effects.contains_key(reference)
            || self.vfx_modules.contains_key(reference)
            || self.luts.contains_key(reference)
    }

    /// Drops every asset stored under `reference` (a released transient asset).
    pub fn remove(&mut self, reference: &AssetRef) {
        self.meshes.remove(reference);
        self.materials.remove(reference);
        self.textures.remove(reference);
        self.effects.remove(reference);
        self.vfx_modules.remove(reference);
        self.luts.remove(reference);
    }

    /// The stored mesh `reference`, for writing (a transient mesh's range update).
    pub(crate) fn mesh_mut(&mut self, reference: &AssetRef) -> Option<&mut MeshData> {
        self.meshes.get_mut(reference)
    }

    /// The stored texture `reference`, for writing (a transient texture's region update).
    pub(crate) fn texture_mut(&mut self, reference: &AssetRef) -> Option<&mut TextureData> {
        self.textures.get_mut(reference)
    }

    /// Moves every asset of `other` in (replacing same references).
    pub fn merge(&mut self, other: MemoryAssets) {
        self.meshes.extend(other.meshes);
        self.materials.extend(other.materials);
        self.textures.extend(other.textures);
        self.effects.extend(other.effects);
        self.vfx_modules.extend(other.vfx_modules);
        self.luts.extend(other.luts);
    }

    /// References of every stored asset.
    pub fn refs(&self) -> impl Iterator<Item = &AssetRef> {
        self.meshes
            .keys()
            .chain(self.materials.keys())
            .chain(self.textures.keys())
            .chain(self.effects.keys())
            .chain(self.vfx_modules.keys())
            .chain(self.luts.keys())
    }

    /// The stored effects.
    pub(crate) fn effects(&self) -> &BTreeMap<AssetRef, Effect> {
        &self.effects
    }

    /// The stored project modules.
    pub(crate) fn vfx_modules(&self) -> &BTreeMap<AssetRef, ProjectModule> {
        &self.vfx_modules
    }

    pub(crate) fn meshes(&self) -> impl Iterator<Item = (&AssetRef, &MeshData)> {
        self.meshes.iter()
    }

    pub(crate) fn materials(&self) -> impl Iterator<Item = (&AssetRef, &Material)> {
        self.materials.iter()
    }

    pub(crate) fn textures(&self) -> impl Iterator<Item = (&AssetRef, &TextureData)> {
        self.textures.iter()
    }

    pub(crate) fn luts(&self) -> impl Iterator<Item = (&AssetRef, &LutData)> {
        self.luts.iter()
    }

    /// Every stored asset with its kind.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = (&AssetRef, AssetKind)> {
        let kind = |k| move |r| (r, k);
        self.meshes
            .keys()
            .map(kind(AssetKind::Mesh))
            .chain(self.materials.keys().map(kind(AssetKind::Material)))
            .chain(self.textures.keys().map(kind(AssetKind::Texture)))
            .chain(self.effects.keys().map(kind(AssetKind::Effect)))
            .chain(self.vfx_modules.keys().map(kind(AssetKind::VfxModule)))
            .chain(self.luts.keys().map(kind(AssetKind::Lut)))
    }
}

/// What an asset reference names, for reloading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AssetKind {
    Mesh,
    Material,
    Texture,
    /// A Sparx effect (re-sent when it is re-imported, e.g. by `vfx` hot reload).
    Effect,
    /// A Sparx project module (re-sent when its descriptor or `.slang` is re-imported; M11
    /// 11.11b).
    VfxModule,
    /// A 3D colour LUT (M16 16.3b).
    Lut,
}

/// The CPU asset data a frame of `world` needs that `held` does not report as already loaded:
/// meshes (each representation's cheaper one too), materials (with their textures; decals' too), what billboards name, the cameras' LUTs and
/// lens dirt masks, the environment map and the sky's and fog volumes' materials (M21 21.17).
pub fn resolve(
    world: &crate::RenderWorld,
    source: &mut dyn AssetSource,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<MemoryAssets, crate::RenderError> {
    resolve_kinds(world, &crate::kinds::Kinds::of(&world.draws), source, held)
}

/// [`resolve`], with the kinds of `world`'s draws.
pub(crate) fn resolve_kinds(
    world: &crate::RenderWorld,
    kinds: &crate::kinds::Kinds,
    source: &mut dyn AssetSource,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<MemoryAssets, crate::RenderError> {
    let fail = |r: &AssetRef| {
        let reference = r.to_string();
        move |message: String| crate::RenderError::Asset { reference, message }
    };
    let mut out = MemoryAssets::default();
    let wanted = |out: &MemoryAssets, r: &AssetRef| !held(r) && !out.contains(r);
    let instanced = world.instanced.iter().map(|i| &*i.draw.kind);
    // What a representation draws far away is loaded with what it draws near.
    let far: Vec<_> = kinds.iter().filter_map(cheap_kind).collect();
    let far = far.iter().map(|kind| &**kind);
    for item in kinds.iter().chain(instanced).chain(far) {
        if wanted(&out, &item.mesh) {
            let data = source.mesh(&item.mesh).map_err(fail(&item.mesh))?;
            out.meshes.insert(item.mesh.clone(), data);
        }
        if wanted(&out, &item.material) {
            add_material(&mut out, source, &item.material, held)?;
        }
    }
    for (kind, r) in world.sprites.iter().flat_map(|s| s.sourced_refs()) {
        if wanted(&out, &r) {
            add_sourced(&mut out, source, kind, &r, held)?;
        }
    }
    for decal in &world.decals {
        if wanted(&out, &decal.decal.material) {
            add_material(&mut out, source, &decal.decal.material, held)?;
        }
    }
    for volume in &world.fog_volumes {
        if wanted(&out, &volume.volume.material) {
            add_material(&mut out, source, &volume.volume.material, held)?;
        }
    }
    if let Some(sky) = world.environment.as_ref().and_then(|e| e.sky_material())
        && wanted(&out, sky)
    {
        add_material(&mut out, source, sky, held)?;
    }
    for instance in &world.effects {
        add_effect(&mut out, source, &instance.effect, held)?;
    }
    for lut in world
        .cameras
        .iter()
        .filter_map(|c| c.camera.grading.applied_lut())
    {
        if wanted(&out, lut) {
            out.luts
                .insert(lut.clone(), source.lut(lut).map_err(fail(lut))?);
        }
    }
    for dirt in world
        .cameras
        .iter()
        .filter_map(|c| c.camera.lens.dirt.applied_texture())
    {
        if wanted(&out, dirt) {
            out.textures
                .insert(dirt.clone(), source.texture(dirt).map_err(fail(dirt))?);
        }
    }
    if let Some(map) = world.environment.as_ref().and_then(|e| e.lighting_map())
        && wanted(&out, map)
    {
        out.textures
            .insert(map.clone(), source.texture(map).map_err(fail(map))?);
    }
    Ok(out)
}

/// Loads `stale` assets again (they changed); materials bring textures not yet held.
pub(crate) fn reload(
    stale: &[(AssetRef, AssetKind)],
    source: &mut dyn AssetSource,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<MemoryAssets, crate::RenderError> {
    let fail = |r: &AssetRef| {
        let reference = r.to_string();
        move |message: String| crate::RenderError::Asset { reference, message }
    };
    let mut out = MemoryAssets::default();
    for (reference, kind) in stale {
        match kind {
            AssetKind::Mesh => {
                let mesh = source.mesh(reference).map_err(fail(reference))?;
                out.meshes.insert(reference.clone(), mesh);
            }
            AssetKind::Texture => {
                let texture = source.texture(reference).map_err(fail(reference))?;
                out.textures.insert(reference.clone(), texture);
            }
            AssetKind::Material => add_material(&mut out, source, reference, held)?,
            AssetKind::Effect => {
                add_effect(&mut out, source, reference, &|r| r != reference && held(r))?
            }
            AssetKind::VfxModule => {
                let bytes = source
                    .artifact(reference, concordia_assets::AssetKind::VfxModule)
                    .map_err(fail(reference))?;
                let code: ProjectModule =
                    postcard::from_bytes(&bytes).map_err(|e| fail(reference)(e.to_string()))?;
                out.vfx_modules.insert(reference.clone(), code);
            }
            AssetKind::Lut => {
                let lut = source.lut(reference).map_err(fail(reference))?;
                out.luts.insert(reference.clone(), lut);
            }
        }
    }
    Ok(out)
}

/// Adds `reference`, a mesh, material (with its textures) or texture a billboard names.
fn add_sourced(
    out: &mut MemoryAssets,
    source: &mut dyn AssetSource,
    kind: concordia_assets::AssetKind,
    reference: &AssetRef,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<(), crate::RenderError> {
    let fail = |message: String| crate::RenderError::Asset {
        reference: reference.to_string(),
        message,
    };
    match kind {
        concordia_assets::AssetKind::Material => add_material(out, source, reference, held)?,
        concordia_assets::AssetKind::Mesh => {
            out.meshes
                .insert(reference.clone(), source.mesh(reference).map_err(fail)?);
        }
        _ => {
            out.textures
                .insert(reference.clone(), source.texture(reference).map_err(fail)?);
        }
    }
    Ok(())
}

/// Adds what render-target draws read (M21 21.57) that is neither held nor in `out`: each
/// draw's material (with its textures) and its target.
pub(crate) fn add_draws(
    out: &mut MemoryAssets,
    draws: &[concordia_assets::MaterialDraw],
    source: &mut dyn AssetSource,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<(), crate::RenderError> {
    for draw in draws {
        add_drawn_material(out, source, &draw.material, held)?;
        if !held(&draw.target) && !out.contains(&draw.target) {
            add_sourced(
                out,
                source,
                concordia_assets::AssetKind::Texture,
                &draw.target,
                held,
            )?;
        }
    }
    Ok(())
}

/// Adds the `Ui` materials the UI's boxes are drawn with on the GPU (M21 21.61), like
/// [`add_draws`]' materials; one that can't be read is skipped with a warning (the box stays
/// clear) rather than failing the frame.
pub(crate) fn add_ui_materials(
    out: &mut MemoryAssets,
    ui: &concordia_api::UiDrawList,
    source: &mut dyn AssetSource,
    held: &dyn Fn(&AssetRef) -> bool,
) {
    let fills = ui
        .textures
        .iter()
        .filter_map(|t| t.material.as_ref())
        .chain(&ui.post);
    for material in fills.filter_map(|f| f.material.parse::<AssetRef>().ok()) {
        if let Err(e) = add_drawn_material(out, source, &material, held) {
            tracing::warn!(target: "concordia::render", %material, "UI material not drawn: {e}");
        }
    }
}

/// Adds `material` (with its textures) unless it's held or already in `out`.
fn add_drawn_material(
    out: &mut MemoryAssets,
    source: &mut dyn AssetSource,
    material: &AssetRef,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<(), crate::RenderError> {
    match held(material) || out.contains(material) {
        true => Ok(()),
        false => add_material(out, source, material, held),
    }
}

/// Adds a material and its textures that are neither held nor already in `out`.
fn add_material(
    out: &mut MemoryAssets,
    source: &mut dyn AssetSource,
    reference: &AssetRef,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<(), crate::RenderError> {
    let fail = |r: &AssetRef| {
        let reference = r.to_string();
        move |message: String| crate::RenderError::Asset { reference, message }
    };
    let material = source.material(reference).map_err(fail(reference))?;
    for t in &crate::material_rows::material_textures(&material) {
        if !held(t) && !out.contains(t) {
            out.textures
                .insert(t.clone(), source.texture(t).map_err(fail(t))?);
        }
    }
    out.materials.insert(reference.clone(), material);
    Ok(())
}

/// Adds effect `reference` (decoded every frame: its materials are resolved like the draws'), the
/// materials its renderers name and the project modules its stacks use, unless held or present.
fn add_effect(
    out: &mut MemoryAssets,
    source: &mut dyn AssetSource,
    reference: &AssetRef,
    held: &dyn Fn(&AssetRef) -> bool,
) -> Result<(), crate::RenderError> {
    // The render thread holds no effects (it decodes them each frame); the engine ships each once.
    if held(reference) || out.effects.contains_key(reference) {
        return Ok(());
    }
    let fail = |r: &AssetRef| {
        let reference = r.to_string();
        move |message: String| crate::RenderError::Asset { reference, message }
    };
    let bytes = source
        .artifact(reference, concordia_assets::AssetKind::VfxEffect)
        .map_err(fail(reference))?;
    let effect: Effect =
        postcard::from_bytes(&bytes).map_err(|e| fail(reference)(e.to_string()))?;
    for material in effect_materials(&effect) {
        if !out.materials.contains_key(&material) {
            add_material(out, source, &material, held)?;
        }
    }
    for mesh in effect_meshes(&effect) {
        if !held(&mesh) && !out.meshes.contains_key(&mesh) {
            let data = source.mesh(&mesh).map_err(fail(&mesh))?;
            out.meshes.insert(mesh, data);
        }
    }
    // Texture arguments (the `texture` interface) sample texture assets.
    for texture in effect_textures(&effect) {
        if !held(&texture) && !out.textures.contains_key(&texture) {
            let data = source.texture(&texture).map_err(fail(&texture))?;
            out.textures.insert(texture, data);
        }
    }
    for module in effect_modules(&effect) {
        if !held(&module) && !out.vfx_modules.contains_key(&module) {
            let bytes = source
                .artifact(&module, concordia_assets::AssetKind::VfxModule)
                .map_err(fail(&module))?;
            let code: ProjectModule =
                postcard::from_bytes(&bytes).map_err(|e| fail(&module)(e.to_string()))?;
            out.vfx_modules.insert(module, code);
        }
    }
    out.effects.insert(reference.clone(), effect);
    Ok(())
}

/// The material mesh particles draw with when their renderer names none (meshes carry none).
pub(crate) const MESH_PARTICLE_MATERIAL: &str = "builtin:material/default";

/// The meshes an effect's mesh renderers draw.
pub(crate) fn effect_meshes(effect: &Effect) -> Vec<AssetRef> {
    let mut out: Vec<AssetRef> = effect
        .emitters
        .values()
        .flat_map(|e| &e.renderers)
        .filter_map(|r| match r {
            RendererDesc::Mesh { mesh, .. } => mesh.parse().ok(),
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The materials an effect's renderers name (a name that isn't a reference is skipped; the
/// renderer reports it).
pub(crate) fn effect_materials(effect: &Effect) -> Vec<AssetRef> {
    let mut out: Vec<AssetRef> = effect
        .emitters
        .values()
        .flat_map(|e| &e.renderers)
        .map(|r| match r {
            RendererDesc::Sprite { material, .. } | RendererDesc::Ribbon { material, .. } => {
                material.as_str()
            }
            RendererDesc::Mesh { material, .. } => {
                material.as_deref().unwrap_or(MESH_PARTICLE_MATERIAL)
            }
        })
        .filter_map(|m| m.parse().ok())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The texture assets an effect's module arguments sample.
fn effect_textures(effect: &Effect) -> Vec<AssetRef> {
    let mut out: Vec<AssetRef> = effect
        .emitters
        .values()
        .flat_map(|e| e.spawn_stack.iter().chain(&e.update_stack))
        .flat_map(|m| m.args.values())
        .filter_map(|a| match a {
            concordia_sparx::format::ParamValue::Texture(t) => t.parse().ok(),
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The project modules (`asset:` references) an effect's stacks use.
pub(crate) fn effect_modules(effect: &Effect) -> Vec<AssetRef> {
    let mut out: Vec<AssetRef> = effect
        .emitters
        .values()
        .flat_map(|e| e.spawn_stack.iter().chain(&e.update_stack))
        .filter(|m| m.module.starts_with("asset:"))
        .filter_map(|m| m.module.parse().ok())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn missing(reference: &AssetRef) -> String {
    format!("{reference} is not loaded")
}

impl AssetSource for MemoryAssets {
    fn artifact(
        &mut self,
        reference: &AssetRef,
        kind: concordia_assets::AssetKind,
    ) -> Result<Vec<u8>, String> {
        let encoded = match kind {
            concordia_assets::AssetKind::VfxEffect => {
                self.effects.get(reference).map(postcard::to_allocvec)
            }
            concordia_assets::AssetKind::VfxModule => {
                self.vfx_modules.get(reference).map(postcard::to_allocvec)
            }
            other => {
                return Err(format!(
                    "{reference}: memory assets hold no {other:?} artifacts"
                ));
            }
        };
        encoded
            .ok_or_else(|| missing(reference))?
            .map_err(|e| format!("{reference}: {e}"))
    }

    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Mesh(m)) => Ok(m),
            _ => self
                .meshes
                .get(reference)
                .cloned()
                .ok_or_else(|| missing(reference)),
        }
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Material(m)) => Ok(m),
            _ => self
                .materials
                .get(reference)
                .cloned()
                .ok_or_else(|| missing(reference)),
        }
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Texture(t)) => Ok(t),
            _ => self
                .textures
                .get(reference)
                .cloned()
                .ok_or_else(|| missing(reference)),
        }
    }

    fn lut(&mut self, reference: &AssetRef) -> Result<LutData, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Lut(l)) => Ok(l),
            _ => self
                .luts
                .get(reference)
                .cloned()
                .ok_or_else(|| missing(reference)),
        }
    }
}

/// Two sources as one: `top`'s own assets first, then `rest` (a preview's draft material over
/// the project's assets).
pub(crate) struct Layered<'a> {
    /// Looked in first, for the assets it holds.
    pub(crate) top: &'a mut MemoryAssets,
    /// Everything else, built-ins included.
    pub(crate) rest: &'a mut dyn AssetSource,
}

impl Layered<'_> {
    fn source(&mut self, reference: &AssetRef) -> &mut dyn AssetSource {
        if self.top.contains(reference) {
            self.top
        } else {
            self.rest
        }
    }
}

impl AssetSource for Layered<'_> {
    fn artifact(
        &mut self,
        reference: &AssetRef,
        kind: concordia_assets::AssetKind,
    ) -> Result<Vec<u8>, String> {
        self.source(reference).artifact(reference, kind)
    }

    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        self.source(reference).mesh(reference)
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        self.source(reference).material(reference)
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        self.source(reference).texture(reference)
    }

    fn lut(&mut self, reference: &AssetRef) -> Result<LutData, String> {
        self.source(reference).lut(reference)
    }
}

#[cfg(test)]
mod effect_tests {
    use super::*;

    /// A re-imported effect is loaded again though the render thread holds it (hot reload,
    /// M11 11.8.1), and its generation is tracked like a material's.
    #[test]
    fn a_stale_effect_is_reloaded_though_held() {
        let text = r#"Effect(version: 1, emitters: {})"#;
        let mut source = MemoryAssets::default();
        let effect = source.insert_effect("e", concordia_sparx::read_effect(text).unwrap());
        let kinds: Vec<_> = source.kinds().map(|(r, k)| (r.clone(), k)).collect();
        assert_eq!(kinds, [(effect.clone(), AssetKind::Effect)]);
        let held = |_: &AssetRef| true;
        let again = reload(&[(effect.clone(), AssetKind::Effect)], &mut source, &held).unwrap();
        assert!(again.effects().contains_key(&effect));
    }
}
