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
use concordia_rig::format::Unit;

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
fn file<'p>(plan: &'p ImportPlan, suffix: &str) -> &'p str {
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
    let player = r#"
[node name="Moves" type="AnimationPlayer" parent="."]
libraries = {&"": ExtResource("2_lib")}
"#;
    let p = project(subs, "", player);
    p.write("anims/moves.tres", LIBRARY);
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
    assert!(ix.animations[index].as_str().ends_with("#Animation_reset"));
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

/// A skinned arm: `shoulder` → `elbow` → `hand`, with a clip `wave`.
fn arm_glb(p: &Project, rel: &str) {
    let skin = GlbSkin::with_rest_inverse_binds(vec![
        GlbJoint::new("shoulder", None, [0.0, 1.0, 0.0]),
        GlbJoint::new("elbow", Some(0), [0.5, 0.0, 0.0]),
        GlbJoint::new("hand", Some(1), [0.5, 0.0, 0.0]),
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
