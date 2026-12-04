//! Skeleton modifiers as rigs (D10): `SkeletonIK3D` → a two-bone IK unit (a three-bone chain) or
//! FABRIK (longer chains, Godot's own solver), `LookAtModifier3D` → a look-at unit; each rig has
//! one `target` control. Other modifiers are reported by the table.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_core::math::{Quat, Vec3};
use concordia_interchange::{IxId, IxMeshRef, IxRig, ReportCategory, Severity};
use concordia_rig::format::{Axis, Control, ControlValue, Input, Rig, Space, Unit, Value};
use concordia_scene::builtin::Transform;

use crate::map::registry::NodeMapper;
use crate::map::value::{file_id, number, trs};
use crate::map::view::{MappedNode, NodeView, Resolved};
use crate::text::GodotVariant;

/// The rigs' one control.
const TARGET: &str = "target";
/// The unit's name in each rig.
const UNIT: &str = "solve";
/// `SkeletonIK3D`'s defaults (class reference).
const MIN_DISTANCE: f64 = 0.01;
const MAX_ITERATIONS: i64 = 10;
/// The engine's limits on FABRIK's settings.
const MIN_TOLERANCE: f64 = 1e-6;
const MAX_ITERATIONS_LIMIT: i64 = 1000;

/// Maps `SkeletonIK3D`.
pub(crate) struct SkeletonIk;

/// Maps `LookAtModifier3D`.
pub(crate) struct LookAt;

/// Reports every `SkeletonModifier3D` without a rig unit of its own (D10).
pub(crate) struct Modifier;

/// The modifiers with their own mapper.
const MAPPED: [&str; 2] = ["SkeletonIK3D", "LookAtModifier3D"];

impl NodeMapper for Modifier {
    fn name(&self) -> &'static str {
        "skeleton_modifier"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        if MAPPED.contains(&node.type_name) {
            return;
        }
        let kind = node.type_name;
        out.note(
            Severity::NeedsAgent,
            ReportCategory::Animation,
            "",
            &format!("unmapped:{kind}"),
            format!("{kind} has no rig unit (D10: only SkeletonIK3D and LookAtModifier3D map); its settings stay in provenance"),
        );
    }
}

impl NodeMapper for SkeletonIk {
    fn name(&self) -> &'static str {
        "skeleton_ik"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(skeleton) = Skeleton::of(node, out) else {
            return;
        };
        let root = string(node, "root_bone");
        let tip = string(node, "tip_bone");
        let Some(chain) = skeleton.chain(&root, &tip) else {
            out.reject(
                ReportCategory::Animation,
                "tip_bone",
                format!("{tip:?} is not below {root:?} in the skeleton; no rig is written"),
            );
            return;
        };
        let weight = Input::Lit(Value::F32(influence(node)));
        let target = Input::Control(TARGET.to_owned());
        let unit = match chain.as_slice() {
            [root, mid, tip] => Unit::TwoBoneIk {
                root: root.clone(),
                mid: mid.clone(),
                tip: tip.clone(),
                target,
                pole: magnet(node).unwrap_or_else(|| Input::Bone(mid.clone())),
                max_stretch: Input::Lit(Value::F32(1.0)),
                weight,
            },
            _ => {
                if magnet(node).is_some() {
                    out.note(
                        Severity::Approximated,
                        ReportCategory::Animation,
                        "magnet",
                        "magnet",
                        "FABRIK units have no pole; the magnet is dropped",
                    );
                }
                Unit::FabrikIk {
                    chain,
                    target,
                    tolerance: node
                        .get("min_distance")
                        .and_then(number)
                        .unwrap_or(MIN_DISTANCE)
                        .clamp(MIN_TOLERANCE, 1.0) as f32,
                    max_iterations: u32::try_from(
                        node.get("max_iterations")
                            .and_then(GodotVariant::as_int)
                            .unwrap_or(MAX_ITERATIONS)
                            .clamp(1, MAX_ITERATIONS_LIMIT),
                    )
                    .unwrap_or(1),
                    weight,
                }
            }
        };
        let control = match node.get("override_tip_basis") {
            Some(GodotVariant::Bool(false)) => ControlValue::Vec3,
            _ => ControlValue::Transform,
        };
        out.note(Severity::NeedsAgent, ReportCategory::Animation, "", "start", "Godot solves a SkeletonIK3D only after start(); the rig solves while its instance's weight is above 0, so the game sets that");
        let initial = target_value(node, control);
        target_source(node, out);
        skeleton.emit(node, out, unit, control, initial);
    }
}

