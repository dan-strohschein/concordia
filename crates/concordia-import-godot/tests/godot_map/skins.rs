//! M21 21.5: skinned meshes follow their `Skeleton3D`, and `AnimationPlayer` / `AnimationTree`
//! put their player on the skinned meshes of the skeleton they drive. Every fixture is written
//! here (the skinned glTF by `concordia-gen`, the `ArrayMesh` bytes in Godot's layout).

use std::time::{Duration, Instant};

use concordia_import_gltf::GltfImporter;
use concordia_import_model::OutlineReader;
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::{
    ImportPlan, IxAnimatorRef, IxComponent, IxDocument, IxId, ReportEntry, Severity,
};
use serde_json::{Value, json};

use crate::support::{DEST, Project, component, entries, node, registry, scene};

const HERO: &str = "godot:res://models/hero.glb";
const MAIN: &str = "godot:res://scenes/main.tscn";

/// The skinned hero instanced, its player overridden by `player` (properties) and `nodes`
/// appended.
fn hero_scene(player: &str, nodes: &str) -> String {
    format!(
        r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/hero.glb" id="1_hero"]

[node name="Root" type="Node3D"]

[node name="Hero" parent="." instance=ExtResource("1_hero")]

[node name="AnimationPlayer" parent="Hero"]
{player}
{nodes}"#
    )
}

fn hero_project(player: &str, nodes: &str) -> Project {
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    p.write("scenes/main.tscn", &hero_scene(player, nodes));
    p
}

/// The animator on `n`.
fn animator(n: &concordia_interchange::IxNode) -> &IxAnimatorRef {
    match component(n, "Animator") {
        IxComponent::Animator(a) => a,
        _ => unreachable!(),
    }
}

/// The lowered entity named `name` in scene `file`, as JSON by component.
fn entity(plan: &ImportPlan, file: &str, name: &str) -> Value {
    let mut reg = registry();
    concordia_anim::register_types(&mut reg).unwrap();
    let path = format!("{DEST}/scenes/{file}.scene.ron");
    let text = match &plan.files.iter().find(|f| f.path == path).unwrap().content {
        PlannedContent::Text(t) => t,
        other => panic!("{other:?}"),
    };
    let scene = concordia_scene::read_scene(text, &reg).unwrap();
    scene
        .entities
        .iter()
        .map(|e| {
            let all = e
                .components
                .iter()
                .map(|(k, v)| (k.clone(), v.to_json().unwrap()));
            Value::Object(all.collect())
        })
        .find(|c| c["Name"] == json!(name))
        .unwrap_or_else(|| panic!("no {name} in {text}"))
}

/// Entries of `severity` about objects under `prefix`.
fn under<'r>(entries: &'r [ReportEntry], prefix: &str, severity: Severity) -> Vec<&'r ReportEntry> {
    entries
        .iter()
        .filter(|e| e.source_ref.object.starts_with(prefix) && e.severity == severity)
        .collect()
}

