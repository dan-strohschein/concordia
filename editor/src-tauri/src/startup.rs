//! Loading first, then the engine (ADR-0382; M18 18.12): the window opens at once on a loading
//! screen while the engine starts on another thread; the page asks `engine_status` until it is
//! ready, then connects.

use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;

use crate::EngineHost;
use crate::native::NativeSupport;

/// What the page sees of the engine's start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EngineStatus {
    /// No project is open: the page shows the start screen (Close Project, or no `--project`).
    NoProject,
    /// The engine is starting for `project` (its display name).
    Starting {
        /// The project being opened.
        project: String,
    },
    /// The engine is up: connect to `url`.
    Ready {
        /// The engine's WebSocket URL, token included.
        url: String,
        /// The engine presents into the window's native view.
        native: bool,
        /// The shell's own input drives the camera and gizmo.
        native_input: bool,
    },
    /// The engine could not start.
    Failed {
        /// Why.
        error: String,
    },
}

/// The engine as the shell holds it while it starts: its status, then the host.
#[derive(Debug)]
pub struct HostSlot {
    status: Mutex<EngineStatus>,
    host: OnceLock<Arc<EngineHost>>,
}

impl HostSlot {
    /// A slot whose engine is starting for `project`.
    pub fn starting(project: impl Into<String>) -> Self {
        Self {
            status: Mutex::new(EngineStatus::Starting {
                project: project.into(),
            }),
            host: OnceLock::new(),
        }
    }

    /// A slot with no project and no engine: the start screen.
    pub fn without_project() -> Self {
        Self {
            status: Mutex::new(EngineStatus::NoProject),
            host: OnceLock::new(),
        }
    }

    /// The current status.
    pub fn status(&self) -> EngineStatus {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    /// The engine is up and its native view (if any) attached.
    pub fn ready(&self, host: Arc<EngineHost>, native: NativeSupport) -> Result<(), String> {
        let url = host.url();
        self.host
            .set(host)
            .map_err(|_| "the engine was already started".to_owned())?;
        self.set(EngineStatus::Ready {
            url,
            native: native.viewport,
            native_input: native.input,
        });
        Ok(())
    }

    /// The engine could not start.
    pub fn failed(&self, error: impl Into<String>) {
        self.set(EngineStatus::Failed {
            error: error.into(),
        });
    }

    /// The engine, once it is ready.
    pub fn host(&self) -> Result<Arc<EngineHost>, String> {
        self.host
            .get()
            .cloned()
            .ok_or_else(|| "the engine is still starting".to_owned())
    }

    fn set(&self, status: EngineStatus) {
        match self.status.lock() {
            Ok(mut s) => *s = status,
            Err(e) => *e.into_inner() = status,
        }
    }
}

/// The page asks this until the engine is ready (or failed).
#[tauri::command]
pub fn engine_status(slot: tauri::State<'_, Arc<HostSlot>>) -> EngineStatus {
    slot.status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_starting_slot_names_the_project_and_has_no_host() {
        let slot = HostSlot::starting("Lamplight");
        assert_eq!(
            slot.status(),
            EngineStatus::Starting {
                project: "Lamplight".into()
            }
        );
        assert!(slot.host().unwrap_err().contains("still starting"));
    }

    #[test]
    fn without_a_project_the_page_shows_the_start_screen() {
        let slot = HostSlot::without_project();
        assert_eq!(slot.status(), EngineStatus::NoProject);
        assert_eq!(
            serde_json::to_value(slot.status()).unwrap(),
            serde_json::json!({"state": "no_project"})
        );
        assert!(slot.host().is_err());
    }

    #[test]
    fn a_failed_start_says_why() {
        let slot = HostSlot::starting("x");
        slot.failed("project: no concordia.toml");
        assert_eq!(
            slot.status(),
            EngineStatus::Failed {
                error: "project: no concordia.toml".into()
            }
        );
        assert!(slot.host().is_err());
    }

    #[test]
    fn the_status_serializes_with_its_state() {
        let ready = EngineStatus::Ready {
            url: "ws://127.0.0.1:1/?token=t".into(),
            native: true,
            native_input: false,
        };
        assert_eq!(
            serde_json::to_value(ready).unwrap(),
            serde_json::json!({"state": "ready", "url": "ws://127.0.0.1:1/?token=t", "native": true, "native_input": false})
        );
        assert_eq!(
            serde_json::to_value(EngineStatus::Starting {
                project: "p".into()
            })
            .unwrap(),
            serde_json::json!({"state": "starting", "project": "p"})
        );
    }
}
