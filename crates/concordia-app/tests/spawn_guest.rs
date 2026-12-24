//! M21 21.41 acceptance (ADR-0456), on a Godot project imported through `import.run`:
//! - a WASM module (the `spawn-guest` fixture) spawns `res://scenes/chest.tscn` by path: the whole
//!   hierarchy (`Chest` → `Lid` → `Hinge`, and `Loot`, a static body that stays under the root
//!   since 21.95) at x = 3, z = -2 turned 90° about Y. The root takes the spawn's transform, `Loot`
//!   follows it (local x = 1), `Lid` gets the override `spawnr.Mark { n: 7 }`, and the root
//!   keeps what the run inserted on it (`spawnr.Owner`, the name `chosen`). The same world at 1
//!   and 8 threads.
//! - the module's ground quad (static triangle-mesh collision from its mesh arrays) and height
//!   field (1 m high) catch a ball each: they rest on y = 0.5 and 1.5; when the module lowers the
//!   quad's collider to y = -1 on its 90th tick, its ball settles at -0.5.
//! - the imported input map has only the game's own action (`jump`, no `ui_*`), yet a click on the
//!   imported HUD's button presses it: with `[ui]`, play adds the engine's built-in UI actions.

use std::num::NonZeroUsize;

use concordia_api::Engine;
use concordia_app::Project;
use concordia_core::id::{EntityId, SessionId};
use concordia_core::math::{Quat, Vec3};
use concordia_input::InputMap;
use concordia_scene::builtin::{Name, Parent, Tags, Transform};
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";
const DEST: &str = "imported/game";

const PROJECT: &str = r#"config_version=5

[application]

config/name="Spawn"
config/features=PackedStringArray("4.7")

[input]

