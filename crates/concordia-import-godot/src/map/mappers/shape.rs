//! `CollisionShape3D` → a collider on its parent body, offset by the shape node's position.

use concordia_interchange::{
    IxCollider, IxComponent, IxShape, IxShapeAxis, ReportCategory, Severity,
};

use super::boolean;
use crate::map::registry::NodeMapper;
use crate::map::value::{number, trs};
use crate::map::view::{MappedNode, NodeView, Resolved, ResourceView};
use crate::text::GodotVariant;

/// Maps `CollisionShape3D`.
pub(crate) struct CollisionShape;

impl NodeMapper for CollisionShape {
    fn name(&self) -> &'static str {
        "collision_shape"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let c = ReportCategory::Physics;
        if boolean(node, out, c, "disabled", false) {
            out.reject(c, "shape", "the shape is disabled; no collider is added");
            return;
        }
        let parent = node.parent_type.unwrap_or("");
        if !node.ctx.is_a(parent, "CollisionObject3D") {
            out.reject(
                c,
                "shape",
                format!("the parent ({parent}) is not a body or area; the shape does nothing"),
            );
            return;
        }
        let Some(shape) = shape(node, out) else {
            return;
        };
        let (offset, scale) = placement(node, out);
        let shape = scaled(shape, scale, out);
        out.parent_components
            .push(IxComponent::Collider(IxCollider {
                shape,
                offset,
                is_sensor: node.ctx.is_a(parent, "Area3D"),
                material: None,
            }));
    }
}

