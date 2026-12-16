//! M21 21.26: the SDK's save reads answer at once from the batch's `SaveCache`, its writes and
//! deletes change that copy in the same run and record checked commands in call order (errors
//! reach the module's code), and its JSON codec stringifies like Godot (sorted keys, indent).

use concordia_reflect::Reflect;
use concordia_reflect::wire::ColumnWriter;
use concordia_script_guest::json;
use concordia_script_guest::protocol::{Batch, Column, Command, TickContext};
use concordia_script_guest::{RunCtx, SaveCache, SaveData, SaveFormat, UserSettings};

/// A batch carrying `cache` as its one-row `SaveCache` column.
fn batch_with(cache: &SaveCache) -> Batch {
    let info = SaveCache::type_info();
    let mut writer = ColumnWriter::new(info, 1).unwrap();
    writer.write(0, cache).unwrap();
    Batch {
        columns: vec![Column {
            name: info.name.into(),
            data: writer.finish().unwrap().into_bytes(),
        }],
        ..Batch::default()
    }
}

#[test]
fn reads_answer_at_once_and_see_this_runs_writes() {
    let mut on_disk = SaveCache::default();
    let old = SaveData::json(&serde_json::json!({"gold": 7})).unwrap();
    on_disk.insert(0, "old", old);
    on_disk.settings.master_volume = 0.25;
    let batch = batch_with(&on_disk);
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let old: serde_json::Value = ctx.load_json_from_slot("old", 0).unwrap().unwrap();
    assert_eq!(old["gold"], 7);
    assert!(!ctx.does_save_game_exist("slot1", 0).unwrap());
    assert_eq!(ctx.load_user_settings().unwrap().master_volume, 0.25);

    ctx.save_json_to_slot("slot1", 0, &serde_json::json!({"gold": 1}))
        .unwrap();
    assert!(
        ctx.does_save_game_exist("slot1", 0).unwrap(),
        "seen in the same run"
    );
    assert_eq!(ctx.list_save_games(0).unwrap(), ["old", "slot1"]);
    ctx.delete_game_in_slot("old", 0).unwrap();
    assert_eq!(ctx.load_game_from_slot("old", 0).unwrap(), None);
    let mut settings = UserSettings::default();
    settings.set("audio", "volume", serde_json::json!(0.5));
    ctx.save_user_settings(&settings).unwrap();
    assert_eq!(ctx.load_user_settings().unwrap(), settings);
}

#[test]
fn reads_without_the_declared_cache_fail_with_a_hint() {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let err = ctx.does_save_game_exist("slot1", 0).unwrap_err();
    assert!(
        err.contains("SaveCache") && err.contains("declare"),
        "{err}"
    );
    ctx.save_json_to_slot("slot1", 0, &1).unwrap();
}

#[test]
fn save_calls_record_checked_commands_in_order() {
    let batch = batch_with(&SaveCache::default());
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    ctx.save_json_to_slot("slot1", 0, &serde_json::json!({"gold": 1}))
        .unwrap();
    ctx.delete_game_in_slot("slot1", 0).unwrap();
    ctx.save_user_settings(&UserSettings::default()).unwrap();
    let err = ctx
        .save_game_to_slot("../escape", 0, SaveData::text(SaveFormat::Text, "x"))
        .unwrap_err();
    assert!(err.contains("slot"), "{err}");
    let bad = UserSettings {
        quality: 99,
        ..UserSettings::default()
    };
    assert!(ctx.save_user_settings(&bad).is_err());
    assert!(
        ctx.list_save_games(0).unwrap().is_empty(),
        "refused writes change nothing"
    );
    let ops: Vec<&'static str> = ctx
        .finish()
        .commands
        .iter()
        .map(|c| match c {
            Command::Save(op) => op.name(),
            _ => "other",
        })
        .collect();
    assert_eq!(
        ops,
        ["write", "delete", "write-settings"],
        "refused calls record nothing"
    );
}

#[test]
fn json_stringifies_with_sorted_keys_and_parses_back() {
    let value = json::parse(r#"{"b": [1, 2.5, "x"], "a": {"z": null, "y": true}}"#).unwrap();
    assert_eq!(
        json::stringify(&value, ""),
        r#"{"a":{"y":true,"z":null},"b":[1,2.5,"x"]}"#
    );
    let pretty = json::stringify(&value, "\t");
    assert!(
        pretty.starts_with("{\n\t\"a\": {\n\t\t\"y\": true"),
        "{pretty}"
    );
    assert_eq!(json::parse(&pretty).unwrap(), value);
    let err = json::parse("{\"a\": }").unwrap_err();
    assert!(err.contains("line 1"), "{err}");
}
