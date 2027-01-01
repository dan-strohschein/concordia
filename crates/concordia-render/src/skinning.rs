//! Skinned draws in one frame: the joint palette buffer, and where each draw is placed (world
//! matrix, object-space bounds and its instance's skin row).

use std::collections::BTreeMap;

use concordia_anim::{JointBounds, skinned_bounds};
use concordia_assets::AssetRef;
use concordia_core::math::{Mat4, Vec3};

use crate::frame::push_rows;
use crate::gpu::GpuMesh;
use crate::kinds::PerKind;
use crate::motion::MotionHistory;
use crate::{DrawItem, RenderWorld, SkinView};

/// Where one draw goes this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    /// World matrix (a skinned draw takes its posed entity's).
    pub(crate) world: Mat4,
    /// Object-space bounds (posed when skinned).
    pub(crate) bounds: (Vec3, Vec3),
    /// The instance's skin row: first palette matrix and joint count (0: unskinned).
    pub(crate) skin: [u32; 4],
    /// The first matrix of last frame's palette (motion vectors; the current one without it), or
    /// a garment's last frame positions + 1 (`cloth::place`).
    pub(crate) prev_first: u32,
    /// Index into `RenderWorld::skins` when skinned.
    pub(crate) pose: Option<usize>,
}

/// Every draw's placement and the palette rows (four `float4` columns per matrix).
pub(crate) struct SkinFrame {
    pub(crate) placements: Vec<Placement>,
    pub(crate) palette: Vec<u8>,
    /// Skinned meshes drawn at their bind pose because they can't be skinned with their palette.
    pub(crate) refused: Vec<AssetRef>,
}

impl SkinFrame {
    /// Places `world`'s draws, whose uploaded meshes are `meshes`.
    /// `history` holds the pose owners' palettes last frame (motion vectors).
    pub(crate) fn new(
        world: &RenderWorld,
        meshes: &PerKind<'_, &GpuMesh>,
        bounds: &BTreeMap<AssetRef, JointBounds>,
        history: &MotionHistory,
    ) -> Self {
        let (palette, firsts) = palette_rows(&world.skins, history);
        let place = |item: usize| {
            let (d, mesh) = (&world.draws[item], meshes[item]);
            let unskinned = Placement {
                world: d.world,
                bounds: mesh.aabb,
                skin: [0; 4],
                prev_first: 0,
                pose: None,
            };
            let pose = d.skin.and_then(|owner| pose_of(world, owner));
            let posed = pose.and_then(|i| {
                let placed = skinned(d, mesh, bounds, &world.skins[i], firsts[i])?;
                Some(Placement {
                    pose: Some(i),
                    ..placed
                })
            });
            culled_as(posed.unwrap_or(unskinned), d.cull.as_ref())
        };
        let placements = concordia_core::wide::collect(world.draws.len(), place);
        // Nothing is refused where nothing is posed.
        let posable = if world.skins.is_empty() {
            0
        } else {
            placements.len()
        };
        let refused = concordia_core::wide::filter_map(posable, |i| {
            let d = &world.draws[i];
            let posed = || d.skin.is_some_and(|s| pose_of(world, s).is_some());
            (placements[i].pose.is_none() && posed()).then(|| d.mesh.clone())
        });
        Self {
            placements,
            palette,
            refused,
        }
    }
}

/// Grows each draw's bounds by how far its material's World Position Offset may move a vertex
/// (`displaced` says which materials do; `reach` gives it for an instance's largest axis scale and its mesh's radius, in
/// world units; M21 21.13, 21.84), so culling, shadow fitting and shadow-page binning never lose
/// a displaced surface.
pub(crate) fn pad_displaced(
    placements: &mut [Placement],
    world: &RenderWorld,
    displaced: &PerKind<'_, bool>,
    reach: &dyn Fn(&AssetRef, f32, f32) -> Option<f32>,
) {
    if !displaced.answers().contains(&true) {
        return;
    }
    let draws = placements.iter_mut().zip(&world.draws).enumerate();
    for (_, (placed, draw)) in draws.filter(|(item, _)| displaced[*item]) {
        let (scale, radius) = (
            crate::cull::max_scale(&placed.world),
            crate::cull::radius(placed.bounds),
        );
        if let Some(reach) = reach(&draw.material, scale, radius).filter(|r| *r > 0.0) {
            placed.bounds = padded(placed.bounds, &placed.world, reach);
        }
    }
}