/// An instanced glTF's player with `autoplay` plays on the model's skinned mesh: no NeedsAgent
/// for the mesh or the player, and the mesh entity gets `Skinned` and the `AnimPlayer`.
#[test]
fn autoplay_plays_on_the_instanced_models_skinned_mesh() {
    let p = hero_project("autoplay = \"wave\"\nspeed_scale = 2.0", "");
    let doc = p.read();
    let main = scene(&doc, "scenes/main.tscn");
    let skeleton = IxId::new(format!("{MAIN}#Hero/Skeleton3D"));
    let IxComponent::SkinnedMesh {
        skeleton: followed,
        skin,
        ..
    } = component(node(main, "Hero/Skeleton3D/mesh"), "SkinnedMesh")
    else {
        unreachable!()
    };
    assert_eq!(followed.as_ref(), Some(&skeleton));
    let skin = skin.as_ref().unwrap();
    assert_eq!(
        (skin.asset.as_str(), skin.sub_path.as_str()),
        (HERO, "skin/0")
    );
    let a = animator(node(main, "Hero/AnimationPlayer"));
    assert_eq!(a.skeleton.as_ref(), Some(&skeleton));
    assert_eq!(
        a.clip.as_ref().map(IxId::as_str),
        Some(format!("{HERO}::clip/wave").as_str())
    );
    assert_eq!(a.speed, 2.0);
    assert!(doc.skeletons.iter().any(|s| s.id == skeleton));

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let needs = under(&plan.report.entries, "Hero", Severity::NeedsAgent);
    assert!(needs.is_empty(), "{needs:?}");
    let mesh = entity(&plan, "main", "mesh");
    assert!(
        mesh["MeshRenderer"]["mesh"]
            .as_str()
            .unwrap()
            .ends_with("#mesh/mesh/0"),
        "{mesh}"
    );
    assert!(
        mesh["Skinned"]["skin"]
            .as_str()
            .unwrap()
            .ends_with("#skin/0"),
        "{mesh}"
    );
    assert!(
        mesh["AnimPlayer"]["clip"]
            .as_str()
            .unwrap()
            .ends_with("#clip/wave"),
        "{mesh}"
    );
    assert_eq!(mesh["AnimPlayer"]["speed"], 2.0);
    assert_eq!(
        mesh["AnimPlayer"]["looping"], false,
        "`wave` doesn't loop by name"
    );
    let player = entity(&plan, "main", "AnimationPlayer");
    assert!(
        player.get("AnimPlayer").is_none(),
        "the player node holds no player"
    );
}

/// Without `autoplay`, `current_animation` starts the player; with neither nothing plays and
/// nothing is reported (its animator only holds the clips for scripts, M21 21.39).
#[test]
fn current_animation_starts_the_player_and_none_plays_nothing() {
    let p = hero_project("current_animation = \"wave\"", "");
    let doc = p.read();
    let a = animator(node(
        scene(&doc, "scenes/main.tscn"),
        "Hero/AnimationPlayer",
    ));
    assert!(a.clip.is_some());
    let quiet = hero_project("", "");
    let doc = quiet.read();
    let main = scene(&doc, "scenes/main.tscn");
    let idle = animator(node(main, "Hero/AnimationPlayer"));
    assert!(idle.clip.is_none() && idle.controller.is_none(), "{idle:?}");
    assert!(idle.clips.contains_key("wave"), "{idle:?}");
    let plan = quiet.lower(&doc);
    assert!(under(&plan.report.entries, "Hero", Severity::NeedsAgent).is_empty());
    let mesh = entity(&plan, "main", "mesh");
    assert!(
        mesh["Skinned"].is_object() && mesh.get("AnimPlayer").is_none(),
        "{mesh}"
    );
}

const TREE: &str = r#"
[node name="Tree" type="AnimationTree" parent="."]
tree_root = SubResource("root")
anim_player = NodePath("../Hero/AnimationPlayer")
"#;

