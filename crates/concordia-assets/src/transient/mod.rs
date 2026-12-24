//! Transient assets (M21 21.8, ADR-0440): meshes, material instances and textures a play world
//! makes at run time. They live in the play world's `TransientSession`, are read through
//! `AssetSource` like any asset, change through `TransientOp` commands, and are never saved.

mod draw;
mod error;
mod material;
mod mesh;
pub(crate) mod methods;
pub(crate) use methods::apply_script_assets_in;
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

/// Logs what a play session never released (its leak report) and returns it: one line with
/// the totals, then one per kind and maker (M21 21.111: the processor whose script made it, else
/// the actor), naming each asset with the tick it was made at.
pub fn report_leaks(assets: &TransientAssets) -> Vec<TransientInfo> {
    let leaks = assets.list();
    if leaks.is_empty() {
        return leaks;
    }
    let bytes: u64 = leaks.iter().map(|l| l.bytes).sum();
    let groups = leak_groups(&leaks);
    let summary = groups
        .iter()
        .map(|((kind, maker), g)| format!("{} {kind} by {maker}", g.len()))
        .collect::<Vec<_>>()
        .join(", ");
    tracing::warn!(target: "concordia::assets", count = leaks.len(), bytes, groups = %summary, "transient assets leaked: made and never released before play stopped");
    for ((kind, maker), group) in &groups {
        let bytes: u64 = group.iter().map(|l| l.bytes).sum();
        let assets = group
            .iter()
            .map(|l| format!("{} (tick {})", l.reference, l.created_tick))
            .collect::<Vec<_>>()
            .join(", ");
        tracing::warn!(target: "concordia::assets", %kind, maker = %maker, count = group.len(), bytes, assets, "transient assets leaked by one maker");
    }
    leaks
}

/// Leaks grouped by kind, then maker (the processor, else the actor), in order.
fn leak_groups(
    leaks: &[TransientInfo],
) -> std::collections::BTreeMap<(String, String), Vec<&TransientInfo>> {
    let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
    for leak in leaks {
        let maker = leak
            .made_by
            .clone()
            .unwrap_or_else(|| leak.created_by.to_string());
        let kind = leak.reference.0.kind().to_string();
        groups.entry((kind, maker)).or_default().push(leak);
    }
    groups
}
