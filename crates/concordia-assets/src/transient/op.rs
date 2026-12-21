//! Transient asset commands: data applied through `concordia-command`'s play log, attributed
//! to an actor and recorded, so a replay makes the same assets with the same ids.

use std::collections::BTreeMap;

use concordia_command::{Actor, PlayLog, PlayOp, PlayStamp, Record};
use concordia_core::transient::TransientId;
use serde::{Deserialize, Serialize};

use super::mesh::MeshRange;
use super::texture::TextureRegion;
use super::{MaterialInstance, TransientAssets, TransientError};
use crate::data::{MeshData, TextureData};
use crate::source::AssetSource;

/// A transient asset to make.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[allow(
    clippy::large_enum_variant,
    reason = "made once per script create and moved straight into the registry"
)]
pub enum TransientAsset {
    /// A mesh.
    Mesh(MeshData),
    /// A material instance.
    Material(MaterialInstance),
    /// A texture.
    Texture(TextureData),
    /// A particle effect: its artifact bytes, as an imported effect's (M21 21.50; built from a
    /// script's description by the `ScriptEffects` builder).
    Effect(Vec<u8>),
}

/// A change to a transient asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TransientUpdate {
    /// Replace a mesh whole.
    Mesh(Box<MeshData>),
    /// Replace part of a mesh's streams and indices.
    MeshRange(MeshRange),
    /// Merge parameter overrides into a material instance (`null` removes one).
    Material(BTreeMap<String, serde_json::Value>),
    /// Replace a texture whole.
    Texture(TextureData),
    /// Write a region of a single-mip texture.
    TextureRegion(TextureRegion),
}

/// One transient asset command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TransientOp {
    /// Make an asset (its id is the session's next serial).
    Create(TransientAsset),
    /// Make an asset under the id a script run named it ([`TransientId::scripted`], M21 21.9).
    CreateNamed {
        /// Its id.
        id: TransientId,
        /// The asset.
        asset: TransientAsset,
    },
    /// Change one.
    Update {
        /// The asset.
        id: TransientId,
        /// The change.
        update: TransientUpdate,
    },
    /// Release one.
    Release {
        /// The asset.
        id: TransientId,
    },
}

/// What transient commands apply to: the registry, and where non-transient parent materials
/// are read (the asset database).
pub struct TransientTarget<'a> {
    /// The registry.
    pub assets: &'a mut TransientAssets,
    /// Parent materials that aren't transient.
    pub parents: &'a mut dyn AssetSource,
}

impl PlayOp<TransientTarget<'_>> for TransientOp {
    type Output = TransientId;
    type Error = TransientError;

    fn apply(
        &self,
        target: &mut TransientTarget<'_>,
        stamp: &PlayStamp,
    ) -> Result<TransientId, TransientError> {
        let assets = &mut *target.assets;
        match self {
            Self::Create(TransientAsset::Mesh(mesh)) => assets.create_mesh(mesh.clone(), stamp),
            Self::Create(TransientAsset::Texture(t)) => assets.create_texture(t.clone(), stamp),
            Self::Create(TransientAsset::Material(m)) => {
                assets.create_material(m.clone(), target.parents, stamp)
            }
            Self::Create(TransientAsset::Effect(bytes)) => {
                assets.create_effect(bytes.clone(), stamp)
            }
            Self::CreateNamed { id, asset } => {
                assets.create_named(*id, asset.clone(), target.parents, stamp)
            }
            Self::Update { id, update } => {
                update_one(assets, *id, update, target.parents).map(|()| *id)
            }
            Self::Release { id } => assets.release(*id).map(|()| *id),
        }
    }
}

fn update_one(
    assets: &mut TransientAssets,
    id: TransientId,
    update: &TransientUpdate,
    parents: &mut dyn AssetSource,
) -> Result<(), TransientError> {
    match update {
        TransientUpdate::Mesh(mesh) => assets.replace_mesh(id, (**mesh).clone()),
        TransientUpdate::MeshRange(range) => assets.update_mesh(id, range),
        TransientUpdate::Material(changes) => assets.update_material(id, changes, parents),
        TransientUpdate::Texture(texture) => assets.replace_texture(id, texture.clone()),
        TransientUpdate::TextureRegion(region) => assets.update_texture(id, region),
    }
}

/// A play world's transient assets and their command record (a world resource, dropped with
/// the play world).
#[derive(Debug, Clone, Default)]
pub struct TransientSession {
    /// The live assets.
    pub assets: TransientAssets,
    /// The commands applied so far, in order.
    pub log: PlayLog<TransientOp>,
}

impl TransientSession {
    /// Applies `op` as `actor` at `tick`, reading non-transient parents from `parents`.
    pub fn apply(
        &mut self,
        op: TransientOp,
        actor: &Actor,
        tick: u64,
        parents: &mut dyn AssetSource,
    ) -> Result<TransientId, TransientError> {
        self.apply_as(op, actor, tick, parents, Record::Yes)
    }

    /// [`apply`](Self::apply), recorded in the log or only ordered (`Record::No`: content its
    /// maker makes again on replay, M21 21.9).
    pub fn apply_as(
        &mut self,
        op: TransientOp,
        actor: &Actor,
        tick: u64,
        parents: &mut dyn AssetSource,
        record: Record,
    ) -> Result<TransientId, TransientError> {
        let mut target = TransientTarget {
            assets: &mut self.assets,
            parents,
        };
        self.log.apply_as(&mut target, actor, tick, op, record)
    }
}
