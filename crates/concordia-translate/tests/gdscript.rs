//! The GDScript front end (M5 5.7; M2 2.2's structure tests): our own versioned structure output,
//! not raw tree-sitter nodes.

mod common;

use common::{mini_file, structure_of};
use concordia_translate::gdscript::{
    ApiStatus, ReferenceKind, Resolution, STRUCTURE_VERSION, SiteKind, structure,
};
use concordia_translate::maps::Maps;

#[test]
fn gdscript_ast_parses_class_name_extends_exports_signals_regions() {
    let s = structure_of("scripts/hero.gd");
    assert_eq!(s.version, STRUCTURE_VERSION);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let class = &s.classes[0];
    assert_eq!(class.name, "Hero");
    assert_eq!(s.class_name.as_deref(), Some("Hero"));
    assert_eq!(
        class.extends.as_deref(),
        Some("res://scripts/base_actor.gd")
    );
    assert!(class.doc.contains("The player character"), "{}", class.doc);

    let signals: Vec<(&str, usize)> = class
        .signals
        .iter()
        .map(|s| (s.name.as_str(), s.params.len()))
        .collect();
    assert_eq!(signals, [("hit", 1), ("died", 0)]);
    assert_eq!(class.signals[0].params[0].ty.as_deref(), Some("int"));

    let state = &class.enums[0];
    assert_eq!(state.name, "State");
    let values: Vec<(&str, Option<&str>)> = state
        .values
        .iter()
        .map(|v| (v.name.as_str(), v.value.as_deref()))
        .collect();
    assert_eq!(values, [("IDLE", None), ("WALK", Some("3"))]);

    let fx = class.constants.iter().find(|c| c.name == "Fx").unwrap();
    assert_eq!(fx.preload.as_deref(), Some("res://scripts/fx.gd"));
    let max = class
        .constants
        .iter()
        .find(|c| c.name == "MAX_HEALTH")
        .unwrap();
    assert_eq!(max.value, "10");

    let var = |name: &str| class.variables.iter().find(|v| v.name == name).unwrap();
    let health = var("Health");
    assert!(health.export && !health.onready);
    assert_eq!(
        (health.ty.as_deref(), health.default.as_deref()),
        (Some("int"), Some("MAX_HEALTH"))
    );
    let armor = var("armor");
    assert_eq!(armor.annotations, ["@export_range(0.0, 1.0)"]);
    assert!(armor.export, "@export_range is an export");
    assert_eq!(
        var("tags").ty.as_deref(),
        Some("Dictionary[String, int]"),
        "typed dictionaries (Godot 4.4+) parse"
    );
    let gem = var("gem");
    assert!(gem.onready && !gem.export);
    assert_eq!(gem.node_path.as_deref(), Some("$Gem/Mesh"));
    assert!(var("spawned").is_static);

    let clamp = class
        .functions
        .iter()
        .find(|f| f.name == "clamp_health")
        .unwrap();
    assert!(clamp.is_static);
    assert_eq!(clamp.return_type.as_deref(), Some("int"));
    assert_eq!(clamp.params[0].name, "value");
    let names: Vec<&str> = class.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "clamp_health",
            "_ready",
            "_physics_process",
            "take_hit",
            "_on_hit"
        ]
    );

    let stats = s.classes.iter().find(|c| c.name == "Stats").unwrap();
    assert_eq!(stats.outer.as_deref(), Some("Hero"));
    assert_eq!(stats.extends.as_deref(), Some("RefCounted"));
    assert_eq!(stats.functions[0].name, "record");
    assert_eq!(stats.variables[0].name, "kills");

    assert_eq!(s.regions.len(), 1);
    assert_eq!(s.regions[0].label, "Signals");
    assert!(s.regions[0].span.end_line > s.regions[0].span.start_line);

    assert!(!s.tool);
    assert!(structure_of("scripts/fx.gd").tool, "@tool is reported");
    assert_eq!(
        structure_of("scripts/enemy.gd").classes[0]
            .extends
            .as_deref(),
        Some("BaseActor")
    );
}

