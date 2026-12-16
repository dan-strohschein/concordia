//! M21 21.40 acceptance: a WASM gameplay module sets a material instance's named parameters (a
//! colour and a number, by the names its parent's Slang file declares: Unreal's
//! `SetScalarParameterValue` / `SetVectorParameterValue`, Godot's `set_shader_parameter`) and binds
//! a texture array it packs; and it spawns Sparx effects on, under and away from an entity, sets
//! an effect's parameter, turns it off and on, restarts and bursts it, and finished effects stop or
//! despawn as asked (Niagara's auto-destroy, Godot's `one_shot`).

use std::num::NonZeroUsize;

use concordia_api::{Engine, WorldSel};
use concordia_app::Project;
use concordia_assets::{AssetDb, AssetRef, AssetSource, TransientSession};
use concordia_material_graph::ParamValue;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";

/// The parent: a Slang material declaring `glow`, `speed` and the array `tiles` (with its
/// layout), its graph the stand-in.
const SLANG: &str = r#"/* concordia:material
(
    parameters: {
        "glow": (default: Color((1.0, 1.0, 1.0, 1.0))),
        "speed": (default: Float(1.0)),
        "tiles": (default: Texture("builtin:texture/white")),
        "tiles_layout": (default: Vec4((1.0, 1.0, 1.0, 1.0))),
    },
    drives: ["surface.base_color"],
)
*/
void material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)
{
    o.surface_base_color = float4(p.glow.rgb * p.speed, 1.0);
}
"#;

const MATERIAL: &str = r#"(
    nodes: { "surface": Slab(()) },
    root: "surface",
    shader: (
        nodes: {
            "glow": (op: "param.color"),
            "speed": (op: "param.float"),
            "tiles": (op: "param.texture"),
        },
        drives: { "surface.base_color": Link("glow", "out") },
    ),
    slang: (file: "glow.slang", parameters: {}, stand_in: Approximate(reason: "the graph skips the speed")),
)"#;

struct Stage {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Stage {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let manifest = "[assets]\n\n[vfx]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/effects_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let guest =
            concordia_tests::wasm_fixture_path("effects_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/effects_guest.wasm")).unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/glow.slang"), SLANG).unwrap();
        std::fs::write(root.join("assets/glow.material.ron"), MATERIAL).unwrap();
        let puff = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../concordia-sparx/tests/fixtures/puff.vfx.ron"
        );
        std::fs::copy(puff, root.join("assets/puff.vfx.ron")).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(40);
        config.threads = NonZeroUsize::new(2).unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            _dir: dir,
            engine,
            session,
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/fx.scene.ron", "name": "Fx", "actor": ACTOR}),
        );
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn import(&mut self, path: &str) -> String {
        let id = self.ok("asset.import", json!({"path": path, "actor": ACTOR}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        format!("asset:{id}")
    }

    fn spawn(&mut self, components: Value) -> Value {
        self.ok(
            "entity.spawn",
            json!({"components": components, "actor": ACTOR}),
        )["id"]
            .clone()
    }

    fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({"ticks": ticks}));
    }

    fn get(&mut self, entity: &Value, component: &str) -> Value {
        self.ok(
            "component.get",
            json!({"entity": entity, "component": component, "world": "play"}),
        )["value"]
            .clone()
    }

    fn command(&mut self, entity: &Value, command: &str) {
        self.ok(
            "component.patch",
            json!({"entity": entity, "component": "effects.Show", "patch": {"command": command}, "world": "play", "actor": ACTOR}),
        );
        self.step(1);
        assert_eq!(
            self.get(entity, "effects.Show")["command"],
            "",
            "{command} ran"
        );
    }

    /// The play world's effects, as `(entity, VfxEffect)`.
    fn effects(&mut self) -> Vec<Value> {
        let found = self.ok(
            "query.run",
            json!({"world": "play", "with": ["VfxEffect"], "select": ["VfxEffect"]}),
        );
        found["rows"].as_array().unwrap().clone()
    }
}