impl NodeMapper for LookAt {
    fn name(&self) -> &'static str {
        "look_at"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(skeleton) = Skeleton::of(node, out) else {
            return;
        };
        let bone = string(node, "bone_name");
        if !skeleton.bones.iter().any(|b| b.name == bone) {
            out.reject(
                ReportCategory::Animation,
                "bone_name",
                format!("the skeleton has no bone {bone:?}; no rig is written"),
            );
            return;
        }
        let aim = bone_axis(
            node.get("forward_axis")
                .and_then(GodotVariant::as_int)
                .unwrap_or(4),
        );
        let up = up_axis(
            node.get("primary_rotation_axis")
                .and_then(GodotVariant::as_int)
                .unwrap_or(1),
            aim,
        );
        // Godot's limit is the whole span, centred on the rest direction (measured, 4.7: π/2
        // turns 45° each way); the unit's is the angle either side.
        let limit = match node.get("use_angle_limitation") {
            Some(GodotVariant::Bool(true)) => {
                node.get("primary_limit_angle")
                    .and_then(number)
                    .unwrap_or(std::f64::consts::TAU)
                    .to_degrees()
                    / 2.0
            }
            _ => 180.0,
        };
        for (key, why) in [
            (
                "duration",
                "the look-at turns at once; Godot's smoothing over duration is not mapped",
            ),
            ("origin_from", "the look-at measures from the bone itself"),
            (
                "use_secondary_rotation",
                "the look-at always rolls about its up axis",
            ),
        ] {
            if node.get(key).is_some() {
                out.note(
                    Severity::Approximated,
                    ReportCategory::Animation,
                    key,
                    key,
                    why,
                );
            }
        }
        let unit = Unit::LookAt {
            chain: vec![bone],
            weights: vec![influence(node)],
            target: Input::Control(TARGET.to_owned()),
            aim_axis: aim,
            up_axis: up,
            limit_deg: Input::Lit(Value::F32(limit.clamp(0.0, 180.0) as f32)),
        };
        target_source(node, out);
        skeleton.emit(node, out, unit, ControlValue::Vec3, None);
    }
}

/// The modifier's skeleton: its parent's bones and the skin a mesh under it uses.
struct Skeleton {
    bones: Vec<Bone>,
    skin: IxMeshRef,
}

struct Bone {
    name: String,
    parent: Option<usize>,
}

impl Skeleton {
    /// The parent `Skeleton3D`'s bones and skin, or a report.
    fn of(node: &NodeView<'_>, out: &mut MappedNode) -> Option<Self> {
        let parent = node.path.rsplit_once('/').map_or(".", |(p, _)| p);
        let skeleton = node.at(parent).filter(|p| p.type_name == "Skeleton3D");
        let Some(skeleton) = skeleton else {
            out.note(Severity::Dropped, ReportCategory::Animation, "", "skeleton", "a skeleton modifier works on its parent Skeleton3D, and this one has none; no rig is written");
            return None;
        };
        let bones = bones(&skeleton);
        let skin = skin_under(node, parent);
        match skin {
            Some(skin) if !bones.is_empty() => Some(Self { bones, skin }),
            _ => {
                out.note(Severity::Dropped, ReportCategory::Animation, "", "skeleton", "the skeleton has no bones or no skinned mesh of an instanced model; no rig is written");
                None
            }
        }
    }

    /// The bones from `root` down to `tip`, if `root` is `tip` or above it.
    fn chain(&self, root: &str, tip: &str) -> Option<Vec<String>> {
        let mut at = self.bones.iter().position(|b| b.name == tip)?;
        let mut chain = vec![self.bones[at].name.clone()];
        while self.bones[at].name != root {
            at = self.bones[at].parent.filter(|p| *p < self.bones.len())?;
            chain.push(self.bones[at].name.clone());
            if chain.len() > self.bones.len() {
                return None;
            }
        }
        chain.reverse();
        (chain.len() >= 2).then_some(chain)
    }

    fn emit(
        self,
        node: &NodeView<'_>,
        out: &mut MappedNode,
        unit: Unit,
        control: ControlValue,
        initial: Option<Value>,
    ) {
        let scene = node.scene_id().map_or_else(String::new, |s| s.to_string());
        let rig = Rig {
            version: concordia_rig::format::FORMAT_VERSION,
            skeleton: AssetRef::Builtin {
                kind: "skin".to_owned(),
                name: "unresolved".to_owned(),
            },
            params: BTreeMap::new(),
            controls: BTreeMap::from([(
                TARGET.to_owned(),
                Control {
                    value: control,
                    space: Space::World,
                    initial,
                    limits: None,
                    shape: None,
                    animatable: true,
                },
            )]),
            units: BTreeMap::from([(UNIT.to_owned(), unit)]),
            setup: Vec::new(),
            forward: vec![UNIT.to_owned()],
            backward: Vec::new(),
            symmetry: None,
        };
        out.rigs.push(IxRig {
            id: IxId::new(format!("{scene}#{}", node.path)),
            name: super::join(
                scene_stem(node)
                    .iter()
                    .map(String::as_str)
                    .chain(node.path.split('/')),
            ),
            skin: self.skin,
            rig,
        });
    }
}

