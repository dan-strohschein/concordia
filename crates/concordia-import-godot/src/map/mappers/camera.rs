//! `Camera3D` → a perspective or orthographic camera.

use concordia_interchange::{IxCamera, IxComponent, IxProjection, ReportCategory, Severity};

use super::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};

/// `Camera3D.projection` values.
const PERSPECTIVE: i64 = 0;
const ORTHOGONAL: i64 = 1;
/// `Camera3D.keep_aspect`: `KEEP_WIDTH`.
const KEEP_WIDTH: i64 = 0;

/// Maps `Camera3D`.
pub(crate) struct Camera;

impl NodeMapper for Camera {
    fn name(&self) -> &'static str {
        "camera"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let c = ReportCategory::Camera;
        let near = float(node, out, c, "near", 0.05);
        let far = float(node, out, c, "far", 4000.0);
        if int(node, out, c, "keep_aspect", 1) == KEEP_WIDTH {
            out.note(
                Severity::Approximated,
                c,
                "keep_aspect",
                "keep_aspect",
                "KEEP_WIDTH makes Godot's fov and size horizontal; engine cameras keep the \
                 height, so they are used as vertical",
            );
        }
        let projection = match int(node, out, c, "projection", PERSPECTIVE) {
            PERSPECTIVE => IxProjection::Perspective {
                fov_y: float(node, out, c, "fov", 75.0).to_radians(),
                near,
                far,
            },
            ORTHOGONAL => IxProjection::Orthographic {
                height: float(node, out, c, "size", 1.0),
                near,
                far,
            },
            _ => {
                out.reject(
                    c,
                    "projection",
                    "frustum projections are not mapped; the camera is not imported",
                );
                return;
            }
        };
        let current = boolean(node, out, c, "current", false);
        out.components.push(IxComponent::Camera(IxCamera {
            projection,
            priority: i32::from(current),
            post: None,
        }));
    }
}