#[test]
fn a_guest_sets_named_material_parameters_and_a_texture_array() {
    let mut stage = Stage::new();
    let parent = stage.import("assets/glow.material.ron");
    let look = stage.spawn(
        json!({"effects.Look": {"parent": parent, "material": "", "array": "", "layers": 0}}),
    );
    stage.step(1);
    let made = stage.get(&look, "effects.Look");
    assert_eq!(made["layers"], 2, "{made}");
    let instance: AssetRef = made["material"].as_str().unwrap().parse().unwrap();
    let array: AssetRef = made["array"].as_str().unwrap().parse().unwrap();

    let transient = stage
        .engine
        .world(WorldSel::play)
        .unwrap()
        .resource::<TransientSession>()
        .expect("a transient session")
        .assets
        .clone();
    let packed = transient.texture_of(array.transient().unwrap()).unwrap();
    assert_eq!(
        (packed.width, packed.height),
        (2, 2 * (2 + 2)),
        "two 2×2 layers, each with a one-row gutter above and below"
    );
    let db = stage.engine.state_mut::<AssetDb>().unwrap();
    let material = transient.over(db).material(&instance).unwrap();
    let values = material.parameters();
    assert_eq!(values["glow"], ParamValue::Color([1.0, 0.5, 0.25, 1.0]));
    assert_eq!(values["speed"], ParamValue::Float(2.0));
    assert_eq!(values["tiles"], ParamValue::Texture(array.to_string()));
    assert_eq!(
        values["tiles_layout"],
        ParamValue::Vec4([2.0, 2.0, 1.0, 1.0]),
        "2×2 layers are too small for a mip chain"
    );
    let slang = material.slang.as_ref().unwrap();
    assert_eq!(
        slang.parameters["glow"],
        ParamValue::Color([1.0, 0.5, 0.25, 1.0]),
        "the Slang file's value is set, not only the stand-in's"
    );
}

#[test]
fn a_guest_spawns_drives_and_finishes_particle_effects() {
    let mut stage = Stage::new();
    let puff = stage.import("assets/puff.vfx.ron");
    let at = json!({"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]});
    let show = stage.spawn(
        json!({"Transform": at, "effects.Show": {"effect": puff, "spawned": false, "command": ""}}),
    );
    stage.step(1);
    let effects = stage.effects();
    assert_eq!(
        effects.len(),
        3,
        "on, under and away from the entity: {effects:#?}"
    );
    let finishes: Vec<&Value> = effects
        .iter()
        .map(|r| &r["components"]["VfxEffect"]["finish"])
        .collect();
    assert!(finishes.contains(&&json!("Despawn")), "{finishes:?}");
    assert!(finishes.contains(&&json!("Stop")), "{finishes:?}");

    stage.command(&show, "param");
    let own = stage.get(&show, "VfxEffect");
    assert_eq!(own["params"]["size"], json!({"Lit": {"F32": 3.0}}), "{own}");
    stage.command(&show, "off");
    assert_eq!(stage.get(&show, "VfxEffect")["playing"], false);
    stage.command(&show, "on");
    assert_eq!(stage.get(&show, "VfxEffect")["playing"], true);
    stage.command(&show, "off");
    stage.command(&show, "restart");
    // The `VfxReset` signal arrives the tick after it is raised.
    stage.step(1);
    assert_eq!(
        stage.get(&show, "VfxEffect")["playing"],
        true,
        "a restart turns the effect on"
    );
    stage.command(&show, "burst");

    // The puff lasts 1.75 s: two seconds on, the attached copy is gone and the free one stopped.
    stage.step(120);
    let effects = stage.effects();
    assert_eq!(
        effects.len(),
        2,
        "the attached copy despawned: {effects:#?}"
    );
    let stopped = effects
        .iter()
        .find(|r| r["components"]["VfxEffect"]["finish"] == "Stop")
        .expect("the free effect is kept");
    assert_eq!(stopped["components"]["VfxEffect"]["playing"], false);
    assert_eq!(
        stage.get(&show, "VfxEffect")["playing"],
        true,
        "an effect that keeps itself stays on"
    );
}
