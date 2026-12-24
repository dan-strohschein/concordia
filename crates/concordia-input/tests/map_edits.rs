//! Run-time input-map edits (M21 21.33), the Enhanced Input way: per-action edits on the project
//! layer, mapping contexts by priority, the player's own bindings from applied settings, and a
//! reset. Edits raised as `InputMapEdit` signals apply at the start of the next tick, before
//! sampling, so the same tick's input already reads the new bindings; a bad edit changes
//! nothing.

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_core::id::{EntityId, SessionId};
use concordia_input::{
    ActionStates, Binding, InputEvent, InputMap, InputMapLayers, InputModule, InputSampler, KeyCode,
};
use concordia_script_protocol::input_map::{InputMapEdit, InputMapOp};
use concordia_script_protocol::save::{AppliedSettings, UserSettings};
use serde_json::{Value, json};

const MAP: &str = r#"(
    actions: {
        "jump": (kind: Button, bindings: [Key(Space)]),
        "debug_fly": (kind: Button, bindings: [Key(F)]),
    },
)"#;

fn project() -> InputMap {
    InputMap::parse(MAP).unwrap()
}

fn bindings(map: &InputMap, action: &str) -> Vec<Binding> {
    map.action(action)
        .map(|a| a.bindings.clone())
        .unwrap_or_default()
}

fn edit(layers: &mut InputMapLayers, op: InputMapOp) {
    layers.apply(&op).unwrap();
}

#[test]
fn action_and_binding_edits_change_the_project_layer() {
    let mut layers = InputMapLayers::new(project());
    edit(&mut layers, InputMapOp::RemoveAction("debug_fly".into()));
    edit(
        &mut layers,
        InputMapOp::AddAction {
            action: "dash".into(),
            definition: json!({"kind": "Button", "bindings": [{"Key": "ShiftLeft"}]}),
        },
    );
    edit(
        &mut layers,
        InputMapOp::AddBinding {
            action: "jump".into(),
            binding: json!({"GamepadButton": "South"}),
        },
    );
    let map = layers.build().unwrap();
    assert_eq!(map.action_names().collect::<Vec<_>>(), ["dash", "jump"]);
    assert_eq!(bindings(&map, "jump").len(), 2);
    edit(
        &mut layers,
        InputMapOp::RemoveBinding {
            action: "jump".into(),
            binding: json!({"Key": "Space"}),
        },
    );
    edit(&mut layers, InputMapOp::ClearBindings("dash".into()));
    let map = layers.build().unwrap();
    assert_eq!(
        bindings(&map, "jump"),
        [Binding::GamepadButton(
            concordia_input::GamepadButton::South
        )]
    );
    assert!(bindings(&map, "dash").is_empty());
    edit(&mut layers, InputMapOp::Reset);
    assert_eq!(
        layers.build().unwrap(),
        project(),
        "back to the project's map"
    );
}

#[test]
fn contexts_stack_by_priority_and_player_bindings_win() {
    let mut layers = InputMapLayers::new(project());
    let context =
        |key: &str| json!({"actions": {"jump": {"kind": "Button", "bindings": [{"Key": key}]}}});
    edit(
        &mut layers,
        InputMapOp::AddContext {
            context: "vehicle".into(),
            priority: 2,
            actions: context("V"),
        },
    );
    edit(
        &mut layers,
        InputMapOp::AddContext {
            context: "menu".into(),
            priority: 1,
            actions: context("M"),
        },
    );
    let jump = |layers: &InputMapLayers| bindings(&layers.build().unwrap(), "jump");
    assert_eq!(
        jump(&layers),
        [Binding::Key(KeyCode::V)],
        "the higher priority"
    );
    edit(&mut layers, InputMapOp::RemoveContext("vehicle".into()));
    assert_eq!(jump(&layers), [Binding::Key(KeyCode::M)]);
    edit(
        &mut layers,
        InputMapOp::SetPlayerBindings {
            action: "jump".into(),
            bindings: vec![json!({"Key": "J"})],
        },
    );
    assert_eq!(
        jump(&layers),
        [Binding::Key(KeyCode::J)],
        "player-mapped keys"
    );
    edit(
        &mut layers,
        InputMapOp::SetPlayerBindings {
            action: "jump".into(),
            bindings: Vec::new(),
        },
    );
    assert_eq!(jump(&layers), [Binding::Key(KeyCode::M)], "cleared");
}

