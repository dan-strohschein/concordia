//! The windowed game loop (M19 19.1b, moved from `concordia run`): open the project's window on
//! the main thread and play its main scene in it (window input into the play world, drawn from the
//! game camera; M2 2.5b.2b). [`LoopMode::Edit`] draws the edit world from the editor camera
//! instead; [`LoopMode::Bench`] measures input-to-photon of the engine alone. `concordia run` and
//! the player both run it; what each adds (file watching, the OS clipboard, a dev Engine API) is
//! the caller's.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use concordia_api::{Engine, EngineConfig, EngineHandle};
use concordia_core::id::SessionId;
use concordia_input::CursorMode;
use concordia_platform::{
    CursorIcon, Flow, NativeView, RunOptions, WindowApp, WindowDesc, WindowEvent, run_window,
};
use serde_json::{Value, json};

use crate::clipboard::{Clipboard, NoClipboard};
use crate::error::PlayError;
use crate::player::Player;

/// How often a playing window re-reads the cursor mode between events (M21 21.109).
const CURSOR_POLL: Duration = Duration::from_millis(100);

/// The longest the loop waits for the engine to stop after play ends.
pub(crate) const ENGINE_SHUTDOWN: Duration = Duration::from_secs(30);

/// The longest the bench waits for the window's first frame (pipelines and the scene upload
/// take seconds in a debug build).
const BENCH_WARM_UP: Duration = Duration::from_secs(30);

/// Makes the clipboard a player's text fields use (one per [`Player`] the loop builds).
pub type ClipboardFactory = fn() -> Box<dyn Clipboard>;

/// Runs once the engine is up, before the window opens; what it returns lives until the window
/// closes (a player's dev Engine API server).
pub type OnStart = Box<dyn FnOnce(&EngineHandle) -> Result<Box<dyn Any>, PlayError>>;

/// What the window does.
#[derive(Debug, Clone)]
pub enum LoopMode {
    /// Play the scene: window input reaches the play world, drawn from the game camera.
    Play,
    /// Show the edit world from the editor camera.
    Edit,
    /// Measure input-to-photon latency of the engine's own window (shows the edit world).
    Bench(LatencyBench),
}

/// The latency bench's settings.
#[derive(Debug, Clone)]
pub struct LatencyBench {
    out: PathBuf,
    frames: u32,
    hz: f64,
}

impl LatencyBench {
    /// `frames` camera moves paced to a `hz` display (1..=1000), written to `out`.
    pub fn new(out: PathBuf, frames: u32, hz: f64) -> Result<Self, PlayError> {
        if !(1.0..=1000.0).contains(&hz) || frames == 0 {
            return Err(PlayError::Failed(format!(
                "a latency bench needs a refresh rate of 1..=1000 Hz and at least one frame (got {hz} Hz, {frames} frames)"
            )));
        }
        Ok(Self { out, frames, hz })
    }
}

/// How to run the window.
pub struct GameLoop {
    /// The log prefix (`concordia run`, `concordia-player`).
    pub name: String,
    /// The window to open.
    pub window: WindowDesc,
    /// The scene to open first (`[scene] main`).
    pub scene: Option<String>,
    /// What the window does.
    pub mode: LoopMode,
    /// Close the window after this long (smoke tests).
    pub exit_after: Option<Duration>,
    /// The players' clipboard.
    pub clipboard: ClipboardFactory,
    /// Debug layers drawn over the game (development only; F3 hides them).
    pub debug_layers: Vec<String>,
    /// Runs once the engine is up (nothing by default).
    pub on_start: Option<OnStart>,
    /// Closes the window once true (nothing by default).
    pub stop: Option<Arc<AtomicBool>>,
}

impl GameLoop {
    /// Plays `scene` in `window`, with no clipboard and nothing on start.
    pub fn play(name: impl Into<String>, window: WindowDesc, scene: Option<String>) -> Self {
        Self {
            name: name.into(),
            window,
            scene,
            mode: LoopMode::Play,
            exit_after: None,
            clipboard: || Box::new(NoClipboard),
            debug_layers: Vec::new(),
            on_start: None,
            stop: None,
        }
    }
}

