//! `import.scan`, `import.run` and `import.report` through the Engine API (M5 5.1): one
//! attributed transaction that `txn.undo` removes whole, with the report and provenance beside
//! the import.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use common::*;
use concordia_api::{Engine, EngineConfig};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_interchange::*;
use serde_json::{Value, json};

const ACTOR: &str = "agent:porter#1";
const DEST: &str = "imported/level1";

struct Rig {
    project: tempfile::TempDir,
    source: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

/// A source folder holding an interchange document, a texture and a model.
fn write_source(dir: &Path) {
    std::fs::create_dir_all(dir.join("textures")).unwrap();
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::write(dir.join("textures/crate.png"), png([200, 100, 50, 255])).unwrap();
    let glb = concordia_gen::glb::write_glb(&concordia_assets::shapes::sphere(1.0, 8, 4)).unwrap();
    std::fs::write(dir.join("models/ball.glb"), glb).unwrap();
    let mut d = doc();
    d.source = IxSource::Godot {
        engine_version: "4.7.2".into(),
    };
    d.assets = vec![
        IxAsset {
            id: id("res://textures/crate.png"),
            path: "textures/crate.png".into(),
            kind: IxAssetKind::Image,
            generate_lods: None,
            generate_uv1: None,
            sample_rate: None,
        },
        IxAsset {
            id: id("res://models/ball.glb"),
            path: "models/ball.glb".into(),
            kind: IxAssetKind::Model,
            generate_lods: None,
            generate_uv1: None,
            sample_rate: None,
        },
    ];
    d.textures.push(IxTexture {
        id: id("tex:crate"),
        asset: id("res://textures/crate.png"),
    });
    let mut model = pbr();
    model.base_color_texture = Some(texture_ref("tex:crate"));
    d.materials.push(material("mat:crate", Some(model)));
    let ball = with(
        node("ball", Some("root")),
        IxComponent::MeshRenderer {
            mesh: IxMeshRef {
                asset: id("res://models/ball.glb"),
                sub_path: "mesh/0".into(),
            },
            materials: vec![id("mat:crate")],
            cast_shadows: true,
        },
    );
    d.scenes.push(scene(
        "godot:level",
        vec![
            node("root", None),
            ball,
            with(node("lamp", Some("root")), point_light(800.0)),
            with(node("fx", Some("root")), unknown("GPUParticles3D")),
        ],
    ));
    std::fs::write(dir.join("interchange.json"), to_json(&d).unwrap()).unwrap();
}

impl Rig {
    fn new() -> Self {
        Self::with_module(ImportModule::new())
    }

    fn with_module(module: ImportModule) -> Self {
        Self::with_modules(module, Vec::new())
    }

    /// The rig with `extra` modules loaded after the import module.
    fn with_modules(
        module: ImportModule,
        extra: Vec<Arc<dyn concordia_api::EngineModule>>,
    ) -> Self {
        Self::with_importer(module, extra, None)
    }

    /// The rig with `extra` modules, and `importer` registered beside the glTF importer.
    fn with_importer(
        module: ImportModule,
        extra: Vec<Arc<dyn concordia_api::EngineModule>>,
        importer: Option<Arc<dyn concordia_assets::Importer>>,
    ) -> Self {
        let project = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        write_source(source.path());
        let mut config = EngineConfig::new(project.path());
        let mut assets = AssetsModule::new(project.path())
            .with_importer(Arc::new(concordia_import_gltf::GltfImporter));
        if let Some(importer) = importer {
            assets = assets.with_importer(importer);
        }
        config.modules = vec![Arc::new(assets), Arc::new(module)];
        config.modules.extend(extra);
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            project,
            source,
            engine,
            session,
        };
        rig.ok(
            "scene.new",
            json!({"path": "scenes/main.scene.ron", "name": "Main", "actor": ACTOR}),
        );
        rig.ok("scene.save", json!({"actor": ACTOR}));
        rig
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn params(&self) -> Value {
        json!({
            "format": "interchange",
            "source": self.source.path().to_string_lossy(),
            "dest": DEST,
        })
    }

    fn run(&mut self) -> Value {
        let mut p = self.params();
        p["actor"] = ACTOR.into();
        self.ok("import.run", p)
    }

