//! `scene.close` and `project.info` (ADR-0382; M18 18.11): the editor closes scenes and names the
//! open project.

mod common;

use std::sync::{Arc, Mutex};

use common::Harness;
use concordia_api::ApiErrorKind;
use serde_json::{Value, json};

#[test]
fn closing_the_scene_leaves_none_open_and_reports_it() {
    let mut h = Harness::new().ready();
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let sink = seen.clone();
    let session = h.session;
    h.engine
        .set_event_sink(session, Box::new(move |v| sink.lock().unwrap().push(v)));
    h.ok("events.subscribe", json!({"topics": ["scene"]}));
    let closed = h.ok("scene.close", json!({}));
    assert_eq!(closed["path"], "scenes/test.scene.ron");
    assert_eq!(
        h.err("scene.info", json!({})).kind,
        ApiErrorKind::NoSceneOpen
    );
    let events = seen.lock().unwrap().clone();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["params"]["event"], "closed");
    assert_eq!(events[0]["params"]["path"], "scenes/test.scene.ron");
}

#[test]
fn closing_a_scene_with_unsaved_changes_needs_discard() {
    let mut h = Harness::new().ready();
    h.spawn("Crate", 1.0);
    assert_eq!(
        h.err("scene.close", json!({})).kind,
        ApiErrorKind::SceneDirty
    );
    assert_eq!(h.ok("scene.info", json!({}))["entity_count"], 1);
    h.ok("scene.close", json!({"discard": true}));
    assert_eq!(
        h.err("scene.info", json!({})).kind,
        ApiErrorKind::NoSceneOpen
    );
}

#[test]
fn closing_with_no_scene_open_says_so() {
    let mut h = Harness::new();
    h.ok(
        "session.open",
        json!({"client": "test", "actor": "agent:test"}),
    );
    assert_eq!(
        h.err("scene.close", json!({})).kind,
        ApiErrorKind::NoSceneOpen
    );
}

#[test]
fn project_info_names_the_project_and_its_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let mut h = Harness::with_config(dir, |c| c.project_name = Some("Lamplight".into()));
    let info = h.ok("project.info", json!({}));
    assert_eq!(info["name"], "Lamplight");
    assert_eq!(info["root"], root.display().to_string());
}

#[test]
fn an_unnamed_project_goes_by_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut h = Harness::with_config(dir, |_| {});
    assert_eq!(h.ok("project.info", json!({}))["name"], folder);
}