impl std::fmt::Debug for GameLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameLoop")
            .field("name", &self.name)
            .field("window", &self.window)
            .field("scene", &self.scene)
            .field("mode", &self.mode)
            .field("exit_after", &self.exit_after)
            .finish_non_exhaustive()
    }
}

/// Starts an engine from `config` and runs `game`'s window on this (the main) thread until it
/// closes; the engine stops before this returns.
pub fn run_game(config: EngineConfig, game: GameLoop) -> Result<(), PlayError> {
    let GameLoop {
        name,
        window,
        scene,
        mode,
        exit_after,
        clipboard,
        debug_layers,
        on_start,
        stop,
    } = game;
    let (handle, engine_thread) = Engine::new(config)?.spawn_with_thread();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| PlayError::Failed(format!("cannot start the async runtime: {e}")))?;
    let session = runtime.block_on(handle.open_session())?;
    if let Some(main) = &scene {
        runtime.block_on(handle.call(session, "scene.open", json!({ "path": main })))?;
    }
    let started = on_start.map(|start| start(&handle)).transpose()?;
    let plays = matches!(mode, LoopMode::Play);
    let bench = match mode {
        LoopMode::Bench(b) => Some(Bench {
            settings: b,
            done: Arc::new(AtomicBool::new(false)),
        }),
        _ => None,
    };
    // A backstop only: the bench closes the window itself when it is done.
    let exit_after = exit_after.or_else(|| {
        bench.as_ref().map(|b| {
            BENCH_WARM_UP
                + Duration::from_secs_f64(f64::from(b.settings.frames) / b.settings.hz + 6.0)
        })
    });
    let stop = bench.as_ref().map(|b| b.done.clone()).or(stop);
    let player = plays.then(|| Player::with_clipboard(false, clipboard()));
    let mut viewer = Viewer {
        name: name.clone(),
        handle,
        session,
        runtime,
        layer: None,
        size: (0, 0),
        bench,
        failure: None,
        player,
        clipboard,
        debug_layers,
    };
    let ran = run_window(&window, RunOptions { exit_after, stop }, &mut viewer);
    let failure = viewer.failure.take();
    // The engine, its render thread and the GPU's threads stop before the process exits: drivers'
    // exit handlers crash threads still inside them (seen with lavapipe).
    drop(started);
    drop(viewer);
    if !concordia_api::join_engine(engine_thread, ENGINE_SHUTDOWN) {
        eprintln!("{name}: the engine did not stop within {ENGINE_SHUTDOWN:?}");
    }
    ran.map_err(|e| PlayError::Failed(e.to_string()))?;
    failure.map_or(Ok(()), Err)
}

/// A running bench: its settings, and the flag that closes the window when it is done.
#[derive(Debug, Clone)]
struct Bench {
    settings: LatencyBench,
    done: Arc<AtomicBool>,
}

/// Draws the scene into the window (when the project renders) and runs the latency bench.
struct Viewer {
    name: String,
    handle: EngineHandle,
    session: SessionId,
    runtime: tokio::runtime::Runtime,
    #[cfg(target_os = "macos")]
    layer: Option<concordia_rhi_metal::ViewLayer>,
    #[cfg(not(target_os = "macos"))]
    layer: Option<()>,
    size: (u32, u32),
    bench: Option<Bench>,
    failure: Option<PlayError>,
    /// Plays the scene (absent in edit and bench modes).
    player: Option<Player>,
    clipboard: ClipboardFactory,
    debug_layers: Vec<String>,
}

impl Viewer {
    fn call(&self, method: &str, params: Value) -> Result<Value, PlayError> {
        Ok(self
            .runtime
            .block_on(self.handle.call(self.session, method, params))?)
    }

