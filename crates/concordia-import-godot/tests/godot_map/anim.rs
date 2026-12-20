//! Animation (M5 5.5): players' clips, `AnimationTree` → `.animgraph.ron` version 2 with
//! Godot's choices written explicitly (ADR-0282), and skeleton modifiers → `.rig.ron` units.

use concordia_assets::{
    AnimGraph, AnimNode, AssetRef, ChannelPath, CurvePoint, FadeCurve, Interpolation, MixMode,
    Parameter, read_animgraph,
};
use concordia_gen::glb::{GlbChannel, GlbClip, GlbJoint, GlbModel, GlbSkin, write_glb_model};
use concordia_import_godot::map::anim::{ParameterAction, parameter_action};
use concordia_import_godot::text::GodotVariant;
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::{ImportPlan, IxDocument, IxFormat, ReportEntry, Severity};
use concordia_rig::format::{Axis, ControlValue, Input, Unit, Value};

use crate::support::Project;

/// A scene with the skinned `hero` model, a player of its clips and a tree whose root is
/// the sub-resource `root` among `subs`; `nodes` are appended (tree parameters included).
const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/hero.glb" id="1_hero"]

{subs}

[node name="Root" type="Node3D"]

[node name="Hero" parent="." instance=ExtResource("1_hero")]

[node name="Tree" type="AnimationTree" parent="."]
tree_root = SubResource("root")
anim_player = NodePath("../Hero/AnimationPlayer")
{params}
{nodes}
"#;

/// Two clip nodes `a` and `b` playing the model's `wave`.
const CLIPS: &str = r#"[sub_resource type="AnimationNodeAnimation" id="a"]
animation = &"wave"

[sub_resource type="AnimationNodeAnimation" id="b"]
animation = &"wave"
"#;

/// A machine `a` → `b` whose transition is `t` (written by the caller).
const MACHINE: &str = r#"[sub_resource type="AnimationNodeStateMachineTransition" id="start"]
advance_mode = 2

[sub_resource type="AnimationNodeStateMachine" id="root"]
states/a/node = SubResource("a")
states/b/node = SubResource("b")
transitions = ["Start", "a", SubResource("start"), "a", "b", SubResource("t")]
"#;

/// A project whose `scenes/main.tscn` is [`SCENE`] filled in.
fn project(subs: &str, params: &str, nodes: &str) -> Project {
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    let text = SCENE
        .replace("{subs}", subs)
        .replace("{params}", params)
        .replace("{nodes}", nodes);
    p.write("scenes/main.tscn", &text);
    p
}

/// The document's one graph.
fn graph(doc: &IxDocument) -> &AnimGraph {
    match doc.anim_graphs.as_slice() {
        [g] => &g.graph,
        other => panic!(
            "expected one graph, got {}: {:?}",
            other.len(),
            doc.report.entries
        ),
    }
}

/// The text of the one planned file ending in `suffix`.
pub(crate) fn file<'p>(plan: &'p ImportPlan, suffix: &str) -> &'p str {
    let found: Vec<&str> = plan
        .files
        .iter()
        .filter(|f| f.path.ends_with(suffix))
        .filter_map(|f| match &f.content {
            PlannedContent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    match found.as_slice() {
        [one] => one,
        _ => {
            let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
            panic!(
                "expected one {suffix} file; files: {paths:?}; report: {:?}",
                plan.report.entries
            )
        }
    }
}

/// Report entries whose feature starts with `feature`.
fn reported<'r>(entries: &'r [ReportEntry], feature: &str) -> Vec<&'r ReportEntry> {
    entries
        .iter()
        .filter(|e| e.feature.starts_with(feature))
        .collect()
}

/// A one-shot over `a` playing `b`.
fn one_shot(settings: &str) -> String {
    format!(
        r#"{CLIPS}
[sub_resource type="AnimationNodeOneShot" id="shot"]
{settings}

[sub_resource type="AnimationNodeBlendTree" id="root"]
nodes/base/node = SubResource("a")
nodes/clip/node = SubResource("b")
nodes/shot/node = SubResource("shot")
node_connections = [&"shot", 0, &"base", &"shot", 1, &"clip", &"output", 0, &"shot"]
"#
    )
}

/// The sample's `AnimationTree` (a machine under a Blend2 under a one-shot) imports as a valid
/// version 2 graph over the mannequin's glTF clips; its canonical text is pinned.
#[test]
fn animation_tree_imports_to_animgraph_v2() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/godot-sample");
    let doc = crate::support::format()
        .read(std::path::Path::new(root))
        .unwrap();
    let plan =
        concordia_interchange::lower(&doc, &crate::support::opts(std::path::Path::new(root)))
            .unwrap();
    let text = file(&plan, ".animgraph.ron");
    let parsed = read_animgraph(text).unwrap();
    assert_eq!(parsed.version, 2);
    assert!(matches!(parsed.nodes["wave"], AnimNode::OneShot { .. }));
    assert!(
        matches!(&parsed.nodes["locomotion-idle"], AnimNode::Clip { clip: AssetRef::Asset { sub: Some(s), .. }, .. } if s.starts_with("clip/")),
        "glTF clips stay in their model, referenced by name"
    );
    assert_eq!(
        parsed.parameters["locomotion-conditions-stopped"],
        Parameter::Bool(true)
    );
    insta::assert_snapshot!("sample_tree", text);
}

/// Godot's one-shot `request` enum (FIRE, ABORT, FADE_OUT) becomes three triggers; `mix_mode`
/// becomes `mix`.
#[test]
fn one_shot_request_enum_maps_to_triggers() {
    let p = project(&one_shot("mix_mode = 1"), "parameters/shot/request = 1", "");
    let doc = p.read();
    let g = graph(&doc);
    let AnimNode::OneShot {
        request,
        abort,
        fade_out_request,
        mix,
        ..
    } = &g.nodes["shot"]
    else {
        panic!("shot is {:?}", g.nodes["shot"]);
    };
    assert_eq!(request, "shot-request");
    assert_eq!(abort.as_deref(), Some("shot-abort"));
    assert_eq!(fade_out_request.as_deref(), Some("shot-fade_out"));
    assert_eq!(*mix, MixMode::Add);
    for t in ["shot-request", "shot-abort", "shot-fade_out"] {
        assert_eq!(g.parameters[t], Parameter::Trigger, "{t}");
    }
    let action = |v| parameter_action("parameters/shot/request", &GodotVariant::Int(v));
    assert_eq!(action(0), Some(ParameterAction::None));
    assert_eq!(
        action(1),
        Some(ParameterAction::Fire("shot-request".into()))
    );
    assert_eq!(action(2), Some(ParameterAction::Fire("shot-abort".into())));
    assert_eq!(
        action(3),
        Some(ParameterAction::Fire("shot-fade_out".into()))
    );
    assert_eq!(
        reported(&doc.report.entries, "request").len(),
        1,
        "the scene's pending FIRE is reported"
    );
}

/// Godot's read-only `parameters/<one-shot>/active` names a declared bool the engine writes with
/// the shot's live state (M21 21.67, gap 97).
#[test]
fn one_shot_active_is_a_declared_bool() {
    use concordia_import_godot::map::anim::parameter_name;
    let p = project(&one_shot(""), "", "");
    let doc = p.read();
    let g = graph(&doc);
    let name = parameter_name("parameters/shot/active");
    assert_eq!(name, concordia_assets::one_shot_active("shot"));
    assert_eq!(g.parameters[&name], Parameter::Bool(false));
}

