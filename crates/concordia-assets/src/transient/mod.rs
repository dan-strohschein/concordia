//! Transient assets (M21 21.8, ADR-0440): meshes, material instances and textures a play world
//! makes at run time. They live in the play world's `TransientSession`, are read through
//! `AssetSource` like any asset, change through `TransientOp` commands, and are never saved.

mod draw;
mod error;
mod material;
mod mesh;
pub(crate) mod methods;
mod op;
mod reference;
mod registry;
mod script;
mod texture;

pub use draw::{
    GpuDraws, MAX_DRAW_SIZE, MAX_QUEUED_DRAWS, MaterialDraw, MaterialPainter, Painter,
    check_draw_size, check_drawable,
};
pub use error::TransientError;
pub use material::MaterialInstance;
pub use mesh::{MAX_TRANSIENT_VERTICES, MeshChanges, MeshRange};
pub use methods::{
    AssetTransientCreate, AssetTransientCreateParams, AssetTransientList, AssetTransientListParams,
    AssetTransientListResult, AssetTransientRelease, AssetTransientReleaseParams,
    AssetTransientUpdate, AssetTransientUpdateParams, MeshStreams, RegionBytes, TextureBytes,
    TransientAssetDesc, TransientReleased, TransientResult, TransientUpdateDesc,
    apply_queued_script_assets,
};
pub use op::{TransientAsset, TransientOp, TransientSession, TransientTarget, TransientUpdate};
pub use reference::TransientRef;
pub use registry::{TransientAssets, TransientInfo, WithTransient};
pub use script::{EffectBuilder, ScriptAssetRefusal, ScriptEffects, apply_script_assets};
pub use texture::{MAX_TRANSIENT_TEXTURE_SIZE, TextureChanges, TextureRegion};

/// The last stopped play session's leak report (engine state; `asset.transient_list` shows it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LastLeaks(pub Vec<TransientInfo>);

/// Logs what a play session never released (its leak report) and returns it.
pub fn report_leaks(assets: &TransientAssets) -> Vec<TransientInfo> {
    let leaks = assets.list();
    if !leaks.is_empty() {
        let bytes: u64 = leaks.iter().map(|l| l.bytes).sum();
        let references = leaks
            .iter()
            .map(|l| {
                format!(
                    "{} (by {} at tick {})",
                    l.reference, l.created_by, l.created_tick
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        tracing::warn!(target: "concordia::assets", count = leaks.len(), bytes, references, "transient assets leaked: made and never released before play stopped");
    }
    leaks
}
