//! M21 21.5b: an `AnimationTree`'s `node_connections` and the player it names. Connections are
//! read in both name spellings and every entry that can't be one is reported; a player inside
//! an instanced model (nested or not) is the one its import made, and a player's libraries are
//! read in both of Godot's layouts. Every fixture is written here.

use concordia_assets::{AnimGraph, AnimNode};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::{IxComponent, IxDocument, ReportEntry, Severity};

use crate::skins::bar_surface;
use crate::support::{Project, component, entries, node, scene};

/// Clips for the model's `wave` and the tree's nodes: a TimeScale over a machine (`walk`) as
/// the one-shot's base, a Transition between two clips under a TimeScale as its shot.
fn subs(q: &str) -> String {
    let name = |n: &str| format!("{q}{n}\"");
    let links = [
        ("output", 0, "attack_shot"),
        ("locomotion_speed", 0, "locomotion"),
        ("attack_pick", 0, "attack1"),
        ("attack_pick", 1, "attack2"),
        ("attack_speed", 0, "attack_pick"),
        ("attack_shot", 0, "locomotion_speed"),
        ("attack_shot", 1, "attack_speed"),
    ]
    .iter()
    .map(|(to, port, from)| format!("{}, {port}, {}", name(to), name(from)))
    .collect::<Vec<_>>()
    .join(", ");
    format!(
        r#"[sub_resource type="AnimationNodeAnimation" id="idle"]
animation = &"wave"

[sub_resource type="AnimationNodeAnimation" id="walk"]
animation = &"wave"

[sub_resource type="AnimationNodeAnimation" id="a1"]
animation = &"wave"

[sub_resource type="AnimationNodeAnimation" id="a2"]
animation = &"wave"

[sub_resource type="AnimationNodeStateMachineTransition" id="start"]
advance_mode = 2

[sub_resource type="AnimationNodeStateMachineTransition" id="go"]
advance_condition = &"moving"

[sub_resource type="AnimationNodeStateMachine" id="machine"]
states/idle/node = SubResource("idle")
states/walk/node = SubResource("walk")
transitions = ["Start", "idle", SubResource("start"), "idle", "walk", SubResource("go")]

[sub_resource type="AnimationNodeTimeScale" id="scale"]

[sub_resource type="AnimationNodeTimeScale" id="scale2"]

[sub_resource type="AnimationNodeTransition" id="pick"]
input_0/name = "attack1"
input_1/name = "attack2"

[sub_resource type="AnimationNodeOneShot" id="shot"]

[sub_resource type="AnimationNodeBlendTree" id="root"]
nodes/locomotion/node = SubResource("machine")
nodes/locomotion_speed/node = SubResource("scale")
nodes/attack1/node = SubResource("a1")
nodes/attack2/node = SubResource("a2")
nodes/attack_pick/node = SubResource("pick")
nodes/attack_speed/node = SubResource("scale2")
nodes/attack_shot/node = SubResource("shot")
node_connections = [{links}]
"#
    )
}

/// `main.tscn`: the hero model instanced as `model` and the tree over `subs`, whose player is
/// `player`.
fn tree_scene(subs: &str, player: &str) -> String {
    format!(
        r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/hero.glb" id="1_hero"]

{subs}
[node name="Enemy" type="Node3D"]

[node name="model" parent="." instance=ExtResource("1_hero")]

[node name="AnimationTree" type="AnimationTree" parent="."]
tree_root = SubResource("root")
anim_player = NodePath("{player}")
"#
    )
}

fn project(subs: &str, player: &str) -> Project {
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    p.write("scenes/main.tscn", &tree_scene(subs, player));
    p
}

/// The document's one graph.
fn graph(doc: &IxDocument) -> &AnimGraph {
    match doc.anim_graphs.as_slice() {
        [g] => &g.graph,
        other => panic!("{} graphs: {:#?}", other.len(), doc.report.entries),
    }
}

