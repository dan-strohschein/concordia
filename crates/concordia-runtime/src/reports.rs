//! Script reports that need the renderer (M21 21.58, ADR-0493), here, the composition root that
//! sees both the saves and the renderer: each play world learns the GPU's name for its machine
//! facts (Unreal's `GetPrimaryGPUBrand`), and the play-view captures scripts asked for
//! (`FScreenshotRequest::RequestScreenshot`) are rendered after the simulation advanced and
//! written into the user folder's reports. A replay asks for none (its save commands write
//! nothing).

use concordia_api::{ApiError, Engine, EngineModule, PlaySetup};
use concordia_save::{PendingCaptures, SaveStore};
use concordia_script_protocol::report::MachineGpu;
use concordia_terra::World;

/// Renders script captures into a [`SaveStore`]'s reports and names the GPU to play worlds.
#[derive(Debug, Clone)]
pub struct ReportsModule {
    store: SaveStore,
}

impl ReportsModule {
    /// Writes captures into `store`.
    pub fn new(store: SaveStore) -> Self {
        Self { store }
    }

    /// Renders and writes the play world's queued captures.
    fn write_captures(&self, engine: &mut Engine) {
        let pending = engine
            .play_world_mut()
            .ok()
            .and_then(|w| w.remove_resource::<PendingCaptures>())
            .map(|p| p.0)
            .unwrap_or_default();
        for path in pending {
            let written = capture(engine).and_then(|png| {
                self.store
                    .write_report(&path, &png)
                    .map_err(|e| e.to_string())
            });
            match written {
                Ok(()) => tracing::info!(target: "concordia::saves", path, "screenshot written"),
                Err(error) => {
                    tracing::warn!(target: "concordia::saves", path, %error, "screenshot not written");
                }
            }
        }
    }
}

impl EngineModule for ReportsModule {
    fn name(&self) -> &'static str {
        "reports"
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        if let Some(gpu) = gpu_name(engine) {
            world.insert_resource(MachineGpu(gpu));
        }
        Ok(PlaySetup::default())
    }

    fn after_sim(&self, engine: &mut Engine) {
        self.write_captures(engine);
    }
}

/// The play view as a PNG.
#[cfg(feature = "render")]
fn capture(engine: &mut Engine) -> Result<Vec<u8>, String> {
    concordia_render::capture_view_png(engine, concordia_api::WorldSel::play).map_err(|e| e.message)
}

#[cfg(feature = "render")]
fn gpu_name(engine: &mut Engine) -> Option<String> {
    concordia_render::gpu_name(engine)
}

#[cfg(not(feature = "render"))]
fn capture(_: &mut Engine) -> Result<Vec<u8>, String> {
    Err("this program has no renderer".into())
}

#[cfg(not(feature = "render"))]
fn gpu_name(_: &mut Engine) -> Option<String> {
    None
}