    /// Every project file outside `.concordia`, with its bytes.
    fn tree(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        walk(self.project.path(), self.project.path(), &mut out);
        out
    }
}

fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let rel = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if rel.starts_with(".concordia") {
            continue;
        }
        match path.is_dir() {
            true => walk(root, &path, out),
            false => {
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
}

fn commits(rig: &mut Rig) -> Vec<Value> {
    rig.ok("txn.history", json!({}))["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "commit")
        .cloned()
        .collect()
}

#[test]
fn import_scan_does_not_mutate_project() {
    let mut rig = Rig::new();
    let before = rig.tree();
    let params = rig.params();
    let scan = rig.ok("import.scan", params);
    assert_eq!(rig.tree(), before, "the project tree is unchanged");
    assert!(commits(&mut rig).is_empty(), "nothing was committed");
    assert_eq!(scan["summary"]["scenes"], 1);
    assert_eq!(scan["summary"]["materials"], 1);
    assert_eq!(scan["summary"]["assets"], 2);
    let files: Vec<&str> = scan["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    assert!(
        files.contains(&"imported/level1/scenes/godot-level.scene.ron"),
        "{files:?}"
    );
    assert!(
        scan["report"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["feature"] == "Unknown:GPUParticles3D"),
        "{scan}"
    );
}

#[test]
fn apply_is_single_transaction_with_actor() {
    let mut rig = Rig::new();
    let before = rig.tree();
    let run = rig.run();
    assert!(run["files_written"].as_u64().unwrap() > 0, "{run}");
    let after = rig.tree();
    assert!(after.len() > before.len());
    let commits = commits(&mut rig);
    assert_eq!(commits.len(), 1, "one transaction: {commits:?}");
    assert_eq!(commits[0]["actor"], ACTOR);
    assert_eq!(commits[0]["label"], "import.run");
    // The imported scene reads back, and its mesh resolves through the copied asset.
    let scene =
        String::from_utf8(after["imported/level1/scenes/godot-level.scene.ron"].clone()).unwrap();
    let ball_sidecar =
        String::from_utf8(after["imported/level1/assets/models/ball.glb.import.ron"].clone())
            .unwrap();
    assert!(
        ball_sidecar.contains("mesh/"),
        "sub-assets are in the sidecar: {ball_sidecar}"
    );
    assert!(scene.contains("MeshRenderer"), "{scene}");
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(
        rig.tree(),
        before,
        "undo removes every file the import created"
    );
    rig.ok("txn.redo", json!({"actor": ACTOR}));
    assert_eq!(rig.tree(), after, "redo writes them back byte for byte");
    // Imports need an actor.
    let err = rig.call("import.run", rig.params()).unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::ActorRequired,
        "{err:?}"
    );
}

#[test]
fn import_run_writes_report_and_provenance_sidecars() {
    let mut rig = Rig::new();
    let run = rig.run();
    assert_eq!(run["report"], "imported/level1/import-report.ron");
    assert_eq!(run["provenance"], "imported/level1/import-provenance.ron");
    let tree = rig.tree();
    for path in [
        "imported/level1/import-report.ron",
        "imported/level1/import-provenance.ron",
        "imported/level1/materials/mat-crate.material.ron",
        "imported/level1/materials/mat-crate.material.ron.import.ron",
        "imported/level1/assets/textures/crate.png",
        "imported/level1/assets/textures/crate.png.import.ron",
        "imported/level1/assets/models/ball.glb",
    ] {
        assert!(
            tree.contains_key(path),
            "{path} written; tree: {:?}",
            tree.keys()
        );
    }
    assert_eq!(
        tree["imported/level1/assets/models/ball.glb"],
        std::fs::read(rig.source.path().join("models/ball.glb")).unwrap(),
        "copied byte for byte"
    );
    let report = rig.ok("import.report", json!({"dest": DEST}))["report"].clone();
    let on_disk: ImportReport = concordia_scene::read_document(
        std::str::from_utf8(&tree["imported/level1/import-report.ron"]).unwrap(),
    )
    .unwrap();
    assert_eq!(serde_json::to_value(&on_disk).unwrap(), report);
    assert_eq!(on_disk.importer, "interchange");
    let provenance = std::str::from_utf8(&tree["imported/level1/import-provenance.ron"]).unwrap();
    assert!(provenance.contains("GPUParticles3D"), "{provenance}");
    // Re-import is a deterministic overwrite: nothing changes, nothing is committed.
    let again = rig.run();
    assert_eq!(again["files_written"], 0, "{again}");
    assert_eq!(rig.tree(), tree, "byte-identical");
    assert_eq!(commits(&mut rig).len(), 1);
    // The material resolves through the asset database.
    let material = rig.ok(
        "material.get",
        json!({"path": "imported/level1/materials/mat-crate.material.ron"}),
    );
    assert!(material["id"].is_string(), "{material}");
    let err = rig
        .call("import.report", json!({"dest": "imported/none"}))
        .unwrap_err();
    assert_eq!(err.code(), -32602, "{err:?}");
}

#[test]
fn import_methods_name_unknown_formats_and_bad_folders() {
    let mut rig = Rig::new();
    let mut p = rig.params();
    p["format"] = "blender".into();
    let err = rig.call("import.scan", p).unwrap_err();
    assert!(
        err.message.contains("interchange"),
        "lists the formats: {err:?}"
    );
    let mut p = rig.params();
    p["dest"] = "../outside".into();
    assert_eq!(rig.call("import.scan", p).unwrap_err().code(), -32602);
}

#[test]
fn import_run_writes_planned_texture_settings_and_cleans_its_staging() {
    let mut rig = Rig::new();
    // Use the crate image as a normal map too: a second copy with its own decode settings.
    let path = rig.source.path().join("interchange.json");
    let mut d = from_json(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .document;
    let mut model = pbr();
    model.normal_texture = Some(texture_ref("tex:crate"));
    d.materials.push(material("mat:bumpy", Some(model)));
    std::fs::write(&path, to_json(&d).unwrap()).unwrap();
    rig.run();
    assert!(
        !rig.project
            .path()
            .join(".concordia/import-staging")
            .exists(),
        "staging copies are removed"
    );
    let tree = rig.tree();
    let normal = tree
        .keys()
        .find(|k| {
            k.starts_with("imported/level1/assets/textures/crate.")
                && k.ends_with(".png.import.ron")
                && *k != "imported/level1/assets/textures/crate.png.import.ron"
        })
        .unwrap_or_else(|| panic!("a normal-map copy: {:?}", tree.keys()));
    let sidecar: concordia_assets::Sidecar =
        concordia_scene::read_document(std::str::from_utf8(&tree[normal]).unwrap()).unwrap();
    assert_eq!(
        sidecar.settings["normal_map"], true,
        "{:?}",
        sidecar.settings
    );
    assert_eq!(sidecar.settings["color_space"], "Linear");
}

#[test]
fn import_run_writes_generate_uv1_over_the_model_defaults() {
    let mut rig = Rig::new();
    let path = rig.source.path().join("interchange.json");
    let mut d = from_json(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .document;
    let ball = d
        .assets
        .iter_mut()
        .find(|a| a.path == "models/ball.glb")
        .unwrap();
    ball.generate_uv1 = Some(true);
    std::fs::write(&path, to_json(&d).unwrap()).unwrap();
    rig.run();
    let tree = rig.tree();
    let text = &tree["imported/level1/assets/models/ball.glb.import.ron"];
    let sidecar: concordia_assets::Sidecar =
        concordia_scene::read_document(std::str::from_utf8(text).unwrap()).unwrap();
    assert_eq!(
        sidecar.settings["uv1"], "generate",
        "{:?}",
        sidecar.settings
    );
    assert_eq!(
        sidecar.settings["meshlets"], "auto",
        "the importer's other defaults stay: {:?}",
        sidecar.settings
    );
}

/// Adds a script (a translation unit) to the rig's source document.
fn add_script(rig: &Rig) {
    let path = rig.source.path().join("interchange.json");
    let mut d = from_json(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .document;
    d.scripts.push(IxScriptRef {
        unit_id: "scripts/door.gd".into(),
        language: IxScriptLanguage::GdScript,
        source_path: "scripts/door.gd".into(),
        field_values: Default::default(),
        singleton: None,
    });
    std::fs::write(&path, to_json(&d).unwrap()).unwrap();
}

const UNIT: &str = "port/units/scripts/door.gd.unit.ron";

/// Each script gets a translation unit stub in the import's transaction; a re-import never
/// overwrites a unit, so an agent's progress on it survives.
#[test]
fn script_units_are_written_once_and_kept_on_reimport() {
    let mut rig = Rig::new();
    add_script(&rig);
    let p = rig.params();
    let scan = rig.ok("import.scan", p);
    assert!(
        scan["files"].as_array().unwrap().iter().any(|f| f == UNIT),
        "{scan}"
    );
    rig.run();
    let tree = rig.tree();
    let stub: UnitStub =
        concordia_scene::read_document(std::str::from_utf8(&tree[UNIT]).unwrap()).unwrap();
    assert_eq!(
        stub,
        UnitStub {
            id: "scripts/door.gd".into(),
            language: IxScriptLanguage::GdScript,
            source: "scripts/door.gd".into(),
            status: UnitStatus::Untranslated,
            singleton: None,
        }
    );
    // An agent moves the unit on; the next import leaves it alone and commits nothing.
    let advanced = std::str::from_utf8(&tree[UNIT])
        .unwrap()
        .replace("Untranslated", "Scaffolded");
    std::fs::write(rig.project.path().join(UNIT), &advanced).unwrap();
    let again = rig.run();
    assert_eq!(again["files_written"], 0, "{again}");
    assert_eq!(
        std::fs::read_to_string(rig.project.path().join(UNIT)).unwrap(),
        advanced
    );
    assert_eq!(commits(&mut rig).len(), 1);
}

/// `concordia-translate` (M5 5.7) writes its own unit format through `UnitWriter`.
#[derive(Debug)]
struct CustomUnits;

impl UnitWriter for CustomUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        Ok(UnitFile {
            path: format!("port/custom/{}.txt", script.unit_id),
            text: format!("unit {}\n", script.unit_id),
        })
    }
}

#[test]
fn a_registered_unit_writer_replaces_the_stub() {
    let mut rig = Rig::with_module(ImportModule::new().with_units(Arc::new(CustomUnits)));
    add_script(&rig);
    rig.run();
    let tree = rig.tree();
    assert_eq!(
        tree["port/custom/scripts/door.gd.txt"],
        b"unit scripts/door.gd\n"
    );
    assert!(!tree.contains_key(UNIT));
}

/// A writer whose unit text records an exclusion as `excluded: <reason>` (M21 21.63).
#[derive(Debug)]
struct ProgressUnits;

impl UnitWriter for ProgressUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        CustomUnits.unit(script)
    }

    fn progress(&self, text: &str) -> Option<UnitProgress> {
        let reason = text.strip_prefix("excluded: ")?;
        Some(UnitProgress {
            status: UnitStatus::Excluded,
            reason: Some(reason.trim().to_owned()),
        })
    }
}

/// The door script's report severities from an `import.scan`.
fn script_severities(rig: &mut Rig) -> Vec<serde_json::Value> {
    let scan = rig.ok("import.scan", rig.params());
    scan["report"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["category"] == "Script")
        .map(|e| e["severity"].clone())
        .collect()
}

/// The import reads each unit's progress from the project's unit files: a missing or unreadable
/// one leaves the script translation work; an excluded one drops it.
#[test]
fn the_import_reads_unit_progress_and_falls_back_without_it() {
    let mut rig = Rig::with_module(ImportModule::new().with_units(Arc::new(ProgressUnits)));
    add_script(&rig);
    let missing = script_severities(&mut rig);
    assert!(
        !missing.is_empty() && missing.iter().all(|s| s == "NeedsAgent"),
        "{missing:?}"
    );
    let unit = rig.project.path().join("port/custom/scripts/door.gd.txt");
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    std::fs::write(&unit, "garbled").unwrap();
    let unreadable = script_severities(&mut rig);
    assert!(
        unreadable.iter().all(|s| s == "NeedsAgent"),
        "{unreadable:?}"
    );
    std::fs::write(&unit, "excluded: replaced by an engine feature").unwrap();
    let excluded = script_severities(&mut rig);
    assert!(
        !excluded.is_empty() && excluded.iter().all(|s| s == "Dropped"),
        "{excluded:?}"
    );
}

/// A writer whose slice adds a script the document doesn't attach (M21 21.24).
#[derive(Debug)]
struct SlicingUnits;

impl UnitWriter for SlicingUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        CustomUnits.unit(script)
    }

    fn slice(
        &self,
        _source: &std::path::Path,
        mut scripts: Vec<IxScriptRef>,
        _report: &mut concordia_interchange::ImportReport,
    ) -> Result<Vec<IxScriptRef>, IxError> {
        scripts.push(IxScriptRef {
            unit_id: "scripts/lib.gd".into(),
            language: IxScriptLanguage::GdScript,
            source_path: "scripts/lib.gd".into(),
            field_values: Default::default(),
            singleton: None,
        });
        Ok(scripts)
    }
}

