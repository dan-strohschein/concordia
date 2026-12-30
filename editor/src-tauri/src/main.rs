//! `concordia-editor [--project <dir>] [--smoke-test [--smoke-key <digit>]] [--bench <out.json> [--bench-entities N]
//! [--bench-frames N]]`: the editor window over an in-process engine.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use concordia_editor::EngineHost;
use concordia_editor::import_picker;
use concordia_editor::launcher_commands::{self as launcher, LauncherState};
use concordia_editor::projects;
use concordia_editor::scene_picker::{self, ScenePicker};
use concordia_editor::startup::{self, EngineStatus, HostSlot};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

/// Set once the page has reported its viewport slot (the UI is up).
struct Shell {
    slot_seen: AtomicBool,
    /// The latest slot, in physical pixels (width, height).
    slot_px: std::sync::Mutex<(u32, u32)>,
    /// The latest slot height in points (for panning).
    slot_height: std::sync::Mutex<f64>,
    /// The latest slot size in points (for gizmo drags).
    slot_size: std::sync::Mutex<(f64, f64)>,
    /// Where `--bench` writes its report.
    bench_out: Option<PathBuf>,
    bench_entities: usize,
    /// The display's refresh rate (set once the window is up).
    display_hz: std::sync::Mutex<Option<f64>>,
}

/// The display refresh rate for the bench (WebKit caps requestAnimationFrame at 60 Hz).
#[tauri::command]
fn bench_display_hz(shell: tauri::State<'_, Arc<Shell>>) -> Option<f64> {
    shell.display_hz.lock().ok().and_then(|hz| *hz)
}

