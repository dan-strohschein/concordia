//! The canyon's own meshes from `concordia-gen` (M4 4.4c): its first rock and first ground strip.

use concordia_gen::canyon::Canyon;
use concordia_gen::mesh::build;

use super::CorpusError;

type Mesh = (Vec<[f32; 3]>, Vec<u32>);

/// The canyon's first rock (surface nets over a signed distance field).
pub(super) fn canyon_rock(name: &'static str) -> Result<Mesh, CorpusError> {
    nth_asset(name, |a| a.family.is_some())
}

/// The canyon's first ground strip.
pub(super) fn canyon_tile(name: &'static str) -> Result<Mesh, CorpusError> {
    nth_asset(name, |a| a.family.is_none())
}

fn nth_asset(
    name: &'static str,
    pick: impl Fn(&concordia_gen::canyon::CanyonAsset) -> bool,
) -> Result<Mesh, CorpusError> {
    let asset = Canyon::M4
        .assets()
        .into_iter()
        .find(pick)
        .ok_or_else(|| CorpusError::load(name, "the canyon has no such asset"))?;
    let mesh = build(&asset.request, asset.seed).map_err(|e| CorpusError::load(name, e))?;
    Ok((mesh.positions, mesh.indices))
}
