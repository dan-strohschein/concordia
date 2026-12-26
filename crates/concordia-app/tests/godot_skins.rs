//! M21 21.5 acceptance: a Godot project with an instanced skinned glTF whose `AnimationPlayer`
//! autoplays, the same model under an `AnimationTree`, and a scene-defined `Skeleton3D` with a
//! skinned `ArrayMesh`, imported through `import.run`: nothing about the meshes or players needs
//! an agent, and in a headless play run each character's pose changes over time. With a device,
//! the character is captured at two times into `target/m21/21.5/` (untracked) for review. M21
//! 21.5b adds a blend tree over an instanced model's own player, and a tree over a scene
//! player whose library is a `libraries/` property, on a two-surface skinned mesh.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use concordia_api::Engine;
use concordia_app::Project;
use concordia_assets::{ChannelPath, Interpolation};
use concordia_core::id::SessionId;
use concordia_gen::glb::{GlbChannel, GlbClip, GlbJoint, GlbModel, GlbSkin, write_glb_model};
use serde_json::{Value, json};

use crate::anim::device_factory;

const ACTOR: &str = "agent:test";
const DEST: &str = "imported/skins";

/// A skinned bar: joints `base` and `tip`, its upper vertices on `tip`, and a looping clip
/// `wave_loop` swinging `tip` sideways.
fn hero_glb() -> Vec<u8> {
    let skin = GlbSkin::with_rest_inverse_binds(vec![
        GlbJoint::new("base", None, [0.0, 0.0, 0.0]),
        GlbJoint::new("tip", Some(0), [0.0, 1.0, 0.0]),
    ])
    .unwrap();
    let mut mesh = concordia_assets::shapes::cube([0.3, 2.0, 0.3]);
    mesh.joints = mesh
        .positions
        .iter()
        .map(|p| [u16::from(p[1] > 0.0), 0, 0, 0])
        .collect();
    mesh.weights = vec![[1.0, 0.0, 0.0, 0.0]; mesh.positions.len()];
    let clip = GlbClip {
        name: "wave_loop".to_owned(),
        channels: vec![GlbChannel {
            joint: 1,
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.5, 1.0],
            values: vec![0.0, 1.0, 0.0, 0.8, 1.0, 0.0, 0.0, 1.0, 0.0],
        }],
    };
    // M21 21.5b: more clips, as a character has; `idle` sways `tip` forwards.
    let idle = GlbClip {
        name: "idle".to_owned(),
        channels: vec![GlbChannel {
            joint: 1,
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.5, 1.0],
            values: vec![0.0, 1.0, 0.0, 0.0, 1.0, 0.6, 0.0, 1.0, 0.0],
        }],
    };
    let attack = GlbClip {
        name: "attack".to_owned(),
        ..clip.clone()
    };
    write_glb_model(&GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: &[clip, idle, attack],
        base_color: None,
    })
    .unwrap()
}