/// An `AnimationTree` naming the model's player drives the model's skeleton: the mesh gets an
/// `AnimGraphPlayer` on the written graph and the player's clips as a `ClipLibrary` (21.69), and
/// an autoplaying player under it is reported.
#[test]
fn animation_tree_drives_the_models_skeleton() {
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    let text = hero_scene("autoplay = \"wave\"", TREE).replacen(
        "[node name=\"Root\"",
        "[sub_resource type=\"AnimationNodeAnimation\" id=\"a\"]\nanimation = &\"wave\"\n\n[sub_resource type=\"AnimationNodeBlendTree\" id=\"root\"]\nnodes/a/node = SubResource(\"a\")\nnode_connections = [&\"output\", 0, &\"a\"]\n\n[node name=\"Root\"",
        1,
    );
    p.write("scenes/main.tscn", &text);
    let doc = p.read();
    let main = scene(&doc, "scenes/main.tscn");
    let a = animator(node(main, "Tree"));
    assert_eq!(
        a.skeleton.as_ref().map(IxId::as_str),
        Some(format!("{MAIN}#Hero/Skeleton3D").as_str())
    );
    assert!(a.clips.contains_key("wave"), "{a:?}");
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let mesh = entity(&plan, "main", "mesh");
    assert!(mesh["AnimGraphPlayer"]["graph"].is_string(), "{mesh}");
    assert!(
        mesh["ClipLibrary"]["clips"]["wave"].is_string(),
        "scripts read the tree's clips on the graph's entity: {mesh}"
    );
    assert!(mesh.get("AnimPlayer").is_none(), "{mesh}");
    let shadowed = entries(&plan.report.entries, "Hero/AnimationPlayer");
    assert!(
        shadowed
            .iter()
            .any(|e| e.severity == Severity::Approximated && e.message.contains("driven by Tree")),
        "{shadowed:?}"
    );
    assert!(
        entries(&plan.report.entries, "Tree")
            .iter()
            .all(|e| e.severity != Severity::NeedsAgent)
    );
}

/// Two players driving one skeleton: the first in scene order plays, the second is reported.
#[test]
fn two_players_on_one_skeleton_report_the_second() {
    let second = r#"
[node name="Second" type="AnimationPlayer" parent="."]
root_node = NodePath("../Hero")
libraries = {&"": SubResource("Lib")}
autoplay = "nod"
"#;
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    let text = hero_scene("autoplay = \"wave\"", second).replacen(
        "[node name=\"Root\"",
        "[sub_resource type=\"Animation\" id=\"Nod\"]\nresource_name = \"nod\"\nlength = 1.0\ntracks/0/type = \"position_3d\"\ntracks/0/path = NodePath(\"Skeleton3D:tip\")\ntracks/0/keys = PackedFloat32Array(0, 1, 0, 1, 0, 1, 1, 0, 2, 0)\n\n[sub_resource type=\"AnimationLibrary\" id=\"Lib\"]\n_data = {&\"nod\": SubResource(\"Nod\")}\n\n[node name=\"Root\"",
        1,
    );
    p.write("scenes/main.tscn", &text);
    let doc = p.read();
    let main = scene(&doc, "scenes/main.tscn");
    assert_eq!(
        animator(node(main, "Second")).skeleton,
        animator(node(main, "Hero/AnimationPlayer")).skeleton
    );
    let plan = p.lower(&doc);
    let lost = entries(&plan.report.entries, "Second");
    assert!(
        lost.iter().any(|e| e.severity == Severity::NeedsAgent
            && e.feature == "Animator"
            && e.message.contains("driven by Hero/AnimationPlayer")),
        "{lost:?}"
    );
    let mesh = entity(&plan, "main", "mesh");
    assert!(
        mesh["AnimPlayer"]["clip"]
            .as_str()
            .unwrap()
            .ends_with("#clip/wave"),
        "{mesh}"
    );
}

