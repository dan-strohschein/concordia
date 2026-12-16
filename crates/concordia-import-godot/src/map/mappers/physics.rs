//! Physics objects: layer and mask bits, bodies and areas.

use concordia_interchange::{
    IxBody, IxBodyKind, IxComponent, IxOverlapEvents, ReportCategory, Severity,
};

use super::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::view::{CollisionBits, MappedNode, NodeView};

/// `RigidBody3D.linear_damp_mode`: `DAMP_MODE_REPLACE`.
const DAMP_REPLACE: i64 = 1;

/// `CollisionObject3D`: `collision_layer` and `collision_mask`.
pub(crate) struct CollisionObject;

impl NodeMapper for CollisionObject {
    fn name(&self) -> &'static str {
        "collision_object"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let c = ReportCategory::Physics;
        let mut bits = |key: &str| {
            let v = int(node, out, c, key, 1);
            u32::try_from(v).unwrap_or_else(|_| {
                out.reject(c, key, format!("{key} {v} is not a 32-bit mask; 1 is used"));
                1
            })
        };
        let layer = bits("collision_layer");
        let mask = bits("collision_mask");
        out.collision = Some(CollisionBits { layer, mask });
    }
}

/// Static, animatable, rigid and character bodies.
pub(crate) struct Body;

impl NodeMapper for Body {
    fn name(&self) -> &'static str {
        "body"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let kind = match node.type_name {
            "StaticBody3D" => IxBodyKind::Static,
            "AnimatableBody3D" => IxBodyKind::Kinematic,
            "RigidBody3D" => IxBodyKind::Dynamic,
            "CharacterBody3D" => IxBodyKind::Character,
            other => {
                out.note(
                    Severity::Dropped,
                    ReportCategory::Physics,
                    "",
                    "body_type",
                    format!("{other} is not a body type the body mapper knows"),
                );
                return;
            }
        };
        let body = match kind {
            IxBodyKind::Dynamic => rigid(node, out),
            _ => still(kind),
        };
        out.components.push(IxComponent::RigidBody(body));
    }
}

/// A body with no simulation settings.
fn still(kind: IxBodyKind) -> IxBody {
    IxBody {
        kind,
        mass: None,
        linear_damping: 0.0,
        angular_damping: 0.0,
        gravity_scale: 1.0,
        ccd: false,
    }
}

/// A `RigidBody3D`: Godot's damping combines with the project default unless replaced
/// (written explicitly, D12).
fn rigid(node: &NodeView<'_>, out: &mut MappedNode) -> IxBody {
    let c = ReportCategory::Physics;
    let defaults = node.ctx.physics;
    let mut damp = |key: &str, mode: &str, default: f64| {
        let own = float(node, out, c, key, 0.0);
        match int(node, out, c, mode, 0) {
            DAMP_REPLACE => own,
            _ => own + default,
        }
    };
    let linear_damping = damp("linear_damp", "linear_damp_mode", defaults.linear_damp);
    let angular_damping = damp("angular_damp", "angular_damp_mode", defaults.angular_damp);
    IxBody {
        kind: IxBodyKind::Dynamic,
        mass: Some(float(node, out, c, "mass", 1.0)),
        linear_damping,
        angular_damping,
        gravity_scale: float(node, out, c, "gravity_scale", 1.0),
        ccd: boolean(node, out, c, "continuous_cd", false),
    }
}

/// `Area3D`: a kinematic body whose shapes are sensors, reporting overlaps (M21 21.38: its
/// `body_entered`/`area_entered` signals and overlap lists; `monitoring` and `monitorable`,
/// both true by default).
pub(crate) struct Area;

impl NodeMapper for Area {
    fn name(&self) -> &'static str {
        "area"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let c = ReportCategory::Physics;
        out.components
            .push(IxComponent::RigidBody(still(IxBodyKind::Kinematic)));
        let events = IxOverlapEvents {
            monitoring: boolean(node, out, c, "monitoring", true),
            monitorable: boolean(node, out, c, "monitorable", true),
        };
        out.components.push(IxComponent::OverlapEvents(events));
    }
}