/// M21 21.5b: the model instanced as `model` under an `AnimationTree` whose player is the
/// model's own (`../model/AnimationPlayer`) and whose blend tree is a one-shot over a TimeScale
/// of a machine (`idle` → `walk`), shooting a TimeScale over a Transition of two clips.
fn blend_scene(view: &str) -> String {
    let clip = |id: &str, anim: &str| {
        format!(
            "[sub_resource type=\"AnimationNodeAnimation\" id=\"{id}\"]\nanimation = &\"{anim}\"\n\n"
        )
    };
    format!(
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://models/hero.glb\" id=\"1_hero\"]\n\n{}{}{}{}\
[sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"start\"]\nadvance_mode = 2\n\n\
[sub_resource type=\"AnimationNodeStateMachineTransition\" id=\"go\"]\nadvance_condition = &\"moving\"\n\n\
[sub_resource type=\"AnimationNodeStateMachine\" id=\"machine\"]\nstates/idle/node = SubResource(\"idle\")\nstates/walk/node = SubResource(\"walk\")\ntransitions = [\"Start\", \"idle\", SubResource(\"start\"), \"idle\", \"walk\", SubResource(\"go\")]\n\n\
[sub_resource type=\"AnimationNodeTimeScale\" id=\"scale\"]\n\n\
[sub_resource type=\"AnimationNodeTimeScale\" id=\"scale2\"]\n\n\
[sub_resource type=\"AnimationNodeTransition\" id=\"pick\"]\ninput_0/name = \"attack1\"\ninput_1/name = \"attack2\"\n\n\
[sub_resource type=\"AnimationNodeOneShot\" id=\"shot\"]\n\n\
[sub_resource type=\"AnimationNodeBlendTree\" id=\"root\"]\nnodes/locomotion/node = SubResource(\"machine\")\nnodes/locomotion_speed/node = SubResource(\"scale\")\nnodes/attack1/node = SubResource(\"a1\")\nnodes/attack2/node = SubResource(\"a2\")\nnodes/attack_pick/node = SubResource(\"pick\")\nnodes/attack_speed/node = SubResource(\"scale2\")\nnodes/attack_shot/node = SubResource(\"shot\")\n\
node_connections = [&\"output\", 0, &\"attack_shot\", &\"locomotion_speed\", 0, &\"locomotion\", &\"attack_pick\", 0, &\"attack1\", &\"attack_pick\", 1, &\"attack2\", &\"attack_speed\", 0, &\"attack_pick\", &\"attack_shot\", 0, &\"locomotion_speed\", &\"attack_shot\", 1, &\"attack_speed\"]\n\n\
[node name=\"Enemy\" type=\"Node3D\"]\n\n{view}\n[node name=\"model\" parent=\".\" instance=ExtResource(\"1_hero\")]\n\n\
[node name=\"AnimationTree\" type=\"AnimationTree\" parent=\".\"]\ntree_root = SubResource(\"root\")\nanim_player = NodePath(\"../model/AnimationPlayer\")\nparameters/locomotion/conditions/moving = false\nparameters/locomotion_speed/scale = 1.0\nparameters/attack_speed/scale = 1.0\n",
        clip("idle", "idle"),
        clip("walk", "wave_loop"),
        clip("a1", "attack"),
        clip("a2", "wave_loop"),
    )
}

/// M21 21.5b: the scene skeleton's rig with a two-surface bar, its player's library written
/// the newer way (`libraries/`), under a tree playing `bend` through a TimeScale.
fn inline_scene(view: &str) -> String {
    let (subs, nodes) = godot_rig();
    let one = format!("_surfaces = [{}]", bar_surface());
    let subs = subs.replace(&one, &format!("_surfaces = [{0}, {0}]", bar_surface()))
        + "[sub_resource type=\"AnimationNodeAnimation\" id=\"bend\"]\nanimation = &\"bend\"\n\n\
[sub_resource type=\"AnimationNodeTimeScale\" id=\"speed\"]\n\n\
[sub_resource type=\"AnimationNodeBlendTree\" id=\"root\"]\nnodes/bend/node = SubResource(\"bend\")\nnodes/speed/node = SubResource(\"speed\")\nnode_connections = [&\"output\", 0, &\"speed\", &\"speed\", 0, &\"bend\"]\n\n";
    let nodes = nodes.replace(
        "libraries = {&\"\": SubResource(\"Lib\")}\nautoplay = \"bend\"",
        "libraries/ = SubResource(\"Lib\")",
    ) + "\n[node name=\"RigTree\" type=\"AnimationTree\" parent=\".\"]\ntree_root = SubResource(\"root\")\nanim_player = NodePath(\"../RigPlayer\")\n";
    format!("[gd_scene format=3]\n\n{subs}[node name=\"Root\" type=\"Node3D\"]\n\n{view}\n{nodes}")
}

const VIEW: &str = r#"[node name="Camera" type="Camera3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 0.894, 0.447, 0, -0.447, 0.894, 0, 3.5, 7)

[node name="Sun" type="DirectionalLight3D" parent="."]
transform = Transform3D(0.866, -0.25, 0.433, 0, 0.866, 0.5, -0.5, -0.433, 0.75, 0, 5, 0)
"#;

/// The model instanced at (−1, 1, 0) with its player autoplaying, and the scene skeleton's bar.
fn show_scene(view: &str) -> String {
    let rig = godot_rig();
    format!(
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://models/hero.glb\" id=\"1_hero\"]\n\n{subs}[node name=\"Root\" type=\"Node3D\"]\n\n{view}\n[node name=\"Hero\" parent=\".\" instance=ExtResource(\"1_hero\")]\ntransform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, -1, 1, 0)\n\n[node name=\"AnimationPlayer\" parent=\"Hero\"]\nautoplay = \"wave_loop\"\n\n{nodes}",
        subs = rig.0,
        nodes = rig.1,
    )
}

/// The model under an `AnimationTree` playing `wave_loop`.
fn tree_scene(view: &str) -> String {
    format!(
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://models/hero.glb\" id=\"1_hero\"]\n\n[sub_resource type=\"AnimationNodeAnimation\" id=\"a\"]\nanimation = &\"wave_loop\"\n\n[sub_resource type=\"AnimationNodeBlendTree\" id=\"root\"]\nnodes/a/node = SubResource(\"a\")\nnode_connections = [&\"output\", 0, &\"a\"]\n\n[node name=\"Root\" type=\"Node3D\"]\n\n{view}\n[node name=\"Hero\" parent=\".\" instance=ExtResource(\"1_hero\")]\n\n[node name=\"Tree\" type=\"AnimationTree\" parent=\".\"]\ntree_root = SubResource(\"root\")\nanim_player = NodePath(\"../Hero/AnimationPlayer\")\n"
    )
}

/// A floor, a scene `Skeleton3D` (`root`, `tip` 1 above) at x = +1, a skinned `ArrayMesh` bar on it and
/// a looping `bend` clip turning `tip` about Z: (sub-resources, nodes).
fn godot_rig() -> (String, String) {
    let subs = format!(
        r#"[sub_resource type="ArrayMesh" id="Bar"]
_surfaces = [{}]

[sub_resource type="Animation" id="Bend"]
resource_name = "bend"
length = 1.0
loop_mode = 1
tracks/0/type = "rotation_3d"
tracks/0/path = NodePath("Rig:tip")
tracks/0/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 0.5, 1, 0, 0, 0.7071068, 0.7071068, 1, 1, 0, 0, 0, 1)

[sub_resource type="PlaneMesh" id="Floor"]
size = Vector2(6, 6)

[sub_resource type="AnimationLibrary" id="Lib"]
_data = {{&"bend": SubResource("Bend")}}

"#,
        bar_surface()
    );
    let nodes = r#"[node name="Rig" type="Skeleton3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0)
bones/0/name = "root"
bones/0/parent = -1
bones/0/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0)
bones/1/name = "tip"
bones/1/parent = 0
bones/1/rest = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0)

