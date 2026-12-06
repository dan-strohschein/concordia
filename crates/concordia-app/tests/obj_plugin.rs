//! The OBJ importer as the first-party `concordia.obj` plugin (M6 6.7a): with the plugin enabled
//! the plugin's importer imports `.obj` files byte for byte as the built-in one does, disabling it
//! falls back to the built-in, and a project without `[plugins]` imports them exactly as before.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_api::{Engine, SessionId};
use concordia_app::Project;
use concordia_assets::{AssetDb, AssetKind, AssetRef, Sidecar};
use concordia_core::id::SystemIdGen;
use concordia_import_obj::ObjImporter;
use serde_json::{Value, json};

/// The OBJ suite's key cases: groups and `.mtl` materials with a texture, a missing `.mtl`
/// (a warning) and a model without `vt` (generated UVs).
const MODELS: [&str; 3] = ["groups.obj", "missing_mtl.obj", "rock.obj"];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../concordia-import-obj/tests/fixtures")
}

/// Copies the OBJ fixtures into `root`.
fn copy_fixtures(root: &Path) {
    for name in ["groups.obj", "groups.mtl", "checker.png", "missing_mtl.obj"] {
        std::fs::copy(fixtures().join(name), root.join(name)).unwrap();
    }
    let rock =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../concordia-unwrap/tests/corpus/rock.obj");
    std::fs::copy(rock, root.join("rock.obj")).unwrap();
}

/// Copies `from`'s import sidecars to `to`, so both import under the same asset ids.
fn copy_sidecars(from: &Path, to: &Path) {
    for model in MODELS {
        let sidecar = Sidecar::path_for(&from.join(model));
        std::fs::copy(&sidecar, Sidecar::path_for(&to.join(model))).unwrap();
    }
}

/// What importing every model produced: each artifact's kind and bytes, the notes and the
/// sidecar text, by model and sub-path.
#[derive(Debug, PartialEq)]
struct Imported {
    artifacts: BTreeMap<(String, String), (AssetKind, Vec<u8>)>,
    notes: BTreeMap<String, Vec<String>>,
    sidecars: BTreeMap<String, String>,
}

fn import_all(db: &mut AssetDb, root: &Path) -> Imported {
    let mut imported = Imported {
        artifacts: BTreeMap::new(),
        notes: BTreeMap::new(),
        sidecars: BTreeMap::new(),
    };
    for model in MODELS {
        let report = db.import(Path::new(model)).unwrap();
        for sub in report.sub_assets.keys() {
            let reference: AssetRef = format!("asset:{}#{sub}", report.id).parse().unwrap();
            let artifact = db.load_artifact(&reference).unwrap();
            imported
                .artifacts
                .insert((model.to_owned(), sub.clone()), artifact);
        }
        imported.notes.insert(model.to_owned(), report.notes);
        let sidecar = std::fs::read_to_string(Sidecar::path_for(&root.join(model))).unwrap();
        imported.sidecars.insert(model.to_owned(), sidecar);
    }
    imported
}

/// An engine for the project at `root`.
fn engine(root: &Path) -> Engine {
    let project = Project::load(root).unwrap();
    Engine::new(project.engine_config().unwrap()).unwrap()
}

fn db(engine: &mut Engine) -> &mut AssetDb {
    engine.state_mut::<AssetDb>().expect("[assets] is on")
}

/// The pre-M6 path: an asset database with only the OBJ importer.
fn reference_import(sidecars_from: &Path) -> Imported {
    let dir = tempfile::tempdir().unwrap();
    copy_fixtures(dir.path());
    copy_sidecars(sidecars_from, dir.path());
    let mut db = AssetDb::new(dir.path(), Box::new(SystemIdGen)).unwrap();
    db.register(Arc::new(ObjImporter));
    import_all(&mut db, dir.path())
}