/// The writer's slice decides which scripts get units: a script only reached from an attached
/// one gets its unit and its report entry too.
#[test]
fn the_unit_writers_slice_adds_units_for_reached_scripts() {
    let mut rig = Rig::with_module(ImportModule::new().with_units(Arc::new(SlicingUnits)));
    add_script(&rig);
    rig.run();
    let tree = rig.tree();
    assert_eq!(
        tree["port/custom/scripts/door.gd.txt"],
        b"unit scripts/door.gd\n"
    );
    assert_eq!(
        tree["port/custom/scripts/lib.gd.txt"],
        b"unit scripts/lib.gd\n"
    );
    let report = tree
        .iter()
        .find(|(k, _)| k.ends_with("import-report.ron"))
        .map(|(_, v)| String::from_utf8_lossy(v).into_owned())
        .unwrap();
    assert!(report.contains("scripts/lib.gd"), "{report}");
}

/// A unit path outside the project is refused before anything is written.
#[test]
fn unit_ids_that_leave_the_project_are_refused() {
    let err = StubUnits
        .unit(&IxScriptRef {
            unit_id: "../evil".into(),
            language: IxScriptLanguage::GdScript,
            source_path: "evil.gd".into(),
            field_values: Default::default(),
            singleton: None,
        })
        .unwrap_err();
    assert!(err.to_string().contains("../evil"), "{err}");
}

