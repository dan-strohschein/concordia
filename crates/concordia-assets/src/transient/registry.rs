//! `TransientAssets`: the assets one play session made at run time, by transient id, with a
//! generation per change so readers (the renderer) re-send only what changed.

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU64;
use std::sync::Arc;

use concordia_command::{Actor, PlayStamp};
use concordia_core::transient::{SCRIPTED_SERIALS, TransientId, TransientKind};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::mesh::{MeshChanges, MeshRange, checked_mesh};
use super::texture::{TextureChanges, TextureRegion, checked_texture};
use super::{MaterialInstance, TransientAsset, TransientError, TransientRef};
use crate::AssetRef;
use crate::data::{MeshData, TextureData};
use crate::material::Material;
use crate::source::AssetSource;

/// Partial updates kept per asset, so a reader a few changes behind re-sends only their parts.
const HISTORY: usize = 64;

/// The transient assets of one play session (ADR-0440): never written to the asset database
/// or disk, and dropped with the play world.
#[derive(Debug, Clone, Default)]
pub struct TransientAssets {
    entries: BTreeMap<TransientId, Entry>,
    /// The last serial given (ids are given in command order, so replays match).
    serial: u64,
    /// The last generation given (one per change, across the registry).
    clock: u64,
}

#[derive(Debug, Clone)]
struct Entry {
    content: Content,
    generation: u64,
    created: PlayStamp,
    /// The processor whose script made it (M21 21.111), when a script did.
    maker: Option<String>,
    /// Partial updates (mesh ranges, texture regions) after `floor`, oldest first.
    history: VecDeque<(u64, Part)>,
    /// The generation since which `history` holds every change.
    floor: u64,
}

/// What one partial update changed.
#[derive(Debug, Clone)]
enum Part {
    Mesh(MeshChanges),
    Texture(TextureChanges),
}

#[derive(Debug, Clone)]
enum Content {
    Mesh(Arc<MeshData>),
    Material(Arc<(MaterialInstance, Material)>),
    Texture(Arc<TextureData>),
    /// An effect artifact's bytes (M21 21.50).
    Effect(Arc<Vec<u8>>),
}

impl Content {
    fn kind(&self) -> TransientKind {
        match self {
            Self::Mesh(_) => TransientKind::Mesh,
            Self::Material(_) => TransientKind::Material,
            Self::Texture(_) => TransientKind::Texture,
            Self::Effect(_) => TransientKind::Effect,
        }
    }

    /// Bytes of vertex, index and texel data.
    fn bytes(&self) -> u64 {
        let size = |n: usize, each: usize| (n * each) as u64;
        match self {
            Self::Mesh(m) => {
                size(m.positions.len() + m.normals.len(), 12)
                    + size(m.tangents.len() + m.colors.len() + m.weights.len(), 16)
                    + size(m.uv0.len() + m.uv1.len() + m.joints.len(), 8)
                    + size(m.indices.len(), 4)
                    + size(m.customs().iter().map(|c| c.len()).sum(), 16)
            }
            Self::Material(_) => 0,
            Self::Texture(t) => t.mips.iter().map(|m| m.len() as u64).sum(),
            Self::Effect(e) => e.len() as u64,
        }
    }
}

/// One live transient asset, as `asset.transient_list` and the leak report show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TransientInfo {
    /// Its reference (`transient:<kind>/<n>`).
    pub reference: TransientRef,
    /// Its generation (moves on every change).
    pub generation: u64,
    /// Bytes of vertex, index and texel data it holds.
    pub bytes: u64,
    /// Who made it.
    pub created_by: Actor,
    /// The play world's tick when it was made.
    pub created_tick: u64,
    /// The processor whose script made it (M21 21.111), when a script did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<String>,
}

impl TransientAssets {
    /// Adds a mesh (checked; meshlets dropped, bounds recomputed).
    pub fn create_mesh(
        &mut self,
        mesh: MeshData,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        let mesh = checked_mesh(mesh)?;
        self.insert(Content::Mesh(Arc::new(mesh)), stamp)
    }