#[test]
fn project_without_plugins_imports_obj_as_before() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    copy_fixtures(dir.path());
    let mut engine = engine(dir.path());
    assert!(
        !engine
            .methods()
            .all_names()
            .iter()
            .any(|m| m.starts_with("plugin.")),
        "no plugins module without [plugins]"
    );
    let imported = import_all(db(&mut engine), dir.path());
    assert!(
        imported
            .artifacts
            .contains_key(&("groups.obj".into(), "material/Red".into()))
    );
    assert!(
        imported.notes["rock.obj"].iter().any(|n| n.contains("uv")),
        "{:?}",
        imported.notes
    );
    for sidecar in imported.sidecars.values() {
        assert!(sidecar.contains("importer: \"obj\""), "{sidecar}");
    }
    assert_eq!(
        imported,
        reference_import(dir.path()),
        "byte for byte as before"
    );
}

const OBJ_PLUGIN: &str = "concordia.obj";

/// A `[assets]` project with the first-party plugins enabled, as `concordia new` makes it.
fn project_with_plugins() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    concordia_app::enable_first_party(dir.path(), "2026-12-06T00:00:00Z").unwrap();
    copy_fixtures(dir.path());
    dir
}

/// An engine with a session open as an agent.
fn session(root: &Path) -> (Engine, SessionId) {
    let mut engine = engine(root);
    let session = engine.open_session();
    call(
        &mut engine,
        session,
        "session.open",
        json!({"client": "test", "actor": "agent:test"}),
    );
    (engine, session)
}

fn call(engine: &mut Engine, session: SessionId, method: &str, params: Value) -> Value {
    engine
        .call(session, method, params.clone())
        .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
}

/// How many importers named `obj` the database holds (the plugin's comes first).
fn obj_importers(engine: &mut Engine) -> usize {
    db(engine)
        .importers()
        .iter()
        .filter(|i| i.name() == "obj")
        .count()
}

/// `concordia.obj`'s `plugin.list` row.
fn obj_row(engine: &mut Engine, session: SessionId) -> Value {
    let list = call(engine, session, "plugin.list", json!({}));
    let rows = list["plugins"].as_array().unwrap();
    rows.iter()
        .find(|r| r["id"] == OBJ_PLUGIN)
        .cloned()
        .unwrap_or_else(|| panic!("{list}"))
}

#[test]
fn obj_import_suite_passes_unchanged_with_the_obj_plugin_enabled() {
    let dir = project_with_plugins();
    let (mut engine, session) = session(dir.path());
    let row = obj_row(&mut engine, session);
    assert_eq!(row["loaded"], true, "{row}");
    assert_eq!(row["approval"], "approved", "{row}");
    let check = call(&mut engine, session, "plugin.check", json!({}));
    assert!(
        !check.to_string().contains(OBJ_PLUGIN),
        "no problems: {check}"
    );
    assert_eq!(
        obj_importers(&mut engine),
        2,
        "the plugin's beside the built-in"
    );
    let imported = import_all(db(&mut engine), dir.path());
    for sidecar in imported.sidecars.values() {
        assert!(sidecar.contains("importer: \"obj\""), "{sidecar}");
    }
    assert_eq!(imported, reference_import(dir.path()), "byte for byte");
}

#[test]
fn disabling_obj_plugin_falls_back_to_or_removes_the_importer() {
    let dir = project_with_plugins();
    let (mut engine, session) = session(dir.path());
    call(
        &mut engine,
        session,
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    call(
        &mut engine,
        session,
        "plugin.disable",
        json!({"id": OBJ_PLUGIN}),
    );
    assert_eq!(obj_row(&mut engine, session)["loaded"], false);
    assert_eq!(obj_importers(&mut engine), 1, "the built-in only");
    let imported = import_all(db(&mut engine), dir.path());
    assert_eq!(
        imported,
        reference_import(dir.path()),
        "the built-in imports"
    );

    call(
        &mut engine,
        session,
        "plugin.enable",
        json!({"id": OBJ_PLUGIN}),
    );
    assert_eq!(obj_importers(&mut engine), 2, "the plugin's is back");
    assert_eq!(import_all(db(&mut engine), dir.path()), imported);
}
