//! `maps/godot-api.map.ron` and `maps/idioms.ron` (M5 5.7): unique keys, valid statuses, and
//! every engine target exists in the reflection registry or the WIT world.

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule};
use concordia_translate::maps::{ApiStatus, EngineTarget, MapProblem, Maps, WitWorld, validate};

/// The registry of a project with the gameplay modules a translation targets.
fn engine() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    let modules: Vec<Arc<dyn EngineModule>> = vec![
        Arc::new(concordia_physics::PhysicsModule::new(Default::default())),
        Arc::new(concordia_nav::NavModule::with_plans_per_tick(
            NonZeroU32::new(4).unwrap(),
        )),
        Arc::new(concordia_anim::AnimModule::new()),
        Arc::new(concordia_ui::UiModule::new()),
        Arc::new(concordia_input::InputModule::default()),
        Arc::new(concordia_assets::AssetsModule::new(dir.path())),
        Arc::new(concordia_save::SavesModule::new(
            concordia_save::SaveStore::new(concordia_save::UserFolder::at(dir.path())),
        )),
        Arc::new(RenderTypes),
    ];
    config.modules = modules;
    let engine = Engine::new(config).unwrap();
    (dir, engine)
}

/// The render components (lights, environment, fog) without a renderer, and the audio types.
#[derive(Debug)]
struct RenderTypes;

impl EngineModule for RenderTypes {
    fn name(&self) -> &'static str {
        "render-types"
    }

    fn register_types(
        &self,
        registry: &mut concordia_reflect::TypeRegistry,
    ) -> Result<(), concordia_reflect::RegistryError> {
        concordia_render_types::register_components(registry)?;
        concordia_audio::register_types(registry)
    }
}

fn wit() -> WitWorld {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wit/concordia-game/world.wit"),
    )
    .unwrap();
    WitWorld::parse(&text).unwrap()
}

#[test]
fn mapping_tables_validate_against_reflect_schema() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(maps.api.entries.len() >= 30, "{}", maps.api.entries.len());
    assert!(
        maps.idioms.idioms.len() >= 14,
        "{}",
        maps.idioms.idioms.len()
    );
    for e in &maps.api.entries {
        // Global functions and Variant types' members map to Rust's own (`clampi` →
        // `i64::clamp`, `Array.append` → `Vec::push`; M21 21.24).
        let class = concordia_translate::maps::class_of(&e.godot);
        if e.status == ApiStatus::Mapped && !e.godot.starts_with('@') && !maps.api.is_variant(class)
        {
            // The guest SDK's paths count (M21 21.29; `noise_images.rs` checks they exist).
            assert!(
                e.engine.iter().any(|t| match t {
                    EngineTarget::Rust(path) => path.starts_with("concordia_script_guest::"),
                    _ => true,
                }),
                "{}: a mapped entry names a checked engine target",
                e.godot
            );
        }
    }
    for key in [
        "signal",
        "await_timer",
        "await_signal",
        "onready",
        "export",
        "group",
        "autoload",
        "queue_free",
        "ready",
        "process",
        "physics_process",
        "time_scale",
        "tween",
        "timer",
    ] {
        assert!(maps.idioms.get(key).is_some(), "idiom {key}");
    }
}

#[test]
fn validation_reports_duplicates_unknown_targets_and_bad_classes() {
    let (_dir, engine) = engine();
    let mut maps = Maps::builtin().unwrap();
    let mut dup = maps.api.entries[0].clone();
    dup.notes = "again".into();
    maps.api.entries.push(dup.clone());
    let mut ghost = maps.api.entries[0].clone();
    ghost.godot = "Node.ghost".into();
    ghost.engine = vec![
        EngineTarget::Component("NoSuchComponent".into()),
        EngineTarget::Wit("command.teleport".into()),
    ];
    maps.api.entries.push(ghost);
    let mut orphan = maps.api.entries[0].clone();
    orphan.godot = "NoSuchClass.method".into();
    maps.api.entries.push(orphan);
    let mut idiom = maps.idioms.idioms[0].clone();
    idiom.engine = vec![EngineTarget::Component("Nope".into())];
    maps.idioms.idioms.push(idiom);
    let problems = validate(&maps, engine.registry(), &wit());
    let has = |f: &dyn Fn(&MapProblem) -> bool| problems.iter().any(f);
    assert!(
        has(&|p| matches!(p, MapProblem::Duplicate { key } if *key == dup.godot)),
        "{problems:#?}"
    );
    assert!(has(
        &|p| matches!(p, MapProblem::UnknownTarget { target, .. } if target.contains("NoSuchComponent"))
    ));
    assert!(has(
        &|p| matches!(p, MapProblem::UnknownTarget { target, .. } if target.contains("command.teleport"))
    ));
    assert!(has(
        &|p| matches!(p, MapProblem::UnknownClass { key } if key == "NoSuchClass.method")
    ));
}

