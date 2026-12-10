//! The play world's transient assets on the render thread (M21 21.8, ADR-0440): which sent ones
//! were released, which meshes changed only in ranges and textures only in regions (only those
//! bytes are copied), and which must be re-sent whole.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{AssetRef, MeshRange, TextureRegion, TransientAssets};
use concordia_core::transient::TransientId;

use crate::assets::AssetKind;
use crate::thread::TransientChanges;

/// Each sent asset with its kind and the generation sent.
pub(crate) type Generations = BTreeMap<AssetRef, (AssetKind, u64)>;

/// A transient asset's partial update: only these bytes are copied to its GPU copy.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Patch {
    /// A mesh's changed vertex and index ranges.
    Mesh(MeshRange),
    /// The rectangle of a single-mip texture its region updates changed.
    Texture(TextureRegion),
}

/// Compares the transient assets sent (in `generations`) with `assets`: released ones leave
/// `sent` and `generations`; meshes changed only in remembered ranges and textures only in
/// remembered regions become patches (and are noted at their new generation); the rest that
/// changed are returned to re-send whole.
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
                Some(part) => {
                    out.patches.push((reference.clone(), part));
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

/// The partial update bringing asset `id` from `generation` to now, when one does.
fn patch(
    assets: &TransientAssets,
    id: TransientId,
    kind: AssetKind,
    generation: u64,
) -> Option<Patch> {
    match kind {
        AssetKind::Mesh => mesh_patch(assets, id, generation).map(Patch::Mesh),
        AssetKind::Texture => texture_patch(assets, id, generation).map(Patch::Texture),
        _ => None,
    }
}

/// The range update bringing mesh `id` from `generation` to now, when one does.
fn mesh_patch(assets: &TransientAssets, id: TransientId, generation: u64) -> Option<MeshRange> {
    let changes = assets.mesh_changes_since(id, generation)?;
    let mesh = assets.mesh_of(id).ok()?;
    (!changes.is_empty()).then(|| MeshRange::of(mesh, &changes))
}

/// The region update bringing texture `id` from `generation` to now, when one does.
fn texture_patch(
    assets: &TransientAssets,
    id: TransientId,
    generation: u64,
) -> Option<TextureRegion> {
    let changes = assets.texture_changes_since(id, generation)?;
    let texture = assets.texture_of(id).ok()?;
    (!changes.is_empty()).then(|| TextureRegion::of(texture, &changes))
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
            [(ranged.clone(), Patch::Mesh(MeshRange::of(&current, &union)))]
        );
        let Patch::Mesh(patched) = &changes.patches[0].1 else {
            panic!("a mesh patch");
        };
        assert_eq!(patched.positions, range.positions);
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

    fn texture(side: u32) -> TextureData {
        TextureData {
            width: side,
            height: side,
            format: TextureFormat::Rgba8Linear,
            mips: vec![(0..side * side * 4).map(|i| i as u8).collect()],
        }
    }

    fn region(x: u32, y: u32, width: u32, height: u32, value: u8) -> TextureRegion {
        TextureRegion {
            x,
            y,
            width,
            height,
            bytes: vec![value; (width * height * 4) as usize],
        }
    }

    #[test]
    fn region_updates_patch_only_their_rectangle_and_whole_replaces_stay_stale() {
        let mut assets = TransientAssets::default();
        let regioned: AssetRef = assets.create_texture(texture(16), &stamp()).unwrap().into();
        let whole: AssetRef = assets.create_texture(texture(16), &stamp()).unwrap().into();
        let (mut generations, mut shipped) = sent(
            &assets,
            &[
                (regioned.clone(), AssetKind::Texture),
                (whole.clone(), AssetKind::Texture),
            ],
        );
        let id = regioned.transient().unwrap();
        assets.update_texture(id, &region(2, 3, 2, 2, 7)).unwrap();
        assets.update_texture(id, &region(5, 4, 1, 3, 9)).unwrap();
        let w = whole.transient().unwrap();
        assets.update_texture(w, &region(0, 0, 1, 1, 5)).unwrap();
        assets.replace_texture(w, texture(16)).unwrap();

        let (changes, stale) = super::changes(&mut generations, &mut shipped, &assets);
        let current = assets.texture_of(id).unwrap();
        let union = concordia_assets::transient::TextureChanges {
            x: 2,
            y: 3,
            width: 4,
            height: 4,
        };
        let expected = TextureRegion::of(current, &union);
        assert_eq!(
            changes.patches,
            [(regioned.clone(), Patch::Texture(expected.clone()))]
        );
        assert_eq!(
            expected.bytes.len(),
            4 * 4 * 4,
            "only the 4×4 rectangle covering both updates"
        );
        let mut copy = texture(16);
        expected.apply(&mut copy).unwrap();
        assert_eq!(
            &copy, current,
            "the patch brings the sent texture to the current one"
        );
        assert_eq!(stale, [(whole.clone(), AssetKind::Texture)]);
        assert_eq!(generations[&regioned].1, assets.generation(id).unwrap());

        let (again, stale) = super::changes(&mut generations, &mut shipped, &assets);
        assert!(again.patches.is_empty());
        assert_eq!(stale.len(), 1, "a whole replace stays stale until re-sent");
    }
}