/// Paths that resolve to nothing are reported where they are written, never panics.
#[test]
fn unresolved_paths_are_reported_precisely() {
    let cases = [
        // (player override, extra nodes, object, feature, severity, message part)
        (
            "autoplay = \"missing\"",
            "",
            "Hero/AnimationPlayer",
            "autoplay",
            Severity::NeedsAgent,
            "\"missing\"",
        ),
        (
            "autoplay = \"wave\"\nroot_node = NodePath(\"../Nowhere\")",
            "",
            "Hero/AnimationPlayer",
            "root_node",
            Severity::NeedsAgent,
            "names no node",
        ),
        (
            "autoplay = \"wave\"\nroot_node = NodePath(\"/root/Abs\")",
            "",
            "Hero/AnimationPlayer",
            "root_node",
            Severity::NeedsAgent,
            "names no node",
        ),
        (
            "",
            "[node name=\"mesh\" parent=\"Hero/Skeleton3D\"]\nskeleton = NodePath(\"../../Nope\")\n",
            "Hero/Skeleton3D/mesh",
            "skeleton",
            Severity::NeedsAgent,
            "names no node",
        ),
        (
            "",
            "[node name=\"mesh\" parent=\"Hero/Skeleton3D\"]\nskeleton = NodePath(\"..\")\n",
            "Hero/Skeleton3D/mesh",
            "",
            Severity::Info,
            "",
        ),
        (
            "",
            "[node name=\"mesh\" parent=\"Hero/Skeleton3D\"]\nskeleton = NodePath(\"../..\")\n",
            "Hero/Skeleton3D/mesh",
            "skeleton",
            Severity::NeedsAgent,
            "a Node3D, not a Skeleton3D",
        ),
        (
            "",
            "[node name=\"mesh\" parent=\"Hero/Skeleton3D\"]\nskeleton = NodePath(\"\")\n",
            "Hero/Skeleton3D/mesh",
            "skeleton",
            Severity::NeedsAgent,
            "is empty",
        ),
    ];
    for (player, nodes, object, feature, severity, part) in cases {
        let p = hero_project(player, nodes);
        let doc = p.read();
        let plan = p.lower(&doc);
        assert_no_silent_drop(&doc, &plan);
        let found = entries(&doc.report.entries, object);
        if feature.is_empty() {
            assert!(found.iter().all(|e| e.feature != "skeleton"), "{found:?}");
            continue;
        }
        assert!(
            found.iter().any(|e| e.feature == feature
                && e.severity == severity
                && e.message.contains(part)),
            "{player} {nodes}: {found:?}"
        );
    }
}

/// A scene instancing a scene that instances the model: ids resolve in the outer scene.
#[test]
fn nested_instances_resolve_in_the_outer_scene() {
    let p = hero_project("autoplay = \"wave\"", "");
    p.write(
        "scenes/level.tscn",
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://scenes/main.tscn\" id=\"1_main\"]\n\n[node name=\"Level\" type=\"Node3D\"]\n\n[node name=\"Guy\" parent=\".\" instance=ExtResource(\"1_main\")]\n",
    );
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let expected = "godot:res://scenes/level.tscn#Guy/Hero/Skeleton3D".to_owned();
    assert_eq!(
        animator(node(level, "Guy/Hero/AnimationPlayer"))
            .skeleton
            .as_ref()
            .map(IxId::as_str),
        Some(expected.as_str())
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let mesh = entity(&plan, "level", "mesh");
    assert!(mesh["AnimPlayer"].is_object(), "{mesh}");
    assert!(under(&plan.report.entries, "Guy", Severity::NeedsAgent).is_empty());
}

/// Two bones (`root` at the origin, `tip` 1 above), a two-quad bar skinned to them through a
/// `Skin` (bind 0 → `tip`, bind 1 → `root`, so indices are remapped) and a looping `bend` clip.
pub fn skeleton_scene() -> String {
    format!(
        r#"[gd_scene format=3]

[sub_resource type="Skin" id="Skin"]
bind_count = 2
bind/0/name = &"tip"
bind/0/bone = -1
bind/0/pose = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, -1, 0)
bind/1/name = &""
bind/1/bone = 0
bind/1/pose = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0)

[sub_resource type="ArrayMesh" id="Bar"]
_surfaces = [{surface}]

[sub_resource type="Animation" id="Bend"]
resource_name = "bend"
length = 1.0
loop_mode = 1
tracks/0/type = "rotation_3d"
tracks/0/path = NodePath("Skeleton3D:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 0.5, 1, 0, 0, 0.7071068, 0.7071068, 1, 1, 0, 0, 0, 1)

[sub_resource type="AnimationLibrary" id="Lib"]
_data = {{&"bend": SubResource("Bend")}}

[node name="Root" type="Node3D"]

[node name="Skeleton3D" type="Skeleton3D" parent="."]
bones/0/name = "root"
bones/0/parent = -1
bones/0/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0)
bones/1/name = "tip"
bones/1/parent = 0
bones/1/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0)