#[test]
fn wit_world_names_records_fields_cases_and_funcs() {
    let w = wit();
    for name in [
        "command.despawn",
        "command.signal",
        "tick-context.dt",
        "tick-context.seed",
        "phase.physics",
        "phase.presentation",
        "host.log",
        "gameplay.run",
    ] {
        assert!(w.contains(name), "{name}");
    }
    assert!(!w.contains("command.teleport"));
    assert!(WitWorld::parse("interface x {").is_err());
}

#[test]
fn examples_in_the_maps_are_compiled_as_doc_tests() {
    let maps = Maps::builtin().unwrap();
    let doc = concordia_translate::maps::examples_markdown(&maps);
    let committed = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("maps/examples.md"),
    )
    .unwrap();
    assert_eq!(
        committed, doc,
        "maps/examples.md is generated from the maps' examples (doc tests compile it); \
         regenerate it with `cargo run -p concordia-translate --example write_examples`"
    );
    let examples = maps
        .api
        .entries
        .iter()
        .filter_map(|e| e.example.as_ref())
        .count();
    assert!(examples >= 3, "{examples}");
}

/// Each check names its own problem: an entry may not be `Unresolved` (that is a call-site
/// status), a class's parent must be a known class, and a Rust target must name something.
#[test]
fn validation_reports_unresolved_status_unknown_parents_and_blank_rust_targets() {
    let (_dir, engine) = engine();
    let mut maps = Maps::builtin().unwrap();
    assert!(validate(&maps, engine.registry(), &wit()).is_empty());
    let mut unresolved = maps.api.entries[0].clone();
    unresolved.godot = "Node.unresolved_member".into();
    unresolved.status = ApiStatus::Unresolved;
    maps.api.entries.push(unresolved);
    maps.api
        .classes
        .insert("Ghost3D".into(), "NoSuchParent".into());
    let mut blank = maps.api.entries[0].clone();
    blank.godot = "Node.blank_rust".into();
    blank.engine = vec![EngineTarget::Rust("  ".into())];
    maps.api.entries.push(blank);
    let problems = validate(&maps, engine.registry(), &wit());
    let has = |f: &dyn Fn(&MapProblem) -> bool| problems.iter().any(f);
    assert!(
        has(&|p| matches!(p, MapProblem::InvalidStatus { key } if key == "Node.unresolved_member")),
        "{problems:#?}"
    );
    assert!(
        has(&|p| matches!(p, MapProblem::UnknownClass { key } if key == "Ghost3D")),
        "{problems:#?}"
    );
    assert!(
        has(
            &|p| matches!(p, MapProblem::UnknownTarget { key, target } if key == "Node.blank_rust" && target.contains("Rust"))
        ),
        "{problems:#?}"
    );
}