#[test]
fn bad_edits_are_errors() {
    let mut layers = InputMapLayers::new(project());
    let unknown = InputMapOp::ClearBindings("nope".into());
    assert!(
        layers
            .apply(&unknown)
            .unwrap_err()
            .to_string()
            .contains("nope")
    );
    let not_a_binding = InputMapOp::AddBinding {
        action: "jump".into(),
        binding: json!({"Nope": 1}),
    };
    assert!(layers.apply(&not_a_binding).is_err());
    let wrong_kind = InputMapOp::AddBinding {
        action: "jump".into(),
        binding: json!("MouseDelta"),
    };
    layers.apply(&wrong_kind).unwrap();
    assert!(
        layers.build().is_err(),
        "an axis binding on a button action"
    );
}

struct Rig {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    probe: Option<EntityId>,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(33);
        config.threads = NonZeroUsize::MIN;
        config.journal.sync = false;
        config.modules = vec![Arc::new(InputModule::new(project()))];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            _dir: dir,
            engine,
            session,
            probe: None,
        };
        rig.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        rig.ok(
            "scene.new",
            json!({"path": "scenes/t.scene.ron", "name": "T"}),
        );
        let probe = rig.ok("entity.spawn", json!({"components": {}}))["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        rig.probe = Some(probe);
        rig.step();
        rig
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn step(&mut self) {
        self.ok("sim.step", json!({"ticks": 1}));
    }

    fn raise(&mut self, op: InputMapOp) {
        let probe = self.probe.expect("spawned");
        let world = self.engine.play_world_mut().unwrap();
        world.signal(probe, InputMapEdit { op });
    }

    fn press(&mut self, key: KeyCode) {
        let event = InputEvent::Key {
            key,
            pressed: true,
            echo: false,
        };
        self.ok("input.inject", json!({ "events": [{"event": event}] }));
    }

    fn pressed(&self, action: &str) -> Option<bool> {
        let world = self.engine.world(WorldSel::play).unwrap();
        let states = world.resource::<ActionStates>().unwrap();
        states.actions.get(action).map(|s| s.pressed)
    }

    fn map(&self) -> InputMap {
        let world = self.engine.world(WorldSel::play).unwrap();
        world.resource::<InputSampler>().unwrap().map().clone()
    }
}

#[test]
fn an_added_action_reads_input_on_the_tick_it_applies() {
    let mut rig = Rig::new();
    rig.raise(InputMapOp::AddAction {
        action: "dash".into(),
        definition: json!({"kind": "Button", "bindings": [{"Key": "Q"}]}),
    });
    rig.press(KeyCode::Q);
    rig.step();
    assert_eq!(rig.pressed("dash"), Some(true), "bound before sampling");
    rig.raise(InputMapOp::RemoveAction("debug_fly".into()));
    rig.step();
    assert_eq!(
        rig.pressed("debug_fly"),
        None,
        "stripped, as a release build does"
    );
}

#[test]
fn applied_settings_bring_the_players_bindings_and_bad_edits_change_nothing() {
    let mut rig = Rig::new();
    let mut settings = UserSettings::default();
    settings
        .input_mappings
        .insert("jump".into(), vec![json!({"Key": "J"})]);
    let mut applied = AppliedSettings::default();
    applied.apply(settings).unwrap();
    rig.engine
        .play_world_mut()
        .unwrap()
        .insert_resource(applied);
    rig.press(KeyCode::J);
    rig.step();
    assert_eq!(rig.pressed("jump"), Some(true), "the player's binding");
    assert_eq!(bindings(&rig.map(), "jump"), [Binding::Key(KeyCode::J)]);

    let before = rig.map();
    rig.raise(InputMapOp::AddBinding {
        action: "jump".into(),
        binding: json!("Scroll"),
    });
    rig.step();
    assert_eq!(rig.map(), before, "an invalid result is dropped");
}
