//! Rigid pieces (`PieceRenderer`, M8 8.5b–c): each part is extracted on its own, then the parts
//! of one group join into a single palette, each piece placed by the part that shows it, so a
//! whole breakable is one instance per mesh.

use std::collections::BTreeMap;

use concordia_assets::PieceRenderer;
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;

use crate::{DrawItem, SkinView};

/// The most pieces one palette holds (joint indices are 16-bit).
const MAX_PIECES: u32 = 1 << 16;

/// One part's rigid pieces as extracted (`PieceRenderer`), before its group is joined.
#[derive(Debug, Clone, PartialEq)]
pub struct PieceItems {
    /// The palette it joins: its `PieceRenderer.group`, else itself.
    pub group: EntityId,
    /// Its world matrix.
    pub world: Mat4,
    /// How many pieces the meshes hold.
    pub pieces: u32,
    /// The pieces it shows (all below `pieces`), ascending.
    pub shown: Vec<u32>,
    /// One per mesh, placed at `world`.
    pub draws: Vec<DrawItem>,
}

impl PieceItems {
    /// `r`'s part at `world`, or `None` when it shows nothing or holds too many pieces;
    /// `draw` makes the draw of one of its meshes.
    pub(crate) fn of(
        entity: EntityId,
        world: Mat4,
        r: &PieceRenderer,
        draw: impl Fn(&concordia_assets::MeshRenderer) -> DrawItem,
    ) -> Option<Self> {
        if r.pieces > MAX_PIECES {
            tracing::debug!(target: "concordia::render", %entity, pieces = r.pieces, "too many pieces to draw");
            return None;
        }
        let shown: Vec<u32> = r.shown.iter().copied().filter(|&p| p < r.pieces).collect();
        if r.meshes.is_empty() || shown.is_empty() {
            return None;
        }
        Some(Self {
            group: r.group.unwrap_or(entity),
            world,
            pieces: r.pieces,
            shown,
            draws: r.meshes.iter().map(draw).collect(),
        })
    }
}

/// Joins `parts` (in entity order) into one draw per mesh and one palette per group, both in
/// group order.
pub(crate) fn join(parts: Vec<PieceItems>) -> (Vec<DrawItem>, Vec<SkinView>) {
    let mut groups: BTreeMap<EntityId, Vec<PieceItems>> = BTreeMap::new();
    for part in parts {
        groups.entry(part.group).or_default().push(part);
    }
    let mut draws = Vec::new();
    let mut skins = Vec::with_capacity(groups.len());
    for (group, parts) in groups {
        if let Some((d, skin)) = joined(group, parts) {
            draws.extend(d);
            skins.push(skin);
        }
    }
    (draws, skins)
}

/// One group's draws and palette, in the space of the part showing the most pieces: each
/// piece's matrix takes it from there to its own part, and pieces no part shows collapse to zero.
fn joined(group: EntityId, parts: Vec<PieceItems>) -> Option<(Vec<DrawItem>, SkinView)> {
    let mut parts = parts.into_iter();
    let first = parts.next()?;
    let parts: Vec<PieceItems> = parts.filter(|p| fits(&first, p)).collect();
    let space = invertible(anchor(&first, &parts).world).unwrap_or(Mat4::IDENTITY);
    let to_space = space.inverse();
    let mut palette = vec![Mat4::ZERO; first.pieces as usize];
    let mut place = |part: &PieceItems| {
        let matrix = to_space * part.world;
        for &p in &part.shown {
            palette[p as usize] = matrix;
        }
    };
    place(&first);
    for part in &parts {
        place(part);
    }
    let draws = first
        .draws
        .into_iter()
        .map(|d| DrawItem {
            entity: group,
            world: space,
            skin: Some(group),
            ..d
        })
        .collect();
    let skin = SkinView {
        entity: group,
        world: space,
        palette,
        joints: Vec::new(),
        skeleton: None,
    };
    Some((draws, skin))
}

/// The part that places the group: the one showing the most pieces (the first on a tie). GI
/// places a group's whole mesh at its draws' world without reading the palette (M9's distance
/// fields, ray-tracing proxies and surface cache cards), so this keeps it where most of the mesh
/// is, and still while debris flies off (the M8 quarry's dark pop).
fn anchor<'a>(first: &'a PieceItems, rest: &'a [PieceItems]) -> &'a PieceItems {
    rest.iter().fold(first, |best, p| {
        if p.shown.len() > best.shown.len() {
            p
        } else {
            best
        }
    })
}

/// `matrix` when it can be inverted (a part scaled to nothing can't hold the group's space).
fn invertible(matrix: Mat4) -> Option<Mat4> {
    let det = matrix.determinant();
    (det.is_finite() && det.abs() > f32::EPSILON).then_some(matrix)
}

/// Whether `part` draws the same meshes and pieces as its group's first part (else it is
/// skipped: one palette can't hold both).
fn fits(first: &PieceItems, part: &PieceItems) -> bool {
    let same = part.pieces == first.pieces
        && part.draws.len() == first.draws.len()
        && part
            .draws
            .iter()
            .zip(&first.draws)
            .all(|(a, b)| a.mesh == b.mesh);
    if !same {
        tracing::debug!(target: "concordia::render", group = %first.group, part = %part.draws.first().map_or(first.group, |d| d.entity), "a part's meshes differ from its group's");
    }
    same
}