#[test]
fn wit_comments_declare_nothing() {
    let w = WitWorld::parse(
        "interface host {\n    log: func(msg: string); // ghost: func()\n    // phantom: func(),\n}\n",
    )
    .unwrap();
    assert!(w.contains("host.log"));
    assert!(!w.contains("host.phantom"), "a commented-out member");
    assert!(!w.contains("host.ghost"), "a trailing comment");
    // A trailing comment after `{` must not hide the block it opens.
    let w = WitWorld::parse(
        "interface host {\n    record point { // a point\n        x: f32,\n    }\n    log: func();\n}\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(w.contains("point.x"), "{w:?}");
    assert!(w.contains("host.log"), "{w:?}");
    assert!(!w.contains("host.x"), "{w:?}");
}

#[test]
fn members_resolve_through_ancestors_and_by_member_skips_globals() {
    let maps = Maps::builtin().unwrap();
    let api = &maps.api;
    assert!(api.entry("CharacterBody3D.queue_free").is_none());
    let inherited = api
        .resolve_member("CharacterBody3D", "queue_free")
        .expect("queue_free is Node's, inherited by CharacterBody3D");
    assert_eq!(inherited.godot, "Node.queue_free");
    assert_eq!(
        api.resolve_member("CharacterBody3D", "move_and_slide")
            .map(|e| e.godot.as_str()),
        Some("CharacterBody3D.move_and_slide")
    );
    assert!(api.entry("@GlobalScope.clampi").is_some());
    assert!(
        api.by_member("clampi").is_empty(),
        "global functions are not members of a class"
    );
    assert!(!api.by_member("queue_free").is_empty());
}

/// `maps/unreal-k2.map.ron` (M5 5.12): every `graph_node` is a node of the engine's graph library
/// (the one gameplay graphs compile against) and every mapped pin is one of that node's pins.
#[test]
fn k2_map_targets_resolve_in_graph_node_registry() {
    use concordia_translate::maps::{Confidence, K2Map, validate_k2};
    let (_dir, engine) = engine();
    let library = concordia_graph_script::engine_library(engine.registry());
    let map = K2Map::builtin().unwrap();
    let problems = validate_k2(&map, &library);
    assert!(problems.is_empty(), "{problems:#?}");
    // Every node BP_Door uses, plus common flow, math and actor nodes.
    for key in [
        "PrimitiveComponent::OnComponentBeginOverlap",
        "K2Node_Timeline",
        "K2Node_VariableGet",
        "K2Node_VariableGet:component",
        "KismetMathLibrary::Lerp",
        "KismetMathLibrary::MakeRotator",
        "SceneComponent::K2_SetRelativeRotation",
        "K2Node_IfThenElse",
        "K2Node_ExecutionSequence",
        "Actor::ReceiveTick",
        "KismetMathLibrary::Add_DoubleDouble",
        "KismetMathLibrary::Add_VectorVector",
        "Actor::K2_SetActorLocation",
        "Actor::K2_GetActorLocation",
    ] {
        assert!(map.entry(key).is_some(), "no K2 entry {key}");
    }
    for e in &map.entries {
        assert_eq!(
            e.graph_node.is_some(),
            e.confidence != Confidence::Unmapped,
            "{}: mapped entries name a graph node, unmapped ones don't",
            e.source
        );
    }
}

/// The K2 validator catches what would make a skeleton fail: unknown ops, unknown pins,
/// duplicates and mapped entries without a node.
#[test]
fn k2_map_validation_reports_unknown_ops_pins_and_duplicates() {
    use concordia_translate::maps::{Confidence, K2Map, K2Pin, validate_k2};
    let (_dir, engine) = engine();
    let library = concordia_graph_script::engine_library(engine.registry());
    let mut map = K2Map::builtin().unwrap();
    let lerp = map.entry("KismetMathLibrary::Lerp").unwrap().clone();
    let mut bad_op = lerp.clone();
    bad_op.source = "KismetMathLibrary::Nope".into();
    bad_op.graph_node = Some("math.nope".into());
    let mut bad_pin = lerp.clone();
    bad_pin.source = "KismetMathLibrary::Lerp2".into();
    bad_pin.pins.insert(
        "Alpha".into(),
        K2Pin {
            to: "alpha".into(),
            scale: None,
        },
    );
    let mut no_node = lerp.clone();
    no_node.source = "KismetMathLibrary::Lerp3".into();
    no_node.graph_node = None;
    no_node.confidence = Confidence::Exact;
    map.entries.extend([lerp, bad_op, bad_pin, no_node]);
    let problems = validate_k2(&map, &library);
    let text = format!("{problems:?}");
    for want in [
        "Duplicate { key: \"KismetMathLibrary::Lerp\" }",
        "UnknownTarget { key: \"KismetMathLibrary::Nope\", target: \"math.nope\" }",
        "UnknownPin { key: \"KismetMathLibrary::Lerp2\", pin: \"alpha\" }",
        "MappedWithoutTarget { key: \"KismetMathLibrary::Lerp3\" }",
    ] {
        assert!(text.contains(want), "{want} in {text}");
    }
    assert_eq!(problems.len(), 4, "{problems:#?}");
}

/// Variable entries and statuses (M5 5.12): an `Unmapped` entry naming a node, a variable entry
/// mapping a pin its node lacks, and a variable op that names a variable instead of `{member}`
/// (checked as a library op, so unknown) are each one problem.
#[test]
fn k2_map_validation_checks_variable_entries_and_unmapped_targets() {
    use concordia_translate::maps::{Confidence, K2Map, K2Pin, validate_k2};
    let (_dir, engine) = engine();
    let library = concordia_graph_script::engine_library(engine.registry());
    let builtin = K2Map::builtin().unwrap();
    assert!(validate_k2(&builtin, &library).is_empty());
    let mut map = builtin.clone();
    let get = builtin.entry("K2Node_VariableGet").unwrap().clone();
    let set = builtin.entry("K2Node_VariableSet").unwrap().clone();
    let mut unmapped = builtin.entry("KismetMathLibrary::Lerp").unwrap().clone();
    unmapped.source = "KismetMathLibrary::LerpU".into();
    unmapped.confidence = Confidence::Unmapped;
    let mut get_pin = get.clone();
    get_pin.source = "K2Node_VariableGet:bad".into();
    get_pin.pins.insert(
        "execute".into(),
        K2Pin {
            to: "in".into(),
            scale: None,
        },
    );
    let mut set_pin = set.clone();
    set_pin.source = "K2Node_VariableSet:bad".into();
    set_pin.pins.insert(
        "Extra".into(),
        K2Pin {
            to: "nope".into(),
            scale: None,
        },
    );
    let mut named = get.clone();
    named.source = "K2Node_VariableGet:named".into();
    named.graph_node = Some("var.get.Speed".into());
    let mut odd_kind = get;
    odd_kind.source = "K2Node_VariableGet:odd".into();
    odd_kind.graph_node = Some("var.peek.{member}".into());
    map.entries
        .extend([unmapped, get_pin, set_pin, named, odd_kind]);
    let text = format!("{:?}", validate_k2(&map, &library));
    for want in [
        "InvalidStatus { key: \"KismetMathLibrary::LerpU\" }",
        "UnknownPin { key: \"K2Node_VariableGet:bad\", pin: \"in\" }",
        "UnknownPin { key: \"K2Node_VariableSet:bad\", pin: \"nope\" }",
        "UnknownTarget { key: \"K2Node_VariableGet:named\", target: \"var.get.Speed\" }",
        "UnknownTarget { key: \"K2Node_VariableGet:odd\", target: \"var.peek.{member}\" }",
    ] {
        assert!(text.contains(want), "{want} in {text}");
    }
    assert_eq!(text.matches("{ key:").count(), 5, "{text}");
}

/// M21 21.24: a map may not use `Project` (a call-site status), a Rust target's root must be
/// std, glam, libm or an engine crate, and every Variant type must be a known class.
#[test]
fn validation_refuses_project_status_unknown_rust_roots_and_stray_variants() {
    let (_dir, engine) = engine();
    let mut maps = Maps::builtin().unwrap();
    let mut project = maps.api.entries[0].clone();
    project.godot = "Node.project_member".into();
    project.status = ApiStatus::Project;
    maps.api.entries.push(project);
    let mut foreign = maps.api.entries[0].clone();
    foreign.godot = "Node.foreign_rust".into();
    foreign.engine = vec![EngineTarget::Rust("some_crate::Thing".into())];
    maps.api.entries.push(foreign);
    maps.api.variants.push("NoSuchVariant".into());
    let problems = validate(&maps, engine.registry(), &wit());
    let has = |f: &dyn Fn(&MapProblem) -> bool| problems.iter().any(f);
    assert!(
        has(&|p| matches!(p, MapProblem::InvalidStatus { key } if key == "Node.project_member")),
        "{problems:#?}"
    );
    assert!(
        has(&|p| matches!(p, MapProblem::UnknownTarget { key, .. } if key == "Node.foreign_rust")),
        "{problems:#?}"
    );
    assert!(
        has(&|p| matches!(p, MapProblem::UnknownClass { key } if key == "NoSuchVariant")),
        "{problems:#?}"
    );
}

/// M21 21.24: the map covers the features the engine already has (globals, Variant types, the
/// scene tree, RNG, material parameters, scenes, time, audio, environment and UI), and its
/// engine-crate Rust targets name crates that exist.
#[test]
fn the_map_covers_existing_engine_features() {
    let maps = Maps::builtin().unwrap();
    for (key, status) in [
        ("@GlobalScope.maxf", ApiStatus::Mapped),
        ("@GlobalScope.maxi", ApiStatus::Mapped),
        ("@GlobalScope.lerpf", ApiStatus::Mapped),
        ("@GlobalScope.smoothstep", ApiStatus::Mapped),
        ("@GlobalScope.push_warning", ApiStatus::Mapped),
        ("@GlobalScope.is_instance_valid", ApiStatus::Partial),
        ("Array.append", ApiStatus::Mapped),
        ("PackedVector3Array.append", ApiStatus::Mapped),
        ("Dictionary.get", ApiStatus::Mapped),
        ("String.strip_edges", ApiStatus::Mapped),
        ("Vector3.normalized", ApiStatus::Mapped),
        ("Basis.get_euler", ApiStatus::Mapped),
        ("Transform3D.looking_at", ApiStatus::Mapped),
        ("Color.lerp", ApiStatus::Mapped),
        ("Node.get_parent", ApiStatus::Mapped),
        ("Node.get_children", ApiStatus::Partial),
        ("Node.remove_child", ApiStatus::Mapped),
        ("Node3D.visible", ApiStatus::Mapped),
        ("MeshInstance3D.hide", ApiStatus::Mapped),
        ("RandomNumberGenerator.new", ApiStatus::Mapped),
        ("Material.set_shader_parameter", ApiStatus::Mapped),
        (
            "MeshInstance3D.set_instance_shader_parameter",
            ApiStatus::Mapped,
        ),
        ("PackedScene.instantiate", ApiStatus::Mapped),
        // Mapped by 21.33 (`queries.clock`'s real time).
        ("Time.get_ticks_msec", ApiStatus::Mapped),
        ("AudioStreamPlayer.play", ApiStatus::Mapped),
        ("AudioServer.set_bus_volume_db", ApiStatus::Mapped),
        ("Environment.fog_density", ApiStatus::Mapped),
        ("VBoxContainer.new", ApiStatus::Mapped),
        ("Label.text", ApiStatus::Mapped),
        ("Label.add_theme_color_override", ApiStatus::Mapped),
        ("Control.set_anchors_preset", ApiStatus::Mapped),
        ("OptionButton.add_item", ApiStatus::Mapped),
        ("ProgressBar.value", ApiStatus::Mapped),
        ("SceneTree.paused", ApiStatus::Mapped),
        ("PopupMenu.new", ApiStatus::Unmapped),
        // Mapped by 21.49 (material read-back, script focus, render transforms, modulate).
        ("ShaderMaterial.get_shader_parameter", ApiStatus::Mapped),
        ("Control.grab_focus", ApiStatus::Mapped),
        ("Control.release_focus", ApiStatus::Mapped),
        ("Control.find_valid_focus_neighbor", ApiStatus::Mapped),
        ("Control.scale", ApiStatus::Mapped),
        ("Control.modulate", ApiStatus::Mapped),
        ("Viewport.get_texture", ApiStatus::Partial),
    ] {
        let (class, member) = key.rsplit_once('.').unwrap();
        let e = maps
            .api
            .resolve_member(class, member)
            .unwrap_or_else(|| panic!("no entry for {key}"));
        assert_eq!(e.status, status, "{key}");
    }
    assert!(
        maps.api
            .entry("Node3D.hide")
            .unwrap()
            .engine
            .contains(&EngineTarget::Component("Hidden".into())),
        "visibility maps onto Hidden"
    );
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for e in &maps.api.entries {
        for t in &e.engine {
            if let EngineTarget::Rust(path) = t
                && let Some(krate) = path
                    .split("::")
                    .next()
                    .filter(|r| r.starts_with("concordia_"))
            {
                assert!(
                    crates.join(krate.replace('_', "-")).is_dir(),
                    "{}: {path} names no crate",
                    e.godot
                );
            }
        }
    }
}

/// M21 21.28: the input event, joypad and projection entries name targets that exist (the input
/// module's `InputListener`, `InputDevices` and `ScreenView`, the WIT's processor ordering).
#[test]
fn input_event_and_projection_entries_validate() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    let ours: Vec<_> = problems
        .iter()
        .filter(|p| {
            let text = format!("{p:?}");
            ["Input", "Viewport.", "Camera3D.", "Node._"]
                .iter()
                .any(|k| text.contains(k))
        })
        .collect();
    assert!(ours.is_empty(), "{ours:#?}");
    for key in [
        "Viewport.set_input_as_handled",
        "Camera3D.unproject_position",
        "Input.is_joy_button_pressed",
        "Node._unhandled_input",
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
        assert!(
            e.engine
                .iter()
                .any(|t| matches!(t, EngineTarget::Component(_))),
            "{key} names a checked component"
        );
    }
}