/// Presents an orbit straight from Rust (no web layer): the bench's baseline.
#[tauri::command]
async fn bench_native_orbit(
    frames: usize,
    slot: tauri::State<'_, Arc<HostSlot>>,
    shell: tauri::State<'_, Arc<Shell>>,
) -> Result<(), String> {
    if !(1..=10_000).contains(&frames) {
        return Err(format!("frames must be 1..=10000, got {frames}"));
    }
    let (host, (width, height)) = (
        slot.host()?,
        *shell.slot_px.lock().map_err(|e| e.to_string())?,
    );
    tauri::async_runtime::spawn_blocking(move || {
        let session = host.session()?;
        for (i, view) in concordia_editor::bench::orbit_views(frames).enumerate() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            session.call(
                "viewport.present",
                serde_json::json!({"view": view, "width": width, "height": height, "seq": i + 1, "input_time_ms": now.as_secs_f64() * 1000.0}),
            )?;
            // Like a native UI: the next camera goes once the render thread has taken this one.
            concordia_editor::bench::wait_until_submitted(&session, i as u64 + 1)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Native input's `viewport.stats` tags start here, apart from the page's.
#[cfg(target_os = "macos")]
const NATIVE_SEQ_BASE: u64 = 1 << 32;

/// Applies viewport gestures in order: camera moves (merging any that queued up) go straight to
/// the engine camera and the page gets each new view; gizmo steps edit as `human:local`.
#[cfg(target_os = "macos")]
fn navigation_worker(
    host: &EngineHost,
    control: &concordia_render::ViewportControl,
    shell: &Shell,
    app: &tauri::AppHandle,
    queue: &std::sync::mpsc::Receiver<(concordia_editor::input::Action, f64)>,
) {
    use concordia_editor::input::Action;
    let Ok(human) = host.session_as("human:local") else {
        return eprintln!("concordia-editor: native input has no engine session");
    };
    use tauri::Emitter;
    let mut seq = NATIVE_SEQ_BASE;
    let mut pending: Option<(Action, f64)> = None;
    // Views for the page's overlays, at most every 16 ms (the page draws at 60 Hz).
    let mut views = concordia_editor::input::Throttle::new(Duration::from_millis(16));
    loop {
        let next = match pending.take() {
            Some(next) => next,
            None if views.has_pending() => match queue.recv_timeout(Duration::from_millis(16)) {
                Ok(next) => next,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(view) = views.flush() {
                        let _ = app.emit("viewport-view", view);
                    }
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            },
            None => match queue.recv() {
                Ok(next) => next,
                Err(_) => return,
            },
        };
        let (mut action, mut earliest) = next;
        // Merge what queued up behind it, as long as it is the same kind of step.
        while let Ok((more, at)) = queue.try_recv() {
            match merge(&action, &more) {
                Some(merged) => {
                    action = merged;
                    earliest = earliest.min(at);
                }
                None => {
                    pending = Some((more, at));
                    break;
                }
            }
        }
        seq += 1;
        let input_time_ms = concordia_editor::native::uptime_to_unix_ms(earliest);
        match action {
            Action::Nav(nav) => {
                if let Some(view) = navigate(control, shell, nav, seq, input_time_ms)
                    && let Some(view) = views.offer(view, Instant::now())
                {
                    let _ = app.emit("viewport-view", view);
                }
            }
            Action::Gizmo(step) => gizmo(&human, shell, step, seq, input_time_ms),
        }
    }
}

/// Two queued steps as one, if they combine (camera moves add; gizmo moves keep the latest).
#[cfg(target_os = "macos")]
fn merge(
    a: &concordia_editor::input::Action,
    b: &concordia_editor::input::Action,
) -> Option<concordia_editor::input::Action> {
    use concordia_editor::input::{Action, GizmoStep};
    match (a, b) {
        (Action::Nav(a), Action::Nav(b)) => Some(Action::Nav(a.merge(*b))),
        (Action::Gizmo(GizmoStep::Move { .. }), Action::Gizmo(GizmoStep::Move { .. })) => {
            Some(b.clone())
        }
        _ => None,
    }
}

#[cfg(target_os = "macos")]
/// Moves the camera; returns the new view for the page.
fn navigate(
    control: &concordia_render::ViewportControl,
    shell: &Shell,
    nav: concordia_editor::input::Nav,
    seq: u64,
    input_time_ms: f64,
) -> Option<concordia_render::View> {
    let height = shell.slot_height.lock().map_or(360.0, |h| *h).max(1.0) as f32;
    let params = concordia_render::ViewportNavigateParams {
        orbit: nav.orbit,
        pan: nav.pan,
        zoom: nav.zoom,
        height: Some(height),
        seq: Some(seq),
        input_time_ms: Some(input_time_ms),
        ..Default::default()
    };
    // Straight to the render thread: a busy engine thread never delays the camera.
    control
        .navigate(&params)
        .inspect_err(|e| eprintln!("concordia-editor: navigation: {}", e.message))
        .ok()
}

#[cfg(target_os = "macos")]
fn gizmo(
    human: &concordia_editor::ShellSession<'_>,
    shell: &Shell,
    step: concordia_editor::input::GizmoStep,
    seq: u64,
    input_time_ms: f64,
) {
    use concordia_editor::input::GizmoStep;
    let (width, height) = shell.slot_size.lock().map_or((640.0, 360.0), |s| *s);
    let params = match step {
        GizmoStep::Begin { entity, axis, x, y } => {
            serde_json::json!({"action": "begin", "entity": entity, "axis": axis, "x": x, "y": y})
        }
        GizmoStep::Move { x, y } => serde_json::json!({
            "action": "move", "x": x, "y": y, "width": width, "height": height,
            "seq": seq, "input_time_ms": input_time_ms,
        }),
        GizmoStep::End => serde_json::json!({"action": "end"}),
    };
    if let Err(e) = human.call("viewport.gizmo", params) {
        eprintln!("concordia-editor: gizmo: {e}");
    }
}

/// Drags across the viewport with synthetic native mouse events, one step per display refresh
/// (the native-input bench).
#[cfg(target_os = "macos")]
#[tauri::command]
async fn bench_native_drag(
    frames: usize,
    from: Option<[f64; 2]>,
    alt: Option<bool>,
    shell: tauri::State<'_, Arc<Shell>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use concordia_editor::native::{DragStep, post_drag};
    if !(1..=10_000).contains(&frames) {
        return Err(format!("frames must be 1..=10000, got {frames}"));
    }
    let hz = shell
        .display_hz
        .lock()
        .ok()
        .and_then(|h| *h)
        .unwrap_or(60.0);
    tauri::async_runtime::spawn_blocking(move || {
        let alt = alt.unwrap_or(true);
        let post = |step| {
            app.run_on_main_thread(move || post_drag(step, from, alt))
                .map_err(|e| e.to_string())
        };
        post(DragStep::Down)?;
        // Absolute deadlines: a fixed sleep per step drifts (it ran at ~100 Hz, not 120).
        let (period, mut next) = (Duration::from_secs_f64(1.0 / hz), Instant::now());
        for i in 1..=frames {
            next += period;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            post(DragStep::Move(3.0 * i as f64))?;
        }
        post(DragStep::Up(3.0 * frames as f64))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn bench_native_drag() -> Result<(), String> {
    Err("native viewport input is macOS-only in M1".into())
}

/// Prints the bench's current stage (progress for whoever runs it).
#[tauri::command]
fn bench_progress(stage: String) {
    println!("BENCH stage {stage}");
}

/// Writes the bench report (with the run's settings and process memory) and exits.
#[tauri::command]
fn bench_report(
    report: String,
    shell: tauri::State<'_, Arc<Shell>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let out = shell.bench_out.as_ref().ok_or("not in bench mode")?;
    let ui: serde_json::Value = serde_json::from_str(&report).map_err(|e| e.to_string())?;
    let failed = ui.get("error").is_some();
    let full = serde_json::json!({
        "version": 1,
        "entities_added": shell.bench_entities,
        "editor_rss_mb": concordia_editor::bench::rss_mb(std::process::id()),
        "ui": ui,
    });
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(
        out,
        serde_json::to_string_pretty(&full).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!(
        "BENCH {} {}",
        if failed { "failed" } else { "ok" },
        out.display()
    );
    app.exit(i32::from(failed));
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tauri::command]
fn slot_rect(
    rect: concordia_editor::native::SlotRect,
    window: tauri::WebviewWindow,
    shell: tauri::State<'_, Arc<Shell>>,
) -> Result<(), String> {
    rect.validate()?;
    if let Ok(mut h) = shell.slot_height.lock() {
        *h = rect.height;
    }
    if let Ok(mut size) = shell.slot_size.lock() {
        *size = (rect.width, rect.height);
    }
    if let Ok(mut px) = shell.slot_px.lock() {
        *px = (
            (rect.width * rect.scale).round() as u32,
            (rect.height * rect.scale).round() as u32,
        );
    }
    shell.slot_seen.store(true, Ordering::SeqCst);
    window
        .run_on_main_thread(move || concordia_editor::native::place(rect))
        .map_err(|e| e.to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[tauri::command]
fn slot_rect() -> Result<(), String> {
    Err("the native viewport is built for macOS and Linux".into())
}

/// Shows or hides the native view while another workspace tab shows (ADR-0381).
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tauri::command]
fn slot_visible(visible: bool, window: tauri::WebviewWindow) -> Result<(), String> {
    window
        .run_on_main_thread(move || concordia_editor::native::set_visible(visible))
        .map_err(|e| e.to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[tauri::command]
fn slot_visible() -> Result<(), String> {
    Err("the native viewport is built for macOS and Linux".into())
}

/// Makes GTK open on X11 when the shell chose X11: without `WAYLAND_DISPLAY`, GTK would still try
/// Wayland's default socket and, on a desktop, open there, and the native viewport's setup would
/// fail (under `xvfb-run` on a Wayland desktop; M8 8.12c). Call before GTK starts.
#[cfg(target_os = "linux")]
fn pin_gdk_backend() {
    let var = |name: &str| std::env::var(name).ok();
    if concordia_editor::native::x11_session(
        var("GDK_BACKEND").as_deref(),
        var("WAYLAND_DISPLAY").as_deref(),
        var("DISPLAY").as_deref(),
    ) {
        gtk::gdk::set_allowed_backends("x11");
    }
}

/// This platform's and session's native features (`GDK_BACKEND`, `WAYLAND_DISPLAY`, `DISPLAY`).
fn native_support() -> concordia_editor::native::NativeSupport {
    use concordia_editor::native::{support, x11_session};
    let var = |name: &str| std::env::var(name).ok();
    let x11 = x11_session(
        var("GDK_BACKEND").as_deref(),
        var("WAYLAND_DISPLAY").as_deref(),
        var("DISPLAY").as_deref(),
    );
    support(std::env::consts::OS, x11)
}

/// Gives macOS native input the camera and gizmo, and starts the navigation worker.
#[cfg(target_os = "macos")]
fn native_input(
    host: &Arc<EngineHost>,
    engine: &concordia_api::EngineHandle,
    shell: &Arc<Shell>,
    app: &tauri::AppHandle,
) -> Result<(), String> {
    let control = host
        .runtime()
        .block_on(engine.run(concordia_render::viewport_control))
        .map_err(|e| e.message)?
        .map_err(|e| e.message)?;
    let (moves, queue) = std::sync::mpsc::channel();
    concordia_editor::native::install_input(move |action, at| {
        let _ = moves.send((action, at));
    });
    // Presses grab the gizmo where the engine draws it (ADR-0047).
    let (hit_control, hit_shell) = (control.clone(), shell.clone());
    concordia_editor::native::set_hit_test(Box::new(move |x, y| {
        let (w, h) = hit_shell.slot_size.lock().map_or((0.0, 0.0), |s| *s);
        hit_control
            .gizmo_hit(x as f32, y as f32, w as f32, h as f32)
            .map(|(entity, axis)| (entity.to_string(), format!("{axis:?}")))
    }));
    let (host, worker_shell, app) = (host.clone(), shell.clone(), app.clone());
    std::thread::Builder::new()
        .name("concordia-navigation".into())
        .spawn(move || navigation_worker(&host, &control, &worker_shell, &app, &queue))
        .map_err(|e| e.to_string())?;
    if let Ok(mut hz) = shell.display_hz.lock() {
        *hz = concordia_editor::native::display_hz();
    }
    Ok(())
}

/// Detaches the engine's surface before GTK destroys the window it presents into.
#[cfg(target_os = "linux")]
fn detach_before_window_goes(
    host: &Arc<EngineHost>,
    window: &tauri::WebviewWindow,
) -> Result<(), String> {
    let host = host.clone();
    concordia_editor::native::before_window_goes(window, move || {
        let Some(engine) = host.handle() else { return };
        match host
            .runtime()
            .block_on(engine.run(concordia_render::detach_surface))
        {
            Ok(Ok(())) => println!("VIEWPORT detached"),
            Ok(Err(e)) | Err(e) => {
                eprintln!("concordia-editor: detaching the viewport: {}", e.message)
            }
        }
    })
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    #[cfg(target_os = "linux")]
    pin_gdk_backend();
    let args: Vec<String> = std::env::args().collect();
    // Without --project the editor opens on its start screen (ADR-0382).
    let project = arg(&args, "--project").map(PathBuf::from);
    let wait_for = match arg(&args, "--wait-for-pid").map(|p| p.parse::<u32>()) {
        Some(Ok(pid)) => Some(pid),
        Some(Err(_)) => {
            eprintln!("concordia-editor: --wait-for-pid takes a process id");
            std::process::exit(2);
        }
        None => None,
    };
    let smoke = args.iter().any(|a| a == "--smoke-test");
    let smoke_key = arg(&args, "--smoke-key").and_then(|k| k.chars().next());
    let bench_out = arg(&args, "--bench").map(PathBuf::from);
    let number =
        |name: &str, default: usize| arg(&args, name).map_or(Ok(default), |v| v.parse::<usize>());
    let (Ok(bench_entities), Ok(bench_frames)) =
        (number("--bench-entities", 0), number("--bench-frames", 240))
    else {
        eprintln!("concordia-editor: --bench-entities and --bench-frames take a number");
        std::process::exit(2);
    };
    let log = concordia_core::log::init(&concordia_core::log::LogConfig::from_env()).ok();
    let label = project.as_deref().map(project_label).unwrap_or_default();
    let slot = Arc::new(match project {
        Some(_) => HostSlot::starting(label.clone()),
        None => HostSlot::without_project(),
    });
    let init =
        concordia_editor::startup_script(&label, bench_out.is_some().then_some(bench_frames));
    let bench = bench_out.is_some();
    let shell = Arc::new(Shell {
        slot_seen: AtomicBool::new(false),
        slot_px: std::sync::Mutex::new((640, 360)),
        slot_height: std::sync::Mutex::new(360.0),
        slot_size: std::sync::Mutex::new((640.0, 360.0)),
        bench_out,
        bench_entities,
        display_hz: std::sync::Mutex::new(None),
    });
    let start = project.clone().map(|project| EngineStart {
        project,
        wait_for,
        log: log.as_ref().map(|l| l.ring().clone()),
        bench_entities,
        slot: slot.clone(),
        shell: shell.clone(),
    });
    // The launcher and scene picker work in the project (the start screen has none: the folder
    // the editor started in).
    let root = project.clone().unwrap_or_else(|| PathBuf::from("."));
    let (slot_setup, shell_setup) = (slot.clone(), shell.clone());
    let result = tauri::Builder::default()
        .manage(shell)
        .manage(slot)
        .manage(LauncherState::new(&root))
        .manage(ScenePicker::new(&root))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            launcher::launcher_detect,
            launcher::launcher_open_terminal,
            launcher::launcher_run,
            launcher::launcher_stop,
            scene_picker::pick_scene,
            scene_picker::pick_image,
            import_picker::pick_import_source,
            startup::engine_status,
            projects::pick_project,
            set_nav_settings,
            projects::switch_project,
            slot_rect,
            slot_visible,
            bench_native_orbit,
            bench_progress,
            bench_native_drag,
            bench_display_hz,
            bench_report
        ])
        .setup(move |app| {
            // The window opens at once on the page's loading screen; the engine starts behind it.
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Concordia")
                    .inner_size(1400.0, 900.0)
                    .transparent(true)
                    .background_color(window_background())
                    .initialization_script(&init)
                    // The page's own drag and drop (FileSystem dock → viewport); no OS file drops yet.
                    .disable_drag_drop_handler()
                    .build()?;
            if let Some(start) = start {
                start.spawn(app.handle().clone())?;
            }
            if smoke {
                let (slot, shell, handle) = (
                    slot_setup.clone(),
                    shell_setup.clone(),
                    app.handle().clone(),
                );
                std::thread::spawn(move || {
                    let tested = wait_for_host(&slot).and_then(|h| {
                        let report = smoke_test(&h, &shell)?;
                        match smoke_key {
                            Some(key) => {
                                Ok(format!("{report} {}", smoke_key_test(&h, &handle, key)?))
                            }
                            None => Ok(report),
                        }
                    });
                    let code = match tested {
                        Ok(report) => {
                            println!("SMOKE ok {report}");
                            0
                        }
                        Err(e) => {
                            eprintln!("SMOKE failed: {e}");
                            1
                        }
                    };
                    // Close the window first, so its viewport detaches as when a person closes it.
                    if let Some(window) = handle.get_webview_window("main") {
                        let _ = window.destroy();
                    }
                    handle.exit(code);
                });
            }
            #[cfg(target_os = "macos")]
            if std::env::var_os("CONCORDIA_EDITOR_PRINT_WINDOW").is_some() {
                println!(
                    "EDITOR_WINDOW {}",
                    concordia_editor::native::window_number().unwrap_or(-1)
                );
            }
            if bench {
                // WebKit pauses requestAnimationFrame in occluded windows; keep the bench visible.
                let _ = window.set_always_on_top(true);
            }
            let _ = window.set_focus();
            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("concordia-editor: {e}");
        std::process::exit(1);
    }
}

/// The user's viewport navigation settings (ADR-0383), for the native input. On other platforms
/// the page applies them itself.
#[tauri::command]
fn set_nav_settings(
    app: tauri::AppHandle,
    settings: concordia_editor::input::NavSettings,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    app.run_on_main_thread(move || concordia_editor::native::set_nav_settings(settings))
        .map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let _ = (app, settings);
    Ok(())
}

/// The window's background colour, opaque (the page above it stays transparent).
fn window_background() -> tauri::window::Color {
    let [r, g, b] = concordia_editor::WINDOW_BACKGROUND;
    tauri::window::Color(r, g, b, 255)
}

/// The project's name for the loading screen: its folder's.
fn project_label(project: &std::path::Path) -> String {
    let path = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_owned());
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// What starting the engine behind the loading screen needs (M18 18.12).
struct EngineStart {
    project: PathBuf,
    /// The editor this one replaces (a project switch): its engine must be gone first.
    wait_for: Option<u32>,
    log: Option<Arc<concordia_core::log::LogRing>>,
    bench_entities: usize,
    slot: Arc<HostSlot>,
    shell: Arc<Shell>,
}

impl EngineStart {
    /// Starts the engine on its own thread; the slot turns ready (or failed) when it is done.
    fn spawn(self, app: tauri::AppHandle) -> std::io::Result<()> {
        std::thread::Builder::new()
            .name("concordia-engine-start".into())
            .spawn(move || match self.start(&app) {
                Ok((host, native)) => {
                    if let Err(e) = self.slot.ready(host, native) {
                        self.slot.failed(e);
                    }
                }
                Err(e) => {
                    eprintln!("concordia-editor: {e}");
                    self.slot.failed(e);
                }
            })
            .map(|_| ())
    }

    /// The started engine, with the native view attached when the shell presents natively.
    fn start(
        &self,
        app: &tauri::AppHandle,
    ) -> Result<(Arc<EngineHost>, concordia_editor::native::NativeSupport), String> {
        if let Some(pid) = self.wait_for
            && !projects::wait_for_exit(pid, Duration::from_secs(30))
        {
            return Err(format!(
                "the previous editor (process {pid}) is still running"
            ));
        }
        let host = Arc::new(
            EngineHost::start_with_log(&self.project, self.log.clone())
                .map_err(|e| e.to_string())?,
        );
        if self.bench_entities > 0 {
            concordia_editor::bench::add_entities(&host, self.bench_entities)
                .map_err(|e| format!("bench scene: {e}"))?;
        }
        if !host.is_host() {
            eprintln!(
                "concordia-editor: attached to the project's engine ({}); the viewport renders in the page",
                host.host_description()
            );
        }
        // The native viewport needs the engine in this process; attached, the page renders it.
        let native = match host.is_host() {
            true => native_support(),
            false => concordia_editor::native::NativeSupport::NONE,
        };
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if native.viewport {
            let (done, wait) = std::sync::mpsc::channel();
            let (h, s, a) = (host.clone(), self.shell.clone(), app.clone());
            app.run_on_main_thread(move || {
                let _ = done.send(attach_native(&a, &h, &s));
            })
            .map_err(|e| e.to_string())?;
            wait.recv().map_err(|e| e.to_string())??;
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let _ = app;
        Ok((host, native))
    }
}

/// Installs the native view in the window and points the engine's surface at it (main thread).
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn attach_native(
    app: &tauri::AppHandle,
    host: &Arc<EngineHost>,
    shell: &Arc<Shell>,
) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or("the editor window is gone")?;
    let Some(engine) = host.handle() else {
        return Ok(());
    };
    let target = concordia_editor::native::install(&window)?;
    #[cfg(target_os = "macos")]
    native_input(host, engine, shell, app)?;
    #[cfg(target_os = "linux")]
    {
        let _ = shell;
        detach_before_window_goes(host, &window)?;
    }
    let attached = host.runtime().block_on(engine.run(move |engine| {
        // SAFETY: the native view outlives the surface: macOS keeps its layer in the native
        // thread-local for the life of the app, and Linux detaches before GTK destroys the
        // window holding the child (`detach_before_window_goes`).
        unsafe { concordia_render::attach_surface(engine, target) }.map_err(|e| e.message)
    }));
    attached.map_err(|e| e.message)?
}

/// The engine once the slot is ready; an error if it failed or took over two minutes.
fn wait_for_host(slot: &HostSlot) -> Result<Arc<EngineHost>, String> {
    let start = Instant::now();
    loop {
        match slot.status() {
            EngineStatus::Ready { .. } => return slot.host(),
            EngineStatus::Failed { error } => return Err(error),
            EngineStatus::NoProject => return Err("no project is open".into()),
            EngineStatus::Starting { .. } if start.elapsed() > Duration::from_secs(120) => {
                return Err("the engine did not start within two minutes".into());
            }
            EngineStatus::Starting { .. } => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Waits for the UI, presents 10 frames into the native viewport, and checks a capture of the
/// same view is not blank.
fn smoke_test(host: &EngineHost, shell: &Shell) -> Result<String, String> {
    let start = Instant::now();
    while !shell.slot_seen.load(Ordering::SeqCst) {
        if start.elapsed() > Duration::from_secs(30) {
            return Err("the editor UI never reported its viewport".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let view = serde_json::json!({"eye": [7.0, 6.0, 10.0], "target": [0.0, 1.0, 0.0], "projection": {"Perspective": {"fov_y": 0.9, "near": 0.1, "far": 200.0}}});
    // The slot's size, as the page presents it: a native window (X11) is exactly that size.
    let (width, height) = shell.slot_px.lock().map_or((640, 360), |px| *px);
    let mut presented = 0;
    for _ in 0..30 {
        if presented == 10 {
            break;
        }
        let r = host.call(
            "viewport.present",
            serde_json::json!({"view": view, "width": width, "height": height}),
        )?;
        presented += usize::from(r["presented"] == true);
    }
    if presented < 10 {
        return Err(format!("only {presented} frames queued"));
    }
    let start = Instant::now();
    let rendered = loop {
        let stats = host.call("viewport.stats", serde_json::json!({}))?;
        let rendered = stats["frames"].as_array().map_or(0, |f| {
            f.iter().filter(|f| !f["submitted_ms"].is_null()).count()
        });
        // Every shader may compile first, on a slow virtual GPU.
        if rendered > 0 || start.elapsed() > Duration::from_secs(60) {
            break rendered;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if rendered == 0 {
        return Err("no viewport frame was rendered".into());
    }
    let capture = host.call(
        "capture.screenshot",
        serde_json::json!({"view": view, "width": 64, "height": 36}),
    )?;
    let colors = distinct_colors(capture["image"]["data_base64"].as_str().unwrap_or(""))?;
    if colors < 8 {
        return Err(format!("the capture is nearly uniform ({colors} colors)"));
    }
    Ok(format!(
        "queued={presented} rendered={rendered} capture_colors={colors}"
    ))
}

/// Plays, clicks in the picture and presses `key` with native events; the game must answer with
/// new entities (the M23 test room's number keys do).
#[cfg(target_os = "macos")]
fn smoke_key_test(host: &EngineHost, app: &tauri::AppHandle, key: char) -> Result<String, String> {
    use concordia_editor::native::{DragStep, post_digit, post_drag};
    let window = app.get_webview_window("main").ok_or("no window")?;
    window.set_focus().map_err(|e| e.to_string())?;
    // The page's own Play button: the page only follows what it started.
    window
        .eval("document.querySelector('[aria-label=\"Run\"] button[aria-label=\"Play\"]').click()")
        .map_err(|e| e.to_string())?;
    let count = || {
        let ask = serde_json::json!({"with": ["Transform"], "world": "play"});
        let found = host.call("query.run", ask).ok()?;
        found["rows"].as_array().map(Vec::len)
    };
    let before = wait_until(count).ok_or("the game never started")?;
    // The page hears the answer to Play just after the engine does.
    std::thread::sleep(Duration::from_millis(500));
    let main = |act: fn(char), key| {
        app.run_on_main_thread(move || act(key))
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(100));
        Ok::<_, String>(())
    };
    main(|_| post_drag(DragStep::Down, None, false), key)?;
    main(|_| post_drag(DragStep::Up(0.0), None, false), key)?;
    main(|key| _ = post_digit(key, true), key)?;
    main(|key| _ = post_digit(key, false), key)?;
    let after = wait_until(|| count().filter(|n| *n > before))
        .ok_or_else(|| format!("the game never heard {key}"))?;
    Ok(format!("key_{key}_entities={before}->{after}"))
}

#[cfg(not(target_os = "macos"))]
fn smoke_key_test(_: &EngineHost, _: &tauri::AppHandle, _: char) -> Result<String, String> {
    Err("--smoke-key needs macOS".into())
}

/// Asks every 50 ms until there is an answer, for ten seconds.
#[cfg(target_os = "macos")]
fn wait_until<T>(ask: impl Fn() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Some(found) = ask() {
            return Some(found);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

fn distinct_colors(png_base64: &str) -> Result<usize, String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(png_base64)
        .map_err(|e| e.to_string())?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .map_err(|e| e.to_string())?;
    let mut rgba = vec![0; reader.output_buffer_size().unwrap_or(0)];
    reader.next_frame(&mut rgba).map_err(|e| e.to_string())?;
    let mut colors: Vec<&[u8; 4]> = rgba.as_chunks::<4>().0.iter().collect();
    colors.sort_unstable();
    colors.dedup();
    Ok(colors.len())
}