    /// Adds a texture (checked: size, mips, finite texels).
    pub fn create_texture(
        &mut self,
        texture: TextureData,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        let texture = checked_texture(texture)?;
        self.insert(Content::Texture(Arc::new(texture)), stamp)
    }

    /// Adds an effect artifact (M21 21.50; `bytes` as the effect importer writes them).
    pub fn create_effect(
        &mut self,
        bytes: Vec<u8>,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        self.insert(Content::Effect(Arc::new(checked_effect(bytes)?)), stamp)
    }

    /// Adds a material instance, resolved against its parent (looked up here when transient,
    /// else in `parents`).
    pub fn create_material(
        &mut self,
        instance: MaterialInstance,
        parents: &mut dyn AssetSource,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        let resolved = self.resolve(&instance, parents)?;
        self.insert(Content::Material(Arc::new((instance, resolved))), stamp)
    }

    /// Replaces a mesh whole.
    pub fn replace_mesh(&mut self, id: TransientId, mesh: MeshData) -> Result<(), TransientError> {
        self.mesh_of(id)?;
        let mesh = checked_mesh(mesh)?;
        self.change(id, Content::Mesh(Arc::new(mesh)), None);
        Ok(())
    }

    /// Updates part of a mesh's vertex streams and index list.
    pub fn update_mesh(
        &mut self,
        id: TransientId,
        range: &MeshRange,
    ) -> Result<(), TransientError> {
        self.mesh_of(id)?;
        let Some(Content::Mesh(mesh)) = self.entries.get_mut(&id).map(|e| &mut e.content) else {
            return Err(TransientError::Unknown(id));
        };
        let changes = range.apply(Arc::make_mut(mesh))?;
        let content = Content::Mesh(Arc::clone(mesh));
        self.change(id, content, Some(Part::Mesh(changes)));
        Ok(())
    }

    /// Replaces a texture whole.
    pub fn replace_texture(
        &mut self,
        id: TransientId,
        texture: TextureData,
    ) -> Result<(), TransientError> {
        self.texture_of(id)?;
        let texture = checked_texture(texture)?;
        self.change(id, Content::Texture(Arc::new(texture)), None);
        Ok(())
    }

    /// Writes a region of a single-mip texture.
    pub fn update_texture(
        &mut self,
        id: TransientId,
        region: &TextureRegion,
    ) -> Result<(), TransientError> {
        self.texture_of(id)?;
        let Some(Content::Texture(texture)) = self.entries.get_mut(&id).map(|e| &mut e.content)
        else {
            return Err(TransientError::Unknown(id));
        };
        let changes = region.apply(Arc::make_mut(texture))?;
        let content = Content::Texture(Arc::clone(texture));
        self.change(id, content, Some(Part::Texture(changes)));
        Ok(())
    }

    /// Merges parameter `changes` into a material instance (`null` removes one) and resolves it
    /// again.
    pub fn update_material(
        &mut self,
        id: TransientId,
        changes: &BTreeMap<String, serde_json::Value>,
        parents: &mut dyn AssetSource,
    ) -> Result<(), TransientError> {
        let instance = self.instance_of(id)?.merged(changes);
        let resolved = self.resolve(&instance, parents)?;
        self.change(id, Content::Material(Arc::new((instance, resolved))), None);
        Ok(())
    }

    /// Releases an asset; readers drop their copies when they next look.
    pub fn release(&mut self, id: TransientId) -> Result<(), TransientError> {
        self.entries
            .remove(&id)
            .map(|_| ())
            .ok_or(TransientError::Unknown(id))
    }

    /// Notes that processor `maker`'s script made `id` (M21 21.111: the leak report's maker).
    pub fn set_maker(&mut self, id: TransientId, maker: &str) {
        if let Some(e) = self.entries.get_mut(&id).filter(|_| !maker.is_empty()) {
            e.maker = Some(maker.to_owned());
        }
    }

    /// Whether `id` is live.
    pub fn contains(&self, id: TransientId) -> bool {
        self.entries.contains_key(&id)
    }

    /// How many assets are live.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether none are live.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `id`'s generation, if live.
    pub fn generation(&self, id: TransientId) -> Option<u64> {
        self.entries.get(&id).map(|e| e.generation)
    }