/// A cross-fade curve shapes Godot's outgoing weight; the engine's shapes the incoming one, so
/// it is written as 1 − c(1 − p): points reversed and flipped, tangents swapped.
#[test]
fn xfade_curve_is_mirrored() {
    let subs = format!(
        r#"{CLIPS}
[sub_resource type="Curve" id="c"]
_data = [Vector2(0, 0), 0.0, 1.0, 0, 0, Vector2(0.25, 0.75), 2.0, 0.5, 0, 0, Vector2(1, 1), 0.0, 0.0, 0, 0]
point_count = 3

[sub_resource type="AnimationNodeStateMachineTransition" id="t"]
xfade_time = 0.5
xfade_curve = SubResource("c")

{MACHINE}"#
    );
    let doc = project(&subs, "", "").read();
    let AnimNode::StateMachine { transitions, .. } = &graph(&doc).nodes["root"] else {
        panic!("root is not a machine");
    };
    let point = |x, y, left, right| CurvePoint { x, y, left, right };
    assert_eq!(
        transitions[0].curve,
        FadeCurve::Curve(vec![
            point(0.0, 0.0, 0.0, 0.0),
            point(0.75, 0.25, 0.5, 2.0),
            point(1.0, 1.0, 1.0, 0.0),
        ])
    );
    assert_eq!(transitions[0].xfade, 0.5);
}

/// `TANGENT_LINEAR` points carry no usable stored tangent: each becomes the slope to its
/// neighbour (ends keep the stored value), scaled to the 0..1 domain.
#[test]
fn linear_tangents_resolve_to_slopes() {
    let settings = r#"fadein_time = 0.4
fadein_curve = SubResource("c")"#;
    let subs = format!(
        r#"[sub_resource type="Curve" id="c"]
min_domain = 0.0
max_domain = 2.0
_data = [Vector2(0, 0), 7.0, 0.0, 1, 1, Vector2(1, 1), 0.0, 0.0, 1, 1, Vector2(2, 1), 0.0, 9.0, 1, 1]
point_count = 3

{}"#,
        one_shot(settings)
    );
    let doc = project(&subs, "", "").read();
    let AnimNode::OneShot {
        fade_in_curve,
        fade_out_curve,
        ..
    } = &graph(&doc).nodes["shot"]
    else {
        panic!("shot is not a one-shot");
    };
    let point = |x, y, left, right| CurvePoint { x, y, left, right };
    assert_eq!(
        *fade_in_curve,
        FadeCurve::Curve(vec![
            point(0.0, 0.0, 7.0 * 2.0, 2.0),
            point(0.5, 1.0, 2.0, 0.0),
            point(1.0, 1.0, 0.0, 9.0 * 2.0),
        ]),
        "one-shot fades are not mirrored"
    );
    assert_eq!(*fade_out_curve, FadeCurve::Linear);
}

/// A player library with a `RESET` animation (a resource clip) and another resource clip:
/// both are sampled into `.clip.ron` files.
const LIBRARY: &str = r#"[gd_resource type="AnimationLibrary" format=3]

[sub_resource type="Animation" id="Animation_reset"]
resource_name = "RESET"
length = 0.001
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 2, 0)

[sub_resource type="Animation" id="Animation_nod"]
resource_name = "nod"
length = 1.0
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/interp = 1
tracks/0/keys = PackedFloat32Array(0, 1, 0, 1, 0, 1, 1, 0, 3, 0)

[resource]
_data = {
&"RESET": SubResource("Animation_reset"),
&"nod": SubResource("Animation_nod")
}
"#;

/// The tree plays the scene's own player (`Moves`), whose library is [`LIBRARY`].
fn library_project(subs: &str) -> Project {
    library_project_with(subs, LIBRARY)
}

/// [`library_project`] with the library `library`.
fn library_project_with(subs: &str, library: &str) -> Project {
    let player = r#"
[node name="Moves" type="AnimationPlayer" parent="."]
libraries = {&"": ExtResource("2_lib")}
"#;
    let p = project(subs, "", player);
    p.write("anims/moves.tres", library);
    let scene = std::fs::read_to_string(p.path().join("scenes/main.tscn")).unwrap();
    let scene = scene
        .replace(
            "[ext_resource type=\"PackedScene\" path=\"res://models/hero.glb\" id=\"1_hero\"]",
            "[ext_resource type=\"PackedScene\" path=\"res://models/hero.glb\" id=\"1_hero\"]\n[ext_resource type=\"AnimationLibrary\" path=\"res://anims/moves.tres\" id=\"2_lib\"]",
        )
        .replace("NodePath(\"../Hero/AnimationPlayer\")", "NodePath(\"../Moves\")");
    p.write("scenes/main.tscn", &scene);
    p
}

/// Clips stored in resources are sampled to `.clip.ron`; glTF clips are referenced by name.
#[test]
fn resource_clips_become_clip_files() {
    let subs = one_shot("").replace("&\"wave\"", "&\"nod\"");
    let p = library_project(&subs);
    let doc = p.read();
    let nod = doc
        .animations
        .iter()
        .find(|a| a.name == "nod")
        .expect("nod is imported");
    let sampled = nod.sampled.as_ref().expect("a resource clip is sampled");
    assert_eq!((sampled.rate, sampled.frames), (30, 30));
    let tip = &sampled.bones["tip"].translation;
    assert_eq!(tip[0], [0.0, 1.0, 0.0]);
    assert!(
        (tip[15][1] - 2.0).abs() < 1e-6,
        "linear halfway: {:?}",
        tip[15]
    );
    let plan = p.lower(&doc);
    let text = file(&plan, "nod.clip.ron");
    let clip = concordia_anim::read_clip(text).unwrap();
    assert_eq!(clip.frames, 30);
    let wave = file(&plan, ".animgraph.ron");
    assert!(
        wave.contains("#clip/nod"),
        "the graph plays the written clip: {wave}"
    );
}

/// An additive one-shot adds against the player's `RESET` animation, as Godot does: the graph
/// names it as the one-shot's reference.
#[test]
fn reset_track_becomes_additive_reference() {
    let subs = one_shot("mix_mode = 1").replace("&\"wave\"", "&\"nod\"");
    let p = library_project(&subs);
    let doc = p.read();
    let ix = &doc.anim_graphs[0];
    let AnimNode::OneShot {
        reference: Some(r), ..
    } = &ix.graph.nodes["shot"]
    else {
        panic!(
            "the additive one-shot has no reference: {:?}",
            ix.graph.nodes["shot"]
        );
    };
    let AssetRef::Builtin { name, .. } = r else {
        panic!("{r}")
    };
    let index: usize = name.parse().unwrap();
    assert!(ix.animations[index].as_str().ends_with("::Animation_reset"));
    let plan = p.lower(&doc);
    file(&plan, "RESET.clip.ron");
    let text = file(&plan, ".animgraph.ron");
    let graph = read_animgraph(text).unwrap();
    let AnimNode::OneShot {
        reference: Some(AssetRef::Asset { sub, .. }),
        ..
    } = &graph.nodes["shot"]
    else {
        panic!("the written reference is not an asset: {text}");
    };
    assert_eq!(sub.as_deref(), Some("clip/RESET"));

    let blend = subs.replace("mix_mode = 1", "");
    let doc = library_project(&blend).read();
    let AnimNode::OneShot { reference, .. } = &graph_of(&doc)["shot"] else {
        unreachable!()
    };
    assert_eq!(*reference, None, "a blending one-shot has no reference");
}

fn graph_of(doc: &IxDocument) -> &std::collections::BTreeMap<String, AnimNode> {
    &graph(doc).nodes
}

/// Version 2 defaults `break_loop_at_end` to true; Godot's is false, so it is written.
#[test]
fn break_loop_at_end_written_explicitly() {
    let subs = format!(
        "{CLIPS}\n[sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"t\"]\nswitch_mode = 2\n\n{MACHINE}"
    );
    let p = project(&subs, "", "");
    let doc = p.read();
    let AnimNode::StateMachine { transitions, .. } = &graph(&doc).nodes["root"] else {
        unreachable!()
    };
    assert!(!transitions[0].break_loop_at_end);
    assert_eq!(
        transitions[0].trigger_time,
        Some(0.0),
        "AtEnd fires as the state ends"
    );
    let text = file(&p.lower(&doc), ".animgraph.ron").to_owned();
    assert!(text.contains("break_loop_at_end: false"), "{text}");
    assert!(text.contains("trigger_time: Some(0.0)"), "{text}");

    let p = project(&one_shot(""), "", "");
    let text = file(&p.lower(&p.read()), ".animgraph.ron").to_owned();
    assert!(text.contains("break_loop_at_end: false"), "{text}");
}