/// The shape resource as interchange geometry (rejected if it isn't one that maps).
fn shape(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxShape> {
    let c = ReportCategory::Physics;
    let resolved = match node.resource("shape") {
        Some(r) => r,
        None if node.get("shape").is_none() => {
            out.note(Severity::Info, c, "shape", "shape", "the node has no shape");
            return None;
        }
        None => {
            out.reject(c, "shape", "the shape reference does not resolve");
            return None;
        }
    };
    let Some(resource) = node.ctx.load(&resolved) else {
        let what = match &resolved {
            Resolved::External { path, .. } => path.to_string(),
            Resolved::Internal { resource, .. } => resource.id.clone(),
        };
        out.reject(
            c,
            "shape",
            format!("{what} could not be read (a .tres or .res shape file that did not parse)"),
        );
        return None;
    };
    let geometry = geometry(&resource, out);
    if geometry.is_none() {
        out.reject(
            c,
            "shape",
            format!(
                "{} {} has no collider equivalent or holds bad values",
                resource.type_name,
                resource.id()
            ),
        );
    }
    geometry
}

/// Every Godot 3D shape as interchange geometry, with Godot's defaults; the ones the engine
/// has no shape for are approximated and reported.
fn geometry(resource: &ResourceView<'_>, out: &mut MappedNode) -> Option<IxShape> {
    let num = |key: &str, default: f64| resource.get(key).map_or(Some(default), number);
    let approximated = |out: &mut MappedNode, message: String| {
        out.note(
            Severity::Approximated,
            ReportCategory::Physics,
            "shape",
            "shape",
            message,
        );
    };
    match resource.type_name {
        "BoxShape3D" => {
            let size = match resource.get("size") {
                None => [1.0; 3],
                Some(GodotVariant::Vector3(v)) => *v,
                Some(_) => return None,
            };
            Some(IxShape::Box {
                half_extents: size.map(|s| s / 2.0),
            })
        }
        "SphereShape3D" => Some(IxShape::Sphere {
            radius: num("radius", 0.5)?,
        }),
        "CapsuleShape3D" => {
            let radius = num("radius", 0.5)?;
            let height = num("height", 2.0)?;
            Some(IxShape::Capsule {
                radius,
                half_height: (height / 2.0 - radius).max(0.0),
                axis: IxShapeAxis::Y,
            })
        }
        "CylinderShape3D" => Some(IxShape::Cylinder {
            radius: num("radius", 0.5)?,
            half_height: num("height", 2.0)? / 2.0,
            axis: IxShapeAxis::Y,
        }),
        "ConvexPolygonShape3D" => match resource.get("points") {
            Some(GodotVariant::PackedVector3Array(points)) if !points.is_empty() => {
                Some(IxShape::ConvexPoints {
                    points: points.clone(),
                })
            }
            _ => None,
        },
        "ConcavePolygonShape3D" => match resource.get("data") {
            Some(GodotVariant::PackedVector3Array(soup)) => triangle_soup(soup),
            _ => None,
        },
        "HeightMapShape3D" => heightmap(resource),
        "WorldBoundaryShape3D" => {
            approximated(
                out,
                format!(
                    "an infinite plane becomes a {WORLD_BOUNDARY_SIZE} m square box {} m thick at \
                     the node, facing up (its plane's normal and distance are not applied)",
                    2.0 * WORLD_BOUNDARY_HALF_THICKNESS
                ),
            );
            let half = WORLD_BOUNDARY_SIZE / 2.0;
            Some(IxShape::Box {
                half_extents: [half, WORLD_BOUNDARY_HALF_THICKNESS, half],
            })
        }
        "SeparationRayShape3D" => {
            let length = num("length", 1.0)?;
            approximated(
                out,
                format!(
                    "a separation ray becomes a {} m radius capsule along Z, {length} m long and \
                     centred on the node; it collides instead of separating",
                    RAY_RADIUS
                ),
            );
            Some(IxShape::Capsule {
                radius: RAY_RADIUS,
                half_height: (length / 2.0).max(0.0),
                axis: IxShapeAxis::Z,
            })
        }
        _ => None,
    }
}

/// The square an infinite `WorldBoundaryShape3D` becomes, in metres.
const WORLD_BOUNDARY_SIZE: f64 = 2000.0;
const WORLD_BOUNDARY_HALF_THICKNESS: f64 = 0.5;
/// The radius of the capsule a `SeparationRayShape3D` becomes.
const RAY_RADIUS: f64 = 0.05;

/// A `ConcavePolygonShape3D`'s triangle soup (three vertices a face). Godot winds front faces
/// clockwise; the engine winds them counter-clockwise, so each face is flipped.
fn triangle_soup(soup: &[[f64; 3]]) -> Option<IxShape> {
    if soup.is_empty() || !soup.len().is_multiple_of(3) {
        return None;
    }
    let faces = u32::try_from(soup.len() / 3).ok()?;
    Some(IxShape::Triangles {
        vertices: soup.to_vec(),
        indices: (0..faces).map(|f| [3 * f, 3 * f + 2, 3 * f + 1]).collect(),
    })
}

/// A `HeightMapShape3D`: a `map_width` × `map_depth` grid of heights one metre apart, centred
/// on the node, as triangles facing up.
fn heightmap(resource: &ResourceView<'_>) -> Option<IxShape> {
    let size = |key: &str| match resource.get(key) {
        None => Some(2),
        Some(GodotVariant::Int(i)) => u32::try_from(*i).ok().filter(|n| *n >= 2),
        Some(_) => None,
    };
    let (w, d) = (size("map_width")?, size("map_depth")?);
    let heights: Vec<f64> = match resource.get("map_data") {
        None => vec![0.0; (w * d) as usize],
        Some(GodotVariant::PackedFloat32Array(h)) => h.iter().map(|v| f64::from(*v)).collect(),
        Some(GodotVariant::PackedFloat64Array(h)) => h.clone(),
        Some(_) => return None,
    };
    if heights.len() != (w * d) as usize || !heights.iter().all(|h| h.is_finite()) {
        return None;
    }
    let (cx, cz) = (f64::from(w - 1) / 2.0, f64::from(d - 1) / 2.0);
    let vertices = (0..d)
        .flat_map(|z| (0..w).map(move |x| (x, z)))
        .map(|(x, z)| {
            [
                f64::from(x) - cx,
                heights[(z * w + x) as usize],
                f64::from(z) - cz,
            ]
        })
        .collect();
    let at = |x: u32, z: u32| z * w + x;
    let indices = (0..d - 1)
        .flat_map(|z| (0..w - 1).map(move |x| (x, z)))
        .flat_map(|(x, z)| {
            let (a, b, c, e) = (at(x, z), at(x + 1, z), at(x, z + 1), at(x + 1, z + 1));
            [[a, c, b], [b, c, e]]
        })
        .collect();
    Some(IxShape::Triangles { vertices, indices })
}

/// The shape node's position and scale; its rotation can't carry over, and is reported.
fn placement(node: &NodeView<'_>, out: &mut MappedNode) -> ([f64; 3], [f64; 3]) {
    let unmoved = ([0.0; 3], [1.0; 3]);
    let Some(GodotVariant::Transform3D(v)) = node.get("transform") else {
        return unmoved;
    };
    let Some(t) = trs(v) else {
        return unmoved;
    };
    if t.rotation[..3].iter().any(|q| q.abs() > 1e-6) {
        out.note(
            Severity::Approximated,
            ReportCategory::Physics,
            "transform",
            "shape_transform",
            "colliders are offset and scaled, not rotated; the shape's rotation is ignored",
        );
    }
    (t.translation, t.scale)
}

/// `shape` with the shape node's `scale` baked into its sizes (M21 21.73; Unreal scales a body's
/// shape elements by the component's scale). Boxes, hulls and triangles scale exactly; a sphere,
/// capsule or cylinder scaled unevenly across its round section takes the largest factor there
/// (reported), and a mesh or heightfield shape keeps its size (reported).
fn scaled(shape: IxShape, scale: [f64; 3], out: &mut MappedNode) -> IxShape {
    if scale.iter().all(|s| (s - 1.0).abs() <= 1e-6) {
        return shape;
    }
    let s = scale.map(f64::abs);
    let by = |p: [f64; 3]| [p[0] * scale[0], p[1] * scale[1], p[2] * scale[2]];
    let even = |a: f64, b: f64| (a - b).abs() <= 1e-6;
    let (shape, inexact) = match shape {
        IxShape::Box { half_extents } => (
            IxShape::Box {
                half_extents: [0, 1, 2].map(|i| half_extents[i] * s[i]),
            },
            None,
        ),
        IxShape::Sphere { radius } => (
            IxShape::Sphere {
                radius: radius * s[0].max(s[1]).max(s[2]),
            },
            (!(even(s[0], s[1]) && even(s[1], s[2])))
                .then_some("a sphere scaled unevenly takes its largest scale"),
        ),
        IxShape::Capsule {
            radius,
            half_height,
            axis,
        } => {
            let (along, across, round) = axial(s, axis);
            let r = radius * across;
            (
                IxShape::Capsule {
                    radius: r,
                    half_height: ((half_height + radius) * along - r).max(0.0),
                    axis,
                },
                (!(round && even(along, across)))
                    .then_some("a capsule scaled unevenly keeps round caps sized by its largest cross-section scale"),
            )
        }
        IxShape::Cylinder {
            radius,
            half_height,
            axis,
        } => {
            let (along, across, round) = axial(s, axis);
            (
                IxShape::Cylinder {
                    radius: radius * across,
                    half_height: half_height * along,
                    axis,
                },
                (!round).then_some("a cylinder scaled unevenly across takes the larger scale"),
            )
        }
        IxShape::ConvexPoints { points } => (
            IxShape::ConvexPoints {
                points: points.into_iter().map(by).collect(),
            },
            None,
        ),
        IxShape::Triangles { vertices, indices } => {
            let mirrored = scale.iter().filter(|v| **v < 0.0).count() % 2 == 1;
            let indices = if mirrored {
                indices.into_iter().map(|[a, b, c]| [a, c, b]).collect()
            } else {
                indices
            };
            (
                IxShape::Triangles {
                    vertices: vertices.into_iter().map(by).collect(),
                    indices,
                },
                None,
            )
        }
        other => (
            other,
            Some("this shape keeps its size; the node's scale is ignored"),
        ),
    };
    if let Some(why) = inexact {
        out.note(
            Severity::Approximated,
            ReportCategory::Physics,
            "transform",
            "shape_scale",
            format!("the shape node's scale {scale:?} is baked into the shape: {why}"),
        );
    }
    shape
}

/// The scale along `axis`, the largest across it, and whether the two across are equal.
fn axial(s: [f64; 3], axis: IxShapeAxis) -> (f64, f64, bool) {
    let i = match axis {
        IxShapeAxis::X => 0,
        IxShapeAxis::Y => 1,
        IxShapeAxis::Z => 2,
    };
    let (a, b) = (s[(i + 1) % 3], s[(i + 2) % 3]);
    (s[i], a.max(b), (a - b).abs() <= 1e-6)
}