#[test]
fn structure_output_is_stable_json() {
    let s = structure_of("scripts/hero.gd");
    let json = serde_json::to_value(&s).unwrap();
    for key in [
        "version",
        "tool",
        "class_name",
        "classes",
        "regions",
        "sites",
        "api_calls",
        "references",
        "errors",
    ] {
        assert!(json.get(key).is_some(), "{key} in {json}");
    }
    let again = serde_json::to_value(structure_of("scripts/hero.gd")).unwrap();
    assert_eq!(json, again, "deterministic");
}

#[test]
fn gdscript_structure_reports_await_emit_and_tween_sites() {
    let s = structure_of("scripts/hero.gd");
    let sites: Vec<(SiteKind, &str, u32)> = s
        .sites
        .iter()
        .map(|x| (x.kind, x.text.as_str(), x.span.start_line))
        .collect();
    let text = mini_file("scripts/hero.gd");
    let line = |needle: &str| {
        text.lines()
            .position(|l| l.contains(needle))
            .map(|i| i as u32 + 1)
            .unwrap()
    };
    let want = [
        (SiteKind::Emit, "hit.emit(amount)", line("hit.emit(amount)")),
        (SiteKind::Emit, "emit_signal(\"died\")", line("emit_signal")),
        (SiteKind::Tween, "create_tween()", line("create_tween")),
        (
            SiteKind::TimeScale,
            "Engine.time_scale = 0.5",
            line("= 0.5"),
        ),
        (
            SiteKind::Await,
            "await get_tree().create_timer(0.2).timeout",
            line("create_timer"),
        ),
        (
            SiteKind::Timer,
            "get_tree().create_timer(0.2)",
            line("create_timer"),
        ),
        (
            SiteKind::TimeScale,
            "Engine.time_scale = 1.0",
            line("= 1.0"),
        ),
        (SiteKind::Await, "await died", line("await died")),
    ];
    for w in &want {
        assert!(sites.contains(w), "missing {w:?} in {sites:#?}");
    }
    assert_eq!(sites.len(), want.len(), "{sites:#?}");
    for site in &s.sites {
        assert!(
            !site.hint.is_empty(),
            "every site has a mapping hint: {site:?}"
        );
        assert!(site.function.is_some(), "{site:?}");
    }
    let timer_await = s
        .sites
        .iter()
        .find(|x| x.kind == SiteKind::Await && x.text.contains("create_timer"))
        .unwrap();
    assert_eq!(timer_await.idiom.as_deref(), Some("await_timer"));
    let signal_await = s
        .sites
        .iter()
        .find(|x| x.kind == SiteKind::Await && x.text == "await died")
        .unwrap();
    assert_eq!(signal_await.idiom.as_deref(), Some("await_signal"));
}

#[test]
fn gdscript_structure_lists_godot_api_calls_with_mapping_status() {
    let s = structure_of("scripts/hero.gd");
    let call = |godot: &str| {
        s.api_calls
            .iter()
            .find(|c| c.godot == godot)
            .unwrap_or_else(|| panic!("no {godot} in {:#?}", s.api_calls))
    };
    let next = call("NavigationAgent3D.get_next_path_position");
    assert_eq!(next.status, ApiStatus::Mapped);
    assert_eq!(
        next.resolution,
        Resolution::Typed,
        "agent is declared NavigationAgent3D"
    );
    let ray = call("PhysicsDirectSpaceState3D.intersect_ray");
    assert_eq!(ray.status, ApiStatus::Partial);
    assert_eq!(
        ray.resolution,
        Resolution::ByName,
        "space's type is inferred"
    );
    let travel = call("AnimationNodeStateMachinePlayback.travel");
    assert_eq!(travel.status, ApiStatus::Mapped);
    assert_eq!(call("Node.queue_free").status, ApiStatus::Mapped);
    assert_eq!(call("@GlobalScope.clampi").resolution, Resolution::Global);
    // Calls to the script's own functions are not API calls.
    assert!(s.api_calls.iter().all(|c| !c.godot.ends_with(".take_hit")));
    assert!(
        s.api_calls
            .iter()
            .all(|c| !c.godot.ends_with(".clamp_health"))
    );
    // Inherited through the class table: base_actor extends CharacterBody3D.
    let base = structure_of("scripts/base_actor.gd");
    let slide = base
        .api_calls
        .iter()
        .find(|c| c.godot == "CharacterBody3D.move_and_slide")
        .unwrap_or_else(|| panic!("{:#?}", base.api_calls));
    assert_eq!(
        (slide.status, slide.resolution),
        (ApiStatus::Mapped, Resolution::SelfClass)
    );
    // A Godot class's method with no entry is unmapped, never dropped.
    let weapon = structure_of("scripts/weapon.gd");
    let randf = weapon
        .api_calls
        .iter()
        .find(|c| c.godot == "RandomNumberGenerator.randf")
        .unwrap_or_else(|| panic!("{:#?}", weapon.api_calls));
    assert_eq!(randf.status, ApiStatus::Mapped);
    for c in s.api_calls.iter().chain(&weapon.api_calls) {
        assert!(c.span.start_line > 0, "{c:?}");
    }
}