/// `bones/<i>/name` and `bones/<i>/parent` of a `Skeleton3D`, in index order.
fn bones(skeleton: &NodeView<'_>) -> Vec<Bone> {
    let mut out = Vec::new();
    for i in 0.. {
        let Some(name) = skeleton
            .get(&format!("bones/{i}/name"))
            .and_then(GodotVariant::as_str)
        else {
            break;
        };
        let parent = skeleton
            .get(&format!("bones/{i}/parent"))
            .and_then(GodotVariant::as_int)
            .and_then(|p| usize::try_from(p).ok())
            // Godot allows a parent after its child (measured, 4.7), never the bone itself.
            .filter(|p| *p != i);
        out.push(Bone {
            name: name.to_owned(),
            parent,
        });
    }
    out
}

/// The skin of the first skinned model mesh directly under the skeleton at `skeleton`.
fn skin_under(node: &NodeView<'_>, skeleton: &str) -> Option<IxMeshRef> {
    let prefix = match skeleton {
        "." => String::new(),
        p => format!("{p}/"),
    };
    node.scene
        .iter()
        .filter(|n| {
            n.path
                .strip_prefix(&prefix)
                .is_some_and(|rest| !rest.contains('/'))
        })
        .filter_map(|n| node.at(&n.path))
        .find_map(|mesh| match mesh.resource("skin")? {
            Resolved::Internal { file, resource } if node.ctx.models.contains(file) => {
                Some(IxMeshRef {
                    asset: file_id(file),
                    sub_path: resource.id.clone(),
                })
            }
            _ => None,
        })
}

fn scene_stem(node: &NodeView<'_>) -> Vec<String> {
    node.ctx
        .sources
        .first()
        .map(|s| {
            let file = s.relative().rsplit('/').next().unwrap_or("scene");
            vec![file.split('.').next().unwrap_or(file).to_owned()]
        })
        .unwrap_or_default()
}

fn string(node: &NodeView<'_>, key: &str) -> String {
    node.get(key)
        .and_then(GodotVariant::as_str)
        .unwrap_or("")
        .to_owned()
}

/// `influence` (Godot 4.7's `SkeletonModifier3D`), else the deprecated `interpolation`, in 0..1.
fn influence(node: &NodeView<'_>) -> f32 {
    ["influence", "interpolation"]
        .iter()
        .find_map(|k| node.get(k).and_then(number))
        .unwrap_or(1.0)
        .clamp(0.0, 1.0) as f32
}

fn magnet(node: &NodeView<'_>) -> Option<Input> {
    if node.get("use_magnet") != Some(&GodotVariant::Bool(true)) {
        return None;
    }
    let [x, y, z] = match node.get("magnet") {
        Some(GodotVariant::Vector3(v)) => *v,
        _ => [0.0; 3],
    };
    Some(Input::Lit(Value::Vec3(Vec3::new(
        x as f32, y as f32, z as f32,
    ))))
}

/// The `target` transform as the control's initial value.
fn target_value(node: &NodeView<'_>, control: ControlValue) -> Option<Value> {
    let GodotVariant::Transform3D(v) = node.get("target")? else {
        return None;
    };
    let t = trs(v)?;
    let translation = Vec3::from_array(t.translation.map(|c| c as f32));
    Some(match control {
        ControlValue::Vec3 => Value::Vec3(translation),
        _ => Value::Transform(Transform {
            translation,
            rotation: Quat::from_array(t.rotation.map(|c| c as f32)).normalize(),
            scale: Vec3::from_array(t.scale.map(|c| c as f32)),
        }),
    })
}

/// A `target_node` becomes a job for the game: set the control from that node every tick.
fn target_source(node: &NodeView<'_>, out: &mut MappedNode) {
    if let Some(target) = node.node_path("target_node") {
        out.note(
            Severity::NeedsAgent,
            ReportCategory::Animation,
            "target_node",
            "target_node",
            format!("Godot follows node {target}; the game sets the rig's `{TARGET}` control to its world transform every tick"),
        );
    }
}

/// `SkeletonModifier3D.BoneAxis` (+X, −X, +Y, −Y, +Z, −Z).
fn bone_axis(value: i64) -> Axis {
    match value {
        0 => Axis::PosX,
        1 => Axis::NegX,
        2 => Axis::PosY,
        3 => Axis::NegY,
        5 => Axis::NegZ,
        _ => Axis::PosZ,
    }
}

/// The axis the look-at turns about (`Vector3.Axis`) as its up axis; one along the aim axis
/// falls back to the next.
fn up_axis(value: i64, aim: Axis) -> Axis {
    let along = |a: Axis| {
        matches!(
            (a, aim),
            (Axis::PosX | Axis::NegX, Axis::PosX | Axis::NegX)
                | (Axis::PosY | Axis::NegY, Axis::PosY | Axis::NegY)
                | (Axis::PosZ | Axis::NegZ, Axis::PosZ | Axis::NegZ)
        )
    };
    let wanted = match value {
        0 => Axis::PosX,
        2 => Axis::PosZ,
        _ => Axis::PosY,
    };
    [wanted, Axis::PosY, Axis::PosZ, Axis::PosX]
        .into_iter()
        .find(|a| !along(*a))
        .unwrap_or(Axis::PosY)
}
