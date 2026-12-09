//! The play world's transient assets on the render thread (M21 21.8, ADR-0440): which sent ones
//! were released, which meshes changed only in ranges (only those bytes are copied), and which
//! must be re-sent whole.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{AssetRef, MeshRange, TransientAssets};

use crate::assets::AssetKind;
use crate::thread::TransientChanges;

/// Each sent asset with its kind and the generation sent.
pub(crate) type Generations = BTreeMap<AssetRef, (AssetKind, u64)>;

/// Compares the transient assets sent (in `generations`) with `assets`: released ones leave
/// `sent` and `generations`; meshes changed only in remembered ranges become patches (and are
/// noted at their new generation); the rest that changed are returned to re-send whole.
pub(crate) fn changes(
    generations: &mut Generations,
    sent: &mut BTreeSet<AssetRef>,
    assets: &TransientAssets,
) -> (TransientChanges, Vec<(AssetRef, AssetKind)>) {
    let mut out = TransientChanges::default();
    let mut stale = Vec::new();
    for (reference, (kind, generation)) in generations.iter_mut() {
        let Some(id) = reference.transient() else {
            continue;
        };
        match assets.generation(id) {
            None => out.released.push(reference.clone()),
            Some(now) if now == *generation => {}
            Some(now) => match patch(assets, id, *kind, *generation) {
                Some(range) => {
                    out.patches.push((reference.clone(), range));
                    *generation = now;
                }
                None => stale.push((reference.clone(), *kind)),
            },
        }
    }
    for reference in &out.released {
        generations.remove(reference);
        sent.remove(reference);
    }
    (out, stale)
}

/// The range update bringing mesh `id` from `generation` to now, when one does.
fn patch(
    assets: &TransientAssets,
    id: concordia_core::transient::TransientId,
    kind: AssetKind,
    generation: u64,
) -> Option<MeshRange> {
    if kind != AssetKind::Mesh {
        return None;
    }
    let changes = assets.mesh_changes_since(id, generation)?;
    let mesh = assets.mesh_of(id).ok()?;
    (!changes.is_empty()).then(|| MeshRange::of(mesh, &changes))
}

/// Takes every transient asset out of `generations` and `sent` (the play session ended).
pub(crate) fn take_all(
    generations: &mut Generations,
    sent: &mut BTreeSet<AssetRef>,
) -> Vec<AssetRef> {
    let taken: Vec<AssetRef> = sent
        .iter()
        .filter(|r| r.transient().is_some())
        .cloned()
        .collect();
    for reference in &taken {
        generations.remove(reference);
        sent.remove(reference);
    }
    taken
}

/// The generation of transient asset `reference` in `assets`, if it is one and live.
pub(crate) fn generation(assets: Option<&TransientAssets>, reference: &AssetRef) -> Option<u64> {
    assets?.generation(reference.transient()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_assets::transient::MeshChanges;
    use concordia_assets::{MeshData, TextureData, TextureFormat};
    use concordia_command::PlayStamp;

    fn stamp() -> PlayStamp {
        PlayStamp {
            seq: 0,
            tick: 0,
            actor: "agent:test".parse().unwrap(),
        }
    }

    fn mesh() -> MeshData {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ];
        MeshData {
            normals: vec![[0.0, 0.0, 1.0]; 4],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
            uv0: vec![[0.0; 2]; 4],
            indices: vec![0, 1, 2, 1, 3, 2],
            positions,
            ..MeshData::default()
        }
    }

    /// What was sent of each asset, as the module notes it.
    fn sent(
        assets: &TransientAssets,
        kinds: &[(AssetRef, AssetKind)],
    ) -> (Generations, BTreeSet<AssetRef>) {
        let generations = kinds
            .iter()
            .map(|(r, k)| (r.clone(), (*k, generation(Some(assets), r).unwrap())))
            .collect();
        (generations, kinds.iter().map(|(r, _)| r.clone()).collect())
    }

    #[test]
    fn range_updates_patch_whole_ones_resend_and_releases_drop() {
        let mut assets = TransientAssets::default();
        let ranged: AssetRef = assets.create_mesh(mesh(), &stamp()).unwrap().into();
        let whole: AssetRef = assets.create_mesh(mesh(), &stamp()).unwrap().into();
        let texture = TextureData {
            width: 1,
            height: 1,
            format: TextureFormat::Rgba8Linear,
            mips: vec![vec![0; 4]],
        };
        let gone: AssetRef = assets.create_texture(texture, &stamp()).unwrap().into();
        let kept: AssetRef = assets.create_mesh(mesh(), &stamp()).unwrap().into();
        let (mut generations, mut shipped) = sent(
            &assets,
            &[
                (ranged.clone(), AssetKind::Mesh),
                (whole.clone(), AssetKind::Mesh),
                (gone.clone(), AssetKind::Texture),
                (kept.clone(), AssetKind::Mesh),
            ],
        );
        let range = MeshRange {
            first_vertex: 2,
            positions: vec![[5.0, 5.0, 0.0]],
            ..MeshRange::default()
        };
        assets
            .update_mesh(ranged.transient().unwrap(), &range)
            .unwrap();
        assets
            .replace_mesh(whole.transient().unwrap(), mesh())
            .unwrap();
        assets.release(gone.transient().unwrap()).unwrap();

        let (changes, stale) = super::changes(&mut generations, &mut shipped, &assets);
        assert_eq!(changes.released, std::slice::from_ref(&gone));
        let current = assets.mesh_of(ranged.transient().unwrap()).unwrap().clone();
        let union = MeshChanges {
            vertices: 2..3,
            indices: 0..0,
        };
        // The patch carries every stream over the changed vertices, from the current mesh.
        assert_eq!(
            changes.patches,
            [(ranged.clone(), MeshRange::of(&current, &union))]
        );
        assert_eq!(changes.patches[0].1.positions, range.positions);
        assert_eq!(stale, [(whole.clone(), AssetKind::Mesh)]);
        assert!(!shipped.contains(&gone) && !generations.contains_key(&gone));
        assert_eq!(
            generations[&ranged].1,
            generation(Some(&assets), &ranged).unwrap()
        );

        let (again, stale) = super::changes(&mut generations, &mut shipped, &assets);
        assert!(again.patches.is_empty() && again.released.is_empty());
        assert_eq!(
            stale.len(),
            1,
            "a whole change stays stale until re-sent and noted"
        );

        let taken = take_all(&mut generations, &mut shipped);
        assert_eq!(taken.len(), 3);
        assert!(shipped.is_empty() && generations.is_empty());
        assert!(shipped.iter().all(|r| r != &kept));
    }
}
