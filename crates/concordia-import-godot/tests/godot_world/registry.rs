//! M21 21.36: the asset registry an import writes, read back the way gameplay scripts read it.
//! A `res://` path resolves to exactly its own data document even when two files share a stem;
//! nested sub-resources keep their class in the JSON form; `.tres` files reached only through
//! links become data documents; the game's own text files are imported and readable by path,
//! and folders list by class.

use concordia_assets::{
    AssetQuery, DataDoc, DataValue, REGISTRY_FILE, ScriptData, TEXT_CLASS, read_data_doc,
    read_registry,
};
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::{ImportPlan, IxAssetKind, Severity};
use concordia_script_protocol::query::DataService;
use serde::Deserialize;

use crate::engine::*;
use crate::support::*;

const SKILL: &str = "class_name Skill\nextends Resource\n\n@export var power: int\n";

/// A skill whose `delivery` and `effects` are sub-resources of different script classes.
const FIREBALL: &str = r#"[gd_resource type="Resource" script_class="Skill" format=3]

[ext_resource type="Script" path="res://scripts/skill.gd" id="1_skill"]
[ext_resource type="Script" path="res://scripts/projectile.gd" id="2_proj"]
[ext_resource type="Script" path="res://scripts/burn.gd" id="3_burn"]
[ext_resource type="Script" path="res://scripts/heal.gd" id="4_heal"]

[sub_resource type="Resource" id="Resource_delivery"]
script = ExtResource("2_proj")
speed = 12.0

[sub_resource type="Resource" id="Resource_burn"]
script = ExtResource("3_burn")
damage = 4

[sub_resource type="Resource" id="Resource_heal"]
script = ExtResource("4_heal")
amount = 2

[resource]
script = ExtResource("1_skill")
power = 7
delivery = SubResource("Resource_delivery")
effects = [SubResource("Resource_burn"), SubResource("Resource_heal")]
"#;