    /// The live assets, by id.
    pub fn list(&self) -> Vec<TransientInfo> {
        self.entries
            .iter()
            .map(|(id, e)| TransientInfo {
                reference: (*id).into(),
                generation: e.generation,
                bytes: e.content.bytes(),
                created_by: e.created.actor.clone(),
                created_tick: e.created.tick,
                made_by: e.maker.clone(),
            })
            .collect()
    }

    /// What mesh `id` changed since `generation`: its ranges when only range updates happened
    /// since (and are still remembered), `None` when a reader must re-send it whole.
    pub fn mesh_changes_since(&self, id: TransientId, generation: u64) -> Option<MeshChanges> {
        self.changes_since(id, generation, |part| match part {
            Part::Mesh(c) => Some(c),
            Part::Texture(_) => None,
        })
        .map(|parts| {
            parts
                .into_iter()
                .fold(MeshChanges::default(), |all, c| all.union(c))
        })
    }

    /// What texture `id` changed since `generation`: the rectangle covering its region updates
    /// when only those happened since (and are still remembered), `None` when a reader must
    /// re-send it whole.
    pub fn texture_changes_since(
        &self,
        id: TransientId,
        generation: u64,
    ) -> Option<TextureChanges> {
        self.changes_since(id, generation, |part| match part {
            Part::Texture(c) => Some(c),
            Part::Mesh(_) => None,
        })
        .map(|parts| {
            parts
                .into_iter()
                .fold(TextureChanges::default(), |all, c| all.union(c))
        })
    }