/// M21 21.33: time dilation and the real-time clock, log severity, applied settings and
/// run-time input-map edits name targets that exist (the WIT's `queries.clock`,
/// `queries.set-time-dilation` and `save.apply-settings`, the input module's `InputMapEdit`, the
/// saves module's `UserSettings`), and the calls the port uses most are Mapped.
#[test]
fn time_log_settings_and_input_map_entries_validate() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    let ours: Vec<_> = problems
        .iter()
        .filter(|p| {
            let text = format!("{p:?}");
            [
                "Engine.",
                "Time.",
                "push_",
                "InputMap.",
                "Viewport.scaling_3d",
                "time_scale",
            ]
            .iter()
            .any(|k| text.contains(k))
        })
        .collect();
    assert!(ours.is_empty(), "{ours:#?}");
    for key in [
        "Engine.time_scale",
        "Time.get_ticks_msec",
        "Time.get_ticks_usec",
        "@GlobalScope.push_error",
        "@GlobalScope.push_warning",
        "Engine.max_fps",
        "InputMap.add_action",
        "InputMap.erase_action",
        "InputMap.action_add_event",
        "InputMap.action_erase_events",
        "InputMap.load_from_project_settings",
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
    }
    for key in ["Viewport.scaling_3d_scale", "Viewport.scaling_3d_mode"] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(
            e.status,
            ApiStatus::Partial,
            "{key}: supersampling isn't built"
        );
    }
}

