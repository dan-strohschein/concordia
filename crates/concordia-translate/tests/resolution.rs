//! Call resolution (M21 21.24): globals before the base class, `ByName` only for engine methods,
//! light type inference, `X.new()` constructors, `Project` calls into the project's own scripts,
//! and a translation slice that gives every reached script a unit.

mod common;

use std::path::{Path, PathBuf};

use concordia_interchange::{ImportReport, IxScriptLanguage, IxScriptRef, Severity, UnitWriter};
use concordia_translate::gdscript::{
    ApiCall, ApiStatus, ProjectScope, Resolution, ScriptMembers, Structure, structure, structure_in,
};
use concordia_translate::maps::Maps;
use concordia_translate::project::GodotProject;
use concordia_translate::unit::TranslateUnits;

fn parse(source: &str) -> Structure {
    let maps = Maps::builtin().unwrap();
    structure(source, &maps.api).unwrap_or_else(|e| panic!("{e}"))
}

/// The first call whose key ends with `.member`.
fn call<'a>(s: &'a Structure, member: &str) -> &'a ApiCall {
    s.api_calls
        .iter()
        .find(|c| c.godot.ends_with(&format!(".{member}")))
        .unwrap_or_else(|| panic!("no call to {member}: {:#?}", s.api_calls))
}

fn key(c: &ApiCall) -> (&str, ApiStatus, Resolution) {
    (c.godot.as_str(), c.status, c.resolution)
}

/// The reach fixture: one attached script that reaches the rest.
fn reach() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reach")
}

fn reach_project() -> GodotProject {
    let maps = Maps::builtin().unwrap();
    GodotProject::scan(&reach(), &maps.api).expect("the reach project scans")
}

fn script(project: &GodotProject, path: &str) -> Structure {
    project
        .scripts()
        .find(|(p, _)| *p == path)
        .map(|(_, s)| s.clone())
        .unwrap_or_else(|| panic!("no {path}"))
}

#[test]
fn global_functions_resolve_before_the_base_class() {
    let s = parse(
        "extends CharacterBody3D\n\
         func run(a: float, b: float) -> void:\n\
         \tvar m := maxf(a, b)\n\
         \tpush_warning(\"x\")\n\
         \tvar ok := is_instance_valid(self)\n\
         \tmove_and_slide()\n",
    );
    assert_eq!(
        key(call(&s, "maxf")),
        ("@GlobalScope.maxf", ApiStatus::Mapped, Resolution::Global)
    );
    assert_eq!(
        key(call(&s, "push_warning")),
        (
            "@GlobalScope.push_warning",
            ApiStatus::Mapped,
            Resolution::Global
        )
    );
    assert_eq!(call(&s, "is_instance_valid").resolution, Resolution::Global);
    assert!(
        !s.api_calls
            .iter()
            .any(|c| c.godot.starts_with("CharacterBody3D.max")),
        "{:#?}",
        s.api_calls
    );
    assert_eq!(
        key(call(&s, "move_and_slide")),
        (
            "CharacterBody3D.move_and_slide",
            ApiStatus::Mapped,
            Resolution::SelfClass
        )
    );
}

#[test]
fn by_name_never_takes_a_property_or_a_variant_types_member() {
    let s = parse(
        "extends Node\n\
         func run(thing, other, more) -> void:\n\
         \tthing.size()\n\
         \tother.queue_free()\n\
         \tmore.append(1)\n",
    );
    assert_eq!(
        key(call(&s, "size")),
        ("?.size", ApiStatus::Unresolved, Resolution::Unknown),
        "Decal.size is a property and Array.size a Variant member: the receiver is unknown"
    );
    assert_eq!(
        key(call(&s, "queue_free")),
        ("Node.queue_free", ApiStatus::Mapped, Resolution::ByName),
        "an engine method no Variant type shares still resolves by name"
    );
    assert_eq!(call(&s, "append").status, ApiStatus::Unresolved);
    let maps = Maps::builtin().unwrap();
    assert!(maps.api.method_by_name("size").is_none());
    assert!(
        maps.api.method_by_name("texture_albedo").is_none(),
        "a property"
    );
}

#[test]
fn inferred_receivers_resolve_from_constructors_literals_casts_and_typed_returns() {
    let s = parse(
        "extends Node\n\
         func make() -> RandomNumberGenerator:\n\
         \treturn RandomNumberGenerator.new()\n\
         func children() -> Array[Node]:\n\
         \treturn []\n\
         func run(node) -> void:\n\
         \tvar list := []\n\
         \tlist.append(1)\n\
         \tvar dir := Vector3(1, 0, 0)\n\
         \tdir.normalized()\n\
         \tvar word := \" a \"\n\
         \tword.strip_edges()\n\
         \tvar label := node as Label\n\
         \tlabel.add_theme_color_override(\"font_color\", Color.RED)\n\
         \tvar rng := make()\n\
         \trng.randf_range(0.0, 1.0)\n\
         \tvar kids := children()\n\
         \tkids.pick_random()\n\
         \tvar loose = []\n\
         \tloose.erase(1)\n",
    );
    for (member, want) in [
        ("append", "Array.append"),
        ("normalized", "Vector3.normalized"),
        ("strip_edges", "String.strip_edges"),
        (
            "add_theme_color_override",
            "Control.add_theme_color_override",
        ),
        ("randf_range", "RandomNumberGenerator.randf_range"),
    ] {
        assert_eq!(
            key(call(&s, member)),
            (want, ApiStatus::Mapped, Resolution::Inferred),
            "{member}"
        );
    }
    assert_eq!(
        key(call(&s, "pick_random")),
        (
            "Array.pick_random",
            ApiStatus::Partial,
            Resolution::Inferred
        ),
        "a typed return's generic arguments are dropped"
    );
    assert_eq!(
        key(call(&s, "erase")),
        ("?.erase", ApiStatus::Unresolved, Resolution::Unknown),
        "`=` without a type is not inferred"
    );
}