jump={
"deadzone": 0.5,
"events": [Object(InputEventKey,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":false,"meta_pressed":false,"pressed":false,"keycode":0,"physical_keycode":32,"key_label":0,"unicode":32,"location":0,"echo":false,"script":null)
]
}
"#;

const CHEST: &str = r#"[gd_scene format=3]

[sub_resource type="BoxShape3D" id="box"]
size = Vector3(1, 1, 1)

[node name="Chest" type="Node3D"]

[node name="Lid" type="Node3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0.5, 0)

[node name="Hinge" type="Node3D" parent="Lid"]

[node name="Loot" type="StaticBody3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0)

[node name="Shape" type="CollisionShape3D" parent="Loot"]
shape = SubResource("box")
"#;

const HUD: &str = r#"[gd_scene format=3]

[node name="Hud" type="Control"]
layout_mode = 3
anchors_preset = 15
anchor_right = 1.0
anchor_bottom = 1.0

[node name="Start" type="Button" parent="."]
layout_mode = 0
offset_right = 200.0
offset_bottom = 100.0
text = "Start"
"#;

const MANIFEST: &str = "[project]\nname = \"spawn\"\n\n[assets]\n\n[physics]\n\n[ui]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/spawn_guest.wasm\"\n";

struct Stage {
    _project: tempfile::TempDir,
    _godot: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Stage {
    /// Imports the Godot project, then opens the project again (as a player would) on `threads`.
    fn new(threads: usize) -> Self {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let guest =
            concordia_tests::wasm_fixture_path("spawn_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/spawn_guest.wasm")).unwrap();
        std::fs::write(root.join("concordia.toml"), MANIFEST).unwrap();
        let godot = tempfile::tempdir().unwrap();
        std::fs::write(godot.path().join("project.godot"), PROJECT).unwrap();
        std::fs::create_dir_all(godot.path().join("scenes")).unwrap();
        std::fs::write(godot.path().join("scenes/chest.tscn"), CHEST).unwrap();
        std::fs::write(godot.path().join("scenes/hud.tscn"), HUD).unwrap();
        import(root, godot.path());
        let loaded = Project::load(root).unwrap();
        let mut config = loaded.engine_config().unwrap();
        config.deterministic_ids = Some(41);
        config.threads = NonZeroUsize::new(threads).unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            _project: project,
            _godot: godot,
            engine,
            session,
        }
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn spawn(&mut self, components: Value) -> String {
        self.ok(
            "entity.spawn",
            json!({"components": components, "actor": ACTOR}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({ "ticks": ticks }));
    }

    fn world(&mut self) -> &mut concordia_terra::World {
        self.engine.play_world_mut().unwrap()
    }

    /// Play-world entities named `name`.
    fn named(&mut self, name: &str) -> Vec<EntityId> {
        let world = self.world();
        world
            .entity_ids_sorted()
            .into_iter()
            .filter(|id| world.get::<Name>(*id).is_some_and(|n| n.0 == name))
            .collect()
    }

    fn one(&mut self, name: &str) -> EntityId {
        let found = self.named(name);
        assert_eq!(found.len(), 1, "one {name}: {found:?}");
        found[0]
    }

    fn json(&mut self, id: EntityId, component: &str) -> Value {
        self.world()
            .get_json(id, component)
            .unwrap_or_else(|e| panic!("{component} on {id}: {e}"))
    }

    fn height(&mut self, id: &str) -> f32 {
        let id: EntityId = id.parse().unwrap();
        self.world().get::<Transform>(id).unwrap().translation.y
    }

    /// Every play-world entity's components, as JSON, by id.
    fn snapshot(&mut self) -> Vec<(EntityId, Vec<(String, Value)>)> {
        let world = self.world();
        world
            .entity_ids_sorted()
            .into_iter()
            .map(|id| {
                let mut names = world.component_names(id).unwrap_or_default();
                names.sort_unstable();
                let values = names
                    .into_iter()
                    .filter_map(|n| Some((n.to_owned(), world.get_json(id, n).ok()?)))
                    .collect();
                (id, values)
            })
            .collect()
    }
}

/// Imports `godot` into `root` with a first engine (whose modules predate the import's manifest
/// keys).
fn import(root: &std::path::Path, godot: &std::path::Path) {
    let loaded = Project::load(root).unwrap();
    let mut engine = Engine::new(loaded.engine_config().unwrap()).unwrap();
    let session = engine.open_session();
    let call = |engine: &mut Engine, method: &str, params: Value| {
        engine
            .call(session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    };
    call(
        &mut engine,
        "scene.new",
        json!({"path": "scenes/start.scene.ron", "name": "Start", "actor": ACTOR}),
    );
    let from = godot.to_string_lossy().into_owned();
    let run = call(
        &mut engine,
        "import.run",
        json!({"format": "godot", "source": from, "dest": DEST, "actor": ACTOR}),
    );
    assert_eq!(run["entries"]["blocked"], 0, "{run}");
}

fn at(x: f32, y: f32, z: f32) -> Value {
    json!({"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

fn ball(x: f32, y: f32) -> Value {
    json!({
        "Transform": at(x, y, 0.0),
        "RigidBody": {"kind": "Dynamic", "mass": 1.0},
        "Collider": {"shape": {"Sphere": {"radius": 0.5}}},
    })
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

/// The play level: two balls over the module's ground and the probe that spawns the chest.
fn level(threads: usize) -> (Stage, String, String) {
    let mut s = Stage::new(threads);
    s.ok(
        "scene.new",
        json!({"path": "scenes/play.scene.ron", "name": "Play", "actor": ACTOR}),
    );
    let on_mesh = s.spawn(ball(-20.0, 3.0));
    let on_field = s.spawn(ball(20.0, 4.0));
    s.spawn(json!({"spawnr.Probe": {"prefab": "res://scenes/chest.tscn"}}));
    s.step(1);
    (s, on_mesh, on_field)
}

#[test]
fn a_wasm_module_spawns_an_imported_scene_by_its_res_path() {
    let (mut s, _, _) = level(1);
    let probes = s.world().entity_ids_sorted();
    let errors: Vec<Value> = probes
        .iter()
        .filter_map(|id| s.world().get_json(*id, "spawnr.Probe").ok())
        .map(|p| p["errors"].clone())
        .collect();
    assert_eq!(errors, vec![json!([])], "the probe's SDK calls succeeded");

    assert!(s.named("Chest").is_empty(), "the run's name won");
    let root = s.one("chosen");
    let lid = s.one("Lid");
    let hinge = s.one("Hinge");
    let loot = s.one("Loot");
    assert_eq!(s.json(root, "spawnr.Owner")["by"], "drive");
    let world = s.world();
    let placed = world.get::<Transform>(root).copied().unwrap();
    assert!(
        near(placed.translation, Vec3::new(3.0, 0.0, -2.0)),
        "{placed:?}"
    );
    let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    assert!(placed.rotation.dot(turned).abs() > 0.9999, "{placed:?}");
    assert!(world.get::<Parent>(root).is_none());
    assert_eq!(world.get::<Parent>(lid).map(|p| p.0), Some(root));
    assert_eq!(world.get::<Parent>(hinge).map(|p| p.0), Some(lid));
    let lid_at = world.get::<Transform>(lid).unwrap().translation;
    assert!(
        near(lid_at, Vec3::new(0.0, 0.5, 0.0)),
        "children keep local transforms"
    );
    // Since 21.95 (ADR-0528) a static body stays under its parent and follows it.
    assert_eq!(
        world.get::<Parent>(loot).map(|p| p.0),
        Some(root),
        "the static body stays under the root"
    );
    let loot_at = world.get::<Transform>(loot).unwrap().translation;
    assert!(
        near(loot_at, Vec3::new(1.0, 0.0, 0.0)),
        "it keeps its local transform: {loot_at}"
    );
    assert!(
        !world
            .get::<Tags>(loot)
            .is_some_and(|t| t.has("concordia.hoisted"))
    );
    assert!(
        world.get_json(loot, "Collider").is_ok(),
        "with its collision"
    );
    assert_eq!(s.json(lid, "spawnr.Mark")["n"], 7, "the override");
}

#[test]
fn prefab_spawns_are_the_same_at_1_and_8_threads() {
    let (mut one, _, _) = level(1);
    let (mut eight, _, _) = level(8);
    assert_eq!(one.snapshot(), eight.snapshot());
    one.step(5);
    eight.step(5);
    assert_eq!(one.snapshot(), eight.snapshot());
}

#[test]
fn bodies_rest_on_script_made_trimesh_and_height_field_collision() {
    let (mut s, on_mesh, on_field) = level(1);
    s.step(79);
    let (mesh_y, field_y) = (s.height(&on_mesh), s.height(&on_field));
    assert!((mesh_y - 0.5).abs() < 0.05, "rests on the quad: {mesh_y}");
    assert!(
        (field_y - 1.5).abs() < 0.05,
        "rests on the height field: {field_y}"
    );
    s.step(120);
    let (mesh_y, field_y) = (s.height(&on_mesh), s.height(&on_field));
    assert!(
        (mesh_y + 0.5).abs() < 0.05,
        "follows the lowered quad: {mesh_y}"
    );
    assert!((field_y - 1.5).abs() < 0.05, "{field_y}");
}

#[test]
fn an_imported_godot_button_takes_a_click_with_no_ui_actions_in_the_map() {
    let mut s = Stage::new(1);
    let root = s._project.path().to_owned();
    let text = std::fs::read_to_string(root.join(DEST).join("project.input.ron")).unwrap();
    let imported = InputMap::parse(&text).unwrap();
    let names: Vec<&str> = imported.action_names().collect();
    assert_eq!(names, ["jump"], "only the game's own action");
    let project = Project::load(&root).unwrap();
    assert!(project.input_map().unwrap().action("ui_click").is_none());
    assert!(
        project
            .play_input_map()
            .unwrap()
            .action("ui_click")
            .is_some()
    );

    s.ok(
        "scene.open",
        json!({"path": format!("{DEST}/scenes/hud.scene.ron"), "discard": true}),
    );
    let press =
        |pressed: bool| json!({"event": {"MouseButton": {"button": "Left", "pressed": pressed}}});
    s.ok(
        "input.inject",
        json!({"events": [{"event": {"PointerMove": {"x": 100.0, "y": 50.0}}}, press(true)]}),
    );
    s.step(1);
    s.ok("input.inject", json!({"events": [press(false)]}));
    s.step(1);
    let pressed = s.world().signals::<concordia_ui::UiPressed>().len();
    assert_eq!(pressed, 1, "the button was pressed");
}

#[test]
fn the_sdk_physics_mirrors_decode_as_the_engine_components() {
    use concordia_reflect::Reflect;
    use concordia_reflect::wire::WireColumn;
    use concordia_script_guest::physics as sdk;
    use concordia_script_guest::value;

    fn decoded<T: Reflect + serde::de::DeserializeOwned>(
        v: concordia_script_guest::protocol::Value,
    ) -> T {
        assert_eq!(v.name, T::type_info().name);
        WireColumn::from_bytes(T::type_info(), 1, v.data)
            .unwrap()
            .read(0)
            .unwrap()
    }
    let body: concordia_physics::RigidBody = decoded(value(&sdk::RigidBody::fixed()).unwrap());
    assert_eq!(body, concordia_physics::RigidBody::fixed());
    let p = Vec3::new(1.0, 2.0, 3.0);
    let shapes = [
        sdk::ColliderShape::Box { half_extents: p },
        sdk::ColliderShape::Sphere { radius: 0.5 },
        sdk::ColliderShape::Capsule {
            radius: 0.5,
            half_height: 1.0,
        },
        sdk::ColliderShape::Cylinder {
            radius: 0.5,
            half_height: 1.0,
        },
        sdk::ColliderShape::ConvexHull { points: vec![p; 4] },
        sdk::ColliderShape::Compound {
            parts: vec![vec![p; 4]],
        },
        sdk::ColliderShape::from_faces(&[Vec3::ZERO, Vec3::Z, Vec3::X]).unwrap(),
        sdk::ColliderShape::height_field(2, 2, 0.5, vec![0.0, 1.0, 2.0, 3.0]).unwrap(),
    ];
    for shape in shapes {
        let mut collider = sdk::Collider::new(shape, 3);
        collider.is_sensor = true;
        collider.offset = p;
        let engine: concordia_physics::Collider = decoded(value(&collider).unwrap());
        let back = serde_json::to_value(&engine).unwrap();
        assert_eq!(
            back,
            serde_json::to_value(&collider).unwrap(),
            "{collider:?}"
        );
    }
    assert!(sdk::ColliderShape::height_field(2, 2, 0.5, vec![0.0; 3]).is_err());
    assert!(sdk::ColliderShape::from_faces(&[Vec3::ZERO, Vec3::Z]).is_err());
}