    /// Makes the window's content view the engine's viewport surface.
    #[cfg(target_os = "macos")]
    fn attach(&mut self, view: NativeView) -> Result<(), PlayError> {
        let NativeView::AppKit(view) = view else {
            return Err(PlayError::Failed(
                "a macOS window has an AppKit view".into(),
            ));
        };
        // SAFETY: the view belongs to the open window; the layer is kept until the viewer drops.
        let (layer, target) = unsafe { concordia_rhi_metal::layer_for_view(view) };
        self.layer = Some(layer);
        let attached = self.runtime.block_on(
            self.handle
                // SAFETY: the layer lives in `self.layer` for the rest of the run.
                .run(move |engine| unsafe { concordia_render::attach_surface(engine, target) }),
        );
        Ok(attached??)
    }

    /// Makes the window (X11 or Wayland) the engine's viewport surface, on Vulkan.
    #[cfg(not(target_os = "macos"))]
    fn attach(&mut self, view: NativeView) -> Result<(), PlayError> {
        let target = vulkan_target(view).ok_or_else(|| {
            PlayError::Failed("this window has no X11 or Wayland handle to draw into".into())
        })?;
        let attached = self.runtime.block_on(
            self.handle
                // SAFETY: the window outlives the surface: the viewer detaches it on
                // `WindowEvent::Closing`, which the platform sends before destroying the window.
                .run(move |engine| unsafe { concordia_render::attach_surface(engine, target) }),
        );
        attached??;
        self.layer = Some(());
        Ok(())
    }

    /// Releases the viewport surface before the platform destroys the window.
    fn detach(&mut self) {
        if self.layer.take().is_none() {
            return;
        }
        let detached = self
            .runtime
            .block_on(self.handle.run(concordia_render::detach_surface));
        if let Err(e) = detached
            .map_err(|e| e.message)
            .and_then(|r| r.map_err(|e| e.message))
        {
            eprintln!("{}: detaching the window surface failed: {e}", self.name);
        }
    }

    /// Draws the scene from the editor camera at the window's size.
    fn present(&self) -> Result<(), PlayError> {
        let (width, height) = self.size;
        let view = self.call("viewport.navigate", json!({}))?["view"].clone();
        self.call(
            "viewport.present",
            json!({"view": view, "width": width, "height": height}),
        )?;
        Ok(())
    }

    fn opened(
        &mut self,
        width: u32,
        height: u32,
        view: Option<NativeView>,
    ) -> Result<(), PlayError> {
        eprintln!("{}: window opened ({width}x{height} px)", self.name);
        self.size = (width.max(1), height.max(1));
        let (Some(view), true) = (view, renders(&self.handle, &self.runtime)) else {
            return Ok(());
        };
        self.attach(view)?;
        if let Some(player) = &mut self.player {
            *player = Player::with_clipboard(true, (self.clipboard)())
                .with_debug_layers(self.debug_layers.clone());
            self.runtime.block_on(self.handle.run(|engine| {
                concordia_render::set_frames_in_flight(
                    engine,
                    concordia_render::GAME_FRAMES_IN_FLIGHT,
                )
            }))??;
            return Ok(());
        }
        self.present()?;
        if let Some(bench) = self.bench.clone() {
            let (handle, name) = (self.handle.clone(), self.name.clone());
            std::thread::spawn(move || {
                match latency_bench(&handle, &bench.settings) {
                    Ok(frames) => eprintln!("{name}: latency bench wrote {frames} frames"),
                    Err(e) => eprintln!("{name}: latency bench failed: {e}"),
                }
                bench.done.store(true, Ordering::Release);
            });
        }
        Ok(())
    }

    /// Tells the renderer the screen's refresh rate, for even frame pacing.
    fn refresh(&self, hz: f64) -> Result<(), PlayError> {
        let told = self.runtime.block_on(
            self.handle
                .run(move |engine| concordia_render::set_display_refresh(engine, hz)),
        );
        Ok(told??)
    }

    /// Hands `event` to the player, through the engine handle.
    fn play(&mut self, event: &WindowEvent) -> Result<(), PlayError> {
        let Some(player) = &mut self.player else {
            return Ok(());
        };
        let (handle, session, runtime) = (&self.handle, self.session, &self.runtime);
        let mut api =
            |method: &str, params: Value| runtime.block_on(handle.call(session, method, params));
        if matches!(event, WindowEvent::Opened { .. }) {
            eprintln!("{}: playing the main scene", self.name);
        }
        Ok(player.event(event, &mut api)?)
    }