#[test]
fn x_new_resolves_to_the_constructor() {
    let s = parse(
        "extends Node\n\
         func run() -> void:\n\
         \tvar rng := RandomNumberGenerator.new()\n\
         \tvar box := VBoxContainer.new()\n\
         \tvar thing := Mystery.new()\n",
    );
    let news: Vec<(&str, ApiStatus, Resolution)> = s
        .api_calls
        .iter()
        .filter(|c| c.godot.ends_with(".new"))
        .map(key)
        .collect();
    assert_eq!(
        news,
        [
            (
                "RandomNumberGenerator.new",
                ApiStatus::Mapped,
                Resolution::Static
            ),
            ("VBoxContainer.new", ApiStatus::Mapped, Resolution::Static),
            ("Mystery.new", ApiStatus::Unresolved, Resolution::Static),
        ],
        "a class neither the map nor the project knows stays unresolved, named"
    );
}

#[test]
fn calls_into_the_projects_own_scripts_are_project() {
    let p = reach_project();
    let main = script(&p, "res://scripts/main.gd");
    let project = |member: &str| {
        let c = call(&main, member);
        (c.godot.clone(), c.status, c.resolution, c.script.clone())
    };
    let lib = Some("res://scripts/lib.gd".to_owned());
    assert_eq!(
        project("sum"),
        (
            "Lib.sum".into(),
            ApiStatus::Project,
            Resolution::Static,
            lib.clone()
        ),
        "a class_name's static function"
    );
    assert_eq!(
        project("announce"),
        (
            "Bus.announce".into(),
            ApiStatus::Project,
            Resolution::Static,
            Some("res://autoload/bus.gd".into())
        ),
        "an autoload's function"
    );
    assert_eq!(
        project("tidy"),
        (
            "Util.tidy".into(),
            ApiStatus::Project,
            Resolution::Inferred,
            Some("res://scripts/helpers/util.gd".into())
        ),
        "a preloaded script's instance, its path relative to main.gd"
    );
    assert_eq!(
        project("spawn_one"),
        (
            "Spawner.spawn_one".into(),
            ApiStatus::Project,
            Resolution::Typed,
            Some("res://scripts/spawner.gd".into())
        )
    );
    let greet = call(&main, "greet");
    assert_eq!(
        (greet.status, greet.resolution, greet.script.as_deref()),
        (
            ApiStatus::Project,
            Resolution::SelfClass,
            Some("res://scripts/base.gd")
        ),
        "a function inherited from the project script main.gd extends"
    );
    let news: Vec<&ApiCall> = main
        .api_calls
        .iter()
        .filter(|c| c.godot.ends_with(".new"))
        .collect();
    assert!(
        news.iter()
            .any(|c| c.godot == "Lib.new" && c.status == ApiStatus::Project),
        "{news:#?}"
    );
    assert!(
        news.iter()
            .any(|c| c.godot == "Util.new" && c.status == ApiStatus::Project),
        "{news:#?}"
    );
    assert_eq!(
        key(call(&main, "queue_free")),
        ("Node.queue_free", ApiStatus::Mapped, Resolution::Typed),
        "an engine method a project script inherits is the engine's"
    );
    assert_eq!(call(&main, "maxi").status, ApiStatus::Mapped);
    assert!(
        main.api_calls
            .iter()
            .all(|c| c.status != ApiStatus::Unresolved),
        "{:#?}",
        main.api_calls
    );
}

#[test]
fn an_inner_class_of_a_project_script_is_project() {
    let mut scope = ProjectScope::default();
    scope
        .classes
        .insert("Codec".into(), "res://codec.gd".into());
    scope.scripts.insert(
        "res://codec.gd".into(),
        ScriptMembers {
            class_name: Some("Codec".into()),
            extends: Some("RefCounted".into()),
            ..ScriptMembers::default()
        },
    );
    let maps = Maps::builtin().unwrap();
    let s = structure_in(
        "extends Node\nvar report: Codec.Report\nfunc run() -> void:\n\treport.total()\n",
        &maps.api,
        &scope,
        "res://user.gd",
    )
    .unwrap();
    let c = call(&s, "total");
    assert_eq!(
        (c.godot.as_str(), c.status, c.script.as_deref()),
        (
            "Codec.Report.total",
            ApiStatus::Project,
            Some("res://codec.gd")
        )
    );
}