#[test]
fn references_list_preloads_loads_and_path_extends() {
    let hero = structure_of("scripts/hero.gd");
    let refs: Vec<(ReferenceKind, &str)> = hero
        .references
        .iter()
        .map(|r| (r.kind, r.target.as_str()))
        .collect();
    assert!(refs.contains(&(ReferenceKind::Extends, "res://scripts/base_actor.gd")));
    assert!(refs.contains(&(ReferenceKind::Preload, "res://scripts/fx.gd")));
    assert!(hero.identifiers.iter().any(|i| i == "Weapon"));
    assert!(hero.identifiers.iter().any(|i| i == "Score"));
    let weapon = structure_of("scripts/weapon.gd");
    assert!(
        weapon
            .references
            .iter()
            .any(|r| r.kind == ReferenceKind::Load && r.target == "res://data/sword.tres")
    );
}

#[test]
fn syntax_errors_are_reported_with_spans_not_panics() {
    let maps = Maps::builtin().unwrap();
    let s = structure("func broken(:\n\tpass\n", &maps.api).unwrap();
    assert!(!s.errors.is_empty());
    assert_eq!(s.errors[0].start_line, 1);
    for bad in [
        "",
        "\0\0\0",
        "class_name\n",
        "@export var",
        "func f():\n\tawait",
    ] {
        let _ = structure(bad, &maps.api).unwrap();
    }
}

#[test]
fn the_godot_samples_scripts_parse_cleanly() {
    let maps = Maps::builtin().unwrap();
    for entry in std::fs::read_dir(common::sample().join("scripts")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "gd") {
            let s = structure(&std::fs::read_to_string(&path).unwrap(), &maps.api).unwrap();
            assert!(s.errors.is_empty(), "{}: {:?}", path.display(), s.errors);
        }
    }
}

/// Every `.gd` file in the reference port parses without error nodes (`CONCORDIA_PORT_SRC`).
#[test]
#[ignore = "needs the private port source (CONCORDIA_PORT_SRC); run with --ignored"]
fn corpus_every_gd_file_parses_without_error_nodes() {
    let root = std::env::var_os("CONCORDIA_PORT_SRC")
        .expect("CONCORDIA_PORT_SRC must name the port's Godot project; this test never skips");
    let maps = Maps::builtin().unwrap();
    let project =
        concordia_translate::project::GodotProject::scan(std::path::Path::new(&root), &maps.api)
            .expect("the port scans");
    let broken: Vec<String> = project
        .scripts()
        .filter(|(_, s)| !s.errors.is_empty())
        .map(|(path, s)| format!("{path}: {:?}", s.errors))
        .collect();
    assert!(project.scripts().count() > 0, "no .gd files under {root:?}");
    assert!(
        broken.is_empty(),
        "{} files with error nodes:\n{}",
        broken.len(),
        broken.join("\n")
    );
}