[node name="Bar" type="MeshInstance3D" parent="Rig"]
mesh = SubResource("Bar")

[node name="Floor" type="MeshInstance3D" parent="."]
mesh = SubResource("Floor")

[node name="RigPlayer" type="AnimationPlayer" parent="."]
libraries = {&"": SubResource("Lib")}
autoplay = "bend"
"#
    .to_owned();
    (subs, nodes)
}

/// A 0.4 × 2 bar facing +Z (rows at y 0, 1, 2), the bottom row on bone 0 and the rest on bone 1
/// (no `Skin`: Godot binds every bone at its rest). Uncompressed, version 2, clockwise.
fn bar_surface() -> String {
    let mut vertex = Vec::new();
    for y in [0.0f32, 1.0, 2.0] {
        for x in [-0.2f32, 0.2] {
            vertex.extend([x, y, 0.0].iter().flat_map(|c| c.to_le_bytes()));
        }
    }
    for _ in 0..6 {
        vertex.extend(32767u16.to_le_bytes());
        vertex.extend(32767u16.to_le_bytes());
    }
    let mut skin = Vec::new();
    for v in 0..6u16 {
        for b in [u16::from(v >= 2), 0, 0, 0] {
            skin.extend(b.to_le_bytes());
        }
        for w in [65535u16, 0, 0, 0] {
            skin.extend(w.to_le_bytes());
        }
    }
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

/// The Godot project; `view` is the camera node, or empty for headless runs.
fn source(view: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("project.godot"),
        "config_version=5\n\n[application]\n\nconfig/name=\"Skins\"\nconfig/features=PackedStringArray(\"4.7\")\n",
    )
    .unwrap();
    for (rel, bytes) in [
        ("models/hero.glb", hero_glb()),
        ("scenes/show.tscn", show_scene(view).into_bytes()),
        ("scenes/tree.tscn", tree_scene(view).into_bytes()),
        ("scenes/blend.tscn", blend_scene(view).into_bytes()),
        ("scenes/inline.tscn", inline_scene(view).into_bytes()),
    ] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    dir
}

