//! The dependency graph of a Godot project and the slice closure (M5 5.7; M2 2.2).

mod common;

use common::mini;
use concordia_translate::maps::Maps;
use concordia_translate::project::{EdgeKind, GodotProject, SliceManifest};

fn project() -> GodotProject {
    let maps = Maps::builtin().unwrap();
    GodotProject::scan(&mini(), &maps.api).expect("the mini project scans")
}

fn edges(p: &GodotProject, from: &str) -> Vec<(EdgeKind, String)> {
    p.graph()
        .edges_from(from)
        .map(|e| (e.kind, e.to.clone()))
        .collect()
}

#[test]
fn dependency_graph_resolves_class_name_preload_and_extends() {
    let p = project();
    let hero = edges(&p, "res://scripts/hero.gd");
    for want in [
        (EdgeKind::Extends, "res://scripts/base_actor.gd"),
        (EdgeKind::Preload, "res://scripts/fx.gd"),
        (EdgeKind::ClassName, "res://scripts/weapon.gd"),
        (EdgeKind::Autoload, "res://autoload/score.gd"),
    ] {
        assert!(
            hero.contains(&(want.0, want.1.to_owned())),
            "missing {want:?} in {hero:?}"
        );
    }
    assert!(
        !hero.iter().any(|(_, to)| to == "res://scripts/hero.gd"),
        "a script's own class_name is no edge: {hero:?}"
    );
    assert_eq!(
        edges(&p, "res://scripts/enemy.gd"),
        [(EdgeKind::Extends, "res://scripts/base_actor.gd".to_owned())],
        "extends by class_name resolves to the file"
    );
    assert!(
        edges(&p, "res://scripts/weapon.gd")
            .contains(&(EdgeKind::Load, "res://data/sword.tres".to_owned()))
    );
    let main = edges(&p, "res://scenes/main.tscn");
    assert!(main.contains(&(EdgeKind::SceneScript, "res://scripts/hero.gd".to_owned())));
    assert!(main.contains(&(
        EdgeKind::SceneResource,
        "res://scenes/enemy.tscn".to_owned()
    )));
    assert!(
        edges(&p, "res://data/sword.tres")
            .contains(&(EdgeKind::SceneScript, "res://scripts/weapon.gd".to_owned()))
    );
    assert_eq!(
        p.autoloads().get("Score").map(String::as_str),
        Some("res://autoload/score.gd")
    );
    assert_eq!(
        p.global_classes().get("Weapon").map(String::as_str),
        Some("res://scripts/weapon.gd")
    );
}

#[test]
fn slice_closure_is_deterministic_and_minimal() {
    let p = project();
    let manifest = SliceManifest::read(&common::mini_file("slice.ron")).unwrap();
    let closure = p.graph().closure(&manifest).unwrap();
    assert_eq!(
        closure,
        [
            "res://autoload/score.gd",
            "res://data/sword.tres",
            "res://scenes/enemy.tscn",
            "res://scenes/main.tscn",
            "res://scripts/base_actor.gd",
            "res://scripts/enemy.gd",
            "res://scripts/fx.gd",
            "res://scripts/hero.gd",
            "res://scripts/weapon.gd",
        ]
    );
    assert_eq!(
        closure,
        project().graph().closure(&manifest).unwrap(),
        "stable"
    );
    let unknown = SliceManifest {
        entries: vec!["res://nope.tscn".into()],
    };
    let err = p.graph().closure(&unknown).unwrap_err().to_string();
    assert!(err.contains("res://nope.tscn"), "{err}");
}

#[test]
fn the_sample_graph_links_scenes_scripts_and_the_autoload() {
    let maps = Maps::builtin().unwrap();
    let p = GodotProject::scan(&common::sample(), &maps.api).unwrap();
    let pickup = edges(&p, "res://scripts/pickup.gd");
    assert!(
        pickup.contains(&(EdgeKind::Autoload, "res://scripts/game_state.gd".to_owned())),
        "{pickup:?}"
    );
    assert!(
        pickup.contains(&(
            EdgeKind::ClassName,
            "res://scripts/loot_table.gd".to_owned()
        )),
        "{pickup:?}"
    );
}

/// The port's slice closure, with line counts, matches the snapshot kept in the port project
/// (`$CONCORDIA_PORT_PROJECT/port/slice-closure.ron`, from `port/slice.ron`).
#[test]
#[ignore = "needs the private port (CONCORDIA_PORT_SRC, CONCORDIA_PORT_PROJECT); run with --ignored"]
fn corpus_slice_closure_snapshot() {
    let src = std::env::var_os("CONCORDIA_PORT_SRC")
        .expect("CONCORDIA_PORT_SRC must be set; this test never skips");
    let port = std::path::PathBuf::from(
        std::env::var_os("CONCORDIA_PORT_PROJECT")
            .expect("CONCORDIA_PORT_PROJECT must be set; this test never skips"),
    );
    let maps = Maps::builtin().unwrap();
    let p = GodotProject::scan(std::path::Path::new(&src), &maps.api).unwrap();
    let manifest =
        SliceManifest::read(&std::fs::read_to_string(port.join("port/slice.ron")).unwrap())
            .unwrap();
    let text = p.closure_report(&manifest).unwrap();
    let snapshot = port.join("port/slice-closure.ron");
    match std::fs::read_to_string(&snapshot) {
        Ok(want) => assert_eq!(text, want, "the slice closure changed; review it"),
        Err(_) => {
            std::fs::write(&snapshot, &text).unwrap();
            panic!("wrote {}; review it and run again", snapshot.display());
        }
    }
}

/// A script naming its own class (`Thing.new()` in `thing.gd`) doesn't depend on itself.
#[test]
fn a_script_never_depends_on_itself() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("project.godot"), "config_version=5\n").unwrap();
    std::fs::write(
        dir.path().join("thing.gd"),
        "class_name Thing\nextends Node\n\nstatic func make() -> Thing:\n\treturn Thing.new()\n",
    )
    .unwrap();
    let maps = concordia_translate::maps::Maps::builtin().unwrap();
    let p = GodotProject::scan(dir.path(), &maps.api).unwrap();
    assert_eq!(
        p.global_classes().get("Thing").map(String::as_str),
        Some("res://thing.gd")
    );
    let own: Vec<_> = p.graph().edges_from("res://thing.gd").collect();
    assert!(own.is_empty(), "{own:#?}");
}

/// The closure's scripts as unit ids: `.gd` files only, relative to the project (M5 5.9: the
/// private gate and `translate.list` share it).
#[test]
fn closure_scripts_are_unit_ids_of_the_closures_gd_files() {
    let p = project();
    let manifest = SliceManifest {
        entries: vec!["res://scripts/hero.gd".into()],
    };
    let scripts = p.graph().closure_scripts(&manifest).unwrap();
    for want in [
        "scripts/hero.gd",
        "scripts/base_actor.gd",
        "autoload/score.gd",
    ] {
        assert!(
            scripts.iter().any(|s| s == want),
            "{want} missing: {scripts:?}"
        );
    }
    assert!(
        scripts
            .iter()
            .all(|s| s.ends_with(".gd") && !s.starts_with("res://")),
        "{scripts:?}"
    );
    let files = p.graph().closure(&manifest).unwrap();
    assert_eq!(
        scripts.len(),
        files.iter().filter(|f| f.ends_with(".gd")).count()
    );
}