/// A unit writer that refuses every script.
#[derive(Debug)]
struct RefusingUnits;

impl UnitWriter for RefusingUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        Err(IxError::Invalid {
            at: format!("unit {}", script.unit_id),
            problem: "no translator for this script".into(),
        })
    }
}

/// The registered writer decides what `import.scan` lists, and its failure stops the import
/// before anything is written.
#[test]
fn a_registered_unit_writer_is_used_by_scan_and_its_errors_stop_the_run() {
    let mut rig = Rig::with_module(ImportModule::new().with_units(Arc::new(CustomUnits)));
    add_script(&rig);
    let p = rig.params();
    let scan = rig.ok("import.scan", p);
    let files: Vec<&str> = scan["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(files.contains(&"port/custom/scripts/door.gd.txt"), "{scan}");
    assert!(!files.contains(&UNIT), "{scan}");

    let mut rig = Rig::with_module(ImportModule::new().with_units(Arc::new(RefusingUnits)));
    add_script(&rig);
    let before = rig.tree();
    let mut p = rig.params();
    p["actor"] = ACTOR.into();
    let err = rig.call("import.run", p).unwrap_err();
    assert!(err.to_string().contains("no translator"), "{err}");
    assert_eq!(rig.tree(), before, "nothing is written");
}

/// `import.scan` returns what the source holds, counted by type with how each maps (the
/// format's inventory, since 1.2), sorted.
#[test]
fn import_scan_returns_the_source_inventory() {
    let mut rig = Rig::new();
    let path = rig.source.path().join("interchange.json");
    let mut d = from_json(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .document;
    let item = |category, source_type: &str, count, status| IxInventoryItem {
        category,
        source_type: source_type.into(),
        count,
        status,
    };
    d.inventory = vec![
        item(
            IxInventoryCategory::Node,
            "OmniLight3D",
            1,
            IxMapStatus::Mapped,
        ),
        item(IxInventoryCategory::Asset, "Model", 1, IxMapStatus::Mapped),
        item(
            IxInventoryCategory::Node,
            "GPUParticles3D",
            1,
            IxMapStatus::Unmapped,
        ),
    ];
    std::fs::write(&path, to_json(&d).unwrap()).unwrap();
    let p = rig.params();
    let scan = rig.ok("import.scan", p);
    let counts: Vec<IxInventoryItem> = serde_json::from_value(scan["counts"].clone()).unwrap();
    assert_eq!(
        counts,
        [
            item(
                IxInventoryCategory::Node,
                "GPUParticles3D",
                1,
                IxMapStatus::Unmapped
            ),
            item(
                IxInventoryCategory::Node,
                "OmniLight3D",
                1,
                IxMapStatus::Mapped
            ),
            item(IxInventoryCategory::Asset, "Model", 1, IxMapStatus::Mapped),
        ]
    );
}

/// What the translated door script became, registered by a game module.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    concordia_reflect::Reflect,
)]
#[reflect(name = "doorgame.Door", default)]
struct DoorComponent {
    speed: f64,
}