/// Godot chains transitions without limit; the machine's limit is written, never left to the
/// engine's default of 3, and is at least its state count.
#[test]
fn max_transitions_written_explicitly() {
    let subs = format!(
        "{CLIPS}\n[sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"t\"]\n\n{MACHINE}"
    );
    let p = project(&subs, "", "");
    let doc = p.read();
    let AnimNode::StateMachine {
        max_transitions_per_tick,
        ..
    } = &graph(&doc).nodes["root"]
    else {
        unreachable!()
    };
    assert_eq!(*max_transitions_per_tick, 2);
    let text = file(&p.lower(&doc), ".animgraph.ron").to_owned();
    assert!(text.contains("max_transitions_per_tick: 2"), "{text}");
}

/// Expressions in ADR-0280's grammar are kept (Godot's `and`/`not` as `&&`/`!`, typed from the
/// base node); the rest advance on a stand-in bool parameter and are reported.
#[test]
fn advance_expressions_outside_grammar_reported() {
    let machine = |expr: &str| {
        format!(
            "{CLIPS}\n[sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"t\"]\nadvance_mode = 2\nadvance_expression = \"{expr}\"\n\n{MACHINE}"
        )
    };
    let base = "advance_expression_base_node = NodePath(\"../Body\")";
    let body = "\n[node name=\"Body\" type=\"Node3D\" parent=\".\"]\n";

    let doc = project(
        &machine("moving and not jumping or speed > 2.0"),
        base,
        body,
    )
    .read();
    let g = graph(&doc);
    let AnimNode::StateMachine { transitions, .. } = &g.nodes["root"] else {
        unreachable!()
    };
    assert_eq!(
        transitions[0].expression.as_deref(),
        Some("moving && ! jumping || speed > 2.0")
    );
    assert_eq!(g.parameters["moving"], Parameter::Bool(false));
    assert!(matches!(g.parameters["speed"], Parameter::Float(_)));
    assert!(reported(&doc.report.entries, "unmapped:advance_expression").is_empty());

    let doc = project(&machine("velocity.length() > 0.1"), base, body).read();
    let g = graph(&doc);
    let AnimNode::StateMachine { transitions, .. } = &g.nodes["root"] else {
        unreachable!()
    };
    assert_eq!(transitions[0].expression, None);
    let stand_in = transitions[0]
        .condition
        .clone()
        .expect("a stand-in condition");
    assert_eq!(g.parameters[&stand_in], Parameter::Bool(false));
    let entries = reported(&doc.report.entries, "unmapped:advance_expression");
    assert_eq!(entries.len(), 1, "{:?}", doc.report.entries);
    assert_eq!(entries[0].severity, Severity::NeedsAgent);
    assert!(
        entries[0].message.contains(&stand_in),
        "{}",
        entries[0].message
    );
}

/// The nodes M13 left to the backlog are reported, each naming what plays in its place.
#[test]
fn unsupported_tree_nodes_reported() {
    let subs = format!(
        r#"{CLIPS}
[sub_resource type="AnimationNodeAnimation" id="c"]
animation = &"wave"

[sub_resource type="AnimationNodeBlendSpace2D" id="space"]
blend_point_0/node = SubResource("c")
blend_point_0/pos = Vector2(0, 0)

[sub_resource type="AnimationNodeAdd2" id="add"]

[sub_resource type="AnimationNodeSub2" id="sub"]

[sub_resource type="AnimationNodeBlend2" id="sync"]
sync = true

[sub_resource type="AnimationNodeAnimation" id="d"]
animation = &"wave"

[sub_resource type="AnimationNodeAnimation" id="e"]
animation = &"wave"

[sub_resource type="AnimationNodeStateMachineTransition" id="go"]

[sub_resource type="AnimationNodeStateMachineTransition" id="end"]

[sub_resource type="AnimationNodeStateMachine" id="inner"]
state_machine_type = 1
states/x/node = SubResource("d")
transitions = ["Start", "x", SubResource("go")]

[sub_resource type="AnimationNodeStateMachine" id="machine"]
states/inner/node = SubResource("inner")
states/y/node = SubResource("e")
transitions = ["Start", "y", SubResource("go"), "y", "End", SubResource("end"), "y", "inner", SubResource("go")]

[sub_resource type="AnimationNodeBlendTree" id="root"]
nodes/space/node = SubResource("space")
nodes/a/node = SubResource("a")
nodes/b/node = SubResource("b")
nodes/add/node = SubResource("add")
nodes/sub/node = SubResource("sub")
nodes/machine/node = SubResource("machine")
nodes/sync/node = SubResource("sync")
node_connections = [&"add", 0, &"a", &"add", 1, &"space", &"sub", 0, &"add", &"sub", 1, &"b", &"sync", 0, &"sub", &"sync", 1, &"machine", &"output", 0, &"sync"]
"#
    );
    let doc = project(&subs, "", "").read();
    let g = graph(&doc);
    let e = &doc.report.entries;
    for feature in [
        "unmapped:AnimationNodeBlendSpace2D",
        "unmapped:AnimationNodeAdd2",
        "unmapped:AnimationNodeSub2",
        "unmapped:sync",
        "unmapped:end_state",
        "unmapped:nested_machine",
        "unmapped:state_machine_type",
    ] {
        let found = reported(e, feature);
        assert_eq!(found.len(), 1, "{feature}: {e:?}");
        assert_eq!(found[0].severity, Severity::NeedsAgent, "{feature}");
    }
    assert!(
        reported(e, "unmapped:AnimationNodeAdd2")[0]
            .message
            .contains("a plays in its place")
    );
    let AnimNode::Blend2 { a, .. } = &g.nodes["sync"] else {
        panic!("sync: {:?}", g.nodes["sync"])
    };
    assert_eq!(a, "a", "Sub2 and Add2 pass their first input through");
    assert!(
        reported(e, "unmapped:AnimationNodeBlendSpace2D")[0]
            .message
            .contains("space-blend_point_0 plays in its place"),
        "a blend space plays its first point"
    );
}

/// D10: SkeletonIK3D (three bones → TwoBoneIk, longer or shorter → FABRIK) and
/// LookAtModifier3D become `.rig.ron` units on the model's skin; other modifiers are reported.
#[test]
fn skeleton_modifiers_map_to_rig_units() {
    let p = Project::new();
    arm_glb(&p, "models/arm.glb");
    p.write(
        "scenes/main.tscn",
        r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/arm.glb" id="1_arm"]

[node name="Root" type="Node3D"]

[node name="Arm" parent="." instance=ExtResource("1_arm")]

[node name="Reach" type="SkeletonIK3D" parent="Arm/Skeleton3D"]
root_bone = &"shoulder"
tip_bone = &"hand"
target = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0.5, 1, 0)
use_magnet = true
magnet = Vector3(0, 1, -1)
target_node = NodePath("../../../Goal")

[node name="Fore" type="SkeletonIK3D" parent="Arm/Skeleton3D"]
root_bone = &"elbow"
tip_bone = &"hand"
max_iterations = 4

[node name="Look" type="LookAtModifier3D" parent="Arm/Skeleton3D"]
bone_name = "hand"
forward_axis = 4

[node name="Spring" type="SpringBoneSimulator3D" parent="Arm/Skeleton3D"]

[node name="Goal" type="Marker3D" parent="."]
"#,
    );
    let doc = p.read();
    let rig = |name: &str| {
        doc.rigs
            .iter()
            .find(|r| r.id.as_str().ends_with(name))
            .unwrap_or_else(|| panic!("no rig {name}: {:?}", doc.report.entries))
    };
    let reach = rig("#Arm/Skeleton3D/Reach");
    assert!(
        matches!(&reach.rig.units["solve"], Unit::TwoBoneIk { root, mid, tip, .. } if (root.as_str(), mid.as_str(), tip.as_str()) == ("shoulder", "elbow", "hand")),
        "{:?}",
        reach.rig.units
    );
    assert_eq!(reach.skin.sub_path, "skin/0");
    assert!(
        matches!(&rig("Fore").rig.units["solve"], Unit::FabrikIk { chain, max_iterations: 4, .. } if chain.len() == 2)
    );
    assert!(
        matches!(&rig("Look").rig.units["solve"], Unit::LookAt { chain, .. } if chain == &["hand".to_owned()])
    );
    assert_eq!(doc.rigs.len(), 3);
    let e = &doc.report.entries;
    assert!(
        reported(e, "target_node")
            .iter()
            .any(|x| x.severity == Severity::NeedsAgent)
    );
    let spring: Vec<_> = e
        .iter()
        .filter(|x| x.source_ref.object.ends_with("Spring"))
        .collect();
    assert!(
        spring
            .iter()
            .any(|x| x.feature == "unmapped:SpringBoneSimulator3D"
                && x.severity == Severity::NeedsAgent),
        "SpringBoneSimulator3D is reported (D10): {spring:?}"
    );
    assert!(
        !e.iter().any(|x| x.feature.starts_with("unmapped:")
            && ["Reach", "Fore", "Look"]
                .iter()
                .any(|n| x.source_ref.object.ends_with(n))),
        "mapped modifiers are not reported as unmapped"
    );
    let plan = p.lower(&doc);
    for name in ["Reach", "Fore", "Look"] {
        let text = file(&plan, &format!("{name}.rig.ron"));
        let parsed = concordia_rig::read_rig(text).unwrap();
        assert!(matches!(&parsed.skeleton, AssetRef::Asset { sub: Some(s), .. } if s == "skin/0"));
    }
}