/// `placed` with its bounds as its entity's `CullBounds` say (M21 21.100; Godot's
/// `extra_cull_margin` and `custom_aabb`), else as placed.
fn culled_as(placed: Placement, cull: Option<&concordia_render_types::CullBounds>) -> Placement {
    match cull {
        Some(c) => Placement {
            bounds: c.apply(placed.bounds),
            ..placed
        },
        None => placed,
    }
}

/// Object-space `bounds` grown so that, placed by `world`, they reach `reach` further in every
/// world direction (the object's smallest axis scale sets the object-space pad).
fn padded((lo, hi): (Vec3, Vec3), world: &Mat4, reach: f32) -> (Vec3, Vec3) {
    let scale = [world.x_axis, world.y_axis, world.z_axis]
        .map(|a| a.truncate().length())
        .into_iter()
        .fold(f32::INFINITY, f32::min);
    let pad = reach / scale.max(1.0e-6);
    match pad.is_finite() {
        true => (lo - Vec3::splat(pad), hi + Vec3::splat(pad)),
        false => (lo, hi),
    }
}

/// The index of `owner`'s pose in `world.skins` (sorted by entity).
fn pose_of(world: &RenderWorld, owner: concordia_core::id::EntityId) -> Option<usize> {
    world.skins.binary_search_by_key(&owner, |s| s.entity).ok()
}

/// A skinned placement, or `None` when the mesh lacks streams or joints the palette has.
fn skinned(
    draw: &DrawItem,
    mesh: &GpuMesh,
    bounds: &BTreeMap<AssetRef, JointBounds>,
    pose: &SkinView,
    (first, prev_first): (u32, u32),
) -> Option<Placement> {
    let count = u32::try_from(pose.palette.len()).ok()?;
    if mesh.joint_count == 0 || mesh.joint_count > count {
        return None;
    }
    let bounds = visible_bounds(bounds.get(&draw.mesh)?, &pose.palette)?;
    Some(Placement {
        world: pose.world,
        bounds,
        skin: [first, count, 0, 0],
        prev_first,
        pose: None,
    })
}

/// The skinned bounds of the joints a zero matrix doesn't hide (rigid pieces a part doesn't hold;
/// an affine skinning matrix is never zero). All hidden: an empty box at the origin.
fn visible_bounds(boxes: &JointBounds, palette: &[Mat4]) -> Option<(Vec3, Vec3)> {
    let hidden = |j: usize| palette.get(j) == Some(&Mat4::ZERO);
    if !(0..boxes.len()).any(hidden) {
        return skinned_bounds(boxes, palette);
    }
    let visible: JointBounds = boxes
        .iter()
        .enumerate()
        .map(|(j, b)| b.filter(|_| !hidden(j)))
        .collect();
    skinned_bounds(&visible, palette).or(Some((Vec3::ZERO, Vec3::ZERO)))
}

