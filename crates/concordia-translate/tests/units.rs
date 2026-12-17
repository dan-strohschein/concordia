//! Translation units (D4, ADR-0123): `port/units/<id>.unit.ron`, statuses `untranslated →
//! scaffolded → translated → verified`, `reopen` with a reason, every change by an actor, and
//! `verified` only with green oracles at parity with the Godot baseline.

mod common;

use common::{ACTOR, Rig};
use concordia_interchange::{IxScriptLanguage, IxScriptRef, UnitStatus, UnitWriter};
use concordia_translate::unit::{
    NOTE_MAX_CHARS, TranslateUnits, TranslationUnit, UnitError, check_note, check_transition,
};
use serde_json::json;

const UNIT: &str = "port/units/scripts/weapon.gd.unit.ron";

fn script() -> IxScriptRef {
    IxScriptRef {
        unit_id: "scripts/weapon.gd".into(),
        language: IxScriptLanguage::GdScript,
        source_path: "scripts/weapon.gd".into(),
        field_values: Default::default(),
        singleton: None,
    }
}

/// A rig holding the weapon's unit, as an import writes it.
fn rig() -> Rig {
    let rig = Rig::new();
    let file = TranslateUnits.unit(&script()).unwrap();
    assert_eq!(file.path, UNIT);
    rig.write(&file.path, &file.text);
    rig
}

fn mark(
    rig: &mut Rig,
    params: serde_json::Value,
) -> Result<serde_json::Value, concordia_api::ApiError> {
    rig.call("translate.mark", params)
}

#[test]
fn unit_status_transitions_are_monotonic_unless_reopened() {
    use UnitStatus::*;
    for (from, to) in [
        (Untranslated, Scaffolded),
        (Scaffolded, Translated),
        (Translated, Verified),
        (Untranslated, Translated),
    ] {
        check_transition(from, to, None).unwrap_or_else(|e| panic!("{from:?} -> {to:?}: {e}"));
    }
    for (from, to) in [
        (Verified, Translated),
        (Translated, Untranslated),
        (Scaffolded, Untranslated),
    ] {
        let err = check_transition(from, to, None).unwrap_err();
        assert!(matches!(err, UnitError::Backward { .. }), "{err}");
        assert!(err.to_string().contains("reopen"), "{err}");
        check_transition(from, to, Some("the oracle found a regression")).unwrap();
        assert!(
            check_transition(from, to, Some("  ")).is_err(),
            "a reason is required"
        );
    }
    assert!(matches!(
        check_transition(Translated, Translated, None),
        Err(UnitError::Unchanged { .. })
    ));
    assert!(
        check_transition(Scaffolded, Translated, Some("reason")).is_err(),
        "reopen goes back"
    );
}

#[test]
fn units_are_written_once_with_history_and_read_back() {
    let file = TranslateUnits.unit(&script()).unwrap();
    let unit = TranslationUnit::read(&file.text).unwrap();
    assert_eq!(unit.id, "scripts/weapon.gd");
    assert_eq!(unit.status, UnitStatus::Untranslated);
    assert!(unit.history.is_empty() && unit.oracle_suites.is_empty());
    // A stub from before 5.7 (interchange's `StubUnits`) still reads.
    let stub = concordia_interchange::StubUnits.unit(&script()).unwrap();
    assert_eq!(
        TranslationUnit::read(&stub.text).unwrap().id,
        "scripts/weapon.gd"
    );
}

#[test]
fn unit_mark_requires_actor_and_is_logged() {
    let mut rig = rig();
    let err = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Scaffolded"}),
    )
    .unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::ActorRequired,
        "{err:?}"
    );
    assert!(
        rig.read(UNIT).contains("Untranslated"),
        "refused: nothing written"
    );

    let out = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Scaffolded", "actor": ACTOR}),
    )
    .unwrap();
    assert_eq!(out["status"], "Scaffolded");
    let unit = TranslationUnit::read(&rig.read(UNIT)).unwrap();
    assert_eq!(unit.status, UnitStatus::Scaffolded);
    assert_eq!(unit.history.len(), 1);
    assert_eq!(unit.history[0].actor, ACTOR);
    let history = rig.ok("txn.history", json!({}));
    let entries = history["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["label"] == "translate.mark" && e["actor"].to_string().contains("porter")),
        "{history:#}"
    );
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    assert!(
        rig.read(UNIT).contains("Untranslated"),
        "undoable like any edit"
    );

    let back = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Untranslated", "actor": ACTOR}),
    );
    assert!(back.is_err(), "unchanged or backward without a reason");
    let unknown = mark(
        &mut rig,
        json!({"unit": "scripts/nope.gd", "status": "Scaffolded", "actor": ACTOR}),
    )
    .unwrap_err();
    assert!(unknown.message.contains("scripts/nope.gd"), "{unknown:?}");
}