/// A component the door's translation needs beside its own, registered by the same module.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    concordia_reflect::Reflect,
)]
#[reflect(name = "doorgame.Lamp", default)]
struct LampComponent {
    lumens: f64,
}

#[derive(Debug)]
struct DoorGame;

impl concordia_api::EngineModule for DoorGame {
    fn name(&self) -> &'static str {
        "doorgame"
    }

    fn register_types(
        &self,
        registry: &mut concordia_reflect::TypeRegistry,
    ) -> Result<(), concordia_reflect::RegistryError> {
        concordia_terra::register_component::<DoorComponent>(registry)?;
        concordia_terra::register_component::<LampComponent>(registry)
    }
}

/// Units that record the door as translated and bound to `doorgame.Door`.
#[derive(Debug)]
struct BoundUnits;

impl UnitWriter for BoundUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        StubUnits.unit(script)
    }

    fn binding(&self, text: &str) -> Result<Option<ScriptBinding>, IxError> {
        Ok(text.contains("Translated").then(|| ScriptBinding {
            component: "doorgame.Door".into(),
            nodes: Default::default(),
            with: [("doorgame.Lamp".to_owned(), json!({"lumens": 40.0}))].into(),
        }))
    }
}

/// `import.run` reads each existing unit's binding (M5 5.8): once the unit says the door is
/// translated and bound, re-importing attaches its component with the node's exported values.
#[test]
fn import_run_attaches_scripts_through_their_units() {
    let mut rig = Rig::with_modules(
        ImportModule::new().with_units(Arc::new(BoundUnits)),
        vec![Arc::new(DoorGame)],
    );
    let path = rig.source.path().join("interchange.json");
    let mut d = from_json(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .document;
    let door = IxScriptRef {
        unit_id: "scripts/door.gd".into(),
        language: IxScriptLanguage::GdScript,
        source_path: "scripts/door.gd".into(),
        field_values: [("speed".to_owned(), json!(2.5))].into(),
        singleton: None,
    };
    d.scenes[0].nodes.push(with(
        node("door", Some("root")),
        IxComponent::Script(door.clone()),
    ));
    d.scripts.push(IxScriptRef {
        field_values: Default::default(),
        ..door
    });
    std::fs::write(&path, to_json(&d).unwrap()).unwrap();
    let scene = "imported/level1/scenes/godot-level.scene.ron";
    rig.run();
    let first = String::from_utf8(rig.tree()[scene].clone()).unwrap();
    assert!(!first.contains("doorgame.Door"), "not bound yet");
    let unit = rig.project.path().join(UNIT);
    let text = std::fs::read_to_string(&unit).unwrap();
    std::fs::write(&unit, text.replace("Untranslated", "Translated")).unwrap();
    rig.run();
    let bound = String::from_utf8(rig.tree()[scene].clone()).unwrap();
    assert!(
        bound.contains("\"doorgame.Door\": (\n                    speed: 2.5"),
        "{bound}"
    );
    assert!(
        bound.contains("\"doorgame.Lamp\": (\n                    lumens: 40.0"),
        "the binding's `with` components attach through the registry: {bound}"
    );
}

/// `import.run` writes `license-report.ron` and `.md` beside the import report (M5 5.13), in the
/// same transaction, and returns their counts; it never waits on them.
#[test]
fn import_run_writes_the_license_report_beside_the_import_report() {
    let mut rig = Rig::new();
    std::fs::create_dir_all(rig.project.path().join("import")).unwrap();
    std::fs::write(
        rig.project.path().join("import/licenses.toml"),
        "[[declare]]\npath = \"textures/\"\nlicense = \"CC0-1.0\"\n",
    )
    .unwrap();
    let before = rig.tree();
    let run = rig.run();
    assert_eq!(run["license_report"], "imported/level1/license-report.ron");
    assert_eq!(run["licenses"]["entries"], 2, "{run}");
    let tree = rig.tree();
    let ron = std::str::from_utf8(&tree["imported/level1/license-report.ron"]).unwrap();
    let report: concordia_interchange::LicenseReport = concordia_scene::read_document(ron).unwrap();
    let origins: Vec<(&str, &str)> = report
        .entries
        .iter()
        .map(|e| (e.asset.as_str(), e.origin.family()))
        .collect();
    assert_eq!(
        origins,
        [
            ("res://models/ball.glb", "unknown"),
            ("textures/", "user_declared"),
        ],
        "the declared folder covers its texture"
    );
    let md = std::str::from_utf8(&tree["imported/level1/license-report.md"]).unwrap();
    assert!(md.contains("not legal advice"), "{md}");
    let licenses = rig.ok(
        "import.licenses",
        json!({"format": "interchange", "source": rig.source.path().to_string_lossy()}),
    );
    assert_eq!(
        serde_json::to_value(&report).unwrap(),
        licenses["report"],
        "import.licenses returns what import.run wrote"
    );
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(rig.tree(), before, "undo removes the licence report too");
}

/// `import.run` passes the cache opt-in to the format (M5 5.13): no cache without it.
#[test]
fn import_run_offers_the_cache_only_when_opted_in() {
    let recorder = Arc::new(Recorder::default());
    let mut rig = Rig::with_module(ImportModule::new().with_format(recorder.clone()));
    std::fs::create_dir_all(rig.project.path().join("cache")).unwrap();
    let source = rig.source.path().to_string_lossy().into_owned();
    let mut run = |extra: Value| {
        let mut p = json!({"format": "recorder", "source": source, "dest": DEST, "actor": ACTOR});
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        rig.ok("import.run", p)
    };
    run(json!({}));
    run(json!({"scan_fab_cache": true, "fab_cache": "cache"}));
    assert_eq!(
        *recorder.offered.lock().unwrap(),
        [None, Some(rig.project.path().join("cache"))]
    );
}

/// The import report the run wrote, parsed.
fn written_report(rig: &Rig) -> ImportReport {
    let text =
        std::fs::read_to_string(rig.project.path().join(DEST).join("import-report.ron")).unwrap();
    concordia_scene::read_document(&text).unwrap()
}

/// M21 21.3: one asset that fails to stage is left out with a `Blocked` entry; the rest is
/// written in the one transaction, the report is written, and undo still removes it all.
#[test]
fn a_corrupt_asset_is_blocked_and_the_rest_imports() {
    let mut rig = Rig::new();
    std::fs::write(
        rig.source.path().join("models/ball.glb"),
        b"glTF not really",
    )
    .unwrap();
    let before = rig.tree();
    let run = rig.run();
    assert_eq!(run["entries"]["blocked"], 1, "{run}");
    assert_eq!(run["summary"]["assets"], 1, "{run}");
    let after = rig.tree();
    let assets = format!("{DEST}/assets");
    assert!(!after.contains_key(&format!("{assets}/models/ball.glb")));
    assert!(!after.contains_key(&format!("{assets}/models/ball.glb.import.ron")));
    for file in [
        format!("{assets}/textures/crate.png"),
        format!("{assets}/textures/crate.png.import.ron"),
        format!("{DEST}/scenes/godot-level.scene.ron"),
    ] {
        assert!(after.contains_key(&file), "{file}");
    }
    let report = written_report(&rig);
    let [entry] = report
        .entries
        .iter()
        .filter(|e| e.severity == Severity::Blocked)
        .collect::<Vec<_>>()[..]
    else {
        panic!("{:?}", report.entries)
    };
    assert_eq!(entry.category, ReportCategory::Asset);
    assert_eq!(entry.source_ref.file, "models/ball.glb");
    assert!(entry.message.contains("ball.glb"), "{}", entry.message);
    assert_eq!(report.summary.blocked, 1);
    assert_eq!(commits(&mut rig).len(), 1, "still one transaction");
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(rig.tree(), before, "undo removes everything it wrote");
    assert!(
        !rig.project
            .path()
            .join(".concordia/import-staging")
            .exists(),
        "staging is cleaned up"
    );
}

/// A source file that vanished after planning is reported like an asset that failed.
#[test]
fn an_unreadable_source_file_is_blocked() {
    let mut rig = Rig::new();
    std::fs::remove_file(rig.source.path().join("textures/crate.png")).unwrap();
    let run = rig.run();
    assert!(run["entries"]["blocked"].as_u64().unwrap() >= 1, "{run}");
    let report = written_report(&rig);
    assert!(
        report
            .entries
            .iter()
            .any(|e| e.severity == Severity::Blocked && e.source_ref.file == "textures/crate.png"),
        "{:?}",
        report.entries
    );
    assert!(
        rig.project
            .path()
            .join(DEST)
            .join("assets/models/ball.glb.import.ron")
            .is_file(),
        "the model still imports"
    );
}

/// `*.flaky`: imports from the staging copy, fails from anywhere else (a companion named only
/// while staged keeps the committed import from being a cache hit).
struct Flaky;

impl concordia_assets::Importer for Flaky {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "test-flaky"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["flaky"]
    }
    fn default_settings(&self) -> serde_json::Value {
        json!({})
    }
    fn companions(&self, path: &Path, _bytes: &[u8]) -> Vec<String> {
        match path.starts_with(".concordia") {
            true => vec!["staged-only".into()],
            false => Vec::new(),
        }
    }
    fn import(
        &self,
        input: concordia_assets::ImportInput<'_>,
    ) -> Result<concordia_assets::ImportOutput, concordia_assets::AssetError> {
        match input.path.starts_with(".concordia") {
            true => Ok(concordia_assets::ImportOutput::default()),
            false => Err(concordia_assets::AssetError::Import {
                path: input.path.to_path_buf(),
                reason: "flaky outside staging".into(),
            }),
        }
    }
}

