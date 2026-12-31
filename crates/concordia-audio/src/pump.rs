//! The engine side of a live device: refilling its streams.

use std::thread;
use std::time::Duration;

/// Refills streams and frees retired voices on the engine side every 50 ms, while `core` lives.
pub(crate) fn spawn_pump(core: std::sync::Weak<std::sync::Mutex<crate::core::AudioCore>>) {
    let _ = thread::Builder::new()
        .name("concordia-audio-stream".into())
        .spawn(move || {
            while let Some(core) = core.upgrade() {
                {
                    let mut core = core.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(handle) = core.handle() {
                        for e in handle.pump_streams() {
                            tracing::warn!(target: "concordia::audio", error = %e, "a stream ended early");
                        }
                        handle.collect();
                    }
                }
                drop(core);
                thread::sleep(Duration::from_millis(50));
            }
        });
}