/// The tree's entries of `severity`.
fn tree_entries(doc: &IxDocument, severity: Severity) -> Vec<&ReportEntry> {
    entries(&doc.report.entries, "AnimationTree")
        .into_iter()
        .filter(|e| e.severity == severity)
        .collect()
}

/// Asserts an entry on the tree has `severity` and a message containing `part`.
fn assert_reported(doc: &IxDocument, severity: Severity, part: &str) {
    let found = tree_entries(doc, severity);
    assert!(
        found.iter().any(|e| e.message.contains(part)),
        "no {severity:?} entry with {part:?}: {found:#?}"
    );
}

/// `node_connections` as StringNames and as plain strings give the same graph: every node
/// wired, nothing blocked, and the machine nested in the blend tree.
#[test]
fn connections_read_in_both_spellings() {
    let mut graphs = Vec::new();
    for quote in ["&\"", "\""] {
        let p = project(&subs(quote), "../model/AnimationPlayer");
        let doc = p.read();
        assert!(tree_entries(&doc, Severity::Blocked).is_empty(), "{quote}");
        assert!(
            tree_entries(&doc, Severity::NeedsAgent).is_empty(),
            "{quote}"
        );
        let g = graph(&doc).clone();
        assert_eq!(g.root, "attack_shot");
        let AnimNode::OneShot { base, shot, .. } = &g.nodes["attack_shot"] else {
            panic!("{:?}", g.nodes["attack_shot"]);
        };
        assert_eq!(
            (base.as_str(), shot.as_str()),
            ("locomotion_speed", "attack_speed")
        );
        assert!(
            matches!(&g.nodes["locomotion_speed"], AnimNode::TimeScale { input, .. } if input == "locomotion")
        );
        assert!(matches!(
            &g.nodes["locomotion"],
            AnimNode::StateMachine { .. }
        ));
        assert!(matches!(
            &g.nodes["attack_pick"],
            AnimNode::Transition { .. }
        ));
        let plan = p.lower(&doc);
        assert_no_silent_drop(&doc, &plan);
        graphs.push(g);
    }
    assert_eq!(
        graphs[0], graphs[1],
        "the spelling doesn't change the graph"
    );
}

/// Entries that can't be connections are each reported with their index and why; the inputs
/// they leave empty, and inputs whose source plays nothing, are reported by name.
#[test]
fn bad_connection_entries_are_reported_precisely() {
    let cases = [
        // (replace, with, severity, message part)
        (
            "&\"attack_pick\", 1, &\"attack2\"",
            "&\"attack_pick\", 1.5, &\"attack2\"",
            Severity::Dropped,
            "entry 3 is skipped: its input index is float, not an int",
        ),
        (
            "&\"attack_pick\", 1, &\"attack2\"",
            "&\"attack_pick\", -1, &\"attack2\"",
            Severity::Dropped,
            "entry 3 is skipped: its input index -1 is negative",
        ),
        (
            "&\"attack_pick\", 1, &\"attack2\"",
            "&\"attack_pick\", 1, 7",
            Severity::Dropped,
            "entry 3 is skipped: its from node is int, not a name",
        ),
        (
            "&\"attack_pick\", 1, &\"attack2\"",
            "&\"attack_pick\", 0, &\"attack2\"",
            Severity::Dropped,
            "entry 3 connects attack_pick's input 0 again",
        ),
        (
            "&\"attack_pick\", 1, &\"attack2\"",
            "&\"attack_pick\", 1, &\"attack9\"",
            Severity::Blocked,
            "node_connections names attack9, which is not a node of the blend tree",
        ),
        (
            "&\"attack_shot\", 1, &\"attack_speed\"]",
            "&\"attack_shot\", 1, &\"attack_speed\", &\"extra\", 0]",
            Severity::Dropped,
            "entry 7 is skipped: it has 2 of its 3 values",
        ),
        (
            "&\"attack_shot\", 1, &\"attack_speed\"",
            "&\"attack_shot\", 2, &\"attack_speed\"",
            Severity::Blocked,
            "attack_shot's input 1 is not connected",
        ),
        (
            "id=\"a1\"]\nanimation = &\"wave\"",
            "id=\"a1\"]\nanimation = &\"jump\"",
            Severity::Blocked,
            "attack_pick's input 0 is attack1, which plays nothing the engine can map",
        ),
    ];
    for (from, to, severity, part) in cases {
        let text = subs("&\"");
        assert!(text.contains(from), "{from}");
        let p = project(&text.replacen(from, to, 1), "../model/AnimationPlayer");
        let doc = p.read();
        assert_reported(&doc, severity, part);
        let plan = p.lower(&doc);
        assert_no_silent_drop(&doc, &plan);
    }
    let p = project(
        &subs("&\"").replace(
            "node_connections = [",
            "node_connections = 3\nunused_links = [",
        ),
        "../model/AnimationPlayer",
    );
    assert_reported(
        &p.read(),
        Severity::Dropped,
        "node_connections is int, not an array",
    );
}