/// Every palette's matrices as rows, then each last-frame palette `history` has (of the same
/// length; at least one matrix, so the buffer is never empty), and each pose's (first matrix,
/// first previous matrix): the previous is the current one without a last frame.
fn palette_rows(skins: &[SkinView], history: &MotionHistory) -> (Vec<u8>, Vec<(u32, u32)>) {
    let mut rows = Vec::new();
    let mut push = |palette: &[Mat4]| {
        for m in palette {
            push_rows(&mut rows, &[m.x_axis, m.y_axis, m.z_axis, m.w_axis]);
        }
    };
    let mut current = Vec::with_capacity(skins.len());
    let mut next = 0u32;
    for skin in skins {
        current.push(next);
        push(&skin.palette);
        next += skin.palette.len() as u32;
    }
    let mut firsts = Vec::with_capacity(skins.len());
    for (skin, first) in skins.iter().zip(current) {
        match history
            .previous_palette(skin.entity)
            .filter(|p| p.len() == skin.palette.len())
        {
            Some(palette) => {
                firsts.push((first, next));
                push(palette);
                next += palette.len() as u32;
            }
            None => firsts.push((first, first)),
        }
    }
    if rows.is_empty() {
        let m = Mat4::IDENTITY;
        push_rows(&mut rows, &[m.x_axis, m.y_axis, m.z_axis, m.w_axis]);
    }
    (rows, firsts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};

    fn pose(entity: EntityId, joints: usize, x: f32) -> SkinView {
        let joint = |i: usize| concordia_anim::Joint {
            name: format!("j{i}"),
            parent: i.checked_sub(1),
            offset: Mat4::IDENTITY,
            rest: Default::default(),
            inverse_bind: Mat4::IDENTITY,
        };
        let skeleton = concordia_anim::Skeleton::new((0..joints).map(joint).collect()).unwrap();
        SkinView {
            entity,
            world: Mat4::IDENTITY,
            palette: vec![Mat4::from_translation(Vec3::new(x, 0.0, 0.0)); joints],
            joints: Vec::new(),
            skeleton: Some(std::sync::Arc::new(skeleton)),
        }
    }

    /// M21 21.84 fidelity: an offset in the mesh's own units (Godot's model-space `VERTEX`) on a
    /// node scaled 3 moves a vertex 3 times as far in the world. Read as world units (before),
    /// the padded box missed the moved vertex by 1 m; the instance's own reach holds it.
    #[test]
    fn a_scaled_instance_pads_by_its_own_reach() {
        use concordia_material_graph::{OffsetScaling, OffsetSpace};
        let bounds = (Vec3::splat(-0.5), Vec3::splat(0.5));
        let world = Mat4::from_scale(Vec3::splat(3.0));
        // The corner moved 0.5 up in the mesh's units: object y 1.0, world y 3.0.
        let moved = Vec3::new(0.5, 1.0, 0.5);
        let object = OffsetScaling {
            space: OffsetSpace::Object,
            per_radius: 0.0,
        };
        let scale = crate::cull::max_scale(&world);
        let radius = crate::cull::radius(bounds);
        let before = padded(bounds, &world, 0.5);
        assert!(
            (moved.y - before.1.y - 1.0 / 3.0).abs() < 1e-5,
            "a third short: {before:?}"
        );
        let reach = object.reach(0.5, scale, radius);
        assert!((reach - 1.5).abs() < 1e-5, "{reach}");
        let after = padded(bounds, &world, reach);
        assert!(moved.cmple(after.1).all(), "{after:?}");
        // A billboard of this mesh: twice its radius times the scale.
        let billboard = OffsetScaling {
            space: OffsetSpace::Billboard,
            per_radius: 2.0,
        };
        let reach = billboard.reach(0.0, scale, radius);
        assert!((reach - 2.0 * radius * 3.0).abs() < 1e-4, "{reach}");
    }

    /// Placed bounds grow by the offset's reach in world units, whatever the object's scale and
    /// rotation (M21 21.13).
    #[test]
    fn padding_reaches_the_offset_in_world_space() {
        let bounds = (Vec3::splat(-0.5), Vec3::splat(0.5));
        let world = Mat4::from_scale_rotation_translation(
            Vec3::new(4.0, 2.0, 8.0),
            concordia_core::math::Quat::from_rotation_y(0.7),
            Vec3::new(3.0, 0.0, -1.0),
        );
        let (lo, hi) = padded(bounds, &world, 1.0);
        assert_eq!(lo, Vec3::splat(-1.0), "1 m over the smallest scale (2)");
        assert_eq!(hi, Vec3::splat(1.0));
        // Every world point within 1 m of the placed box lies in the padded one.
        let corner = world.transform_point3(Vec3::splat(0.5));
        let reached = world
            .inverse()
            .transform_point3(corner + Vec3::new(0.0, 1.0, 0.0));
        assert!(
            reached.cmple(hi).all() && reached.cmpge(lo).all(),
            "{reached:?}"
        );
        let flat = Mat4::from_scale(Vec3::new(1.0, 0.0, 1.0));
        let (_, wide) = padded(bounds, &flat, 1.0);
        assert!(
            wide.is_finite() && wide.x > 1.0e5,
            "a flattened axis pads wide: {wide:?}"
        );
    }

    #[test]
    fn previous_palettes_follow_the_current_ones_when_their_length_matches() {
        let mut ids = DeterministicIdGen::new(3);
        let (a, b): (EntityId, EntityId) = (ids.next_id().unwrap(), ids.next_id().unwrap());
        let mut history = MotionHistory::default();
        let (_, firsts) = palette_rows(&[pose(a, 2, 1.0), pose(b, 3, 1.0)], &history);
        assert_eq!(
            firsts,
            [(0, 0), (2, 2)],
            "no last frame: the current palettes"
        );
        history.advance(
            (0, |_| unreachable!("no draws")),
            [(a, vec![Mat4::IDENTITY; 2]), (b, vec![Mat4::IDENTITY; 4])],
            Mat4::IDENTITY,
        );
        let (rows, firsts) = palette_rows(&[pose(a, 2, 1.0), pose(b, 3, 1.0)], &history);
        assert_eq!(
            firsts,
            [(0, 5), (2, 2)],
            "b's last palette had 4 joints, not 3"
        );
        assert_eq!(
            rows.len(),
            7 * 64,
            "5 current matrices, then a's 2 previous"
        );
    }
}
