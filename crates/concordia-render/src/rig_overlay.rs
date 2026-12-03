//! The rig overlay (M12 12.13a, R10): control shapes as engine-drawn lines, and the rig debug view
//! (solver chains, pole vectors, targets and reach errors). The shape geometry here is the one
//! source for drawing and for `viewport.pick`'s control hits.

use concordia_anim::{ControlShapeKind, RigView, ViewChain, ViewControl};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};

use crate::View;
use crate::overlay::{
    GizmoBasis, Projector, REACH, RigOverlay, RigPart, disc, distance_to_segment, line, linear,
    square,
};

/// Segments per circle.
const CIRCLE_SEGMENTS: usize = 32;

/// A world-space segment.
type Segment = (Vec3, Vec3);

/// A control's shape as world-space segments (none for a control without one).
pub(crate) fn control_segments(control: &ViewControl) -> Vec<Segment> {
    let Some(shape) = control.shape else {
        return Vec::new();
    };
    let world = control.world();
    local_segments(shape.kind, shape.size)
        .into_iter()
        .map(|(a, b)| (world.transform_point3(a), world.transform_point3(b)))
        .collect()
}

/// A shape of radius `r` about the origin, around (or along) +Y.
fn local_segments(kind: ControlShapeKind, r: f32) -> Vec<Segment> {
    match kind {
        ControlShapeKind::Circle => circle(Vec3::X * r, Vec3::Z * r),
        ControlShapeKind::Sphere => [
            circle(Vec3::X * r, Vec3::Z * r),
            circle(Vec3::X * r, Vec3::Y * r),
            circle(Vec3::Y * r, Vec3::Z * r),
        ]
        .concat(),
        ControlShapeKind::Box => box_edges(r),
        ControlShapeKind::Diamond => diamond(r),
        ControlShapeKind::Arrow => arrow(r),
    }
}

fn circle(u: Vec3, v: Vec3) -> Vec<Segment> {
    let at = |i: usize| {
        let t = i as f32 / CIRCLE_SEGMENTS as f32 * std::f32::consts::TAU;
        u * t.cos() + v * t.sin()
    };
    (0..CIRCLE_SEGMENTS).map(|i| (at(i), at(i + 1))).collect()
}

fn box_edges(r: f32) -> Vec<Segment> {
    let corner = |i: usize| {
        let c = |bit: usize| if i & bit == 0 { -r } else { r };
        Vec3::new(c(1), c(2), c(4))
    };
    (0..8)
        .flat_map(|i| [1, 2, 4].map(|bit| (i, i | bit)))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (corner(a), corner(b)))
        .collect()
}

fn diamond(r: f32) -> Vec<Segment> {
    let ring = [Vec3::X, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z].map(|v| v * r);
    (0..4)
        .flat_map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % 4]);
            [(a, b), (a, Vec3::Y * r), (a, Vec3::NEG_Y * r)]
        })
        .collect()
}

fn arrow(r: f32) -> Vec<Segment> {
    let tip = Vec3::Y * r;
    let base = Vec3::Y * (0.75 * r);
    let head = 0.12 * r;
    let mut out = vec![(Vec3::ZERO, tip)];
    out.extend([Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z].map(|d| (tip, base + d * head)));
    out
}

/// A control's position and its space's axes, for its gizmo.
pub(crate) fn control_frame(control: &ViewControl) -> (Vec3, GizmoBasis) {
    let at = control.world().transform_point3(Vec3::ZERO);
    (at, basis(&control.space))
}

/// The unit axes of `space` (a degenerate axis falls back to the world's).
pub(crate) fn basis(space: &Mat4) -> GizmoBasis {
    [
        space.x_axis.truncate().normalize_or(Vec3::X),
        space.y_axis.truncate().normalize_or(Vec3::Y),
        space.z_axis.truncate().normalize_or(Vec3::Z),
    ]
}

/// One rig's overlay: its chains and pole vectors, then targets and reach errors, then controls.
pub(crate) fn rig_triangles(
    out: &mut Vec<f32>,
    projector: &Projector,
    overlay: &RigOverlay,
    view: &RigView,
    scale: f32,
) {
    if overlay.shows(RigPart::chains) {
        for chain in &view.chains {
            chain_triangles(out, projector, chain, scale);
        }
    }
    if overlay.shows(RigPart::targets) {
        for chain in &view.chains {
            target_triangles(out, projector, chain, scale);
        }
    }
    if overlay.shows(RigPart::controls) {
        for control in &view.controls {
            control_triangles(out, projector, control, scale);
        }
    }
}

