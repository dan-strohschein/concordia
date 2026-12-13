//! M21 21.36 acceptance: a WASM gameplay module lists imported content by `res://` folder
//! (directly and with subfolders) and by class, reads a text asset by the path it was imported
//! from, decodes a data document whose sub-resources are told apart by `"$class"`, and is
//! refused a path outside the project, all through the gameplay world's `queries` imports.

use concordia_api::Engine;
use concordia_app::Project;
use concordia_assets::{
    AssetEntry, AssetRegistryDoc, DATA_DOC_VERSION, DataDoc, DataObject, DataValue,
    REGISTRY_VERSION, write_data_doc, write_registry,
};
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";

fn object(class: &str, key: &str, value: i64) -> DataValue {
    DataValue::Object(DataObject {
        r#type: class.into(),
        fields: [(key.to_owned(), DataValue::Int(value))].into(),
    })
}

fn text_entry(rel: &str) -> AssetEntry {
    AssetEntry {
        source: format!("godot:res://{rel}"),
        path: format!("imported/assets/{rel}"),
        class: "Text".into(),
    }
}

/// Writes an imported project's content: three quests (one in a subfolder), a dialogue file,
/// a skill data document and the registry naming them.
fn write_content(root: &std::path::Path) {
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "imported/assets/story/quests/a_start.qst",
        "=== start\nFind the well.\n",
    );
    write("imported/assets/story/quests/b_well.qst", "=== well\n");
    write("imported/assets/story/quests/side/c_cat.qst", "=== cat\n");
    write("imported/assets/story/dialogue/ending.dlg", "@npc ghost\n");
    write("secret.txt", "outside the import, but inside the project\n");
    let skill = DataDoc {
        version: DATA_DOC_VERSION,
        r#type: "Skill".into(),
        source: Some("godot:res://skills/fireball.tres".into()),
        fields: [
            ("power".to_owned(), DataValue::Int(7)),
            (
                "effects".to_owned(),
                DataValue::List(vec![
                    object("BurnEffect", "damage", 4),
                    object("HealEffect", "amount", 2),
                ]),
            ),
        ]
        .into(),
    };
    write(
        "imported/data/fireball.data.ron",
        &write_data_doc(&skill).unwrap(),
    );
    let registry = AssetRegistryDoc {
        version: REGISTRY_VERSION,
        entries: vec![
            text_entry("story/quests/a_start.qst"),
            text_entry("story/quests/b_well.qst"),
            text_entry("story/quests/side/c_cat.qst"),
            text_entry("story/dialogue/ending.dlg"),
            AssetEntry {
                source: "godot:res://skills/fireball.tres".into(),
                path: "imported/data/fireball.data.ron".into(),
                class: "Skill".into(),
            },
        ],
    };
    write(
        "imported/asset-registry.ron",
        &write_registry(&registry).unwrap(),
    );
}

fn ok(engine: &mut Engine, session: concordia_core::id::SessionId, m: &str, p: Value) -> Value {
    engine
        .call(session, m, p)
        .unwrap_or_else(|e| panic!("{m}: {e:?}"))
}

#[test]
fn a_wasm_module_lists_reads_and_decodes_imported_content() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let guest =
        concordia_tests::wasm_fixture_path("content_guest").unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::copy(guest, root.join("scripts/content_guest.wasm")).unwrap();
    write_content(root);
    let manifest = "[project]\nname = \"content\"\n\n[assets]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/content_guest.wasm\"\n";
    std::fs::write(root.join("concordia.toml"), manifest).unwrap();
    let project = Project::load(root).unwrap();
    let mut config = project.engine_config().unwrap();
    config.deterministic_ids = Some(36);
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    ok(
        &mut engine,
        s,
        "scene.new",
        json!({"path": "scenes/content.scene.ron", "name": "Content", "actor": ACTOR}),
    );
    let probe = ok(
        &mut engine,
        s,
        "entity.spawn",
        json!({"components": {"content.Probe": {}}, "actor": ACTOR}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    ok(&mut engine, s, "sim.step", json!({"ticks": 2}));
    let value = ok(
        &mut engine,
        s,
        "component.get",
        json!({"entity": probe, "component": "content.Probe", "world": "play"}),
    )["value"]
        .clone();

    assert_eq!(value["done"], true, "{value:#}");
    assert_eq!(value["quests"], json!(["a_start.qst", "b_well.qst"]));
    assert_eq!(
        value["all_quests"],
        json!(["a_start.qst", "b_well.qst", "c_cat.qst"])
    );
    assert_eq!(
        value["texts"],
        json!([
            "res://story/dialogue/ending.dlg",
            "res://story/quests/a_start.qst",
            "res://story/quests/b_well.qst",
            "res://story/quests/side/c_cat.qst",
        ]),
        "by class, sorted by source"
    );
    assert_eq!(value["first"], "=== start\nFind the well.\n");
    assert_eq!(value["power"], 7);
    assert_eq!(value["effects"], json!(["BurnEffect", "HealEffect"]));
    let outside = value["outside"].as_str().unwrap();
    assert!(outside.contains("inside the project"), "{outside}");
}
