//! `[cloth]` in a project without garments (M8 8.10b): every new project enables it for Agent
//! Studio's tech artist, so playing a scene nobody dresses must cost nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use concordia_api::{Engine, EngineConfig};
use concordia_cloth::{BackendChoice, ClothModule, ClothSettings};
use concordia_rhi::{DeviceFactory, RhiError};
use serde_json::json;

#[test]
fn playing_without_garments_never_builds_a_gpu_solver() {
    let dir = tempfile::tempdir().unwrap();
    let made = Arc::new(AtomicUsize::new(0));
    let counter = made.clone();
    let factory: DeviceFactory = Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        Err(RhiError::NoDevice {
            reason: "counted, not made".into(),
        })
    });
    let settings = ClothSettings {
        backend: BackendChoice::auto,
        ..ClothSettings::default()
    };
    let mut config = EngineConfig::new(dir.path());
    let compiler = Arc::new(concordia_shaders::UnavailableCompiler::new(
        "no device is made",
    ));
    config.modules = vec![Arc::new(
        ClothModule::new(settings, Some(factory)).with_shader_compiler(compiler),
    )];
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let actor = "agent:tech-artist";
    engine
        .call(
            session,
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A", "actor": actor}),
        )
        .unwrap();
    engine
        .call(session, "sim.step", json!({"ticks": 3, "actor": actor}))
        .unwrap();
    assert_eq!(
        made.load(Ordering::SeqCst),
        0,
        "no garment is worn, so no device is made"
    );
}