/// The tree's player inside an instanced model is the one the model's import made: its clips
/// play, through a nested instance too; a clip the model lacks and a model without clips are
/// reported precisely.
#[test]
fn players_inside_instanced_models_resolve() {
    let p = project(&subs("&\""), "../model/AnimationPlayer");
    let doc = p.read();
    let main = scene(&doc, "scenes/main.tscn");
    let IxComponent::Animator(a) = component(node(main, "AnimationTree"), "Animator") else {
        unreachable!()
    };
    assert_eq!(
        a.skeleton.as_ref().map(|s| s.as_str()),
        Some("godot:res://scenes/main.tscn#model/Skeleton3D")
    );
    assert!(
        doc.anim_graphs[0]
            .animations
            .iter()
            .all(|c| c.as_str().ends_with("hero.glb::clip/wave")),
        "{:?}",
        doc.anim_graphs[0].animations
    );

    // The model inside an instanced scene that the tree's scene instances.
    let nested = Project::new();
    nested.skinned_glb("models/hero.glb");
    nested.write(
        "scenes/body.tscn",
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://models/hero.glb\" id=\"1_hero\"]\n\n[node name=\"Body\" type=\"Node3D\"]\n\n[node name=\"model\" parent=\".\" instance=ExtResource(\"1_hero\")]\n",
    );
    let text = tree_scene(&subs("&\""), "../body/model/AnimationPlayer").replace(
        "[ext_resource type=\"PackedScene\" path=\"res://models/hero.glb\" id=\"1_hero\"]",
        "[ext_resource type=\"PackedScene\" path=\"res://scenes/body.tscn\" id=\"1_hero\"]",
    );
    nested.write(
        "scenes/main.tscn",
        &text.replace("[node name=\"model\" parent", "[node name=\"body\" parent"),
    );
    let doc = nested.read();
    assert!(tree_entries(&doc, Severity::Blocked).is_empty());
    assert!(tree_entries(&doc, Severity::NeedsAgent).is_empty());
    assert_eq!(graph(&doc).root, "attack_shot");

    let missing = project(
        &subs("&\"").replacen("animation = &\"wave\"", "animation = &\"jump\"", 1),
        "../model/AnimationPlayer",
    );
    assert_reported(
        &missing.read(),
        Severity::Blocked,
        "plays animation \"jump\", which the tree's player doesn't have",
    );

    let still = Project::new();
    still.cube_glb("models/hero.glb");
    still.write(
        "scenes/main.tscn",
        &tree_scene(&subs("&\""), "../model/AnimationPlayer"),
    );
    let doc = still.read();
    let found = tree_entries(&doc, Severity::NeedsAgent);
    assert!(
        found
            .iter()
            .any(|e| e.source_ref.property_path == "anim_player"
                && e.message
                    .contains("model/AnimationPlayer, which is not in the scene")
                && e.message.contains("only when it has animations")),
        "{found:#?}"
    );
}