/// A skinned arm: `shoulder` → `elbow` → `hand`, a second root `prop`, and a clip `wave`.
fn arm_glb(p: &Project, rel: &str) {
    let skin = GlbSkin::with_rest_inverse_binds(vec![
        GlbJoint::new("shoulder", None, [0.0, 1.0, 0.0]),
        GlbJoint::new("elbow", Some(0), [0.5, 0.0, 0.0]),
        GlbJoint::new("hand", Some(1), [0.5, 0.0, 0.0]),
        GlbJoint::new("prop", None, [0.0, 0.0, 1.0]),
    ])
    .unwrap();
    let mut mesh = concordia_assets::shapes::cube([1.0, 0.2, 0.2]);
    let n = mesh.positions.len();
    mesh.joints = (0..n).map(|v| [(v % 3) as u16, 0, 0, 0]).collect();
    mesh.weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
    let clip = GlbClip {
        name: "wave".to_owned(),
        channels: vec![GlbChannel {
            joint: 1,
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 1.0],
            values: vec![0.5, 0.0, 0.0, 0.5, 0.5, 0.0],
        }],
    };
    let model = GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: std::slice::from_ref(&clip),
        base_color: None,
    };
    p.bytes(rel, &write_glb_model(&model).unwrap());
}

// ---- M5 5.5 mutants: every expected value is Godot 4.7's (class reference, or measured with
// the prebuilt 4.7.2 binary where the reference is silent; noted "measured").

/// One position track on `tip` (x carries the value) or a rotation track, as Godot saves it.
const TRACKS: &str = r#"[gd_resource type="AnimationLibrary" format=3]

[sub_resource type="Animation" id="Animation_default"]
resource_name = "default"
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 4, 0, 0)

[sub_resource type="Animation" id="Animation_nearest"]
resource_name = "nearest"
length = 1.0
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/interp = 0
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 4, 0, 0)

[sub_resource type="Animation" id="Animation_long"]
resource_name = "long"
length = 2.0
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 2, 1, 4, 0, 0)

[sub_resource type="Animation" id="Animation_fine"]
resource_name = "fine"
length = 1.0
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 0.01, 1, 1, 0, 0, 1, 1, 1, 0, 0)

[sub_resource type="Animation" id="Animation_looped"]
resource_name = "looped"
length = 1.0
loop_mode = 1
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 4, 0, 0)

[sub_resource type="Animation" id="Animation_pingpong"]
resource_name = "pingpong"
length = 1.0
loop_mode = 2
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 4, 0, 0)

[sub_resource type="Animation" id="Animation_toggled"]
resource_name = "toggled"
length = 1.0
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/enabled = true
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 4, 0, 0)
tracks/1/type = "position_3d"
tracks/1/path = NodePath("Hero/Skeleton3D:base")
tracks/1/enabled = false
tracks/1/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 4, 0, 0)

[sub_resource type="Animation" id="Animation_turn"]
resource_name = "turn"
length = 1.0
tracks/0/type = "rotation_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 2, 1, 1, 0, 1.4142135, 0, 1.4142135)

[sub_resource type="Animation" id="Animation_cubic"]
resource_name = "cubic"
length = 1.0
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/interp = 2
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 0.5, 1, 2, 0, 0, 1, 1, 0, 0, 0)

[sub_resource type="Animation" id="Animation_stacked"]
resource_name = "stacked"
length = 1.0
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 0.5, 1, 1, 0, 0, 0.5, 1, 5, 0, 0, 1, 1, 5, 0, 0)

[resource]
_data = {
&"default": SubResource("Animation_default"),
&"nearest": SubResource("Animation_nearest"),
&"long": SubResource("Animation_long"),
&"fine": SubResource("Animation_fine"),
&"looped": SubResource("Animation_looped"),
&"pingpong": SubResource("Animation_pingpong"),
&"toggled": SubResource("Animation_toggled"),
&"turn": SubResource("Animation_turn"),
&"cubic": SubResource("Animation_cubic"),
&"stacked": SubResource("Animation_stacked")
}
"#;

/// The sampled clip `name` of a document read from a [`TRACKS`] project.
fn sampled_clip<'d>(doc: &'d IxDocument, name: &str) -> &'d concordia_interchange::IxSampledClip {
    doc.animations
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.sampled.as_ref())
        .unwrap_or_else(|| panic!("{name} is sampled: {:?}", doc.report.entries))
}

/// `tip`'s sampled x at `frame` of clip `name`.
fn tip_x(doc: &IxDocument, name: &str, frame: usize) -> f64 {
    sampled_clip(doc, name).bones["tip"].translation[frame][0]
}

fn close(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 1e-5, "{what}: {a} vs {b}");
}

