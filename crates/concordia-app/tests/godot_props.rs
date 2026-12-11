//! M21 21.20 acceptance: a Godot `Node3D` hierarchy animated only by value and `rotation_3d`
//! tracks (no skeleton), with an `AnimationPlayer` and an `AnimationTree` (a blend tree of a
//! TimeScale over a Transition), imports through `import.run` with nothing blocked. In a headless
//! play run the tree turns the nodes to Godot's values and hides one.

use concordia_api::Engine;
use concordia_app::Project;
use concordia_core::id::SessionId;
use concordia_core::math::Quat;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";
const DEST: &str = "imported/props";

/// `swing` (1 s, looping): `Body/Arm:rotation` (Euler radians, linear) 0 → 90° → 0 about Y,
/// `Body` by a `rotation_3d` track 0 → 90° about Y, and `Lamp:visible` true then false from
/// 0.5 s (a headless project has no light components, so light energy is checked by the mapping
/// tests). `idle` moves `Body:position` up.
const SCENE: &str = r#"[gd_scene format=3]

[sub_resource type="Animation" id="swing"]
resource_name = "swing"
length = 1.0
loop_mode = 1
tracks/0/type = "value"
tracks/0/imported = false
tracks/0/enabled = true
tracks/0/path = NodePath("Body/Arm:rotation")
tracks/0/interp = 1
tracks/0/loop_wrap = true
tracks/0/keys = {
"times": PackedFloat32Array(0, 0.5, 1),
"transitions": PackedFloat32Array(1, 1, 1),
"update": 0,
"values": [Vector3(0, 0, 0), Vector3(0, 1.5707964, 0), Vector3(0, 0, 0)]
}
tracks/1/type = "rotation_3d"
tracks/1/imported = false
tracks/1/enabled = true
tracks/1/path = NodePath("Body")
tracks/1/interp = 1
tracks/1/loop_wrap = true
tracks/1/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 1, 0, 0.70710677, 0, 0.70710677)
tracks/2/type = "value"
tracks/2/imported = false
tracks/2/enabled = true
tracks/2/path = NodePath("Lamp:visible")
tracks/2/interp = 1
tracks/2/loop_wrap = true
tracks/2/keys = {
"times": PackedFloat32Array(0, 0.5),
"transitions": PackedFloat32Array(1, 1),
"update": 1,
"values": [true, false]
}

[sub_resource type="Animation" id="idle"]
resource_name = "idle"
length = 1.0
loop_mode = 1
tracks/0/type = "value"
tracks/0/imported = false
tracks/0/enabled = true
tracks/0/path = NodePath("Body:position")
tracks/0/interp = 1
tracks/0/loop_wrap = true
tracks/0/keys = {
"times": PackedFloat32Array(0, 1),
"transitions": PackedFloat32Array(1, 1),
"update": 0,
"values": [Vector3(0, 0, 0), Vector3(0, 1, 0)]
}

[sub_resource type="AnimationLibrary" id="lib"]
_data = {
&"idle": SubResource("idle"),
&"swing": SubResource("swing")
}

[sub_resource type="AnimationNodeAnimation" id="a_swing"]
animation = &"swing"

[sub_resource type="AnimationNodeAnimation" id="a_idle"]
animation = &"idle"

[sub_resource type="AnimationNodeTransition" id="pick"]
input_0/name = "swing"
input_1/name = "idle"

[sub_resource type="AnimationNodeTimeScale" id="speed"]

[sub_resource type="AnimationNodeBlendTree" id="root"]
nodes/swing/node = SubResource("a_swing")
nodes/idle/node = SubResource("a_idle")
nodes/pick/node = SubResource("pick")
nodes/speed/node = SubResource("speed")
node_connections = [&"output", 0, &"speed", &"speed", 0, &"pick", &"pick", 0, &"swing", &"pick", 1, &"idle"]