/// An asset whose committed copy fails to import becomes a `Blocked` entry in the written
/// report (a second, report-only edit), not a bare error.
#[test]
fn a_failure_after_commit_is_reported() {
    let mut rig = Rig::with_importer(ImportModule::new(), Vec::new(), Some(Arc::new(Flaky)));
    std::fs::write(rig.source.path().join("odd.flaky"), b"x").unwrap();
    let json_path = rig.source.path().join("interchange.json");
    let mut d = from_json(&std::fs::read_to_string(&json_path).unwrap())
        .unwrap()
        .document;
    d.assets.push(IxAsset {
        id: id("res://odd.flaky"),
        path: "odd.flaky".into(),
        kind: IxAssetKind::Other,
        generate_lods: None,
        generate_uv1: None,
        sample_rate: None,
    });
    std::fs::write(&json_path, to_json(&d).unwrap()).unwrap();
    let run = rig.run();
    assert_eq!(run["entries"]["blocked"], 1, "{run}");
    let report = written_report(&rig);
    let entry = report
        .entries
        .iter()
        .find(|e| e.severity == Severity::Blocked)
        .unwrap();
    assert_eq!(entry.source_ref.file, "odd.flaky");
    assert!(
        entry.message.contains("committed copy"),
        "{}",
        entry.message
    );
    let labels: Vec<Value> = commits(&mut rig)
        .iter()
        .map(|c| c["label"].clone())
        .collect();
    assert_eq!(labels, [json!("import.run"), json!("import.report")]);
}