    /// One event while playing.
    fn play_event(&mut self, event: WindowEvent) -> Flow {
        let opened = match &event {
            WindowEvent::Opened {
                width,
                height,
                view,
                ..
            } => self.opened(*width, *height, *view),
            WindowEvent::DisplayRefresh { hz } if self.layer.is_some() => self.refresh(*hz),
            _ => Ok(()),
        };
        let result = opened.and_then(|()| self.play(&event));
        match (result, event) {
            (Err(failure), _) => {
                self.failure = Some(failure);
                Flow::Exit
            }
            (Ok(()), WindowEvent::CloseRequested) => Flow::Exit,
            (Ok(()), _) => Flow::Continue,
        }
    }

    /// One event while showing the edit world.
    fn view_event(&mut self, event: WindowEvent) -> Flow {
        let result = match event {
            WindowEvent::Opened {
                width,
                height,
                view,
                ..
            } => self.opened(width, height, view),
            WindowEvent::Resized { width, height } if self.layer.is_some() => {
                self.size = (width.max(1), height.max(1));
                self.present()
            }
            WindowEvent::CloseRequested => return Flow::Exit,
            _ => Ok(()),
        };
        match result {
            Ok(()) => Flow::Continue,
            Err(failure) => {
                self.failure = Some(failure);
                Flow::Exit
            }
        }
    }
}

impl WindowApp for Viewer {
    fn event(&mut self, event: WindowEvent) -> Flow {
        if event == WindowEvent::Closing {
            self.detach();
            return Flow::Exit;
        }
        match self.player.is_some() {
            true => self.play_event(event),
            false => self.view_event(event),
        }
    }

    fn cursor(&self) -> CursorIcon {
        self.player
            .as_ref()
            .map_or(CursorIcon::Arrow, Player::cursor)
    }

    fn cursor_mode(&self) -> CursorMode {
        self.player
            .as_ref()
            .map_or(CursorMode::Visible, Player::cursor_mode)
    }

    fn idle(&mut self) -> Option<Duration> {
        let player = self.player.as_mut()?;
        let (handle, session, runtime) = (&self.handle, self.session, &self.runtime);
        let mut api =
            |method: &str, params: Value| runtime.block_on(handle.call(session, method, params));
        player.poll(&mut api);
        Some(CURSOR_POLL)
    }
}

/// The Vulkan surface target for a Linux window (`None` for an AppKit view, which Metal draws
/// into through its own layer).
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn vulkan_target(view: NativeView) -> Option<concordia_rhi::SurfaceTarget> {
    use concordia_rhi::SurfaceTarget as T;
    match view {
        NativeView::AppKit(_) => None,
        NativeView::Xlib { display, window } => Some(T::Xlib { display, window }),
        NativeView::Xcb { connection, window } => Some(T::Xcb { connection, window }),
        NativeView::Wayland { display, surface } => Some(T::Wayland { display, surface }),
    }
}

/// Whether the project has the render module (`[render]`).
fn renders(handle: &EngineHandle, runtime: &tokio::runtime::Runtime) -> bool {
    runtime
        .block_on(handle.run(|engine| engine.methods().get("viewport.present").is_some()))
        .unwrap_or(false)
}