/// The scene skeleton's rig with its player written the newer way (`libraries/` per library)
/// and a tree over it; the player's `bend` clip holds `tracks`.
fn rig_scene(library: &str, tracks: &str) -> String {
    format!(
        r#"[gd_scene format=3]

[sub_resource type="ArrayMesh" id="Bar"]
_surfaces = [{surface}]

[sub_resource type="Animation" id="Bend"]
resource_name = "bend"
length = 1.0
loop_mode = 1
{tracks}

[sub_resource type="AnimationLibrary" id="Lib"]
_data = {{&"bend": SubResource("Bend")}}

[sub_resource type="AnimationNodeAnimation" id="a"]
animation = &"{library}bend"

[sub_resource type="AnimationNodeTimeScale" id="speed"]

[sub_resource type="AnimationNodeBlendTree" id="root"]
nodes/a/node = SubResource("a")
nodes/speed/node = SubResource("speed")
node_connections = [&"output", 0, &"speed", &"speed", 0, &"a"]

[node name="Root" type="Node3D"]

[node name="model" type="Node3D" parent="."]

[node name="Skeleton3D" type="Skeleton3D" parent="model"]
bones/0/name = "root"
bones/0/parent = -1
bones/0/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0)
bones/1/name = "tip"
bones/1/parent = 0
bones/1/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0)

[node name="Body" type="MeshInstance3D" parent="model/Skeleton3D"]
mesh = SubResource("Bar")

[node name="AnimationPlayer" type="AnimationPlayer" parent="model"]
libraries/{library_key} = SubResource("Lib")

[node name="AnimationTree" type="AnimationTree" parent="."]
tree_root = SubResource("root")
anim_player = NodePath("../model/AnimationPlayer")
"#,
        surface = bar_surface(),
        library_key = library.trim_end_matches('/'),
    )
}

const BONE_TRACK: &str = "tracks/0/type = \"rotation_3d\"\ntracks/0/path = NodePath(\"Skeleton3D:tip\")\ntracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 1, 0, 0, 0.7071068, 0.7071068)";
const AUDIO_TRACK: &str = "tracks/0/type = \"audio\"\ntracks/0/path = NodePath(\"Skeleton3D\")\ntracks/0/keys = {\n\"clips\": [],\n\"times\": PackedFloat32Array()\n}";
const VALUE_TRACK: &str = "tracks/0/type = \"value\"\ntracks/0/path = NodePath(\"Skeleton3D:rotation\")\ntracks/0/keys = {\n\"times\": PackedFloat32Array(0, 1),\n\"transitions\": PackedFloat32Array(1, 1),\n\"update\": 0,\n\"values\": [Vector3(0, 0, 0), Vector3(0, 1, 0)]\n}";

/// `libraries/<name> = …` (one property per library, as newer Godot writes) holds the player's
/// clips like the `libraries` dictionary: the default and a named library both play in the
/// tree, and the property is read (not left as an unknown). A clip of value tracks plays as
/// property tracks (M21 21.20); a clip the import drops (only an audio track) is named as such
/// by the tree.
#[test]
fn per_library_properties_hold_the_players_clips() {
    for library in ["", "moves/"] {
        let p = Project::new();
        p.write("scenes/rig.tscn", &rig_scene(library, BONE_TRACK));
        let doc = p.read();
        assert!(
            tree_entries(&doc, Severity::Blocked).is_empty(),
            "{library}"
        );
        assert_eq!(graph(&doc).root, "speed");
        let player = entries(&doc.report.entries, "model/AnimationPlayer");
        assert!(
            player
                .iter()
                .all(|e| !e.source_ref.property_path.starts_with("libraries")),
            "{player:#?}"
        );
        let plan = p.lower(&doc);
        assert_no_silent_drop(&doc, &plan);
    }
    let p = Project::new();
    p.write("scenes/rig.tscn", &rig_scene("", VALUE_TRACK));
    let doc = p.read();
    assert!(
        tree_entries(&doc, Severity::Blocked).is_empty(),
        "{:#?}",
        doc.report.entries
    );
    assert_no_silent_drop(&doc, &p.lower(&doc));
    let p = Project::new();
    p.write("scenes/rig.tscn", &rig_scene("", AUDIO_TRACK));
    assert_reported(
        &p.read(),
        Severity::Blocked,
        "plays animation \"bend\", which the tree's player has but the import couldn't map",
    );
}

