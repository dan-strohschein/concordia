//! The `lods` import setting (M21 21.89, ADR-0525): each part of a mesh without meshlets gets a
//! chain of coarser levels the renderer picks by projected error.

use concordia_assets::{MeshData, MeshLod};
use concordia_cluster::{ClusterInput, build_lods};

/// Fills `lods` on every part without meshlets when `on` (meshlet parts are culled by cluster).
pub fn attach_lods(parts: &mut [MeshData], on: bool) -> Result<(), String> {
    if !on {
        return Ok(());
    }
    for part in parts.iter_mut().filter(|p| p.meshlets.is_empty()) {
        let input =
            ClusterInput::new(&part.positions, &part.indices, None).map_err(|e| e.to_string())?;
        part.lods = build_lods(&input)
            .map_err(|e| format!("lods: {e}"))?
            .into_iter()
            .map(|l| MeshLod {
                indices: l.indices,
                error: l.error,
            })
            .collect();
    }
    Ok(())
}