fn control_triangles(out: &mut Vec<f32>, projector: &Projector, control: &ViewControl, scale: f32) {
    let Some(shape) = control.shape else {
        return;
    };
    for (a, b) in control_segments(control) {
        if let (Some(a), Some(b)) = (projector.project(a), projector.project(b)) {
            line(out, a, b, 2.0 * scale, shape.color);
        }
    }
}

/// A chain's bones with a dot on each joint, and a line from its middle joint to its pole.
fn chain_triangles(out: &mut Vec<f32>, projector: &Projector, chain: &ViewChain, scale: f32) {
    let color = linear([1.0, 0.55, 0.1]);
    let points: Vec<Option<[f32; 2]>> =
        chain.joints.iter().map(|j| projector.project(*j)).collect();
    for pair in points.windows(2) {
        if let [Some(a), Some(b)] = pair {
            line(out, *a, *b, 3.0 * scale, color);
        }
    }
    for p in points.iter().flatten() {
        disc(out, *p, 4.0 * scale, color);
    }
    let pole_color = linear([0.85, 0.35, 0.95]);
    let mid = chain.joints.get(chain.joints.len() / 2);
    if let (Some(mid), Some(pole)) = (mid, chain.pole)
        && let (Some(a), Some(b)) = (projector.project(*mid), projector.project(pole))
    {
        line(out, a, b, 1.5 * scale, pole_color);
        square(out, b, 3.0 * scale, pole_color);
    }
}

/// A target's cross, green when reached; unreached, a red line from the tip to it.
fn target_triangles(out: &mut Vec<f32>, projector: &Projector, chain: &ViewChain, scale: f32) {
    let Some(target) = projector.project(chain.target) else {
        return;
    };
    let color = match chain.converged {
        true => linear([0.3, 1.0, 0.35]),
        false => linear([1.0, 0.2, 0.2]),
    };
    if !chain.converged
        && let Some(tip) = chain.joints.last().and_then(|t| projector.project(*t))
    {
        line(out, tip, target, 2.0 * scale, color);
    }
    let r = 6.0 * scale;
    let [x, y] = target;
    line(out, [x - r, y - r], [x + r, y + r], 2.0 * scale, color);
    line(out, [x - r, y + r], [x + r, y - r], 2.0 * scale, color);
}

/// A control hit by the pointer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ControlHit {
    /// The character.
    pub(crate) entity: EntityId,
    /// The control's name.
    pub(crate) control: String,
    /// The control's depth along the view direction from the eye.
    pub(crate) depth: f32,
}

/// The nearest drawn control under pixel (x, y) of a `width`×`height` image from `view`: within
/// reach of its outline or inside its on-screen bounds.
pub(crate) fn pick_control(
    rigs: &[RigView],
    view: &View,
    (x, y): (u32, u32),
    (width, height): (u32, u32),
    scale: f32,
) -> Option<ControlHit> {
    let projector = Projector::of(view, width as f32, height as f32)?;
    let pointer = [x as f32 + 0.5, y as f32 + 0.5];
    let forward = (view.target - view.eye).normalize_or_zero();
    rigs.iter()
        .flat_map(|rig| rig.controls.iter().map(move |c| (rig.entity, c)))
        .filter(|(_, c)| hits(&projector, c, pointer, REACH * scale))
        .map(|(entity, c)| ControlHit {
            entity,
            control: c.name.clone(),
            depth: (control_frame(c).0 - view.eye).dot(forward),
        })
        .min_by(|a, b| a.depth.total_cmp(&b.depth))
}

