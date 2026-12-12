use super::*;
use crate::codec::{GuestError, Reply, decode_reply, encode_reply};
use crate::{Command, RunOutput};

fn every_op() -> Vec<SaveOp> {
    let mut settings = UserSettings::default();
    settings.set("audio", "volume", serde_json::json!(0.5));
    settings.window_mode = WindowMode::Fullscreen;
    vec![
        SaveOp::Write {
            slot: "slot1".into(),
            user: 2,
            data: SaveData::json(&serde_json::json!({"gold": 1})).unwrap(),
        },
        SaveOp::Write {
            slot: "raw".into(),
            user: 0,
            data: SaveData::bytes(vec![0, 255, 7]),
        },
        SaveOp::Delete {
            slot: "slot1".into(),
            user: 2,
        },
        SaveOp::WriteSettings(Box::new(settings)),
    ]
}

#[test]
fn save_ops_round_trip_through_the_native_envelope() {
    let reply = Reply {
        logs: Vec::new(),
        outcome: Ok(RunOutput {
            writes: Vec::new(),
            commands: every_op().into_iter().map(Command::Save).collect(),
        }),
    };
    assert_eq!(decode_reply(&encode_reply(&reply)).unwrap(), reply);
    let failed = Reply {
        logs: vec!["x".into()],
        outcome: Err(GuestError::Returned("y".into())),
    };
    assert_eq!(decode_reply(&encode_reply(&failed)).unwrap(), failed);
}

#[test]
fn checks_refuse_bad_slots_payloads_and_settings() {
    for op in every_op() {
        assert_eq!(op.check(), Ok(()), "{op:?}");
    }
    let write = |slot: &str, data: SaveData| SaveOp::Write {
        slot: slot.into(),
        user: 0,
        data,
    };
    let text = SaveData::text(SaveFormat::Text, "x");
    for slot in ["", "../x", ".x", "a/b", "a b"] {
        assert!(
            write(slot, text.clone())
                .check()
                .unwrap_err()
                .contains("slot"),
            "{slot:?}"
        );
    }
    let bad_json = SaveData::text(SaveFormat::Json, "{");
    assert!(write("s", bad_json).check().unwrap_err().contains("JSON"));
    let big = SaveData::bytes(vec![0; MAX_SAVE_BYTES + 1]);
    assert!(write("s", big).check().unwrap_err().contains("bytes"));
    let loud = UserSettings {
        master_volume: 1.5,
        ..UserSettings::default()
    };
    let err = SaveOp::WriteSettings(Box::new(loud)).check().unwrap_err();
    assert!(err.contains("master_volume"), "{err}");
}

#[test]
fn the_cache_reads_and_applies_writes_deletes_and_settings_at_once() {
    let mut cache = SaveCache::default();
    assert!(!cache.exists(0, "slot1"));
    assert!(cache.list(0).is_empty());
    for op in every_op() {
        cache.apply(&op).unwrap();
    }
    assert_eq!(cache.list(0), ["raw"]);
    assert!(!cache.exists(2, "slot1"), "written, then deleted");
    assert_eq!(cache.read(0, "raw").unwrap().bytes, [0, 255, 7]);
    assert_eq!(cache.settings.window_mode, WindowMode::Fullscreen);
    assert_eq!(cache.users.len(), 1, "an emptied user is dropped");
    cache.insert(1, "b", SaveData::bytes(vec![1]));
    cache.insert(1, "a", SaveData::bytes(vec![2]));
    assert_eq!(cache.list(1), ["a", "b"]);
    let users: Vec<u32> = cache.users.iter().map(|u| u.user).collect();
    assert_eq!(users, [0, 1], "users stay sorted");
    let bad = SaveOp::Delete {
        slot: "../x".into(),
        user: 0,
    };
    assert!(cache.apply(&bad).unwrap_err().contains("slot"));
}

#[test]
fn the_cache_crosses_the_wire_as_one_row() {
    use concordia_reflect::wire::{ColumnWriter, WireColumn};
    let mut cache = SaveCache::default();
    for op in every_op() {
        cache.apply(&op).unwrap();
    }
    let info = SaveCache::type_info();
    let mut writer = ColumnWriter::new(info, 1).unwrap();
    writer.write(0, &cache).unwrap();
    let bytes = writer.finish().unwrap().into_bytes();
    let column = WireColumn::from_bytes(info, 1, bytes).unwrap();
    assert_eq!(column.read::<SaveCache>(0).unwrap(), cache);
    assert_eq!(info.name, SAVE_CACHE);
}

#[test]
fn json_payloads_read_back_into_the_scripts_struct() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Progress {
        gold: i64,
    }
    let data = SaveData::json(&Progress { gold: 9 }).unwrap();
    assert_eq!(data.read_json::<Progress>(), Ok(Progress { gold: 9 }));
    assert_eq!(data.as_text(), Some("{\"gold\":9}"));
    let bytes = SaveData::bytes(b"{}".to_vec());
    assert!(
        bytes
            .read_json::<Progress>()
            .unwrap_err()
            .contains("not JSON")
    );
    assert_eq!(bytes.as_text(), None);
}

#[test]
fn applied_settings_count_applications_and_refuse_bad_ones() {
    let mut applied = AppliedSettings::default();
    assert_eq!(applied.generation, 0);
    let fast = UserSettings {
        frame_rate_limit: 144.0,
        ..UserSettings::default()
    };
    applied.apply(fast.clone()).unwrap();
    assert_eq!((applied.generation, &applied.settings), (1, &fast));
    let bad = UserSettings {
        resolution_scale: 9.0,
        ..UserSettings::default()
    };
    assert!(applied.apply(bad).unwrap_err().contains("resolution_scale"));
    assert_eq!(
        (applied.generation, &applied.settings),
        (1, &fast),
        "unchanged"
    );
    let unnamed = UserSettings {
        input_mappings: [(String::new(), Vec::new())].into(),
        ..UserSettings::default()
    };
    assert!(unnamed.check().unwrap_err().contains("input_mappings"));
}

#[test]
fn settings_without_input_mappings_still_read() {
    let old = r#"{"version": 1, "frame_rate_limit": 60.0}"#;
    let settings: UserSettings = serde_json::from_str(old).unwrap();
    assert!(settings.input_mappings.is_empty());
    assert_eq!(settings.frame_rate_limit, 60.0);
}

#[test]
fn the_clock_gives_godot_ticks_in_real_time() {
    let clock = crate::GameClock {
        real_time: 1.2345678,
        ..crate::GameClock::default()
    };
    assert_eq!((clock.ticks_msec(), clock.ticks_usec()), (1235, 1_234_568));
    let bad = crate::GameClock {
        real_time: f64::NAN,
        ..crate::GameClock::default()
    };
    assert_eq!((bad.ticks_msec(), bad.ticks_usec()), (0, 0));
}