/// M21 21.35: Godot's scene changes map onto level travel (`queries.open-level`,
/// `RunCtx::open_level` and `reload_level`) and validate.
#[test]
fn scene_change_entries_map_onto_level_travel() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    let ours: Vec<_> = problems
        .iter()
        .filter(|p| format!("{p:?}").contains("SceneTree."))
        .collect();
    assert!(ours.is_empty(), "{ours:#?}");
    for (key, call) in [
        ("SceneTree.change_scene_to_file", "RunCtx::open_level"),
        ("SceneTree.change_scene_to_packed", "RunCtx::open_level"),
        ("SceneTree.reload_current_scene", "RunCtx::reload_level"),
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
        let targets = format!("{:?}", e.engine);
        assert!(targets.contains("queries.open-level"), "{key}: {targets}");
        assert!(targets.contains(call), "{key}: {targets}");
    }
}

/// M21 21.36: listing `res://` folders and reading the game's own text files map onto the asset
/// registry (`queries.list-assets`) and text assets (`queries.text`), and validate.
#[test]
fn asset_registry_entries_validate() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    let ours: Vec<_> = problems
        .iter()
        .filter(|p| {
            let text = format!("{p:?}");
            [
                "DirAccess.",
                "FileAccess.",
                "ResourceLoader.",
                "list_res_folder",
                "project_text",
            ]
            .iter()
            .any(|k| text.contains(k))
        })
        .collect();
    assert!(ours.is_empty(), "{ours:#?}");
    for (key, wit, call) in [
        (
            "DirAccess.open",
            "queries.list-assets",
            "RunCtx::list_assets",
        ),
        (
            "DirAccess.get_files_at",
            "queries.list-assets",
            "RunCtx::list_assets",
        ),
        (
            "DirAccess.get_directories",
            "queries.list-assets",
            "RunCtx::list_assets",
        ),
        (
            "ResourceLoader.list_directory",
            "queries.list-assets",
            "RunCtx::list_assets",
        ),
        (
            "ResourceLoader.exists",
            "queries.list-assets",
            "RunCtx::list_assets",
        ),
        (
            "FileAccess.get_file_as_string",
            "queries.text",
            "RunCtx::load_text",
        ),
        ("FileAccess.open", "queries.text", "RunCtx::load_text"),
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        let targets = format!("{:?}", e.engine);
        assert!(targets.contains(wit), "{key}: {targets}");
        assert!(targets.contains(call), "{key}: {targets}");
        assert!(e.rule.contains("res://"), "{key}: {}", e.rule);
    }
    for idiom in ["list_res_folder", "project_text"] {
        let i = maps
            .idioms
            .idioms
            .iter()
            .find(|i| i.key == idiom)
            .unwrap_or_else(|| panic!("{idiom}"));
        assert!(i.example.is_some(), "{idiom} has a compiled example");
    }
}

