//! `MultiMeshInstance3D` → an instanced mesh (M21 21.11): its `MultiMesh` resource's mesh (a
//! model's, an `ArrayMesh` or a primitive; further surfaces draw on children), and each instance
//! read from the saved `buffer` (Godot 4: 12 floats of transform per instance, then 4 of colour
//! with `use_colors`, then 4 of custom data with `use_custom_data`). Godot's public `MultiMesh`
//! documentation gives the layout.

use concordia_interchange::{IxComponent, IxTrs, ReportCategory, Severity};
use glam::{DMat4, DQuat, DVec3};

use super::mesh::{cast_shadows, drawn_materials, mesh_at};
use crate::map::registry::NodeMapper;
use crate::map::value::trs;
use crate::map::view::{MappedNode, NodeView};
use crate::map::world::res::Res;
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Component;

/// `MultiMesh.TRANSFORM_3D`.
const TRANSFORM_3D: i64 = 1;

/// How far a decomposed transform may move a basis entry before it counts as sheared.
const SHEAR_TOLERANCE: f64 = 1e-4;

/// Maps `MultiMeshInstance3D`.
pub(crate) struct MultiMeshInstance;

impl NodeMapper for MultiMeshInstance {
    fn name(&self) -> &'static str {
        "multimesh_instance"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(multi) = Res::of_node(node, "multimesh") else {
            if node.get("multimesh").is_some() {
                out.reject(C, "multimesh", "names no MultiMesh resource");
            }
            return;
        };
        let Some(layout) = Layout::of(&multi, out) else {
            return;
        };
        let Some(buffer) = buffer(&multi, &layout, out) else {
            return;
        };
        let given = multi.get("mesh").is_some();
        let Some(drawn) = mesh_at(multi.resolved("mesh"), given, multi.ctx(), out) else {
            out.reject(
                C,
                "multimesh",
                "its MultiMesh has no mesh; nothing is drawn",
            );
            return;
        };
        let materials = drawn_materials(node, &drawn, out);
        let visible = u32::try_from(multi.int("visible_instance_count", -1)).ok();
        let cast_shadows = cast_shadows(node, out);
        out.components.push(IxComponent::InstancedMesh {
            mesh: drawn.mesh,
            materials,
            instances: buffer.transforms,
            colors: buffer.colors,
            custom: buffer.custom,
            cast_shadows,
            visible,
        });
    }
}

/// What each instance holds in the buffer.
struct Layout {
    count: usize,
    colors: bool,
    custom: bool,
}

impl Layout {
    /// The MultiMesh's layout; `None` (rejected) for 2D transforms or a negative count.
    fn of(multi: &Res<'_>, out: &mut MappedNode) -> Option<Self> {
        if multi.int("transform_format", 0) != TRANSFORM_3D {
            out.reject(
                C,
                "multimesh",
                "a 2D-transform MultiMesh (TRANSFORM_2D) is not drawn in 3D",
            );
            return None;
        }
        let count = usize::try_from(multi.int("instance_count", 0)).ok();
        let Some(count) = count else {
            out.reject(C, "multimesh", "a negative instance_count");
            return None;
        };
        Some(Self {
            count,
            colors: multi.boolean("use_colors", false),
            custom: multi.boolean("use_custom_data", false),
        })
    }

    /// Floats per instance.
    fn stride(&self) -> usize {
        12 + 4 * usize::from(self.colors) + 4 * usize::from(self.custom)
    }
}

/// The instances, read from `buffer`.
#[derive(Default)]
struct Instances {
    transforms: Vec<IxTrs>,
    colors: Vec<[f32; 4]>,
    custom: Vec<[f32; 4]>,
}

/// The instances the MultiMesh's `buffer` holds; `None` (rejected) when it is missing (and
/// instances are expected), the wrong length or a transform is degenerate.
fn buffer(multi: &Res<'_>, layout: &Layout, out: &mut MappedNode) -> Option<Instances> {
    let values: &[f32] = match multi.get("buffer") {
        Some(GodotVariant::PackedFloat32Array(v)) => v,
        _ if layout.count == 0 => &[],
        _ => {
            out.reject(
                C,
                "multimesh",
                "no saved buffer (Godot 3's transform_array is not read); nothing is drawn",
            );
            return None;
        }
    };
    if values.len() != layout.count * layout.stride() {
        out.reject(
            C,
            "multimesh",
            format!(
                "the buffer holds {} floats, not {} instances of {}",
                values.len(),
                layout.count,
                layout.stride()
            ),
        );
        return None;
    }
    let mut all = Instances::default();
    let mut sheared = 0;
    for (k, item) in values.chunks_exact(layout.stride().max(1)).enumerate() {
        let Some((t, exact)) = transform(&item[..12]) else {
            out.reject(
                C,
                "multimesh",
                format!("instance {k}: a degenerate transform"),
            );
            return None;
        };
        sheared += usize::from(!exact);
        all.transforms.push(t);
        let mut at = 12;
        let mut four = |on: bool, into: &mut Vec<[f32; 4]>| {
            if on {
                into.push([item[at], item[at + 1], item[at + 2], item[at + 3]]);
                at += 4;
            }
        };
        four(layout.colors, &mut all.colors);
        four(layout.custom, &mut all.custom);
    }
    if sheared > 0 {
        out.note(
            Severity::Approximated,
            C,
            "multimesh",
            "multimesh_shear",
            format!("{sheared} instance transforms are sheared; drawn as translation, rotation and scale"),
        );
    }
    Some(all)
}

/// One instance's buffer transform (rows of the basis, each followed by its origin component)
/// as translation, rotation and scale, and whether that is exact (no shear).
fn transform(v: &[f32]) -> Option<(IxTrs, bool)> {
    let f = |i: usize| f64::from(v[i]);
    let values = [
        f(0),
        f(1),
        f(2),
        f(4),
        f(5),
        f(6),
        f(8),
        f(9),
        f(10),
        f(3),
        f(7),
        f(11),
    ];
    let t = trs(&values)?;
    let back = DMat4::from_scale_rotation_translation(
        DVec3::from(t.scale),
        DQuat::from_array(t.rotation),
        DVec3::from(t.translation),
    );
    let rows = |r: usize| [back.x_axis[r], back.y_axis[r], back.z_axis[r]];
    let exact = (0..3).all(|r| {
        rows(r)
            .iter()
            .zip(&values[3 * r..3 * r + 3])
            .all(|(a, b)| (a - b).abs() <= SHEAR_TOLERANCE * b.abs().max(1.0))
    });
    Some((t, exact))
}
