//! Shutting the engine thread down (M4 4.1v(c)): a process must not exit while the engine (and its
//! render and GPU threads) is still running, or drivers' exit handlers race those threads.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use concordia_api::{Engine, EngineModule, join_engine};
use concordia_terra::World;

#[test]
fn the_engine_thread_finishes_once_every_handle_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, thread) = Engine::new(common::config(&dir))
        .unwrap()
        .spawn_with_thread();
    drop(handle);
    assert!(join_engine(thread, Duration::from_secs(10)), "joined");
}

#[test]
fn a_handle_still_held_makes_the_join_give_up_instead_of_hanging() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, thread) = Engine::new(common::config(&dir))
        .unwrap()
        .spawn_with_thread();
    let start = Instant::now();
    assert!(!join_engine(thread, Duration::from_millis(200)));
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    drop(handle);
}

/// Counts how often play ended.
#[derive(Debug, Default)]
struct Ends(AtomicUsize);

impl EngineModule for Ends {
    fn name(&self) -> &'static str {
        "ends"
    }

    fn stop_play(&self, _: &mut Engine, _: &mut World) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// An engine thread that began play if `play`, and whose handles are gone: how often play ended.
fn ends_after(play: bool) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let ends = Arc::new(Ends::default());
    let mut config = common::config(&dir);
    config.modules.push(ends.clone());
    let mut engine = Engine::new(config).unwrap();
    if play {
        let session = engine.open_session();
        let scene =
            serde_json::json!({ "path": "scenes/a.scene.ron", "name": "A", "actor": "human:test" });
        engine.call(session, "scene.new", scene).unwrap();
        engine.restart_play(None).unwrap();
    }
    let (handle, thread) = engine.spawn_with_thread();
    drop(handle);
    assert!(join_engine(thread, Duration::from_secs(10)), "joined");
    ends.0.load(Ordering::SeqCst)
}

#[test]
fn play_ends_when_the_engine_stops_while_playing() {
    assert_eq!(ends_after(true), 1);
    assert_eq!(ends_after(false), 0);
}