/// Results the harness writes for `suite`: one file per label.
fn results(rig: &Rig, suite: &str, labels: &[(&str, u32, bool)]) {
    for (label, assertions, passed) in labels {
        let r = concordia_translate_harness::LabelResult {
            suite: suite.into(),
            label: (*label).into(),
            assertions: *assertions,
            failures: u32::from(!passed),
            passed: *passed,
            messages: vec![],
        };
        rig.write(
            &format!("port/oracle/results/{suite}/{label}.json"),
            &serde_json::to_string(&r).unwrap(),
        );
    }
}

#[test]
fn unit_verified_requires_green_oracle_and_parity() {
    let mut rig = rig();
    let baseline = concordia_translate::oracle::parse_runner_output(&common::mini_file(
        "tests/runner_output.txt",
    ))
    .unwrap();
    rig.write("port/oracle/baseline.ron", &baseline.to_ron().unwrap());
    for status in ["Scaffolded", "Translated"] {
        mark(
            &mut rig,
            json!({"unit": "scripts/weapon.gd", "status": status, "actor": ACTOR}),
        )
        .unwrap();
    }
    let verify = json!({"unit": "scripts/weapon.gd", "status": "Verified", "actor": ACTOR});
    let err = mark(&mut rig, verify.clone()).unwrap_err();
    assert!(err.message.contains("no oracle suites"), "{err:?}");

    mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "oracle_suites": ["Weapon"], "actor": ACTOR}),
    )
    .unwrap();
    let err = mark(&mut rig, verify.clone()).unwrap_err();
    assert!(err.message.contains("Weapon: no results"), "{err:?}");

    results(
        &rig,
        "Weapon",
        &[("plain_hits", 3, true), ("crits", 1, true)],
    );
    let err = mark(&mut rig, verify.clone()).unwrap_err();
    assert!(
        err.message
            .contains("Weapon: 4 assertions < 5 in the Godot baseline"),
        "{err:?}"
    );

    results(&rig, "Weapon", &[("starter", 2, false)]);
    let err = mark(&mut rig, verify.clone()).unwrap_err();
    assert!(err.message.contains("Weapon: failing"), "{err:?}");

    results(&rig, "Weapon", &[("starter", 2, true)]);
    let out = mark(&mut rig, verify.clone()).unwrap();
    assert_eq!(out["status"], "Verified");

    let reopened = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Translated", "reason": "crit rolls drifted", "actor": ACTOR}),
    )
    .unwrap();
    assert_eq!(reopened["status"], "Translated");
    let unit = TranslationUnit::read(&rig.read(UNIT)).unwrap();
    assert_eq!(
        unit.history.last().unwrap().reason.as_deref(),
        Some("crit rolls drifted")
    );

    // A suite the baseline doesn't know can't prove parity.
    mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "oracle_suites": ["Ghost"], "actor": ACTOR}),
    )
    .unwrap();
    let err = mark(&mut rig, verify).unwrap_err();
    assert!(
        err.message.contains("Ghost: not in the Godot baseline"),
        "{err:?}"
    );
}

/// Parity is "at least the baseline": exactly the baseline's count verifies.
#[test]
fn unit_verified_at_exactly_the_baseline_count() {
    let mut rig = rig();
    let baseline = concordia_translate::oracle::parse_runner_output(&common::mini_file(
        "tests/runner_output.txt",
    ))
    .unwrap();
    rig.write("port/oracle/baseline.ron", &baseline.to_ron().unwrap());
    mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Translated", "oracle_suites": ["Weapon"], "actor": ACTOR}),
    )
    .unwrap();
    results(
        &rig,
        "Weapon",
        &[("plain_hits", 3, true), ("crits", 2, true)],
    );
    let out = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Verified", "actor": ACTOR}),
    )
    .unwrap_or_else(|e| panic!("5 assertions = the baseline's 5: {e:?}"));
    assert_eq!(out["status"], "Verified");
}

