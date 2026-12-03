//! Bake at import (12.11, R7): the rig module's `ClipBaker`, which the clip importer calls for a
//! `.clip.ron` naming a rig. The rig and its bound skeleton come from the import's dependencies
//! (so editing either re-bakes), custom units from the module (their fingerprints are in the
//! importer's version).

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_anim::{Clip, ClipBaker, ClipDiagnostic, ClipDiagnosticKind, Skeleton};
use concordia_assets::{Artifact, AssetKind, AssetRef, ClipData, decode};
use concordia_core::id::EntityId;
use serde::de::DeserializeOwned;

use crate::bake::bake_bones;
use crate::engine::library::BoundRig;
use crate::format::Rig;
use crate::import::rig_skeleton;
use crate::unit::UnitRegistry;

/// Bumped when baked output changes for the same inputs.
const BAKE_VERSION: u32 = 1;

/// Bakes control clips through their rigs, with the project's custom units.
#[derive(Debug, Clone)]
pub struct RigClipBaker {
    units: Arc<UnitRegistry>,
    version: u32,
}

impl RigClipBaker {
    /// A baker compiling rigs with `units`.
    pub fn new(units: Arc<UnitRegistry>) -> Self {
        let version = version_of(&units);
        Self { units, version }
    }
}

/// The bake's version: its own, with every custom unit's fingerprint (24 bits survive the
/// importer's version).
fn version_of(units: &UnitRegistry) -> u32 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"concordia-rig/clip-baker\0");
    hasher.update(&BAKE_VERSION.to_le_bytes());
    for unit in units.custom_units() {
        hasher.update(unit.fingerprint().as_bytes());
        hasher.update(b"\0");
    }
    let bytes = hasher.finalize();
    let b = bytes.as_bytes();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl ClipBaker for RigClipBaker {
    fn version(&self) -> u32 {
        self.version
    }

    fn dependencies(&self, clip: &Clip) -> Vec<AssetRef> {
        clip.rig.iter().filter_map(rig_skeleton).collect()
    }

    fn bake(
        &self,
        name: &str,
        clip: &Clip,
        dependencies: &BTreeMap<AssetRef, Artifact>,
    ) -> Result<ClipData, Vec<ClipDiagnostic>> {
        let rig_ref = clip
            .rig
            .as_ref()
            .ok_or_else(|| vec![problem("the clip names no rig to bake through")])?;
        let rig: Rig = artifact(dependencies, rig_ref, AssetKind::Rig, "the rig")?;
        let skeleton_ref = rig_skeleton(rig_ref)
            .ok_or_else(|| vec![problem(format!("{rig_ref} is not an imported rig"))])?;
        let what = format!("the rig's skeleton ({})", rig.skeleton);
        let skeleton: Skeleton = artifact(dependencies, &skeleton_ref, AssetKind::Skeleton, &what)?;
        let bound = BoundRig::compile(&rig, Arc::new(skeleton), self.units.as_ref())
            .map_err(|e| vec![problem(format!("the rig doesn't bind: {e}"))])?;
        let baked = bake_bones(&bound, clip).map_err(|e| vec![problem(e.to_string())])?;
        baked.bone_clip(name, target(rig_ref)?)
    }
}

/// Dependency `reference` decoded as a `kind`, or a diagnostic naming `what` is missing.
fn artifact<T: DeserializeOwned>(
    dependencies: &BTreeMap<AssetRef, Artifact>,
    reference: &AssetRef,
    kind: AssetKind,
    what: &str,
) -> Result<T, Vec<ClipDiagnostic>> {
    let found = dependencies.get(reference).ok_or_else(|| {
        vec![problem(format!("{what} isn't imported")).suggesting(Some(
            "import the rig and its character's model (asset.import), then the clip".to_owned(),
        ))]
    })?;
    if found.kind != kind {
        return Err(vec![problem(format!(
            "{reference} is a {:?}, not a {kind:?}",
            found.kind
        ))]);
    }
    decode(&found.bytes).map_err(|e| vec![problem(format!("{what}: {e}"))])
}

/// The entity standing in for the channels' prefab (they bind by bone name): the rig's id.
fn target(rig: &AssetRef) -> Result<EntityId, Vec<ClipDiagnostic>> {
    let AssetRef::Asset { id, .. } = rig else {
        return Err(vec![problem(format!("{rig} is not an imported rig"))]);
    };
    EntityId::try_from(id.as_uuid()).map_err(|e| vec![problem(e.to_string())])
}

fn problem(message: impl Into<String>) -> ClipDiagnostic {
    ClipDiagnostic::new(ClipDiagnosticKind::Bake, "/rig", message)
}