/// A model's `.import` that slices an animation is reported by animation, naming the slices; a
/// loop mode maps onto the clip (M21 21.25) and the keys Godot writes at their defaults are quiet.
#[test]
fn animation_import_overrides_are_reported_by_name() {
    let p = project(&subs("&\""), "../model/AnimationPlayer");
    let import = |wave: &str| {
        format!(
            "[remap]\n\nimporter=\"scene\"\n\n[params]\n\n_subresources={{\n\"animations\": {{\n\"wave\": {{\n{wave}\n}}\n}}\n}}\n"
        )
    };
    let about = |p: &Project| {
        let doc = p.read();
        entries(&doc.report.entries, "res://models/hero.glb.import")
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    p.write(
        "models/hero.glb.import",
        &import("\"slices/amount\": 2,\n\"slice_1/name\": \"wave_in\",\n\"slice_2/name\": \"wave_out\",\n\"settings/loop_mode\": 1"),
    );
    let found = about(&p);
    let at_wave = |part: &str| {
        found.iter().any(|e| {
            e.severity == Severity::NeedsAgent
                && e.source_ref.property_path == "_subresources/animations/wave"
                && e.message.contains(part)
        })
    };
    assert!(
        at_wave("split into 2 clips on import (wave_in, wave_out)"),
        "{found:#?}"
    );
    assert!(
        found.iter().all(|e| !e.message.contains("loop mode")),
        "loop mode 1 loops the clip (M21 21.25), so it needs no entry: {found:#?}"
    );
    assert!(
        found
            .iter()
            .all(|e| e.source_ref.property_path != "_subresources"),
        "only animations are overridden: {found:#?}"
    );
    p.write(
        "models/hero.glb.import",
        &import("\"settings/loop_mode\": 0,\n\"slices/amount\": 0,\n\"slice_1/name\": \"\",\n\"save_to_file/enabled\": false"),
    );
    // M21 21.102: an animated model's clips bake at Godot's default rate, reported as Info.
    let quiet = about(&p);
    assert!(
        quiet
            .iter()
            .all(|e| e.source_ref.property_path == "animation/fps" && e.severity == Severity::Info),
        "defaults are quiet: {quiet:#?}"
    );
}

/// M21 21.74: an animation saved to a file keeping custom tracks is Info when the saved file has
/// only the model's own track kinds, and Approximated, naming the kinds, when it adds others.
#[test]
fn saved_animations_report_only_real_custom_tracks() {
    let p = project(&subs("&\""), "../model/AnimationPlayer");
    p.write(
        "models/hero.glb.import",
        "[remap]\n\nimporter=\"scene\"\n\n[params]\n\n_subresources={\n\"animations\": {\n\"wave\": {\n\
         \"save_to_file/enabled\": true,\n\"save_to_file/keep_custom_tracks\": true,\n\
         \"save_to_file/path\": \"uid://savedwave1\",\n\
         \"save_to_file/fallback_path\": \"res://anims/wave.tres\"\n}\n}\n}\n",
    );
    let saved = |extra: &str| {
        format!(
            "[gd_resource type=\"Animation\" format=3 uid=\"uid://savedwave1\"]\n\n[resource]\n\
             resource_name = \"wave\"\nlength = 1.0\ntracks/0/type = \"rotation_3d\"\n\
             tracks/0/path = NodePath(\"Skeleton3D:arm\")\n\
             tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1)\n\
             tracks/1/type = \"position_3d\"\ntracks/1/path = NodePath(\"Skeleton3D:arm\")\n\
             tracks/1/keys = PackedFloat32Array(0, 1, 0, 0, 0)\n{extra}"
        )
    };
    let at_wave = |p: &Project| {
        let doc = p.read();
        entries(&doc.report.entries, "res://models/hero.glb.import")
            .into_iter()
            .filter(|e| e.source_ref.property_path == "_subresources/animations/wave")
            .cloned()
            .collect::<Vec<_>>()
    };
    p.write("anims/wave.tres", &saved(""));
    let found = at_wave(&p);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].severity, Severity::Info, "{found:#?}");
    assert!(
        found[0].message.contains("the saved file has none"),
        "{found:#?}"
    );
    p.write(
        "anims/wave.tres",
        &saved(
            "tracks/2/type = \"method\"\ntracks/2/path = NodePath(\".\")\n\
             tracks/3/type = \"audio\"\ntracks/3/path = NodePath(\"Sfx\")\n\
             tracks/4/type = \"method\"\ntracks/4/path = NodePath(\".\")\n",
        ),
    );
    let found = at_wave(&p);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].severity, Severity::Approximated, "{found:#?}");
    assert!(
        found[0]
            .message
            .contains("keeping custom tracks (method, audio)"),
        "{found:#?}"
    );
}