[node name="Enemy" type="Node3D"]

[node name="Body" type="Node3D" parent="."]

[node name="Arm" type="Node3D" parent="Body"]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0.5, 0, 0)

[node name="Lamp" type="Node3D" parent="."]

[node name="AnimationPlayer" type="AnimationPlayer" parent="."]
libraries = {
&"": SubResource("lib")
}

[node name="AnimationTree" type="AnimationTree" parent="."]
tree_root = SubResource("root")
anim_player = NodePath("../AnimationPlayer")
parameters/speed/scale = 1.0
"#;

/// A mesh whose material colour `flash` (1 s) takes from green to linear-red yellow: the track
/// keys a per-instance base colour on the mesh's `MaterialParams`.
const FLASH: &str = r#"[gd_scene format=3]

[sub_resource type="BoxMesh" id="box"]

[sub_resource type="StandardMaterial3D" id="green"]
albedo_color = Color(0, 1, 0, 1)

[sub_resource type="Animation" id="flash"]
resource_name = "flash"
length = 1.0
tracks/0/type = "value"
tracks/0/path = NodePath("Body:surface_material_override/0:albedo_color")
tracks/0/interp = 1
tracks/0/keys = {
"times": PackedFloat32Array(0, 1),
"transitions": PackedFloat32Array(1, 1),
"update": 0,
"values": [Color(0, 1, 0, 1), Color(1, 1, 0, 1)]
}

[sub_resource type="AnimationLibrary" id="lib"]
_data = {
&"flash": SubResource("flash")
}

[node name="Flash" type="Node3D"]

[node name="Body" type="MeshInstance3D" parent="."]
mesh = SubResource("box")
surface_material_override/0 = SubResource("green")

[node name="AnimationPlayer" type="AnimationPlayer" parent="."]
libraries = {
&"": SubResource("lib")
}
autoplay = "flash"
"#;

/// The same nodes, the player alone autoplaying `swing`.
fn player_scene() -> String {
    let cut = SCENE.find("[node name=\"AnimationTree\"").unwrap();
    SCENE[..cut].replace(
        "&\"\": SubResource(\"lib\")\n}\n",
        "&\"\": SubResource(\"lib\")\n}\nautoplay = \"swing\"\n",
    )
}

fn source() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("project.godot"),
        "config_version=5\n\n[application]\n\nconfig/name=\"Props\"\nconfig/features=PackedStringArray(\"4.7\")\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    std::fs::write(root.join("scenes/tree.tscn"), SCENE).unwrap();
    std::fs::write(root.join("scenes/player.tscn"), player_scene()).unwrap();
    std::fs::write(root.join("scenes/flash.tscn"), FLASH).unwrap();
    dir
}

struct Stage {
    _project: tempfile::TempDir,
    _godot: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    report: String,
}