/// Track sampling as Godot's `Animation` interpolates (measured, 4.7): linear by default (a new
/// track's interpolation is LINEAR), `length` defaulting to 1 s, nearest holding the key before,
/// rotations slerped between normalized keys, a later key at the same time winning, the rate the
/// first that puts every key on a frame (nearest tracks kept at their keys); cubic plays linearly
/// (reported).
#[test]
fn tracks_sample_as_godot_interpolates() {
    let subs = one_shot("").replace("&\"wave\"", "&\"looped\"");
    let doc = library_project_with(&subs, TRACKS).read();
    let default = sampled_clip(&doc, "default");
    assert_eq!(
        (default.rate, default.frames),
        (30, 30),
        "length defaults to 1 s"
    );
    close(
        tip_x(&doc, "default", 15),
        2.0,
        "linear by default, halfway",
    );
    // Nearest holds the key before (Godot: 0 at 0.75 s): kept at its keys, stepped (21.88).
    let nearest = &sampled_clip(&doc, "nearest").keyed["tip"];
    assert!(nearest.translation.step);
    assert_eq!(nearest.translation.times, [0.0, 1.0]);
    assert_eq!(nearest.values.translation, [[0.0; 3], [4.0, 0.0, 0.0]]);
    close(
        tip_x(&doc, "long", 15),
        1.0,
        "0.5 s of a 2 s segment is a quarter of the way",
    );
    assert_eq!(
        sampled_clip(&doc, "fine").rate,
        100,
        "a key at 0.01 s fits 100/s, not 30/s"
    );
    close(tip_x(&doc, "fine", 1), 1.0, "the 0.01 s key is on frame 1");
    close(
        tip_x(&doc, "stacked", 15),
        5.0,
        "the later key at a time wins (Godot: 5 at 0.5 s)",
    );
    close(
        tip_x(&doc, "stacked", 6),
        0.4,
        "before the stacked keys, the first segment",
    );
    close(tip_x(&doc, "cubic", 6), 0.8, "cubic plays linearly");

    let turn = &sampled_clip(&doc, "turn").bones["tip"].rotation;
    let half = 4.5f64.to_radians();
    for (got, want) in turn[3].iter().zip([0.0, half.sin(), 0.0, half.cos()]) {
        close(
            *got,
            want,
            "unnormalized keys slerp as unit ones: 9° at 0.1 s",
        );
    }
    for q in [turn[0], turn[30]] {
        let len = q.iter().map(|c| c * c).sum::<f64>().sqrt();
        close(len, 1.0, "every sampled rotation is a unit quaternion");
    }

    let looping = |name: &str| {
        doc.animations
            .iter()
            .find(|a| a.name == name)
            .unwrap()
            .looping
    };
    assert!(!looping("default"), "LOOP_NONE is Godot's default");
    assert!(looping("looped"), "LOOP_LINEAR loops");
    assert!(
        looping("pingpong"),
        "LOOP_PINGPONG loops (forward, reported)"
    );
    let entries = &doc.report.entries;
    let ping = reported(entries, "loop_mode");
    assert!(
        ping.len() == 1 && ping[0].severity == Severity::Approximated,
        "{ping:?}"
    );
    let toggled = sampled_clip(&doc, "toggled");
    assert!(toggled.bones.contains_key("tip"));
    assert!(
        !toggled.bones.contains_key("base"),
        "a disabled track is skipped"
    );
    let track = reported(entries, "track");
    assert!(
        track
            .iter()
            .any(|e| e.severity == Severity::Info && e.message.contains("disabled")),
        "{track:?}"
    );
    assert!(
        track
            .iter()
            .any(|e| e.severity == Severity::Approximated && e.message.contains("cubic")),
        "{track:?}"
    );
    let AnimNode::Clip { looping, .. } = &graph(&doc).nodes["clip"] else {
        panic!("clip is a clip")
    };
    assert!(*looping, "a clip node loops as its animation does");
}

/// A curve's domain maps onto 0..1 from `min_domain`; an empty domain is refused (linear,
/// reported).
#[test]
fn fade_curve_domains_normalize_from_min() {
    let curve = |domain: &str| {
        let settings = r#"fadein_time = 0.4
fadein_curve = SubResource("c")"#;
        let subs = format!(
            r#"[sub_resource type="Curve" id="c"]
{domain}
_data = [Vector2(1, 0), 0.0, 0.0, 0, 0, Vector2(2, 0.5), 0.0, 0.0, 0, 0, Vector2(3, 1), 0.0, 0.0, 0, 0]
point_count = 3

{}"#,
            one_shot(settings)
        );
        let doc = project(&subs, "", "").read();
        let AnimNode::OneShot { fade_in_curve, .. } = &graph(&doc).nodes["shot"] else {
            unreachable!()
        };
        (
            fade_in_curve.clone(),
            reported(&doc.report.entries, "fadein_curve").len(),
        )
    };
    let (c, reports) = curve("min_domain = 1.0\nmax_domain = 3.0");
    let FadeCurve::Curve(points) = c else {
        panic!("{c:?}")
    };
    let xs: Vec<f32> = points.iter().map(|p| p.x).collect();
    assert_eq!(xs, [0.0, 0.5, 1.0]);
    assert_eq!(reports, 0);
    let (c, reports) = curve("min_domain = 1.0\nmax_domain = 1.0");
    assert_eq!((c, reports), (FadeCurve::Linear, 1), "an empty domain");
}

/// Blend-tree nodes with nothing stored take Godot's defaults (measured, 4.7): time scale 1,
/// seek request −1 with explicit elapse, blend amount 0, no filter unless `filter_enabled`,
/// transition inputs that reset, no transition to self; Add3 plays its `in` input (port 1);
/// only the output's port 0 plays; a negative fade is none; a pending `transition_request`
/// selects its input; a clip feeding two inputs is copied as `<name>-2`.
#[test]
fn blend_tree_nodes_take_godot_defaults() {
    let subs = format!(
        r#"{CLIPS}
[sub_resource type="AnimationNodeAnimation" id="c"]
animation = &"wave"

[sub_resource type="AnimationNodeAnimation" id="d"]
animation = &"wave"

[sub_resource type="AnimationNodeAnimation" id="e"]
animation = &"wave"

[sub_resource type="AnimationNodeTransition" id="tr"]
input_0/name = "first"
input_1/name = "second"

[sub_resource type="AnimationNodeAdd3" id="add3"]

[sub_resource type="AnimationNodeBlend2" id="blend"]
filters = ["Skeleton3D:tip"]

[sub_resource type="AnimationNodeOneShot" id="shot"]
fadein_time = -1.0

[sub_resource type="AnimationNodeTimeScale" id="scale"]

[sub_resource type="AnimationNodeTimeSeek" id="seek"]

[sub_resource type="AnimationNodeBlendTree" id="root"]
nodes/a/node = SubResource("a")
nodes/b/node = SubResource("b")
nodes/c/node = SubResource("c")
nodes/d/node = SubResource("d")
nodes/e/node = SubResource("e")
nodes/tr/node = SubResource("tr")
nodes/add3/node = SubResource("add3")
nodes/blend/node = SubResource("blend")
nodes/shot/node = SubResource("shot")
nodes/scale/node = SubResource("scale")
nodes/seek/node = SubResource("seek")
node_connections = [&"tr", 0, &"a", &"tr", 1, &"b", &"add3", 0, &"c", &"add3", 1, &"tr", &"add3", 2, &"d", &"blend", 0, &"add3", &"blend", 1, &"c", &"shot", 0, &"blend", &"shot", 1, &"e", &"scale", 0, &"shot", &"seek", 0, &"scale", &"output", 1, &"e", &"output", 0, &"seek"]
"#
    );
    let doc = project(&subs, "parameters/tr/transition_request = \"second\"", "").read();
    let g = graph(&doc);
    assert_eq!(g.root, "seek", "the output's port 0");
    let AnimNode::TimeSeek {
        seek_request,
        explicit_elapse,
        ..
    } = &g.nodes["seek"]
    else {
        panic!("{:?}", g.nodes["seek"])
    };
    assert_eq!(g.parameters[seek_request], Parameter::Float(-1.0));
    assert!(*explicit_elapse);
    let AnimNode::TimeScale { scale, .. } = &g.nodes["scale"] else {
        unreachable!()
    };
    assert_eq!(g.parameters[scale], Parameter::Float(1.0));
    let AnimNode::OneShot { fade_in, .. } = &g.nodes["shot"] else {
        unreachable!()
    };
    assert_eq!(*fade_in, 0.0, "a negative fade is none");
    let AnimNode::Blend2 {
        a,
        b,
        amount,
        filter,
        ..
    } = &g.nodes["blend"]
    else {
        unreachable!()
    };
    assert_eq!(g.parameters[amount], Parameter::Float(0.0));
    assert!(filter.is_empty(), "filters apply only with filter_enabled");
    assert_eq!(a, "tr", "Add3 plays its `in` input");
    assert_eq!(b, "c-2", "the second use of c is a copy");
    let AnimNode::Transition {
        inputs,
        select,
        allow_transition_to_self,
        ..
    } = &g.nodes["tr"]
    else {
        unreachable!()
    };
    assert_eq!(inputs.len(), 2, "input_<i>/name counts from 0");
    assert!(inputs.iter().all(|i| i.reset), "inputs reset by default");
    assert!(!allow_transition_to_self);
    assert_eq!(
        g.parameters[select],
        Parameter::Int(1),
        "the pending request selects"
    );
}