[node name="Body" type="MeshInstance3D" parent="Skeleton3D"]
mesh = SubResource("Bar")
skin = SubResource("Skin")

[node name="AnimationPlayer" type="AnimationPlayer" parent="."]
libraries = {{&"": SubResource("Lib")}}
autoplay = "bend"
"#,
        surface = bar_surface()
    )
}

/// A 0.4 × 2 bar facing +Z: rows at y 0, 1 and 2; the bottom row on bind 1 (`root`), the rest
/// on bind 0 (`tip`). Uncompressed, format version 2, clockwise triangles.
pub fn bar_surface() -> String {
    let rows = [0.0f32, 1.0, 2.0];
    let mut vertex = Vec::new();
    for y in rows {
        for x in [-0.2f32, 0.2] {
            vertex.extend([x, y, 0.0].iter().flat_map(|c| c.to_le_bytes()));
        }
    }
    // Octahedral +Z is (0.5, 0.5).
    for _ in 0..6 {
        vertex.extend(32767u16.to_le_bytes());
        vertex.extend(32767u16.to_le_bytes());
    }
    let mut skin = Vec::new();
    for v in 0..6 {
        let bind: u16 = if v < 2 { 1 } else { 0 };
        for b in [bind, 0, 0, 0] {
            skin.extend(b.to_le_bytes());
        }
        for w in [65535u16, 0, 0, 0] {
            skin.extend(w.to_le_bytes());
        }
    }
    // (bottom-left, bottom-right, top-right, top-left) clockwise from +Z: a, d, c and a, c, b.
    let index: Vec<u8> = [0u16, 2, 3, 0, 3, 1, 2, 4, 5, 2, 5, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let list = |b: &[u8]| {
        let items: Vec<String> = b.iter().map(u8::to_string).collect();
        format!("PackedByteArray({})", items.join(", "))
    };
    let format = 1u64 | 2 | (1 << 10) | (1 << 11) | 4096 | (1 << 35);
    format!(
        "{{\n\"aabb\": AABB(-0.2, 0, 0, 0.4, 2, 0),\n\"format\": {format},\n\"index_count\": 12,\n\"index_data\": {},\n\"primitive\": 3,\n\"skin_data\": {},\n\"vertex_count\": 6,\n\"vertex_data\": {}\n}}",
        list(&index),
        list(&skin),
        list(&vertex)
    )
}

fn skeleton_project() -> Project {
    let p = Project::new();
    p.write("scenes/rig.tscn", &skeleton_scene());
    p
}

/// A scene-defined `Skeleton3D` and a skinned `ArrayMesh`: the skeleton keeps its rests, the
/// mesh is written as a skinned GLB with the skeleton's joints, and the player goes on it.
#[test]
fn scene_skeleton_and_skinned_array_mesh_write_a_skinned_glb() {
    let p = skeleton_project();
    let doc = p.read();
    let [skeleton] = doc.skeletons.as_slice() else {
        panic!("{:?}", doc.skeletons)
    };
    assert_eq!(skeleton.bones, ["root", "tip"]);
    assert_eq!(skeleton.rests[1].parent, Some(0));
    assert_eq!(skeleton.rests[1].transform.translation, [0.0, 1.0, 0.0]);
    let rig = scene(&doc, "scenes/rig.tscn");
    let IxComponent::SkinnedMesh { binds, skin, .. } =
        component(node(rig, "Skeleton3D/Body"), "SkinnedMesh")
    else {
        unreachable!()
    };
    assert!(skin.is_none());
    let bones: Vec<&str> = binds.iter().map(|b| b.bone.as_str()).collect();
    assert_eq!(bones, ["tip", "root"], "by name, else by bone index");
    assert_eq!(binds[0].inverse_bind.unwrap()[13], -1.0);

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    assert!(
        under(&plan.report.entries, "", Severity::NeedsAgent).is_empty(),
        "{:?}",
        plan.report.entries
    );
    let skinned: Vec<&[u8]> = plan
        .files
        .iter()
        .filter(|f| f.path.contains("_skinned") && f.path.ends_with(".glb"))
        .filter_map(|f| match &f.content {
            PlannedContent::Bytes(b) => Some(b.as_slice()),
            _ => None,
        })
        .collect();
    let [glb] = skinned.as_slice() else {
        panic!(
            "{:?}",
            plan.files.iter().map(|f| &f.path).collect::<Vec<_>>()
        )
    };
    let outline = GltfImporter.outline(glb).unwrap();
    assert_eq!(
        outline.joints.len(),
        2,
        "the skeleton's bones are the skin's joints"
    );
    assert!(
        outline
            .tree
            .nodes
            .iter()
            .flat_map(|n| &n.parts)
            .any(|p| p.skin.is_some())
    );
    let body = entity(&plan, "rig", "Body");
    assert!(
        body["Skinned"]["skin"]
            .as_str()
            .unwrap()
            .ends_with("#skin/0"),
        "{body}"
    );
    assert!(
        body["AnimPlayer"]["clip"]
            .as_str()
            .unwrap()
            .ends_with("#clip/bend"),
        "{body}"
    );
    assert_eq!(body["AnimPlayer"]["looping"], true);
}

/// Weights without a skeleton draw static, reported; a skeleton with a cycle is rejected.
#[test]
fn weights_without_a_skeleton_and_broken_skeletons_are_reported() {
    let p = Project::new();
    let text = skeleton_scene().replace("parent=\"Skeleton3D\"", "parent=\".\"");
    p.write("scenes/rig.tscn", &text);
    let doc = p.read();
    let rig = scene(&doc, "scenes/rig.tscn");
    assert!(
        node(rig, "Body")
            .components
            .iter()
            .any(|c| c.kind() == "MeshRenderer")
    );
    let found = entries(&doc.report.entries, "Body");
    assert!(
        found.iter().any(|e| e.feature == "skeleton"
            && e.severity == Severity::Approximated
            && e.message.contains("drawn unskinned")),
        "{found:?}"
    );
    let cyclic = skeleton_scene().replace("bones/0/parent = -1", "bones/0/parent = 1");
    let p = Project::new();
    p.write("scenes/rig.tscn", &cyclic);
    let doc = p.read();
    assert!(doc.skeletons.is_empty());
    assert!(
        entries(&doc.report.entries, "Skeleton3D")
            .iter()
            .any(|e| e.message.contains("cycle")),
        "{:?}",
        doc.report.entries
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
}

/// Saved poses away from the rest are carried and reported as Info (M21 21.98); a non-bone
/// track whose keys can't be read is Dropped, naming the track (M21 21.20 maps readable ones to
/// property tracks).
#[test]
fn poses_and_property_tracks_are_reported() {
    let text = skeleton_scene()
        .replace(
            "bones/1/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0)",
            "bones/1/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0)\nbones/1/position = Vector3(0, 1.5, 0)",
        )
        .replace(
            "tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1,",
            "tracks/1/type = \"value\"\ntracks/1/path = NodePath(\"Skeleton3D/Body:visible\")\ntracks/1/keys = {}\ntracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1,",
        );
    let p = Project::new();
    p.write("scenes/rig.tscn", &text);
    let doc = p.read();
    assert!(
        doc.report.entries.iter().any(|e| e.feature == "bone_pose"
            && e.severity == Severity::Info
            && e.message.contains("tip")),
        "{:?}",
        doc.report.entries
    );
    // M21 21.98: the saved pose is carried (root at rest, tip at its saved 1.5 m).
    let pose = &doc.skeletons[0].pose;
    assert_eq!(pose.len(), 2);
    assert_eq!(pose[0].translation, [0.0, 0.0, 0.0]);
    assert_eq!(pose[1].translation, [0.0, 1.5, 0.0]);
    assert!(
        doc.report.entries.iter().any(|e| e.feature == "track"
            && e.severity == Severity::Dropped
            && e.message
                .contains("track 1 (value on \"Skeleton3D/Body:visible\") is not imported")),
        "{:?}",
        doc.report.entries
    );
}

/// Same project, same document and files.
#[test]
fn skinned_imports_are_deterministic() {
    let p = hero_project("autoplay = \"wave\"", "");
    p.write("scenes/rig.tscn", &skeleton_scene());
    let (a, b) = (p.read(), p.read());
    assert_eq!(a, b);
    assert_eq!(p.lower(&a).files, p.lower(&b).files);
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

/// Wiring players costs about nothing: reading and lowering the fixture with an autoplaying
/// player stays in the order of the same fixture without one.
#[test]
fn wiring_players_keeps_import_time_in_order() {
    let timed = |p: &Project| {
        median(
            (0..5)
                .map(|_| {
                    let start = Instant::now();
                    let doc: IxDocument = p.read();
                    let _ = p.lower(&doc);
                    start.elapsed()
                })
                .collect(),
        )
    };
    let with = hero_project("autoplay = \"wave\"", "");
    with.write("scenes/rig.tscn", &skeleton_scene());
    let without = hero_project("", "");
    without.write(
        "scenes/rig.tscn",
        &skeleton_scene().replace("autoplay = \"bend\"", ""),
    );
    let (w, wo) = (timed(&with), timed(&without));
    assert!(
        w <= wo * 3 + Duration::from_millis(50),
        "{w:?} with players, {wo:?} without"
    );
}

/// M21 21.87: a player that starts nothing and whose clips key only node properties drives no
/// skeleton (Godot applies nothing to one), so it neither competes for the hero's skeleton nor is
/// reported; its clips stay on its own entity for scripts.
#[test]
fn a_property_library_that_starts_nothing_drives_no_skeleton() {
    let flash = r#"
[node name="Flash" type="AnimationPlayer" parent="."]
libraries = {&"": SubResource("Lib")}
"#;
    let text = hero_scene("", flash).replacen(
        "[node name=\"Root\"",
        "[sub_resource type=\"Animation\" id=\"Hit\"]\nresource_name = \"hit\"\nlength = 0.5\ntracks/0/type = \"value\"\ntracks/0/path = NodePath(\"Hero:visible\")\ntracks/0/interp = 0\ntracks/0/keys = {\n\"times\": PackedFloat32Array(0, 0.25),\n\"transitions\": PackedFloat32Array(1, 1),\n\"update\": 1,\n\"values\": [false, true]\n}\n\n[sub_resource type=\"AnimationLibrary\" id=\"Lib\"]\n_data = {&\"hit\": SubResource(\"Hit\")}\n\n[node name=\"Root\"",
        1,
    );
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    p.write("scenes/main.tscn", &text);
    let doc = p.read();
    let main = scene(&doc, "scenes/main.tscn");
    let a = animator(node(main, "Flash"));
    assert_eq!(a.skeleton, None, "{a:?}");
    assert!(a.clips.contains_key("hit"), "{a:?}");
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let reported: Vec<_> = entries(&plan.report.entries, "Flash")
        .into_iter()
        .filter(|e| e.feature == "Animator")
        .collect();
    assert!(reported.is_empty(), "{reported:?}");
    let flash = entity(&plan, "main", "Flash");
    assert!(flash["ClipLibrary"]["clips"]["hit"].is_string(), "{flash}");
    let mesh = entity(&plan, "main", "mesh");
    assert!(
        mesh["ClipLibrary"]["clips"]["wave"].is_string(),
        "the model's player keeps its clips on the skinned mesh: {mesh}"
    );
}