    /// `id`'s partial updates after `generation` picked by `pick`; `None` when one was whole,
    /// forgotten, or of another kind.
    fn changes_since<'a, T>(
        &'a self,
        id: TransientId,
        generation: u64,
        pick: impl Fn(&'a Part) -> Option<&'a T>,
    ) -> Option<Vec<&'a T>> {
        let entry = self.entries.get(&id)?;
        if generation < entry.floor || generation > entry.generation {
            return None;
        }
        entry
            .history
            .iter()
            .filter(|(at, _)| *at > generation)
            .map(|(_, part)| pick(part))
            .collect()
    }

    /// A BLAKE3 hash of every live asset's id and content (equal for equal command runs).
    pub fn content_hash(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        for (id, entry) in &self.entries {
            hasher.update(id.to_string().as_bytes());
            let bytes = match &entry.content {
                Content::Mesh(m) => postcard::to_allocvec(m.as_ref()).map(|mut b| {
                    // Run-time custom data isn't in the artifact encoding.
                    for (k, custom) in m.customs().into_iter().enumerate() {
                        if !custom.is_empty() {
                            b.push(k as u8);
                            b.extend(custom.as_flattened().iter().flat_map(|v| v.to_le_bytes()));
                        }
                    }
                    b
                }),
                Content::Material(m) => postcard::to_allocvec(&m.1),
                Content::Texture(t) => postcard::to_allocvec(t.as_ref()),
                Content::Effect(e) => Ok(e.to_vec()),
            };
            hasher.update(&bytes.unwrap_or_default());
        }
        hasher.finalize().to_hex().to_string()
    }

    /// Mesh `id`.
    pub fn mesh_of(&self, id: TransientId) -> Result<&MeshData, TransientError> {
        match self.content(id, TransientKind::Mesh)? {
            Content::Mesh(m) => Ok(m),
            _ => Err(TransientError::Unknown(id)),
        }
    }

    /// Texture `id`.
    pub fn texture_of(&self, id: TransientId) -> Result<&TextureData, TransientError> {
        match self.content(id, TransientKind::Texture)? {
            Content::Texture(t) => Ok(t),
            _ => Err(TransientError::Unknown(id)),
        }
    }

    /// Material `id`, resolved.
    pub fn material_of(&self, id: TransientId) -> Result<&Material, TransientError> {
        match self.content(id, TransientKind::Material)? {
            Content::Material(m) => Ok(&m.1),
            _ => Err(TransientError::Unknown(id)),
        }
    }

    /// Material `id`'s parent and overrides.
    pub fn instance_of(&self, id: TransientId) -> Result<&MaterialInstance, TransientError> {
        match self.content(id, TransientKind::Material)? {
            Content::Material(m) => Ok(&m.0),
            _ => Err(TransientError::Unknown(id)),
        }
    }

    /// Every live material instance's resolved material, shared (M21 21.49's script reads).
    pub(crate) fn materials(&self) -> BTreeMap<TransientId, Arc<(MaterialInstance, Material)>> {
        self.entries
            .iter()
            .filter_map(|(id, e)| match &e.content {
                Content::Material(m) => Some((*id, Arc::clone(m))),
                _ => None,
            })
            .collect()
    }

    /// Moves on every change: the last generation given (creates and updates) and the live count
    /// (releases).
    pub(crate) fn version(&self) -> (u64, usize) {
        (self.clock, self.entries.len())
    }

    /// Effect `id`'s artifact bytes (M21 21.50).
    pub fn effect_of(&self, id: TransientId) -> Result<&[u8], TransientError> {
        match self.content(id, TransientKind::Effect)? {
            Content::Effect(e) => Ok(e),
            _ => Err(TransientError::Unknown(id)),
        }
    }

    /// This registry in front of `rest`: transient references are read here, others there.
    pub fn over<'a>(&'a self, rest: &'a mut dyn AssetSource) -> WithTransient<'a> {
        WithTransient { assets: self, rest }
    }

    fn content(
        &self,
        id: TransientId,
        expected: TransientKind,
    ) -> Result<&Content, TransientError> {
        let entry = self.entries.get(&id).ok_or(TransientError::Unknown(id))?;
        match entry.content.kind() {
            found if found == expected => Ok(&entry.content),
            found => Err(TransientError::WrongKind {
                id,
                expected,
                found,
            }),
        }
    }

    /// `instance`'s parent with its overrides; transient texture overrides must be live.
    fn resolve(
        &self,
        instance: &MaterialInstance,
        parents: &mut dyn AssetSource,
    ) -> Result<Material, TransientError> {
        for (name, value) in &instance.parameters {
            if let Some((_, id)) = concordia_core::transient::find_transient(value) {
                self.texture_of(id)
                    .map_err(|e| TransientError::material(name.clone(), e.to_string()))?;
            }
        }
        let parent = match instance.parent.transient() {
            Some(id) => self.material_of(id).cloned(),
            None => parents
                .material(&instance.parent)
                .map_err(|e| TransientError::material("parent", e)),
        }?;
        instance.resolve(&parent)
    }

    /// Adds `content` under the next sequential serial (always below the scripted half).
    fn insert(
        &mut self,
        content: Content,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        let serial = self.serial.checked_add(1).and_then(NonZeroU64::new);
        let serial = serial
            .filter(|s| s.get() < SCRIPTED_SERIALS)
            .ok_or(TransientError::Exhausted)?;
        self.serial = serial.get();
        self.insert_at(TransientId::new(content.kind(), serial), content, stamp)
    }

    /// Adds `asset` under `id`, the name a script run gave it ([`TransientId::scripted`], M21
    /// 21.9). Refused when `id` is live, not a scripted name, or of another kind.
    pub fn create_named(
        &mut self,
        id: TransientId,
        asset: TransientAsset,
        parents: &mut dyn AssetSource,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        let refuse = |reason: &str| Err(TransientError::BadName(id, reason.to_owned()));
        if !id.is_scripted() {
            return refuse("sequential serials are given by the registry, not named");
        }
        if self.entries.contains_key(&id) {
            return refuse("it is live already (two script runs named the same asset)");
        }
        let content = match asset {
            TransientAsset::Mesh(m) => Content::Mesh(Arc::new(checked_mesh(m)?)),
            TransientAsset::Texture(t) => Content::Texture(Arc::new(checked_texture(t)?)),
            TransientAsset::Effect(e) => Content::Effect(Arc::new(checked_effect(e)?)),
            TransientAsset::Material(instance) => {
                let resolved = self.resolve(&instance, parents)?;
                Content::Material(Arc::new((instance, resolved)))
            }
        };
        match content.kind() == id.kind() {
            true => self.insert_at(id, content, stamp),
            false => refuse(&format!(
                "it names a {}, not a {}",
                id.kind(),
                content.kind()
            )),
        }
    }

    fn insert_at(
        &mut self,
        id: TransientId,
        content: Content,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        self.clock += 1;
        self.entries.insert(
            id,
            Entry {
                content,
                generation: self.clock,
                created: stamp.clone(),
                maker: None,
                history: VecDeque::new(),
                floor: self.clock,
            },
        );
        Ok(id)
    }

    /// Stores `content` as `id`'s next generation; `part` for a partial update (else whole).
    fn change(&mut self, id: TransientId, content: Content, part: Option<Part>) {
        self.clock += 1;
        let Some(entry) = self.entries.get_mut(&id) else {
            return;
        };
        entry.content = content;
        entry.generation = self.clock;
        match part {
            Some(part) => {
                entry.history.push_back((self.clock, part));
                while entry.history.len() > HISTORY {
                    if let Some((dropped, _)) = entry.history.pop_front() {
                        entry.floor = dropped;
                    }
                }
            }
            None => {
                entry.history.clear();
                entry.floor = self.clock;
            }
        }
    }
}

