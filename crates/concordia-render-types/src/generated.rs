//! Assets made per frame from components (M21 21.19): billboards' derived materials, 3D text's
//! glyph meshes and atlas pages. Both renderers read them through [`GeneratedSource`], in front
//! of their own asset source, so they see the same data.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use concordia_assets::{
    AlphaMode, AssetRef, AssetSource, FaceCull, LutData, Material, MaterialNode, MeshData, Slab,
    TextureData, TextureUv,
};
use concordia_core::id::AssetId;

/// The asset id generated references live under (sub-paths `sprite/<kind>/<key>`).
const GENERATED_ASSET: &str = "0193a1c2-7e40-7000-8000-0000737072e7";

/// A generated reference: `sprite/<kind>/<key>` under [`GENERATED_ASSET`].
pub fn generated_ref(kind: &str, key: &str) -> AssetRef {
    let id: AssetId = GENERATED_ASSET
        .parse()
        .unwrap_or_else(|_| unreachable!("constant is a valid v7 id"));
    AssetRef::Asset {
        id,
        sub: Some(format!("sprite/{kind}/{key}")),
    }
}

/// Whether `reference` names a generated asset.
pub fn is_generated(reference: &AssetRef) -> bool {
    reference
        .id()
        .is_some_and(|id| id.to_string() == GENERATED_ASSET)
}

/// A stable key for `value` within one process (its debug form, hashed).
pub(crate) fn content_key(value: &impl std::fmt::Debug) -> String {
    let mut hasher = DefaultHasher::new();
    format!("{value:?}").hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// How a billboard or text changes the material it is drawn with.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteLook {
    /// The base colour texture (replaces the slabs' when set).
    pub texture: Option<AssetRef>,
    /// The base colour texture's UV transform (a region), when set.
    pub uv: Option<TextureUv>,
    /// Multiplied into every slab's base colour.
    pub tint: [f32; 4],
    /// The sprite material's blending.
    pub alpha_mode: AlphaMode,
    /// The sprite material ignores lighting.
    pub unlit: bool,
    /// The sprite material draws both faces.
    pub double_sided: bool,
    /// Off: drawn over nearer surfaces (whatever the material says).
    pub depth_test: bool,
}

/// A derived material: `base` (none: an unlit sprite) changed by `look`.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteMaterial {
    /// The material given, if any.
    pub base: Option<AssetRef>,
    /// What the billboard or text changes.
    pub look: SpriteLook,
}

impl SpriteMaterial {
    /// Its reference (content-keyed: equal materials share one).
    pub fn reference(&self) -> AssetRef {
        generated_ref("material", &content_key(self))
    }

    /// The material drawn: `base` (the material `self.base` names) changed by the look, or the
    /// sprite material without one.
    pub fn apply(&self, base: Option<Material>) -> Material {
        let look = &self.look;
        let Some(mut material) = base else {
            return Material {
                alpha_mode: look.alpha_mode,
                cull: FaceCull::from_double_sided(look.double_sided),
                depth_test: look.depth_test,
                unlit: look.unlit,
                ..Material::from_slab(Slab {
                    base_color: look.tint,
                    base_color_texture: look.texture.clone(),
                    base_color_uv: look.uv.unwrap_or_default(),
                    ..Slab::default()
                })
            };
        };
        for node in material.nodes.values_mut() {
            if let MaterialNode::Slab(slab) = node {
                self.tint(slab);
            }
        }
        material.depth_test &= look.depth_test;
        material
    }

    /// Tints `slab` and gives it the look's texture and region.
    fn tint(&self, slab: &mut Slab) {
        for (c, t) in slab.base_color.iter_mut().zip(self.look.tint) {
            *c *= t;
        }
        if let Some(texture) = &self.look.texture {
            slab.base_color_texture = Some(texture.clone());
        }
        if let Some(uv) = self.look.uv {
            slab.base_color_uv = uv;
        }
    }
}

/// One frame's generated assets, by reference.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GeneratedAssets {
    meshes: BTreeMap<AssetRef, Arc<MeshData>>,
    textures: BTreeMap<AssetRef, Arc<TextureData>>,
    materials: BTreeMap<AssetRef, SpriteMaterial>,
}

impl GeneratedAssets {
    /// Adds a material; returns its reference.
    pub fn material(&mut self, material: SpriteMaterial) -> AssetRef {
        let reference = material.reference();
        self.materials.entry(reference.clone()).or_insert(material);
        reference
    }

    /// Adds a mesh under `reference`.
    pub fn mesh(&mut self, reference: AssetRef, mesh: Arc<MeshData>) {
        self.meshes.entry(reference).or_insert(mesh);
    }

    /// Adds a texture under `reference`.
    pub fn texture(&mut self, reference: AssetRef, texture: Arc<TextureData>) {
        self.textures.entry(reference).or_insert(texture);
    }

    /// Every mesh and texture reference (what a GPU holds; materials are made each frame).
    pub fn held_refs(&self) -> impl Iterator<Item = &AssetRef> {
        self.meshes.keys().chain(self.textures.keys())
    }

    /// The materials, by reference.
    pub fn materials(&self) -> impl Iterator<Item = (&AssetRef, &SpriteMaterial)> {
        self.materials.iter()
    }

    /// Whether nothing was generated.
    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty() && self.textures.is_empty() && self.materials.is_empty()
    }

    /// Adds everything in `other`.
    pub fn merge(&mut self, other: GeneratedAssets) {
        self.meshes.extend(other.meshes);
        self.textures.extend(other.textures);
        self.materials.extend(other.materials);
    }
}

/// `generated` in front of `inner`: generated references are served from it, materials built on
/// their base from `inner`; everything else comes from `inner`.
pub struct GeneratedSource<'a> {
    /// The frame's generated assets.
    pub generated: &'a GeneratedAssets,
    /// Every other asset.
    pub inner: &'a mut dyn AssetSource,
}

impl AssetSource for GeneratedSource<'_> {
    fn artifact(
        &mut self,
        reference: &AssetRef,
        kind: concordia_assets::AssetKind,
    ) -> Result<Vec<u8>, String> {
        self.inner.artifact(reference, kind)
    }

    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        match self.generated.meshes.get(reference) {
            Some(mesh) => Ok(MeshData::clone(mesh)),
            None => self.inner.mesh(reference),
        }
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        let Some(sprite) = self.generated.materials.get(reference) else {
            return self.inner.material(reference);
        };
        let base = sprite
            .base
            .as_ref()
            .map(|b| self.inner.material(b))
            .transpose()?;
        Ok(sprite.apply(base))
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        match self.generated.textures.get(reference) {
            Some(texture) => Ok(TextureData::clone(texture)),
            None => self.inner.texture(reference),
        }
    }

    fn lut(&mut self, reference: &AssetRef) -> Result<LutData, String> {
        self.inner.lut(reference)
    }
}