/// Orbits the camera once per display refresh through the engine's viewport control (the same
/// path the editor's native input takes), then writes `viewport.stats` to `bench.out`.
fn latency_bench(handle: &EngineHandle, bench: &LatencyBench) -> Result<usize, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let control = runtime
        .block_on(handle.run(concordia_render::viewport_control))
        .map_err(|e| e.message)?
        .map_err(|e| e.message)?;
    let session = runtime
        .block_on(handle.open_session())
        .map_err(|e| e.message)?;
    let call = |method: &str, params: Value| {
        runtime
            .block_on(handle.call(session, method, params))
            .map_err(|e| e.message)
    };
    // Until the window is on screen, frames find no drawable and are dropped; keep asking for
    // one (a still camera) and measure only once the window has shown a frame.
    wait_for(BENCH_WARM_UP, || {
        control
            .navigate(&concordia_render::ViewportNavigateParams::default())
            .map_err(|e| e.message)?;
        Ok(submitted(&call("viewport.stats", json!({}))?) > 0)
    })?;
    call("viewport.stats", json!({"clear": true}))?;
    let period = Duration::from_secs_f64(1.0 / bench.hz);
    let mut next = Instant::now();
    for i in 1..=u64::from(bench.frames) {
        next += period;
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        let params = concordia_render::ViewportNavigateParams {
            orbit: Some([3.0, 0.0]),
            seq: Some(i),
            input_time_ms: Some(unix_ms()),
            ..Default::default()
        };
        control.navigate(&params).map_err(|e| e.message)?;
    }
    // Let the last frames reach the display before reading the log.
    wait_for(Duration::from_secs(5), || {
        Ok(presented(&call("viewport.stats", json!({}))?) >= bench.frames as usize)
    })
    .ok();
    let stats = call("viewport.stats", json!({}))?;
    let frames = stats["frames"].as_array().map_or(0, Vec::len);
    let report = json!({"version": 1, "hz": bench.hz, "frames": stats["frames"]});
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(&bench.out, text).map_err(|e| e.to_string())?;
    Ok(frames)
}

/// Polls `done` every 50 ms until it holds, failing after `limit`.
fn wait_for(limit: Duration, mut done: impl FnMut() -> Result<bool, String>) -> Result<(), String> {
    let start = Instant::now();
    while !done()? {
        if start.elapsed() > limit {
            return Err(format!("no frame reached the window within {limit:?}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// How many logged frames have `field` set.
fn frames_with(stats: &Value, field: &str) -> usize {
    stats["frames"]
        .as_array()
        .map_or(0, |f| f.iter().filter(|f| !f[field].is_null()).count())
}

/// How many logged frames were submitted to the GPU.
fn submitted(stats: &Value) -> usize {
    frames_with(stats, "submitted_ms")
}

/// How many logged frames reached the display.
fn presented(stats: &Value) -> usize {
    frames_with(stats, "presented_ms")
}

fn unix_ms() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_rhi::SurfaceTarget;
    use std::ptr::NonNull;

    /// Linux windows become Vulkan surface targets; AppKit views go through a Metal layer instead.
    #[test]
    fn linux_native_views_become_vulkan_surface_targets() {
        let (a, b) = (
            NonNull::<std::ffi::c_void>::dangling(),
            NonNull::new(8usize as *mut std::ffi::c_void).unwrap(),
        );
        assert_eq!(
            vulkan_target(NativeView::Xlib {
                display: a,
                window: 9
            }),
            Some(SurfaceTarget::Xlib {
                display: a,
                window: 9
            })
        );
        assert_eq!(
            vulkan_target(NativeView::Xcb {
                connection: a,
                window: 9
            }),
            Some(SurfaceTarget::Xcb {
                connection: a,
                window: 9
            })
        );
        assert_eq!(
            vulkan_target(NativeView::Wayland {
                display: a,
                surface: b
            }),
            Some(SurfaceTarget::Wayland {
                display: a,
                surface: b
            })
        );
        assert_eq!(vulkan_target(NativeView::AppKit(a)), None);
    }

    /// A bench needs a refresh rate in 1..=1000 Hz and at least one frame.
    #[test]
    fn latency_bench_settings_are_checked() {
        let out = PathBuf::from("bench.json");
        assert!(LatencyBench::new(out.clone(), 60, 120.0).is_ok());
        assert!(LatencyBench::new(out.clone(), 0, 120.0).is_err());
        assert!(LatencyBench::new(out.clone(), 60, 0.5).is_err());
        assert!(LatencyBench::new(out, 60, f64::NAN).is_err());
    }
}