/// An engine on a fresh project with `manifest`, the Godot source imported into [`DEST`]; the
/// scenes carry a camera only when `manifest` has `[render]` (headless runs know no `Camera`).
struct Stage {
    _project: tempfile::TempDir,
    _godot: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    report: String,
}

impl Stage {
    fn new(manifest: &str) -> Self {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("concordia.toml"), manifest).unwrap();
        let godot = source(if manifest.contains("[render]") {
            VIEW
        } else {
            ""
        });
        let loaded = Project::load(project.path()).unwrap();
        let mut engine = Engine::new(loaded.engine_config().unwrap()).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            _project: project,
            _godot: godot,
            engine,
            session,
            report: String::new(),
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/start.scene.ron", "name": "Start", "actor": ACTOR}),
        );
        let from = stage._godot.path().to_string_lossy().into_owned();
        let run = stage.ok(
            "import.run",
            json!({"format": "godot", "source": from, "dest": DEST, "actor": ACTOR}),
        );
        assert_eq!(run["entries"]["blocked"], 0, "{run}");
        stage.report =
            std::fs::read_to_string(stage._project.path().join(DEST).join("import-report.ron"))
                .unwrap();
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn open(&mut self, scene: &str) {
        self.ok(
            "scene.open",
            json!({"path": format!("{DEST}/scenes/{scene}.scene.ron"), "discard": true}),
        );
    }

    /// The edit-world entity named `name` with component `with`.
    fn named(&mut self, name: &str, with: &str) -> Value {
        let rows = self.ok("query.run", json!({"with": [with, "Name"]}))["rows"].clone();
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].clone())
            .find(|id| {
                self.ok("entity.get", json!({"id": id}))["components"]["Name"] == json!(name)
            })
            .unwrap_or_else(|| panic!("no {name} with {with}: {rows}"))
    }

    fn play_get(&mut self, entity: &Value, component: &str) -> Value {
        self.ok(
            "component.get",
            json!({"entity": entity, "component": component, "world": "play"}),
        )["value"]
            .clone()
    }

    /// The entity's pose after the first tick and at 0.5 s (30 more ticks at 60 Hz).
    fn poses(&mut self, entity: &Value) -> (Value, Value) {
        self.ok("sim.step", json!({"ticks": 1}));
        let first = self.play_get(entity, "Pose");
        self.ok("sim.step", json!({"ticks": 30}));
        (first, self.play_get(entity, "Pose"))
    }
}

/// The report's entries (canonical RON, one struct per entry) about objects under `object`.
fn lines_about<'r>(report: &'r str, object: &str) -> Vec<&'r str> {
    report
        .split("\n        (\n")
        .filter(|e| e.contains(&format!("object: \"{object}")))
        .collect()
}

