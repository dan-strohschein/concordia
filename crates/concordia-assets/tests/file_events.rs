//! The `file` topic (ADR-0384; M18 18.21): files the project's watcher sees change reach
//! subscribers as project-relative paths, so the editor's code tabs can reload or warn.

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use concordia_api::{Engine, EngineConfig};
use concordia_assets::{AssetsModule, FileChanges};
use serde_json::{Value, json};

/// A watcher whose changes the test hands it.
struct Fake(Arc<Mutex<Vec<PathBuf>>>);

impl FileChanges for Fake {
    fn drain(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

#[test]
fn watched_changes_reach_file_subscribers_as_project_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("scripts/hero/src")).unwrap();
    std::fs::write(root.join("scripts/hero/src/lib.rs"), "fn a() {}").unwrap();
    let pending = Arc::new(Mutex::new(Vec::new()));
    let fake = pending.clone();
    let mut config = EngineConfig::new(&root);
    config.threads = NonZeroUsize::MIN;
    config.modules = vec![Arc::new(AssetsModule::new(&root).with_watch(Arc::new(
        move |_| Ok(Box::new(Fake(fake.clone())) as Box<dyn FileChanges>),
    )))];
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let sink = seen.clone();
    engine.set_event_sink(session, Box::new(move |v| sink.lock().unwrap().push(v)));
    engine
        .call(session, "events.subscribe", json!({"topics": ["file"]}))
        .unwrap();

    engine.poll(Instant::now());
    assert!(seen.lock().unwrap().is_empty(), "no change, no event");

    pending.lock().unwrap().extend([
        root.join("scripts/hero/src/lib.rs"),
        PathBuf::from("concordia.toml"),
    ]);
    engine.poll(Instant::now());
    let events = seen.lock().unwrap().clone();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["params"]["topic"], "file");
    assert_eq!(
        events[0]["params"]["paths"],
        json!(["scripts/hero/src/lib.rs", "concordia.toml"])
    );
}