impl Stage {
    fn new() -> Self {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(
            project.path().join("concordia.toml"),
            "[assets]\n\n[anim]\n",
        )
        .unwrap();
        let godot = source();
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

    /// The edit-world entity named `name`.
    fn named(&mut self, name: &str) -> Value {
        let rows = self.ok("query.run", json!({"with": ["Name"]}))["rows"].clone();
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].clone())
            .find(|id| {
                self.ok("entity.get", json!({"id": id}))["components"]["Name"] == json!(name)
            })
            .unwrap_or_else(|| panic!("no {name}: {rows}"))
    }

    /// The play world's `component` of `entity`, or null when it has none.
    fn play_get(&mut self, entity: &Value, component: &str) -> Value {
        self.engine
            .call(
                self.session,
                "component.get",
                json!({"entity": entity, "component": component, "world": "play"}),
            )
            .map(|v| v["value"].clone())
            .unwrap_or(Value::Null)
    }

    fn rotation(&mut self, entity: &Value) -> Quat {
        let r = self.play_get(entity, "Transform")["rotation"].clone();
        let n = |i: usize| r[i].as_f64().unwrap() as f32;
        Quat::from_xyzw(n(0), n(1), n(2), n(3))
    }

    /// Plays `scene` and checks the nodes at 0.25 s and just past 0.5 s against Godot's values.
    fn plays_like_godot(&mut self, scene: &str) {
        self.open(scene);
        let (body, arm, lamp) = (self.named("Body"), self.named("Arm"), self.named("Lamp"));
        // 15 ticks at 60 Hz: 0.25 s. Godot: `rotation` lerps per component (45° about Y), the
        // `rotation_3d` track slerps (22.5° about Y).
        self.ok("sim.step", json!({"ticks": 15}));
        let near = |q: Quat, degrees: f32| {
            q.angle_between(Quat::from_rotation_y(degrees.to_radians())) < 0.02
        };
        let (a, b) = (self.rotation(&arm), self.rotation(&body));
        assert!(near(a, 45.0), "{scene}: Arm at 0.25 s: {a}");
        assert!(near(b, 22.5), "{scene}: Body at 0.25 s: {b}");
        assert!(
            self.play_get(&lamp, "Hidden").is_null(),
            "{scene}: visible before 0.5 s"
        );
        // 16 more: 0.5167 s, just past the visibility key.
        self.ok("sim.step", json!({"ticks": 16}));
        assert!(
            !self.play_get(&lamp, "Hidden").is_null(),
            "{scene}: hidden after 0.5 s"
        );
        let a = self.rotation(&arm);
        assert!(near(a, 87.0), "{scene}: Arm at 0.5167 s: {a}");
        let t = self.play_get(&arm, "Transform")["translation"][0]
            .as_f64()
            .unwrap();
        assert!(
            (t - 0.5).abs() < 1e-5,
            "{scene}: untouched fields keep their values: {t}"
        );
        self.ok("sim.stop", json!({}));
    }
}

/// The report's entries about objects under `object`.
fn lines_about<'r>(report: &'r str, object: &str) -> Vec<&'r str> {
    report
        .split("\n        (\n")
        .filter(|e| e.contains(&format!("object: \"{object}")))
        .collect()
}

#[test]
fn node_property_clips_import_unblocked_and_play_like_godot() {
    let mut stage = Stage::new();
    for object in ["AnimationTree", "AnimationPlayer", "Enemy"] {
        for e in lines_about(&stage.report, object) {
            assert!(
                !e.contains("Blocked") && !e.contains("NeedsAgent"),
                "{object}: {e}"
            );
        }
    }
    assert!(
        !stage.report.contains("property tracks (M21 21.20)"),
        "the planned-work entries are gone"
    );
    stage.plays_like_godot("tree");
    stage.plays_like_godot("player");
}

/// A material colour track plays on the mesh's own `MaterialParams` (the material stays shared).
#[test]
fn material_colour_tracks_play_on_material_params() {
    let mut stage = Stage::new();
    for e in lines_about(&stage.report, "Body") {
        assert!(!e.contains("Dropped"), "Body: {e}");
    }
    stage.open("flash");
    let body = stage.named("Body");
    let red = |stage: &mut Stage| {
        stage.play_get(&body, "MaterialParams")["values"]["albedo_color"]["Color"][0]
            .as_f64()
            .unwrap_or_else(|| panic!("{}", stage.play_get(&body, "MaterialParams")))
    };
    // 30 ticks at 60 Hz: 0.5 s. The keys are linear, so red is halfway.
    stage.ok("sim.step", json!({"ticks": 30}));
    let r = red(&mut stage);
    assert!((r - 0.5).abs() < 0.02, "red at 0.5 s: {r}");
    stage.ok("sim.step", json!({"ticks": 40}));
    let r = red(&mut stage);
    assert!((r - 1.0).abs() < 1e-4, "red after the clip: {r}");
    stage.ok("sim.stop", json!({}));
}
