//! M21 21.34: translated scripts read data resources at run time (Godot's `load`, `preload` and
//! `ResourceLoader.load` of a custom `Resource` → `RunCtx::load_data_as`, answered through WIT
//! `queries.data`), and use the guest SDK's input types, which are the engine's own (no mirrors).

use std::any::TypeId;

use concordia_translate::gdscript::structure;
use concordia_translate::maps::{EngineTarget, Maps};

#[test]
fn loading_a_data_resource_maps_onto_run_time_data_reads() {
    let maps = Maps::builtin().unwrap();
    for godot in ["@GDScript.load", "@GDScript.preload", "ResourceLoader.load"] {
        let e = maps.api.entry(godot).unwrap_or_else(|| panic!("{godot}"));
        assert!(
            e.engine.contains(&EngineTarget::Wit("queries.data".into())),
            "{godot}: {:?}",
            e.engine
        );
        assert!(
            e.engine.contains(&EngineTarget::Rust(
                "concordia_script_guest::RunCtx::load_data_as".into()
            )),
            "{godot}: {:?}",
            e.engine
        );
        assert!(e.rule.contains("data_resource"), "{godot}: {}", e.rule);
    }
    let idiom = maps
        .idioms
        .idioms
        .iter()
        .find(|i| i.key == "data_resource")
        .expect("the data_resource idiom");
    assert!(
        idiom
            .example
            .as_deref()
            .is_some_and(|x| x.contains("load_data_as"))
    );
}

#[test]
fn a_script_loading_item_tables_keeps_its_references() {
    let maps = Maps::builtin().unwrap();
    let s = structure(
        "extends Node\nconst SWORD := preload(\"res://items/sword.tres\")\nfunc pick() -> int:\n\tvar axe = load(\"res://items/axe.tres\")\n\treturn axe.damage + SWORD.damage\n",
        &maps.api,
    )
    .unwrap();
    let targets: Vec<&str> = s.references.iter().map(|r| r.target.as_str()).collect();
    assert!(
        targets.contains(&"res://items/sword.tres") && targets.contains(&"res://items/axe.tres"),
        "{targets:?}"
    );
}

#[test]
fn the_guest_sdk_input_types_are_the_engines() {
    macro_rules! same {
        ($($t:ident),*) => {$(
            assert_eq!(
                TypeId::of::<concordia_script_guest::$t>(),
                TypeId::of::<concordia_input::$t>(),
                stringify!($t)
            );
        )*};
    }
    same!(
        InputListener,
        InputMessage,
        InputEvent,
        ActionEvent,
        TriggerEvent,
        ActionValue,
        ActionState,
        ActionKind,
        ConsumeRule,
        DeviceFilter,
        ListenerStage,
        KeyCode,
        MouseButton,
        Modifier,
        GamepadButton,
        GamepadAxis,
        InputActions,
        InputButton,
        InputDevices,
        GamepadState,
        ScreenView,
        TextInput,
        EditKey
    );
}