/// M21 21.43: teleports, widgets' laid-out geometry, bus mute read-back and rich-text effects
/// map onto `RunCtx::teleport`, `UiGeometry` and `TextRun.effects`, and validate.
#[test]
fn teleport_geometry_bus_and_text_effect_entries_validate() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    let ours: Vec<_> = problems
        .iter()
        .filter(|p| {
            let text = format!("{p:?}");
            [
                "PhysicsBody3D.",
                "Control.",
                "AudioServer.",
                "RichText",
                "UiGeometry",
                "Teleport",
            ]
            .iter()
            .any(|k| text.contains(k))
        })
        .collect();
    assert!(ours.is_empty(), "{ours:#?}");
    for key in [
        "PhysicsBody3D.global_position",
        "PhysicsBody3D.global_transform",
        "PhysicsBody3D.position",
        "Control.size",
        "Control.get_size",
        "Control.get_rect",
        "Control.get_global_rect",
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
    }
    for key in [
        "Control.global_position",
        "AudioServer.is_bus_mute",
        "RichTextLabel.text",
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.status, ApiStatus::Partial, "{key}");
    }
    let custom = maps.api.entry("RichTextLabel.install_effect").unwrap();
    assert_eq!(custom.status, ApiStatus::Unmapped);
    // A CharacterBody3D's `global_position` resolves to the body entry, not Node3D's.
    let resolved = maps
        .api
        .resolve_member("CharacterBody3D", "global_position")
        .expect("resolves through ancestors");
    assert_eq!(resolved.godot, "PhysicsBody3D.global_position");
}

/// M21 21.45: a script-preloaded shader is its own material (`asset_ref` of its path), and a
/// decal's textures are parameters of the engine's white decal material, by Godot's names.
#[test]
fn script_shader_and_decal_texture_entries_validate() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    let ours: Vec<_> = problems
        .iter()
        .filter(|p| {
            let text = format!("{p:?}");
            ["ShaderMaterial.", "Decal."]
                .iter()
                .any(|k| text.contains(k))
        })
        .collect();
    assert!(ours.is_empty(), "{ours:#?}");
    for key in ["ShaderMaterial.new", "ShaderMaterial.shader"] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
        assert!(e.rule.contains("asset_ref"), "{key}: {}", e.rule);
    }
    let albedo = maps.api.entry("Decal.texture_albedo").unwrap();
    assert!(
        albedo.rule.contains("builtin:material/decal_textured")
            && albedo.rule.contains("texture_albedo"),
        "{}",
        albedo.rule
    );
    for (key, param) in [
        ("Decal.texture_normal", "texture_normal"),
        ("Decal.texture_orm", "texture_orm"),
        ("Decal.texture_emission", "texture_emission"),
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
        assert!(e.rule.contains(param), "{key}: {}", e.rule);
    }
}