/// Oracle suite names are plain names: empty, path-like and repeated ones are refused.
#[test]
fn unit_mark_refuses_bad_and_repeated_suite_names() {
    let mut rig = rig();
    for bad in [
        json!([""]),
        json!(["a/b"]),
        json!([".hidden"]),
        json!(["Weapon", "Weapon"]),
    ] {
        let err = mark(
            &mut rig,
            json!({"unit": "scripts/weapon.gd", "oracle_suites": bad, "actor": ACTOR}),
        )
        .unwrap_err();
        assert!(err.message.contains("oracle suite"), "{bad}: {err:?}");
    }
    let ok = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "oracle_suites": ["Weapon", "Loot"], "actor": ACTOR}),
    )
    .unwrap();
    assert_eq!(ok["oracle_suites"], json!(["Weapon", "Loot"]));
}

/// A unit is bound to the component its script became with `translate.mark` (M5 5.8), and the
/// import reads that binding back to attach the component; a stub has none, and a component
/// that isn't a module type or an empty node path is refused.
#[test]
fn unit_binding_is_set_by_mark_and_read_by_the_import() {
    let mut rig = rig();
    assert_eq!(TranslateUnits.binding(&rig.read(UNIT)).unwrap(), None);
    let binding =
        json!({"component": "arena.Weapon", "nodes": {"holder": "..", "state": "/root/Score"}});
    let out = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "binding": binding, "actor": ACTOR}),
    )
    .unwrap();
    assert_eq!(out["binding"], binding);
    let unit = TranslationUnit::read(&rig.read(UNIT)).unwrap();
    assert_eq!(
        unit.status,
        UnitStatus::Untranslated,
        "binding is no status change"
    );
    let read = TranslateUnits.binding(&rig.read(UNIT)).unwrap().unwrap();
    assert_eq!(read.component, "arena.Weapon");
    assert_eq!(read.nodes["state"], "/root/Score");
    for bad in [
        json!({"component": ""}),
        json!({"component": "Weapon"}),
        json!({"component": ".Weapon"}),
        json!({"component": "arena."}),
        json!({"component": "arena.Weapon", "nodes": {"holder": ""}}),
        json!({"component": "arena.Weapon", "nodes": {"": "Gem"}}),
        json!({"component": "arena.Weapon", "with": {" ": {}}}),
    ] {
        let err = mark(
            &mut rig,
            json!({"unit": "scripts/weapon.gd", "binding": bad, "actor": ACTOR}),
        )
        .unwrap_err();
        assert!(err.message.contains("binding"), "{bad}: {err:?}");
    }
    assert!(TranslateUnits.binding("not a unit").is_err());
}

/// A unit file edited by hand to an unusable binding is refused when the import reads it, as
/// `translate.mark` would refuse it, never attached.
#[test]
fn the_import_refuses_a_hand_edited_unusable_binding() {
    let rig = rig();
    let mut unit = TranslationUnit::read(&rig.read(UNIT)).unwrap();
    unit.binding = Some(concordia_interchange::ScriptBinding {
        component: "Weapon".into(),
        ..Default::default()
    });
    let err = TranslateUnits
        .binding(&unit.to_ron().unwrap())
        .expect_err("a component that isn't `<module>.<Type>` is refused");
    assert!(err.to_string().contains("binding"), "{err}");
}