#[test]
fn relative_references_resolve_against_the_scripts_folder() {
    let p = reach_project();
    let to: Vec<&str> = p
        .graph()
        .edges_from("res://scripts/main.gd")
        .map(|e| e.to.as_str())
        .collect();
    for want in ["res://scripts/base.gd", "res://scripts/helpers/util.gd"] {
        assert!(to.contains(&want), "{want} in {to:?}");
    }
    assert_eq!(
        concordia_translate::gdscript::resolve_res("res://a/b/c.gd", "../d.gd"),
        "res://a/d.gd"
    );
    assert_eq!(
        concordia_translate::gdscript::resolve_res("res://a/c.gd", "res://x.gd"),
        "res://x.gd"
    );
}

#[test]
fn the_slice_gives_every_reached_script_a_unit() {
    let attached = IxScriptRef {
        unit_id: "scripts/main.gd".into(),
        language: IxScriptLanguage::GdScript,
        source_path: "scripts/main.gd".into(),
        field_values: Default::default(),
        singleton: None,
    };
    let mut report = ImportReport::default();
    let slice = TranslateUnits
        .slice(&reach(), vec![attached], &mut report)
        .unwrap();
    assert!(report.entries.is_empty(), "{report:?}");
    let ids: Vec<&str> = slice.iter().map(|s| s.unit_id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "autoload/bus.gd",
            "scripts/base.gd",
            "scripts/helpers/util.gd",
            "scripts/lib.gd",
            "scripts/main.gd",
            "scripts/spawner.gd",
        ],
        "unused.gd is reached by nothing"
    );
    for s in &slice {
        assert_eq!(s.source_path, s.unit_id);
        assert!(TranslateUnits.unit(s).is_ok(), "{}", s.unit_id);
    }
    let elsewhere = tempfile::tempdir().unwrap();
    let kept = TranslateUnits
        .slice(elsewhere.path(), slice.clone(), &mut report)
        .unwrap();
    assert_eq!(
        kept, slice,
        "a source that isn't a Godot project keeps its scripts"
    );
}

/// Copies the `reach` fixture into a temporary folder.
fn reach_copy() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "project.godot",
        "scripts/spawner.gd",
        "scripts/unused.gd",
        "scripts/lib.gd",
        "scripts/base.gd",
        "scripts/main.gd",
        "scenes/main.tscn",
        "autoload/bus.gd",
        "scripts/helpers/util.gd",
    ] {
        let to = dir.path().join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(reach().join(file), to).unwrap();
    }
    dir
}

/// A file the slice can't parse is an `Approximated` entry, not a failed import; a folder Godot
/// skips (`.gdignore`) is skipped without one.
#[test]
fn the_slice_reports_unreadable_files_and_skips_ignored_folders() {
    let project = reach_copy();
    std::fs::write(
        project.path().join("scenes/broken.tscn"),
        "this is not a Godot scene\n",
    )
    .unwrap();
    let ignored = project.path().join("art/source");
    std::fs::create_dir_all(&ignored).unwrap();
    std::fs::write(ignored.join(".gdignore"), "").unwrap();
    std::fs::write(ignored.join("sketch.tscn"), "this is not a Godot scene\n").unwrap();
    let attached = IxScriptRef {
        unit_id: "scripts/main.gd".into(),
        language: IxScriptLanguage::GdScript,
        source_path: "scripts/main.gd".into(),
        field_values: Default::default(),
        singleton: None,
    };
    let mut report = ImportReport::default();
    let slice = TranslateUnits
        .slice(project.path(), vec![attached], &mut report)
        .unwrap();
    assert_eq!(slice.len(), 6, "the rest of the slice is kept: {slice:?}");
    let files: Vec<&str> = report
        .entries
        .iter()
        .map(|e| e.source_ref.file.as_str())
        .collect();
    assert_eq!(files, ["godot:res://scenes/broken.tscn"], "{report:?}");
    assert_eq!(report.entries[0].severity, Severity::Approximated);
}

/// On the corpus, the report no longer calls a global function its base class's API, and no
/// `.size()` resolves to a property.
#[test]
#[ignore = "corpus: needs CONCORDIA_PORT_SRC"]
fn corpus_resolution_has_no_global_or_property_false_positives() {
    let root = std::env::var("CONCORDIA_PORT_SRC").expect("CONCORDIA_PORT_SRC");
    let maps = Maps::builtin().unwrap();
    let p = GodotProject::scan(Path::new(&root), &maps.api).unwrap();
    for (path, s) in p.scripts() {
        for c in &s.api_calls {
            let member = c.godot.rsplit_once('.').map_or("", |(_, m)| m);
            assert!(
                maps.api.global(member).is_none() || c.resolution != Resolution::SelfClass,
                "{path}: a global function taken as the base class's: {c:?}"
            );
            assert_ne!(c.godot, "Decal.size", "{path}: {c:?}");
        }
    }
}