/// A valid Slang material for the shared-shader test: one tint driving the base colour.
const GLOW: &str = "/* concordia:material\n(\n    parameters: {\"tint\": (default: Color((1.0, 1.0, 1.0, 1.0)))},\n    drives: [\"base.base_color\"],\n)\n*/\n\nvoid material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)\n{\n    o.base_base_color = p.tint;\n}\n";

/// A source whose `count` materials all use one translated shader (one shared `.slang` file).
fn shared_shader_source(dir: &Path, count: usize) {
    use concordia_material_graph::{ParamValue, ShaderGraph, StandIn};
    let mut d = doc();
    for i in 0..count {
        let graph: ShaderGraph = serde_json::from_value(json!({
            "nodes": {"tint": {"op": "param.color"}},
            "drives": {"base.base_color": {"Link": ["tint", "out"]}},
        }))
        .unwrap();
        d.materials.push(IxMaterial {
            slang: Some(IxSlang {
                shader: id("shader:glow"),
                name: "glow".into(),
                code: GLOW.into(),
                graph,
                stand_in: StandIn::Matches { tolerance: 0.02 },
                parameters: [("tint".to_owned(), ParamValue::Color([0.1, 0.2, 0.3, 1.0]))].into(),
                textures: BTreeMap::new(),
                ui: false,
                post_process: false,
                after_tonemapping: false,
                max_world_position_offset: None,
            }),
            ..material(&format!("mat:glow{i}"), Some(pbr()))
        });
    }
    std::fs::write(dir.join("interchange.json"), to_json(&d).unwrap()).unwrap();
}