/// A unit's note (M21 21.34): any status short of verified may carry one, within the limit, and
/// it reads back from the unit file; older unit files without one still read.
#[test]
fn unit_notes_are_checked_and_round_trip() {
    use UnitStatus::*;
    for status in [Untranslated, Scaffolded, Translated] {
        check_note(status, "waits on an engine gap").unwrap();
    }
    assert_eq!(
        check_note(Verified, "anything"),
        Err(UnitError::NoteOnVerified)
    );
    check_note(Verified, "  ").unwrap();
    let long = "é".repeat(NOTE_MAX_CHARS + 1);
    assert!(matches!(
        check_note(Scaffolded, &long),
        Err(UnitError::NoteTooLong { .. })
    ));
    check_note(Scaffolded, &"é".repeat(NOTE_MAX_CHARS)).unwrap();

    let file = TranslateUnits.unit(&script()).unwrap();
    let mut unit = TranslationUnit::read(&file.text).unwrap();
    assert_eq!(unit.note, None);
    assert!(!file.text.contains("note"), "{}", file.text);
    unit.note = Some("stops at Scaffolded: needs popups".into());
    let text = unit.to_ron().unwrap();
    assert_eq!(TranslationUnit::read(&text).unwrap(), unit);
}

/// An excluded unit (M21 21.63) carries why it isn't ported; it round-trips through its file.
#[test]
fn an_excluded_unit_with_a_reason_round_trips() {
    let rig = rig();
    let mut unit = TranslationUnit::read(&rig.read(UNIT)).unwrap();
    unit.status = UnitStatus::Excluded;
    unit.reason = Some("a debug-only overlay".into());
    let text = unit.to_ron().unwrap();
    assert!(text.contains("a debug-only overlay"), "{text}");
    assert_eq!(TranslationUnit::read(&text).unwrap(), unit);
    let progress = TranslateUnits.progress(&text).unwrap();
    assert_eq!(progress.status, UnitStatus::Excluded);
    assert_eq!(progress.reason.as_deref(), Some("a debug-only overlay"));
}

/// A unit file excluded without a reason (or with a reason but not excluded) is refused at load.
#[test]
fn an_excluded_unit_without_a_reason_is_refused() {
    let rig = rig();
    let mut unit = TranslationUnit::read(&rig.read(UNIT)).unwrap();
    unit.status = UnitStatus::Excluded;
    for reason in [None, Some("  ".to_owned())] {
        unit.reason = reason;
        let err = TranslationUnit::read(&unit.to_ron().unwrap()).unwrap_err();
        assert!(err.to_string().contains("needs a reason"), "{err}");
    }
    unit.status = UnitStatus::Translated;
    unit.reason = Some("stray".into());
    let err = TranslationUnit::read(&unit.to_ron().unwrap()).unwrap_err();
    assert!(err.to_string().contains("only an excluded unit"), "{err}");
    assert!(
        TranslateUnits.progress(&unit.to_ron().unwrap()).is_none(),
        "an unreadable unit gives no progress: the import falls back"
    );
    assert!(TranslateUnits.progress("not a unit").is_none());
}

/// `translate.mark` excludes with a reason, refuses without one, and un-excludes only with one.
#[test]
fn units_are_excluded_and_reinstated_with_a_reason() {
    use UnitStatus::*;
    assert!(matches!(
        check_transition(Untranslated, Excluded, None),
        Err(UnitError::ExcludedWithoutReason)
    ));
    check_transition(Verified, Excluded, Some("cut from the game")).unwrap();
    assert!(check_transition(Excluded, Translated, None).is_err());
    check_transition(Excluded, Untranslated, Some("back in scope")).unwrap();

    let mut rig = rig();
    let err = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Excluded", "actor": ACTOR}),
    )
    .unwrap_err();
    assert!(err.message.contains("needs a reason"), "{err:?}");
    let out = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Excluded",
               "reason": " cut from the game ", "actor": ACTOR}),
    )
    .unwrap();
    assert_eq!(out["status"], "Excluded");
    assert_eq!(out["reason"], "cut from the game");
    let listed = rig.ok("translate.list", json!({}));
    assert_eq!(
        listed["units"][0]["reason"], "cut from the game",
        "{listed}"
    );
    let out = mark(
        &mut rig,
        json!({"unit": "scripts/weapon.gd", "status": "Untranslated",
               "reason": "back in scope", "actor": ACTOR}),
    )
    .unwrap();
    assert_eq!(out["reason"], serde_json::Value::Null);
    let unit = TranslationUnit::read(&rig.read(UNIT)).unwrap();
    assert_eq!((unit.status, unit.reason), (Untranslated, None));
    assert_eq!(unit.history.len(), 2);
}