/// A filter is a set of bones; an out-of-range parameter value falls back to Godot's default.
#[test]
fn filters_are_sets_and_unusable_values_take_defaults() {
    let subs = format!(
        r#"{CLIPS}
[sub_resource type="AnimationNodeBlend2" id="blend"]
filter_enabled = true
filters = ["Skeleton3D:tip", "Skeleton3D:tip", "Skeleton3D:base"]

[sub_resource type="AnimationNodeBlendTree" id="root"]
nodes/a/node = SubResource("a")
nodes/b/node = SubResource("b")
nodes/blend/node = SubResource("blend")
node_connections = [&"blend", 0, &"a", &"blend", 1, &"b", &"output", 0, &"blend"]
"#
    );
    let doc = project(&subs, "parameters/blend/blend_amount = 1e+300", "").read();
    let g = graph(&doc);
    let AnimNode::Blend2 { amount, filter, .. } = &g.nodes["blend"] else {
        unreachable!()
    };
    assert_eq!(filter, &["base".to_owned(), "tip".to_owned()]);
    assert_eq!(
        g.parameters[amount],
        Parameter::Float(0.0),
        "1e300 has no f32"
    );
}

/// State machines: Godot starts with the last transition from Start (measured, 4.7); with none
/// it plays nothing, so the first state in file order stands in (reported); a condition is false
/// until set; only `AtEnd` waits for the state's end; a root machine is not reported.
#[test]
fn machines_start_and_advance_as_godot_does() {
    let machine = |transitions: &str| {
        format!(
            r#"{CLIPS}
[sub_resource type="AnimationNodeStateMachineTransition" id="auto"]
advance_mode = 2

[sub_resource type="AnimationNodeStateMachineTransition" id="t"]
switch_mode = 1
advance_condition = &"go"

[sub_resource type="AnimationNodeStateMachine" id="root"]
states/b/node = SubResource("b")
states/a/node = SubResource("a")
transitions = [{transitions}]
"#
        )
    };
    let doc = project(
        &machine(r#""Start", "a", SubResource("auto"), "Start", "b", SubResource("auto"), "b", "a", SubResource("t")"#),
        "",
        "",
    )
    .read();
    let g = graph(&doc);
    let AnimNode::StateMachine {
        start, transitions, ..
    } = &g.nodes["root"]
    else {
        unreachable!()
    };
    assert_eq!(start, "b", "the last Start transition");
    assert_eq!(transitions[0].trigger_time, None, "Sync switches at once");
    let condition = transitions[0].condition.as_deref().unwrap();
    assert_eq!(g.parameters[condition], Parameter::Bool(false));
    let e = &doc.report.entries;
    assert!(
        reported(e, "unmapped:state_machine_type").is_empty(),
        "{e:?}"
    );
    assert!(reported(e, "start").is_empty());

    let doc = project(&machine(r#""b", "a", SubResource("t")"#), "", "").read();
    let AnimNode::StateMachine { start, .. } = &graph(&doc).nodes["root"] else {
        unreachable!()
    };
    assert_eq!(start, "b", "the first state in the file");
    assert_eq!(reported(&doc.report.entries, "start").len(), 1);
}

/// Parameter names keep `_`, drop empty segments; set values keep their fractions.
#[test]
fn parameter_names_and_actions_keep_godot_values() {
    use concordia_import_godot::map::anim::parameter_name;
    assert_eq!(
        parameter_name("parameters/lean_x/blend_amount"),
        "lean_x-blend_amount"
    );
    assert_eq!(parameter_name("parameters/a//b"), "a-b");
    assert_eq!(parameter_name("parameters/"), "root");
    assert_eq!(
        parameter_action("parameters/lean/blend_amount", &GodotVariant::Float(0.75)),
        Some(ParameterAction::Float("lean-blend_amount".into(), 0.75))
    );
}

/// Advance expressions read the tree itself when no base node is set (Godot's default `.`),
/// keep an int base value an int, and guess bool first when both types check.
#[test]
fn expressions_type_from_the_base_node() {
    let machine = |expr: &str| {
        format!(
            "{CLIPS}\n[sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"t\"]\nadvance_mode = 2\nadvance_expression = \"{expr}\"\n\n{MACHINE}"
        )
    };
    let doc = project(
        &machine("moving and count > 2"),
        "moving = true\ncount = 3",
        "",
    )
    .read();
    let g = graph(&doc);
    assert_eq!(
        g.parameters["moving"],
        Parameter::Bool(true),
        "read from the tree"
    );
    assert_eq!(g.parameters["count"], Parameter::Int(3));

    let doc = project(&machine("p == q"), "", "").read();
    let g = graph(&doc);
    assert_eq!(g.parameters["p"], Parameter::Bool(false), "bool first");
    assert_eq!(g.parameters["q"], Parameter::Bool(false));
}

/// Godot's tree processes in idle frames by default (measured, 4.7). The physics mode is the
/// engine's fixed step; the idle mode is Info, since the engine draws once per tick (M21 21.87,
/// ADR-0514); only the manual mode is Approximated.
#[test]
fn tree_callback_mode_defaults_to_idle() {
    let subs = format!(
        "{CLIPS}\n[sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"t\"]\n\n{MACHINE}"
    );
    let severities = |params: &str| {
        let doc = project(&subs, params, "").read();
        reported(&doc.report.entries, "callback_mode_process")
            .iter()
            .map(|e| e.severity)
            .collect::<Vec<_>>()
    };
    assert_eq!(severities(""), [Severity::Info], "idle by default");
    assert_eq!(severities("callback_mode_process = 1"), [Severity::Info]);
    assert_eq!(
        severities("callback_mode_process = 0"),
        Vec::<Severity>::new(),
        "physics"
    );
    assert_eq!(
        severities("callback_mode_process = 2"),
        [Severity::Approximated],
        "manual"
    );
}

/// SkeletonIK3D and LookAtModifier3D settings at Godot's defaults and units (class reference;
/// measured, 4.7): min distance 0.01 and 10 iterations, influence over the deprecated
/// interpolation and within its 0..1 range, the tip's basis followed unless
/// `override_tip_basis` is off, the pole the mid bone without a magnet; the look-at's forward
/// axis +Z, BoneAxis order (+X, −X, +Y, −Y, +Z, −Z), its limit the whole span in radians (π/2
/// turns 45° each way) and only with `use_angle_limitation`.
#[test]
fn modifier_settings_take_godot_defaults_and_units() {
    let p = Project::new();
    arm_glb(&p, "models/arm.glb");
    p.write(
        "scenes/main.tscn",
        r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/arm.glb" id="1_arm"]

[node name="Root" type="Node3D"]

[node name="Arm" parent="." instance=ExtResource("1_arm")]

[node name="Plain" type="SkeletonIK3D" parent="Arm/Skeleton3D"]
root_bone = &"shoulder"
tip_bone = &"hand"
override_tip_basis = false
influence = 0.25
interpolation = 0.75

[node name="Loose" type="SkeletonIK3D" parent="Arm/Skeleton3D"]
root_bone = &"elbow"
tip_bone = &"hand"
influence = 1.5

[node name="Clamped" type="SkeletonIK3D" parent="Arm/Skeleton3D"]
root_bone = &"elbow"
tip_bone = &"hand"
max_iterations = 0
min_distance = 0.0

[node name="Apart" type="SkeletonIK3D" parent="Arm/Skeleton3D"]
root_bone = &"shoulder"
tip_bone = &"prop"

[node name="LookDefault" type="LookAtModifier3D" parent="Arm/Skeleton3D"]
bone_name = "hand"

[node name="LookX" type="LookAtModifier3D" parent="Arm/Skeleton3D"]
bone_name = "hand"
forward_axis = 1
primary_rotation_axis = 2
use_angle_limitation = true
primary_limit_angle = 1.5707964

[node name="LookZ" type="LookAtModifier3D" parent="Arm/Skeleton3D"]
bone_name = "hand"
forward_axis = 5
primary_rotation_axis = 2
influence = 0.5
primary_limit_angle = 1.0

[node name="LookWide" type="LookAtModifier3D" parent="Arm/Skeleton3D"]
bone_name = "hand"
use_angle_limitation = true
primary_limit_angle = 5.0
"#,
    );
    let doc = p.read();
    let rig = |name: &str| {
        &doc.rigs
            .iter()
            .find(|r| r.id.as_str().ends_with(&format!("/{name}")))
            .unwrap_or_else(|| panic!("no rig {name}: {:?}", doc.report.entries))
            .rig
    };
    let lit = |v: f32| Input::Lit(Value::F32(v));
    let Unit::TwoBoneIk { pole, weight, .. } = &rig("Plain").units["solve"] else {
        panic!("{:?}", rig("Plain").units)
    };
    assert_eq!(
        pole,
        &Input::Bone("elbow".into()),
        "no magnet: the mid bone"
    );
    assert_eq!(weight, &lit(0.25), "influence wins over interpolation");
    assert_eq!(rig("Plain").controls["target"].value, ControlValue::Vec3);
    let Unit::FabrikIk {
        tolerance,
        max_iterations,
        weight,
        ..
    } = &rig("Loose").units["solve"]
    else {
        unreachable!()
    };
    assert_eq!((*tolerance, *max_iterations), (0.01, 10));
    assert_eq!(weight, &lit(1.0), "influence stays in 0..1");
    assert_eq!(
        rig("Loose").controls["target"].value,
        ControlValue::Transform
    );
    let Unit::FabrikIk {
        tolerance,
        max_iterations,
        ..
    } = &rig("Clamped").units["solve"]
    else {
        unreachable!()
    };
    assert_eq!(
        (*tolerance, *max_iterations),
        (1e-6, 1),
        "the engine's least"
    );
    assert!(
        !doc.rigs.iter().any(|r| r.id.as_str().ends_with("/Apart")),
        "prop is a second root (parent −1), not below shoulder"
    );

    let look = |name: &str| match &rig(name).units["solve"] {
        Unit::LookAt {
            weights,
            aim_axis,
            up_axis,
            limit_deg: Input::Lit(Value::F32(limit)),
            ..
        } => (weights.clone(), *aim_axis, *up_axis, *limit),
        other => panic!("{other:?}"),
    };
    let check = |name: &str, want: (Vec<f32>, Axis, Axis, f32), why: &str| {
        let got = look(name);
        assert_eq!(
            (&got.0, got.1, got.2),
            (&want.0, want.1, want.2),
            "{name}: {why}"
        );
        assert!(
            (got.3 - want.3).abs() < 1e-3,
            "{name}'s limit {} vs {}",
            got.3,
            want.3
        );
    };
    check(
        "LookDefault",
        (vec![1.0], Axis::PosZ, Axis::PosY, 180.0),
        "defaults",
    );
    check(
        "LookX",
        (vec![1.0], Axis::NegX, Axis::PosZ, 45.0),
        "−X, up Z, π/2 span",
    );
    check(
        "LookZ",
        (vec![0.5], Axis::NegZ, Axis::PosY, 180.0),
        "Z along the aim falls back to Y; no limit without use_angle_limitation",
    );
    check(
        "LookWide",
        (vec![1.0], Axis::PosZ, Axis::PosY, 5f32.to_degrees() / 2.0),
        "a 5 rad span",
    );
}

/// Godot lets a bone's parent come after it (measured, 4.7): a skeleton saved that way chains.
#[test]
fn bone_parents_may_follow_their_children() {
    let p = Project::new();
    arm_glb(&p, "models/arm.glb");
    p.write(
        "scenes/main.tscn",
        r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/arm.glb" id="1_arm"]

[node name="Root" type="Node3D"]

[node name="Arm" parent="." instance=ExtResource("1_arm")]

[node name="Skeleton3D" parent="Arm"]
bones/0/name = "hand"
bones/0/parent = 1
bones/1/name = "elbow"
bones/1/parent = 2
bones/2/name = "shoulder"
bones/2/parent = -1

[node name="Reach" type="SkeletonIK3D" parent="Arm/Skeleton3D"]
root_bone = &"shoulder"
tip_bone = &"hand"
"#,
    );
    let doc = p.read();
    let [r] = doc.rigs.as_slice() else {
        panic!("{:?}", doc.report.entries)
    };
    assert!(
        matches!(&r.rig.units["solve"], Unit::TwoBoneIk { root, mid, tip, .. } if (root.as_str(), mid.as_str(), tip.as_str()) == ("shoulder", "elbow", "hand")),
        "{:?}",
        r.rig.units
    );
}

/// Godot's scene importer loops a model clip whose name begins or ends with `loop` or `cycle`
/// ("Importing 3D scenes").
#[test]
fn model_clips_loop_by_name() {
    use concordia_import_godot::map::anim::looping_by_name;
    assert!(looping_by_name("walk_loop"), "ends with the token");
    assert!(looping_by_name("cycle_run"), "begins with it");
    assert!(!looping_by_name("walk"));
}

/// A `NodePath` from a node, as Godot's `get_node` resolves it inside the scene: `..` climbs,
/// climbing to the root is `.`, and absolute paths or paths above the root leave the scene.
#[test]
fn node_paths_resolve_inside_the_scene() {
    use concordia_import_godot::map::view::relative_path;
    assert_eq!(relative_path("A/B", "../C").as_deref(), Some("A/C"));
    assert_eq!(relative_path("A", "..").as_deref(), Some("."), "the root");
    assert_eq!(relative_path("A", "../.."), None, "above the root");
    assert_eq!(relative_path(".", "/root/Main/A"), None, "absolute");
    assert_eq!(relative_path(".", "A/B:position").as_deref(), Some("A/B"));
}

/// M21 21.20: a player over a node tree with no skeleton. Its value and transform tracks map to
/// property tracks in interchange units, and the tracks that can't be played are reported with
/// precise names: methods need an agent, while audio and unmappable properties are Dropped.
/// The player is wired to its own node, and nothing is Blocked.
const PROPS: &str = r#"[gd_scene format=3]

[sub_resource type="Animation" id="swing"]
resource_name = "swing"
length = 1.0
loop_mode = 1
tracks/0/type = "value"
tracks/0/path = NodePath("Body/Arm:rotation")
tracks/0/interp = 2
tracks/0/loop_wrap = false
tracks/0/keys = {
"times": PackedFloat32Array(0, 0.5, 1),
"transitions": PackedFloat32Array(1, 1, 1),
"update": 0,
"values": [Vector3(0, 0, 0), Vector3(0, 1.5707964, 0), Vector3(0, 0, 0)]
}
tracks/1/type = "position_3d"
tracks/1/path = NodePath("Body")
tracks/1/interp = 1
tracks/1/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 0, 2, 0)
tracks/2/type = "value"
tracks/2/path = NodePath("Body/Mesh:material_override:albedo_color")
tracks/2/interp = 1
tracks/2/keys = {
"times": PackedFloat32Array(0),
"transitions": PackedFloat32Array(1),
"update": 0,
"values": [Color(1, 0, 0, 1)]
}
tracks/3/type = "method"
tracks/3/path = NodePath(".")
tracks/3/interp = 1
tracks/3/keys = {
"times": PackedFloat32Array(0.5),
"transitions": PackedFloat32Array(1),
"values": [{"args": [], "method": &"swing_hit"}]
}
tracks/4/type = "audio"
tracks/4/path = NodePath("Body")
tracks/4/interp = 1
tracks/4/keys = {
"clips": [],
"times": PackedFloat32Array()
}
tracks/6/type = "value"
tracks/6/path = NodePath("Lamp:light_energy")
tracks/6/interp = 1
tracks/6/keys = {
"times": PackedFloat32Array(0, 1),
"transitions": PackedFloat32Array(1, 1),
"update": 0,
"values": [1.0, 2.0]
}
tracks/5/type = "value"
tracks/5/path = NodePath("Body:visible")
tracks/5/interp = 1
tracks/5/keys = {
"times": PackedFloat32Array(0, 0.5),
"transitions": PackedFloat32Array(1, 1),
"update": 1,
"values": [true, false]
}

[sub_resource type="AnimationLibrary" id="lib"]
_data = {
&"swing": SubResource("swing")
}

[node name="Enemy" type="Node3D"]

[node name="Body" type="Node3D" parent="."]

[node name="Arm" type="Node3D" parent="Body"]

[node name="Mesh" type="MeshInstance3D" parent="Body"]

[node name="Lamp" type="OmniLight3D" parent="."]

[node name="AnimationPlayer" type="AnimationPlayer" parent="."]
libraries = {
&"": SubResource("lib")
}
autoplay = "swing"
"#;

#[test]
fn node_tracks_become_property_tracks() {
    use concordia_interchange::{IxAnimProperty, IxPropertyValue, IxTrackInterpolation};
    let p = Project::new();
    p.write("scenes/props.tscn", PROPS);
    let doc = p.read();
    let clip = sampled_clip(&doc, "swing");
    assert!(clip.bones.is_empty(), "no skeleton: {:?}", clip.bones);
    let props: Vec<(&str, &IxAnimProperty)> = clip
        .properties
        .iter()
        .map(|t| (t.node.as_str(), &t.property))
        .collect();
    assert_eq!(props.len(), 4, "{props:?} {:?}", doc.report.entries);

    // `rotation` is Euler radians in Godot's default YXZ order; it becomes degrees.
    let arm = &clip.properties[0];
    assert_eq!(arm.node, "Body/Arm");
    assert!(matches!(arm.property, IxAnimProperty::EulerRotation(_)));
    assert_eq!(arm.interpolation, IxTrackInterpolation::Cubic);
    let IxPropertyValue::Numbers(mid) = &arm.keys[1].value else {
        panic!("numbers")
    };
    close(mid[1], 90.0, "radians become degrees");
    // Catmull-Rom slopes, zero at the end keys and at the middle key, which is symmetric.
    for k in &arm.keys {
        assert!(
            k.tangents.iter().all(|m| m.abs() < 1e-3),
            "{:?}",
            k.tangents
        );
    }
    assert_eq!(clip.properties[1].property, IxAnimProperty::Translation);
    assert_eq!(clip.properties[2].property, IxAnimProperty::Visible);
    assert_eq!(
        clip.properties[2].interpolation,
        IxTrackInterpolation::Nearest,
        "discrete updates hold"
    );
    let lamp = &clip.properties[3];
    assert!(
        matches!(lamp.property, IxAnimProperty::LightIntensity { .. }),
        "{lamp:?}"
    );
    let IxPropertyValue::Numbers(end) = &lamp.keys[1].value else {
        panic!("numbers")
    };
    close(end[0], 2.0, "light energy keeps Godot's units in the IR");
    let plan = p.lower(&doc);
    let text = file(&plan, "swing.clip.ron");
    assert!(
        text.contains("PointLight") && text.contains("/intensity_lumens"),
        "{text}"
    );

    let why = |needle: &str| {
        doc.report
            .entries
            .iter()
            .find(|e| e.message.contains(needle))
            .unwrap_or_else(|| panic!("{needle}: {:?}", doc.report.entries))
    };
    assert_eq!(why("albedo_color").severity, Severity::Dropped);
    let method = why("swing_hit");
    assert_eq!(method.severity, Severity::NeedsAgent, "{method:?}");
    assert_eq!(why("audio tracks").severity, Severity::Dropped);
    assert!(
        doc.report
            .entries
            .iter()
            .all(|e| e.severity != Severity::Blocked
                && !e.message.contains("planned: property tracks")),
        "{:?}",
        doc.report.entries
    );
    assert!(text.contains("Hidden") && text.contains("Euler("), "{text}");
}

/// 21.88: a fast curve with keys off every frame, a stepped track, and a length off a frame.
const OFF_FRAME: &str = r#"[gd_resource type="AnimationLibrary" format=3]

[sub_resource type="Animation" id="Animation_fast"]
resource_name = "fast"
length = 0.2537
tracks/0/type = "position_3d"
tracks/0/path = NodePath("Hero/Skeleton3D:tip")
tracks/0/interp = 1
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 0.0123, 1, 1, 0, 0, 0.0371, 1, -1, 0, 0, 0.25, 1, 0, 0, 0)
tracks/1/type = "scale_3d"
tracks/1/path = NodePath("Hero/Skeleton3D:base")
tracks/1/interp = 0
tracks/1/keys = PackedFloat32Array(0, 1, 1, 1, 1, 0.1111, 1, 2, 2, 2)

[resource]
_data = {
&"fast": SubResource("Animation_fast")
}
"#;

/// The fast curve's keys (time, x).
const FAST: [(f32, f32); 4] = [(0.0, 0.0), (0.0123, 1.0), (0.0371, -1.0), (0.25, 0.0)];

/// Godot's value of [`FAST`] at `t`: linear between keys, the ends held.
fn godot_fast(t: f32) -> f32 {
    let after = FAST.partition_point(|k| k.0 <= t);
    match after {
        0 => FAST[0].1,
        n if n == FAST.len() => FAST[n - 1].1,
        n => {
            let ((t0, a), (t1, b)) = (FAST[n - 1], FAST[n]);
            a + (b - a) * (t - t0) / (t1 - t0)
        }
    }
}

/// Fidelity check (21.88). Godot plays an `Animation`'s keys where they are, linear between them
/// (a nearest track holding each key until the next), for `length` seconds (class reference:
/// `Animation`, `InterpolationType`, `length`). Before, a clip whose keys no rate puts on frames
/// was resampled at 60/s: the 0.0123 s peak read 0.738 of 1 (worst error 0.36 over the clip), the
/// 0.1111 s step ramped over a frame, and the 0.2537 s clip ran 0.2667 s. Now its keys, their
/// interpolation and its length are kept, and the engine's channels match Godot at every
/// millisecond.
#[test]
fn off_frame_keys_play_at_their_times() {
    let subs = one_shot("").replace("&\"wave\"", "&\"fast\"");
    let p = library_project_with(&subs, OFF_FRAME);
    let doc = p.read();
    let notes: Vec<_> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "sample_rate")
        .collect();
    assert!(
        notes.is_empty(),
        "the keys are kept, not resampled: {notes:#?}"
    );
    let plan = p.lower(&doc);
    let clip = concordia_anim::read_clip(file(&plan, "fast.clip.ron")).unwrap();
    let target = "018bcfe5-6800-7000-a424-6c55076b137f".parse().unwrap();
    let data = clip.bone_clip("fast", target).unwrap();
    assert!((data.duration - 0.2537).abs() < 1e-6, "{}", data.duration);
    let channel = |bone: &str| {
        data.channels
            .iter()
            .find(|c| c.target_name == bone)
            .unwrap_or_else(|| panic!("{bone}: {:?}", data.channels))
    };
    let x = |s: &concordia_anim::PartSample| match s {
        concordia_anim::PartSample::Vec3(v) => v[0],
        other => panic!("{other:?}"),
    };
    let times: Vec<f32> = (0..=253).map(|ms| ms as f32 / 1000.0).collect();
    let after = concordia_anim::sample_channel(channel("tip"), &times);
    let worst = |f: &dyn Fn(f32) -> f32| {
        times
            .iter()
            .map(|t| (f(*t) - godot_fast(*t)).abs())
            .fold(0.0f32, f32::max)
    };
    let engine = |t: f32| x(&after[(t * 1000.0).round() as usize]);
    assert!(worst(&engine) < 1e-5, "after: {}", worst(&engine));
    // The gap before, measured the old way: frames at 60/s, linear between them.
    let resampled = |t: f32| {
        let f = t * 60.0;
        let (a, b) = (godot_fast(f.floor() / 60.0), godot_fast(f.ceil() / 60.0));
        a + (b - a) * f.fract()
    };
    assert!(worst(&resampled) > 0.3, "before: {}", worst(&resampled));
    let peak = concordia_anim::sample_channel(channel("tip"), &[0.0123]);
    assert!((x(&peak[0]) - 1.0).abs() < 1e-5, "the peak");

    // The step lands on its key: Godot's nearest holds 1 until 0.1111 s, then 2.
    let base = concordia_anim::sample_channel(channel("base"), &[0.111, 0.1111, 0.112]);
    let got: Vec<f32> = base.iter().map(x).collect();
    assert_eq!(got, [1.0, 2.0, 2.0]);
}