/// Whether `pointer` is within `reach` pixels of the control's outline or inside its bounds.
fn hits(projector: &Projector, control: &ViewControl, pointer: [f32; 2], reach: f32) -> bool {
    let projected: Vec<([f32; 2], [f32; 2])> = control_segments(control)
        .into_iter()
        .filter_map(|(a, b)| Some((projector.project(a)?, projector.project(b)?)))
        .collect();
    if projected.is_empty() {
        return false;
    }
    let near = projected
        .iter()
        .any(|(a, b)| distance_to_segment(pointer, *a, *b) <= reach);
    let (lo, hi) = projected.iter().flat_map(|(a, b)| [a, b]).fold(
        ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
        |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        },
    );
    let inside = (lo[0]..=hi[0]).contains(&pointer[0]) && (lo[1]..=hi[1]).contains(&pointer[1]);
    near || inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_anim::{ControlKind, ControlShape};
    use concordia_scene::builtin::Transform;

    fn id() -> EntityId {
        "01a238a6-53c2-7665-926b-49a0372d8dd7".parse().unwrap()
    }

    fn control(kind: ControlShapeKind, size: f32, at: Vec3) -> ViewControl {
        ViewControl {
            name: "c".into(),
            kind: ControlKind::Transform,
            space: Mat4::from_translation(at),
            value: Transform::default(),
            shape: Some(ControlShape {
                kind,
                size,
                color: [1.0, 1.0, 1.0],
            }),
        }
    }

    fn extent(segments: &[Segment], at: Vec3) -> f32 {
        segments
            .iter()
            .flat_map(|(a, b)| [*a, *b])
            .map(|p| (p - at).abs().max_element())
            .fold(0.0, f32::max)
    }

    #[test]
    fn every_shape_spans_its_size_around_the_control() {
        let at = Vec3::new(1.0, 2.0, 3.0);
        for (kind, edges) in [
            (ControlShapeKind::Circle, CIRCLE_SEGMENTS),
            (ControlShapeKind::Sphere, 3 * CIRCLE_SEGMENTS),
            (ControlShapeKind::Box, 12),
            (ControlShapeKind::Diamond, 12),
            (ControlShapeKind::Arrow, 5),
        ] {
            let segments = control_segments(&control(kind, 0.25, at));
            assert_eq!(segments.len(), edges, "{kind:?}");
            assert!((extent(&segments, at) - 0.25).abs() < 1e-5, "{kind:?}");
        }
    }

    #[test]
    fn a_box_has_its_twelve_edges_over_all_eight_corners() {
        let edges = box_edges(1.0);
        let key = |v: Vec3| v.to_array().map(|c| c as i32);
        let mut seen = std::collections::BTreeSet::new();
        for (a, b) in &edges {
            let d = (*b - *a).abs();
            assert_eq!(
                (d.x + d.y + d.z, d.max_element()),
                (2.0, 2.0),
                "an edge along one axis"
            );
            let (a, b) = (key(*a), key(*b));
            seen.insert(if a < b { (a, b) } else { (b, a) });
        }
        assert_eq!(seen.len(), 12, "twelve distinct edges");
        let corners: std::collections::BTreeSet<_> =
            seen.iter().flat_map(|(a, b)| [*a, *b]).collect();
        assert_eq!(corners.len(), 8, "every corner");
    }

    #[test]
    fn a_control_without_a_shape_is_neither_drawn_nor_picked() {
        let mut c = control(ControlShapeKind::Box, 0.5, Vec3::ZERO);
        c.shape = None;
        assert!(control_segments(&c).is_empty());
        let view = View {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            projection: crate::Projection::Perspective {
                fov_y: 0.9,
                near: 0.1,
                far: 50.0,
            },
        };
        let rig = RigView {
            entity: id(),
            controls: vec![c],
            chains: Vec::new(),
        };
        assert_eq!(pick_control(&[rig], &view, (50, 50), (100, 100), 1.0), None);
    }

    #[test]
    fn the_nearest_control_under_the_pointer_wins() {
        let view = View {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            projection: crate::Projection::Perspective {
                fov_y: 0.9,
                near: 0.1,
                far: 50.0,
            },
        };
        let mut far = control(ControlShapeKind::Box, 0.2, Vec3::new(0.0, 0.0, -1.0));
        far.name = "far".into();
        let mut near = control(ControlShapeKind::Sphere, 0.1, Vec3::new(0.0, 0.0, 1.0));
        near.name = "near".into();
        let rig = RigView {
            entity: id(),
            controls: vec![far, near],
            chains: Vec::new(),
        };
        let hit =
            pick_control(std::slice::from_ref(&rig), &view, (50, 50), (100, 100), 1.0).unwrap();
        assert_eq!((hit.entity, hit.control.as_str()), (id(), "near"));
        assert!((hit.depth - 3.0).abs() < 1e-5, "{hit:?}");
        assert_eq!(pick_control(&[rig], &view, (2, 2), (100, 100), 1.0), None);
    }
}
