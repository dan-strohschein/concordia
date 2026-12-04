//! `CollisionShape3D` → a collider on its parent body, offset by the shape node's position.

use concordia_interchange::{
    IxCollider, IxComponent, IxShape, IxShapeAxis, ReportCategory, Severity,
};

use super::boolean;
use crate::document::SubResource;
use crate::map::registry::NodeMapper;
use crate::map::value::{number, trs};
use crate::map::view::{MappedNode, NodeView, Resolved};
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
        let offset = offset(node, out);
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
    let resource = match node.resource("shape") {
        Some(Resolved::Internal { resource, .. }) => resource,
        None if node.get("shape").is_none() => {
            out.note(Severity::Info, c, "shape", "shape", "the node has no shape");
            return None;
        }
        Some(Resolved::External { path, .. }) => {
            out.reject(
                c,
                "shape",
                format!("shapes saved as files ({path}) are not read yet"),
            );
            return None;
        }
        None => {
            out.reject(c, "shape", "the shape reference does not resolve");
            return None;
        }
    };
    let geometry = geometry(resource);
    if geometry.is_none() {
        out.reject(
            c,
            "shape",
            format!(
                "{} has no interchange equivalent (boxes, spheres and capsules map)",
                resource.type_name
            ),
        );
    }
    geometry
}

/// Box, sphere and capsule resources, with Godot's defaults.
fn geometry(resource: &SubResource) -> Option<IxShape> {
    let get = |key: &str| {
        resource
            .properties
            .iter()
            .find(|p| p.key == key)
            .map(|p| &p.value)
    };
    let num = |key: &str, default: f64| get(key).map_or(Some(default), number);
    match resource.type_name.as_str() {
        "BoxShape3D" => {
            let size = match get("size") {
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
        _ => None,
    }
}

/// The shape node's position; its rotation and scale can't carry over, and are reported.
fn offset(node: &NodeView<'_>, out: &mut MappedNode) -> [f64; 3] {
    let Some(GodotVariant::Transform3D(v)) = node.get("transform") else {
        return [0.0; 3];
    };
    let Some(t) = trs(v) else {
        return [0.0; 3];
    };
    let turned = t.rotation[..3].iter().any(|q| q.abs() > 1e-6);
    let scaled = t.scale.iter().any(|s| (s - 1.0).abs() > 1e-6);
    if turned || scaled {
        out.note(
            Severity::Approximated,
            ReportCategory::Physics,
            "transform",
            "shape_transform",
            "colliders are offset, not rotated or scaled; the shape's rotation and scale are ignored",
        );
    }
    t.translation
}