#[test]
fn imported_players_animate_their_skinned_meshes() {
    let mut stage = Stage::new("[assets]\n\n[anim]\n");
    for object in ["Hero", "Rig", "RigPlayer", "Tree"] {
        for e in lines_about(&stage.report, object) {
            assert!(!e.contains("NeedsAgent"), "{e}");
        }
    }
    stage.open("show");
    let hero = stage.named("mesh", "Skinned");
    let bar = stage.named("Bar", "Skinned");
    assert!(stage.ok("entity.get", json!({"id": hero}))["components"]["AnimPlayer"].is_object());
    let (start, half) = stage.poses(&hero);
    assert_eq!(start["bones"].as_array().map(Vec::len), Some(2), "{start}");
    assert_ne!(start, half, "the autoplayed clip moves the glTF's skeleton");
    let tip = |pose: &Value| pose["bones"][1]["translation"][0].as_f64().unwrap();
    assert!(
        tip(&start).abs() < 0.05 && (tip(&half) - 0.8).abs() < 0.05,
        "{start} {half}"
    );
    let bar_half = stage.play_get(&bar, "Pose");
    let turned = bar_half["bones"][1]["rotation"][2].as_f64().unwrap();
    // 31 ticks: just past the 90° key at 0.5 s.
    assert!(turned > 0.6, "the scene skeleton bends: {bar_half}");
    stage.ok("sim.stop", json!({}));

    stage.open("tree");
    let hero = stage.named("mesh", "Skinned");
    assert!(
        stage.ok("entity.get", json!({"id": hero}))["components"]["AnimGraphPlayer"].is_object()
    );
    let (start, half) = stage.poses(&hero);
    assert_ne!(start, half, "the tree's graph moves the skeleton");
}

/// M21 21.5b acceptance: a blend tree (TimeScale, Transition, OneShot, a machine inside) over an
/// instanced model's own player imports with nothing blocked or needing an agent and moves the
/// model's skeleton; a player whose library is a `libraries/` property drives a tree too, on
/// both surfaces of its skinned mesh.
#[test]
fn trees_over_instanced_and_inline_players_animate() {
    let mut stage = Stage::new("[assets]\n\n[anim]\n");
    for object in ["AnimationTree", "RigTree", "RigPlayer"] {
        for e in lines_about(&stage.report, object) {
            assert!(
                !e.contains("NeedsAgent") && !e.contains("Blocked"),
                "{object}: {e}"
            );
        }
    }
    stage.open("blend");
    let hero = stage.named("mesh", "Skinned");
    assert!(
        stage.ok("entity.get", json!({"id": hero}))["components"]["AnimGraphPlayer"].is_object()
    );
    let (start, half) = stage.poses(&hero);
    assert_ne!(start, half, "the blend tree moves the model's skeleton");
    let forward = half["bones"][1]["translation"][2].as_f64().unwrap();
    assert!(forward > 0.3, "the machine plays idle: {half}");
    stage.ok("sim.stop", json!({}));

    stage.open("inline");
    let bar = stage.named("Bar", "Skinned");
    let second = stage.named("Bar_surface_1", "Skinned");
    for e in [&bar, &second] {
        assert!(
            stage.ok("entity.get", json!({"id": e}))["components"]["AnimGraphPlayer"].is_object(),
            "{e}"
        );
    }
    let (start, half) = stage.poses(&second);
    assert_ne!(start, half, "the second surface bends with the skeleton");
    assert_eq!(
        half,
        stage.play_get(&bar, "Pose"),
        "both surfaces share the pose"
    );
}

fn shots_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m21/21.5")
}

#[test]
fn imported_character_draws_its_pose_at_two_times() {
    if device_factory().is_none() {
        return;
    }
    let mut stage = Stage::new("[assets]\n\n[anim]\n\n[render]\n");
    stage.open("show");
    let shot = |stage: &mut Stage| {
        let s = stage.ok(
            "capture.screenshot",
            json!({"world": "play", "width": 480, "height": 360}),
        );
        base64::engine::general_purpose::STANDARD
            .decode(s["image"]["data_base64"].as_str().unwrap())
            .unwrap()
    };
    // Fixed exposure: auto exposure keeps adapting between the two captures.
    let camera = stage.named("Camera", "Camera");
    stage.ok(
        "component.patch",
        json!({"entity": camera, "component": "Camera", "patch": {"exposure": {"mode": "Manual"}}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let early = shot(&mut stage);
    stage.ok("sim.step", json!({"ticks": 30}));
    let later = shot(&mut stage);
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("character_t0.png"), &early).unwrap();
    std::fs::write(shots_dir().join("character_t05.png"), &later).unwrap();
    let pixels = |png: &[u8]| {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png.to_vec()))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut rgba).unwrap();
        rgba
    };
    let (a, b) = (pixels(&early), pixels(&later));
    let moved = a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
    assert!(
        moved > 300,
        "the drawn pose follows the clips ({moved} pixels)"
    );
}