/// M21 21.64: engines importing into one project at once each stage into their own folder, so
/// many materials sharing one `.slang` file never read another run's half-written copy.
#[test]
fn concurrent_imports_of_materials_sharing_one_shader_all_succeed() {
    let project = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    shared_shader_source(source.path(), 12);
    let runs: Vec<Value> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..4)
            .map(|run| {
                let (project, source) = (project.path(), source.path());
                s.spawn(move || {
                    let mut config = EngineConfig::new(project);
                    config.modules = vec![
                        Arc::new(AssetsModule::new(project)),
                        Arc::new(ImportModule::new()),
                    ];
                    let mut engine = Engine::new(config).unwrap();
                    let session = engine.open_session();
                    let scene = json!({"path": format!("scenes/run{run}.scene.ron"), "name": "Main", "actor": ACTOR});
                    engine.call(session, "scene.new", scene).unwrap();
                    let params = json!({
                        "format": "interchange",
                        "source": source.to_string_lossy(),
                        "dest": format!("imported/run{run}"),
                        "actor": ACTOR,
                    });
                    engine.call(session, "import.run", params).unwrap()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for run in &runs {
        assert_eq!(run["entries"]["blocked"], 0, "{run}");
    }
    for run in 0..4 {
        for i in 0..12 {
            let path = project.path().join(format!(
                "imported/run{run}/materials/mat-glow{i}.material.ron"
            ));
            assert!(path.exists(), "{}", path.display());
        }
    }
    assert!(
        !project.path().join(".concordia/import-staging").exists(),
        "every run's staging is removed"
    );
}