/// A skinned mesh with two surfaces draws both on the skeleton: the second is a skinned child
/// entity with its own skin and the same player.
#[test]
fn every_surface_of_a_skinned_mesh_is_skinned() {
    let p = Project::new();
    let two = rig_scene("", BONE_TRACK).replace(
        &format!("_surfaces = [{}]", bar_surface()),
        &format!("_surfaces = [{0}, {0}]", bar_surface()),
    );
    p.write("scenes/rig.tscn", &two);
    let doc = p.read();
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let text = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("rig.scene.ron"))
        .map(|f| match &f.content {
            concordia_interchange::lower::PlannedContent::Text(t) => t.clone(),
            other => panic!("{other:?}"),
        })
        .unwrap();
    let skinned = text.matches("Skinned").count();
    let graph_players = text.matches("AnimGraphPlayer").count();
    assert!(text.contains("Body_surface_1"), "{text}");
    assert_eq!(skinned, 2, "both surfaces are skinned: {text}");
    assert_eq!(graph_players, 2, "both play the tree: {text}");
    assert!(
        plan.report
            .entries
            .iter()
            .all(|e| e.feature != "mesh_surfaces"),
        "{:#?}",
        plan.report.entries
    );
}

/// Two scenes with the same sampled clip (a shared rig) write it once, and both players name
/// that file's clip.
#[test]
fn equal_clips_in_two_scenes_share_one_file() {
    let p = Project::new();
    p.write("scenes/a.tscn", &crate::skins::skeleton_scene());
    p.write("scenes/b.tscn", &crate::skins::skeleton_scene());
    let doc = p.read();
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let clips: Vec<&str> = plan
        .files
        .iter()
        .filter(|f| f.path.ends_with(".clip.ron"))
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(clips.len(), 1, "{clips:?}");
    let stem = clips[0]
        .rsplit('/')
        .next()
        .unwrap()
        .trim_end_matches(".clip.ron");
    for file in ["a", "b"] {
        let text = plan
            .files
            .iter()
            .find(|f| f.path.ends_with(&format!("/{file}.scene.ron")))
            .map(|f| match &f.content {
                concordia_interchange::lower::PlannedContent::Text(t) => t.clone(),
                other => panic!("{other:?}"),
            })
            .unwrap();
        assert!(text.contains(&format!("#clip/{stem}")), "{file}: {text}");
    }
}