fn not_transient(reference: &AssetRef) -> String {
    TransientError::NotTransient(reference.to_string()).to_string()
}

impl AssetSource for TransientAssets {
    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        let id = reference
            .transient()
            .ok_or_else(|| not_transient(reference))?;
        self.mesh_of(id).cloned().map_err(|e| e.to_string())
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        let id = reference
            .transient()
            .ok_or_else(|| not_transient(reference))?;
        self.material_of(id).cloned().map_err(|e| e.to_string())
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        let id = reference
            .transient()
            .ok_or_else(|| not_transient(reference))?;
        self.texture_of(id).cloned().map_err(|e| e.to_string())
    }
}

/// A registry in front of another source ([`TransientAssets::over`]).
pub struct WithTransient<'a> {
    assets: &'a TransientAssets,
    rest: &'a mut dyn AssetSource,
}

impl AssetSource for WithTransient<'_> {
    fn artifact(
        &mut self,
        reference: &AssetRef,
        kind: crate::importer::AssetKind,
    ) -> Result<Vec<u8>, String> {
        match (reference.transient(), kind) {
            (Some(id), crate::importer::AssetKind::VfxEffect) => self
                .assets
                .effect_of(id)
                .map(<[u8]>::to_vec)
                .map_err(|e| e.to_string()),
            (Some(_), other) => Err(format!("{reference}: transient assets hold no {other:?}")),
            (None, _) => self.rest.artifact(reference, kind),
        }
    }

    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        match reference.transient() {
            Some(id) => self.assets.mesh_of(id).cloned().map_err(|e| e.to_string()),
            None => self.rest.mesh(reference),
        }
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        match reference.transient() {
            Some(id) => self
                .assets
                .material_of(id)
                .cloned()
                .map_err(|e| e.to_string()),
            None => self.rest.material(reference),
        }
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        match reference.transient() {
            Some(id) => self
                .assets
                .texture_of(id)
                .cloned()
                .map_err(|e| e.to_string()),
            None => self.rest.texture(reference),
        }
    }

    fn lut(&mut self, reference: &AssetRef) -> Result<crate::lut::LutData, String> {
        self.rest.lut(reference)
    }
}

/// The most bytes a transient effect's artifact may hold.
pub const MAX_TRANSIENT_EFFECT_BYTES: usize = 1 << 20;

/// Refuses an empty or over-large effect artifact.
fn checked_effect(bytes: Vec<u8>) -> Result<Vec<u8>, TransientError> {
    match bytes.len() {
        0 => Err(TransientError::effect("an empty effect")),
        n if n > MAX_TRANSIENT_EFFECT_BYTES => Err(TransientError::effect(format!(
            "{n} bytes; at most {MAX_TRANSIENT_EFFECT_BYTES}"
        ))),
        _ => Ok(bytes),
    }
}