/// Every file the plan writes, materialized under a fresh project folder.
fn materialize(plan: &ImportPlan) -> tempfile::TempDir {
    let out = tempfile::tempdir().unwrap();
    for f in &plan.files {
        let path = out.path().join(&f.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        match &f.content {
            PlannedContent::Text(t) | PlannedContent::TextIfAbsent(t) => {
                std::fs::write(path, t).unwrap()
            }
            PlannedContent::Copy(from) => {
                std::fs::copy(from, path).unwrap();
            }
            PlannedContent::Bytes(b) => std::fs::write(path, b).unwrap(),
            PlannedContent::TomlKeys(_) => {}
        }
    }
    out
}

fn skill_project() -> Project {
    let p = Project::new();
    p.write("scripts/skill.gd", SKILL);
    p.write(
        "scripts/projectile.gd",
        "class_name Projectile\nextends Resource\n@export var speed: float\n",
    );
    p.write(
        "scripts/burn.gd",
        "class_name BurnEffect\nextends Resource\n@export var damage: int\n",
    );
    p.write(
        "scripts/heal.gd",
        "class_name HealEffect\nextends Resource\n@export var amount: int\n",
    );
    p
}

#[test]
fn a_res_path_resolves_to_its_own_document_when_two_files_share_a_stem() {
    let p = skill_project();
    p.write(
        "skills/fire/bolt.tres",
        &FIREBALL.replace("power = 7", "power = 1"),
    );
    p.write(
        "skills/ice/bolt.tres",
        &FIREBALL.replace("power = 7", "power = 2"),
    );
    let plan = p.lower(&p.read());
    let written = read_registry(text(&plan, &format!("{DEST}/{REGISTRY_FILE}"))).unwrap();
    let bolts: Vec<_> = written
        .entries
        .iter()
        .filter(|e| e.class == "Skill")
        .collect();
    assert_eq!(bolts.len(), 2, "{bolts:?}");
    assert_ne!(bolts[0].path, bolts[1].path, "the stems were renamed apart");

    let out = materialize(&plan);
    let data = ScriptData::new(out.path());
    for (godot, power) in [
        ("res://skills/fire/bolt.tres", 1),
        ("res://skills/ice/bolt.tres", 2),
    ] {
        let doc = data.data(godot).unwrap();
        assert_eq!(doc.fields["power"], DataValue::Int(power), "{godot}");
        assert_eq!(
            doc.source.as_deref(),
            Some(format!("godot:{godot}").as_str())
        );
    }
    assert!(
        data.data("res://skills/bolt.tres").is_err(),
        "no stem match"
    );
}

#[test]
fn nested_sub_resources_keep_their_class_in_json() {
    let p = skill_project();
    p.write("skills/fireball.tres", FIREBALL);
    let plan = p.lower(&p.read());
    let doc: DataDoc =
        read_data_doc(text(&plan, &format!("{DEST}/data/fireball.data.ron"))).unwrap();
    let json = doc.to_json();
    assert_eq!(json["delivery"]["$class"], "Projectile");
    assert_eq!(json["effects"][0]["$class"], "BurnEffect");
    assert_eq!(json["effects"][1]["$class"], "HealEffect");

    #[derive(Deserialize, Debug, PartialEq)]
    #[serde(tag = "$class")]
    enum Effect {
        BurnEffect { damage: i64 },
        HealEffect { amount: i64 },
    }
    #[derive(Deserialize)]
    struct Skill {
        power: i64,
        effects: Vec<Effect>,
    }
    let skill: Skill = doc.decode().unwrap();
    assert_eq!(skill.power, 7);
    assert_eq!(
        skill.effects,
        vec![
            Effect::BurnEffect { damage: 4 },
            Effect::HealEffect { amount: 2 }
        ]
    );
}

#[test]
fn resources_reached_only_through_links_become_data_documents() {
    let p = Project::new();
    p.write(
        "scripts/status.gd",
        "class_name StatusEffect\nextends Resource\n@export var overlay: Material\n",
    );
    p.write(
        "status/burned.tres",
        r#"[gd_resource type="Resource" script_class="StatusEffect" format=3]

[ext_resource type="Script" path="res://scripts/status.gd" id="1_s"]
[ext_resource type="ShaderMaterial" path="res://status/burned_overlay.tres" id="2_o"]
[ext_resource type="Resource" path="res://status/tell.tres" id="3_t"]

[resource]
script = ExtResource("1_s")
id = "burned"
overlay = ExtResource("2_o")
tell = ExtResource("3_t")
"#,
    );
    p.write(
        "status/burned_overlay.tres",
        "[gd_resource type=\"ShaderMaterial\" format=3]\n\n[resource]\nshader_parameter/tint = Color(1, 0.5, 0, 1)\n",
    );
    p.write(
        "status/tell.tres",
        "[gd_resource type=\"Resource\" format=3]\n\n[ext_resource type=\"Curve\" path=\"res://status/fade.tres\" id=\"1_c\"]\n\n[resource]\nlabel = \"ouch\"\nfade = ExtResource(\"1_c\")\n",
    );
    p.write(
        "status/fade.tres",
        "[gd_resource type=\"Curve\" format=3]\n\n[resource]\nmax_value = 2.0\n",
    );
    p.write(
        "status/unlinked.tres",
        "[gd_resource type=\"Curve\" format=3]\n\n[resource]\nmax_value = 3.0\n",
    );
    let doc = p.read();
    let mut types: Vec<(&str, &str)> = doc
        .data
        .iter()
        .map(|d| (d.id.as_str(), d.type_name.as_str()))
        .collect();
    types.sort();
    assert_eq!(
        types,
        vec![
            ("godot:res://status/burned.tres", "StatusEffect"),
            ("godot:res://status/burned_overlay.tres", "ShaderMaterial"),
            ("godot:res://status/fade.tres", "Curve"),
            ("godot:res://status/tell.tres", "Resource"),
        ],
        "linked files follow, transitively; an unlinked one doesn't"
    );

    let out = materialize(&p.lower(&doc));
    let data = ScriptData::new(out.path());
    let status = data.data("res://status/burned.tres").unwrap();
    let DataValue::File(overlay) = &status.fields["overlay"] else {
        panic!("{:?}", status.fields["overlay"])
    };
    let overlay = data.data(overlay).expect("the link resolves");
    assert_eq!(overlay.r#type, "ShaderMaterial");
    assert!(overlay.fields.contains_key("shader_parameter/tint"));
}

#[test]
fn the_games_text_files_import_and_read_by_path_and_folder() {
    let p = Project::new();
    p.write(
        "story/quest_book.gd",
        "extends RefCounted\nconst QUEST_DIR := \"res://story/quests\"\nconst END := 'res://story/dialogue/ending.dlg'\n",
    );
    p.write("story/quests/a_start.qst", "=== start\nFind the well.\n");
    p.write("story/quests/side/b_well.qst", "=== well\nDrink.\n");
    p.write("story/dialogue/ending.dlg", "@npc ghost The Ghost\n");
    p.write("story/dialogue/unused.dlg", "never named\n");
    p.write("notes/readme.txt", "shipped by the export filter\n");
    p.bytes("story/quests/blob.qst", &[0, 159, 146, 150]);
    p.write(
        "export_presets.cfg",
        "[preset.0]\n\nname=\"Linux\"\ninclude_filter=\"*.txt\"\nexclude_filter=\"\"\n",
    );
    let doc = p.read();
    let mut texts: Vec<&str> = doc
        .assets
        .iter()
        .filter(|a| a.kind == IxAssetKind::Text)
        .map(|a| a.path.as_str())
        .collect();
    texts.sort();
    assert_eq!(
        texts,
        vec![
            "notes/readme.txt",
            "story/dialogue/ending.dlg",
            "story/quests/a_start.qst",
            "story/quests/side/b_well.qst",
        ]
    );
    assert!(
        doc.report
            .entries
            .iter()
            .any(|e| e.severity == Severity::Dropped
                && e.source_ref.file == "godot:res://story/quests/blob.qst"),
        "a named binary file is reported"
    );

    let plan = p.lower(&doc);
    let copy = plan
        .files
        .iter()
        .find(|f| f.path == format!("{DEST}/assets/story/quests/a_start.qst"))
        .expect("copied under assets/, keeping its folder");
    assert!(copy.asset.is_none(), "no importer, no sidecar");

    let out = materialize(&plan);
    let data = ScriptData::new(out.path());
    assert_eq!(
        data.text("res://story/quests/a_start.qst").unwrap(),
        "=== start\nFind the well.\n"
    );
    assert_eq!(
        data.text(&format!("{DEST}/assets/story/dialogue/ending.dlg"))
            .unwrap(),
        "@npc ghost The Ghost\n",
        "by project path too"
    );
    assert!(data.text("res://story/dialogue/unused.dlg").is_err());
    assert!(data.text("../outside.txt").is_err(), "project content only");
    assert!(
        data.text(".concordia/ddc/x").is_err(),
        "hidden engine data is not content"
    );

    let names = |q: AssetQuery| -> Vec<String> {
        data.assets(&q)
            .unwrap()
            .iter()
            .map(|e| e.file_name().to_owned())
            .collect()
    };
    assert_eq!(
        names(AssetQuery::in_folder("res://story/quests")),
        vec!["a_start.qst"]
    );
    assert_eq!(
        names(AssetQuery::in_folder("res://story/quests").recursive()),
        vec!["a_start.qst", "b_well.qst"]
    );
    assert_eq!(
        names(
            AssetQuery::in_folder("res://")
                .recursive()
                .of_class(TEXT_CLASS)
        )
        .len(),
        4
    );
}
