//! Measures a perf scene: opens its project with perf mode on (restoring generated files kept out
//! of git first), queues the warm-up and measured frames along the camera path with
//! `render.perf_frame` (offscreen, pipelined, never read back, so the GPU stays busy as in a game),
//! collects each frame's pass times with `render.perf_results`, then times readback apart with a
//! few captures (M8 8.13, ADR-0089 as amended). A scene with `play` draws the play world instead,
//! stepping one tick before each frame, so effects simulate and their passes are timed (M11 11.13). The perf folder holds `reference.ron`, `scenes/`
//! and `budgets/`.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use concordia_api::{Engine, WorldSel};
use concordia_app::Project;
use concordia_core::id::SessionId;
use serde_json::{Value, json};

use crate::report::{CpuTimes, FrameSample};
use crate::{
    BudgetFile, CameraKey, HostProbe, PerfError, PerfReport, PerfScene, ReferenceMachine, Verdict,
    judge,
};

/// Overrides for a run (smoke tests measure a few frames).
#[derive(Debug, Clone, Copy, Default)]
pub struct RunOptions {
    /// Warm-up frames instead of the scene's.
    pub warmup_frames: Option<u32>,
    /// Measured frames instead of the scene's.
    pub frames: Option<u32>,
    /// Replay the particle draws even where they're timed in place (`[render] draw_replay`;
    /// checking M7 7.0b2's replay).
    pub draw_replay: bool,
    /// How many times to measure, each on a fresh engine (default: once).
    pub runs: Option<NonZeroU32>,
}

/// A finished run: the report (with its verdict written in) and the verdict.
#[derive(Debug, Clone)]
pub struct Run {
    /// What was measured.
    pub report: PerfReport,
    /// Against the scene's budget, on the reference machine.
    pub verdict: Verdict,
}

impl Run {
    /// Writes `<out>/<scene>.perf.ron` and returns its path.
    pub fn write(&self, out: &Path) -> Result<PathBuf, PerfError> {
        let path = out.join(format!("{}.perf.ron", self.report.scene));
        std::fs::create_dir_all(out).map_err(|e| file_error(out, e))?;
        std::fs::write(&path, self.report.to_text()?).map_err(|e| file_error(&path, e))?;
        Ok(path)
    }
}

/// Measures the scene in `scene_file` (`<perf>/scenes/<name>.perf.ron`).
pub fn run(
    scene_file: &Path,
    options: &RunOptions,
    probe: &dyn HostProbe,
) -> Result<Run, PerfError> {
    let name = scene_name(scene_file)?;
    let scene = PerfScene::read(&read(scene_file)?).map_err(|e| in_file(scene_file, e))?;
    let root = scene_file.parent().and_then(Path::parent).ok_or_else(|| {
        PerfError::Invalid(format!("{} is not in <perf>/scenes/", scene_file.display()))
    })?;
    let reference_file = root.join("reference.ron");
    let reference =
        ReferenceMachine::read(&read(&reference_file)?).map_err(|e| in_file(&reference_file, e))?;
    let budget = read_budget(&root.join("budgets").join(format!("{name}.budget.ron")))?;
    let project = scene_file.parent().unwrap_or(root).join(&scene.project);
    let host = probe.host(&project_caps(&project)?);
    let once = |_| {
        let mut session = Session::open(&project, &scene.scene, options.draw_replay)?;
        let measured = session.measure(&scene, options)?;
        PerfReport::from_samples(&name, host.clone(), &measured.frames, &measured.transfer)
    };
    let runs = options.runs.map_or(1, NonZeroU32::get);
    let mut report = PerfReport::of_runs((0..runs).map(once).collect::<Result<_, _>>()?)?;
    let verdict = judge(&report, budget.as_ref(), &reference);
    report.record(&verdict);
    Ok(Run { report, verdict })
}

/// The capabilities of the GPU `project` renders on (`CONCORDIA_BACKEND`, then `[render] backend`).
fn project_caps(project: &Path) -> Result<concordia_rhi::RhiCaps, PerfError> {
    let no_gpu = |e: &dyn std::fmt::Display| PerfError::Invalid(format!("no GPU: {e}"));
    let loaded = Project::load(project).map_err(|e| file_error(project, e))?;
    let backend = loaded.render_backend().map_err(|e| no_gpu(&e))?;
    concordia_rhi_select::probe(backend).map_err(|e| no_gpu(&e))
}

/// `<name>` of `<name>.perf.ron`.
fn scene_name(file: &Path) -> Result<String, PerfError> {
    file.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".perf.ron"))
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            PerfError::Invalid(format!("{} is not a <name>.perf.ron file", file.display()))
        })
}

fn read(path: &Path) -> Result<String, PerfError> {
    std::fs::read_to_string(path).map_err(|e| file_error(path, e))
}

/// The budget file, if the scene has one.
fn read_budget(path: &Path) -> Result<Option<BudgetFile>, PerfError> {
    if !path.exists() {
        return Ok(None);
    }
    BudgetFile::read(&read(path)?)
        .map(Some)
        .map_err(|e| in_file(path, e))
}

fn file_error(path: &Path, e: impl std::fmt::Display) -> PerfError {
    PerfError::File {
        path: path.display().to_string(),
        message: e.to_string(),
    }
}

fn in_file(path: &Path, e: PerfError) -> PerfError {
    file_error(path, e)
}

/// An engine on the perf scene's project, with perf mode on and the scene open.
struct Session {
    engine: Engine,
    session: SessionId,
}

impl Session {
    fn open(project: &Path, scene: &str, draw_replay: bool) -> Result<Self, PerfError> {
        let app = |e: concordia_app::AppError| file_error(project, e);
        let mut loaded = Project::load(project).map_err(app)?;
        let render =
            loaded.manifest.render.as_mut().ok_or_else(|| {
                file_error(project, "the project has no [render] section to measure")
            })?;
        render.perf_mode = true;
        render.draw_replay |= draw_replay;
        let config = loaded.engine_config().map_err(app)?;
        let mut engine = Engine::new(config).map_err(|e| file_error(project, format!("{e:?}")))?;
        let session = engine.open_session();
        let mut opened = Self { engine, session };
        opened.call(
            "session.open",
            json!({"client": "perf", "actor": "tool:perf"}),
        )?;
        opened.restore_generated()?;
        opened.call("scene.open", json!({"path": scene}))?;
        // As in a game's window: the GPU draws one frame while the next is prepared.
        concordia_render::set_frames_in_flight(
            &mut opened.engine,
            concordia_render::GAME_FRAMES_IN_FLIGHT,
        )
        .map_err(|e| PerfError::Engine {
            method: "set_frames_in_flight".into(),
            message: e.message,
        })?;
        Ok(opened)
    }

    /// Remakes generated files left out of the project (`gen.restore`, when it has `[gen]`).
    fn restore_generated(&mut self) -> Result<(), PerfError> {
        let params = json!({"actor": "tool:perf"});
        match self.engine.call(self.session, "gen.restore", params) {
            Err(e) if e.kind == concordia_api::ApiErrorKind::MethodNotFound => Ok(()),
            Err(e) => Err(PerfError::Engine {
                method: "gen.restore".into(),
                message: e.message,
            }),
            Ok(_) => Ok(()),
        }
    }

    /// Simulates `ticks` as a running game does: `sim.step` would also hash the world each time.
    fn advance(&mut self, ticks: u32) -> Result<(), PerfError> {
        self.engine.run_play(ticks).map_err(|e| PerfError::Engine {
            method: "run_play".into(),
            message: e.message,
        })
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, PerfError> {
        self.engine
            .call(self.session, method, params)
            .map_err(|e| PerfError::Engine {
                method: method.to_owned(),
                message: e.message,
            })
    }

    /// Draws the warm-up frames, then returns each measured frame's GPU times.
    /// The measured frames' samples, and the transfers timed apart (readback).
    fn measure(&mut self, scene: &PerfScene, options: &RunOptions) -> Result<Measured, PerfError> {
        let warmup = options.warmup_frames.unwrap_or(scene.warmup_frames);
        let frames = options.frames.unwrap_or(scene.frames).max(1);
        if let Some(t) = scene.temporal {
            let params = json!({"backend": t.backend, "upscale": t.upscale});
            self.call("render.set_temporal", params)?;
        }
        if let Some(technique) = scene.shadows {
            let mut params = json!({"technique": technique});
            if let Some(soft) = scene.soft_shadows {
                params["soft_shadows"] = json!(soft);
            }
            self.call("render.set_shadows", params)?;
        }
        if let Some(gi) = scene.gi {
            let mut params = json!({"technique": gi.technique});
            if let Some(tier) = gi.tier {
                params["tier"] = json!(tier);
            }
            self.call("render.set_gi", params)?;
        }
        if let Some(level) = scene.quality {
            concordia_render::set_quality(&mut self.engine, level).map_err(|e| {
                PerfError::Engine {
                    method: "set_quality".into(),
                    message: e.message,
                }
            })?;
        }
        let warmup = match &scene.play {
            Some(play) => {
                self.start_play()?;
                self.tap(&play.press)?;
                warmup + play.warmup_ticks
            }
            None => warmup,
        };
        self.prime(scene, scene.pose(0, frames))?;
        let total = warmup + frames;
        let mut game = Vec::with_capacity(total as usize);
        let mut samples = Samples::default();
        for seq in 0..total {
            let pose = scene.pose(seq.saturating_sub(warmup), frames);
            if scene.play.is_some() {
                // A game's ticks and its frames share the machine: neither may finish first.
                self.collect(&mut samples, GAME_AHEAD)?;
            }
            let start = Instant::now();
            if scene.play.is_some() {
                self.advance(1)?;
            }
            let simulated = start.elapsed();
            self.queue(scene, pose, seq)?;
            samples.queued += 1;
            game.push((ms(simulated), ms(start.elapsed() - simulated)));
        }
        self.collect(&mut samples, 0)?;
        let mut samples = samples.in_order();
        for (sample, (simulate_ms, extract_ms)) in samples.iter_mut().zip(game) {
            (sample.cpu.simulate_ms, sample.cpu.extract_ms) = (simulate_ms, extract_ms);
        }
        samples.drain(..warmup as usize);
        let pose = scene.pose(0, frames);
        let readback = (0..READBACK_CAPTURES)
            .map(|_| Ok(("readback".to_owned(), self.readback(scene, pose)?)))
            .collect::<Result<_, PerfError>>()?;
        Ok(Measured {
            frames: samples,
            transfer: readback,
        })
    }

    /// Makes the paused play world (`sim.play`, then `sim.pause`) that frames step one tick each.
    fn start_play(&mut self) -> Result<(), PerfError> {
        let actor = json!({"actor": "tool:perf"});
        self.call("sim.play", actor.clone())?;
        self.call("sim.pause", actor).map(drop)
    }

    /// Taps `keys` in the first ticks: down for two of them, as a person's tap is.
    fn tap(&mut self, keys: &[String]) -> Result<(), PerfError> {
        if keys.is_empty() {
            return Ok(());
        }
        let key = |tick, key: &String, pressed| json!({"tick": tick, "event": {"Key": {"key": key, "pressed": pressed}}});
        let events: Vec<Value> = keys
            .iter()
            .flat_map(|k| [key(TAP_TICK, k, true), key(TAP_TICK + 2, k, false)])
            .collect();
        self.call(
            "input.inject",
            json!({"events": events, "actor": "tool:perf"}),
        )
        .map(drop)
    }

    /// Renders one frame from `pose` and waits for it, so one-time work (shader compiles, GI's
    /// scene builds such as Photon's distance fields) is done before frames are queued and their
    /// results awaited (M9 9.10).
    fn prime(&mut self, scene: &PerfScene, pose: CameraKey) -> Result<(), PerfError> {
        let params = json!({"view": view(scene, pose), "width": scene.width,
            "height": scene.height, "ui": false, "temporal_frames": 1, "world": world(scene)});
        self.call("capture.screenshot", params).map(drop)
    }

    /// Queues frame `seq` from `pose` (returns before it renders).
    fn queue(&mut self, scene: &PerfScene, pose: CameraKey, seq: u32) -> Result<(), PerfError> {
        let params = json!({"view": view(scene, pose), "width": scene.width,
            "height": scene.height, "seq": seq, "world": world(scene)});
        self.call("render.perf_frame", params).map(drop)
    }

    /// Waits until at most `waiting` of the frames queued so far are unfinished, taking the samples
    /// that arrive; fails if none does for a while.
    fn collect(&mut self, samples: &mut Samples, waiting: usize) -> Result<(), PerfError> {
        let mut last_progress = Instant::now();
        loop {
            let finished = self.call("render.perf_results", json!({}))?;
            for f in finished["frames"].as_array().into_iter().flatten() {
                samples.take(f)?;
                last_progress = Instant::now();
            }
            if samples.waiting() <= waiting {
                return Ok(());
            }
            if last_progress.elapsed() > STATS_TIMEOUT {
                return Err(engine_error(
                    "render.perf_results",
                    format!("{} frames never finished", samples.waiting()),
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// One capture from `pose`; returns its readback pass's GPU time.
    fn readback(&mut self, scene: &PerfScene, pose: CameraKey) -> Result<f64, PerfError> {
        let shot = self.call(
            "capture.screenshot",
            json!({"view": view(scene, pose), "width": scene.width, "height": scene.height,
                "ui": false, "temporal_frames": 1, "world": world(scene)}),
        )?;
        let number = shot["frame"].as_u64();
        let deadline = Instant::now() + STATS_TIMEOUT;
        loop {
            let stats = self.call("render.stats", json!({}))?["frame"].clone();
            if stats["frame"].as_u64() == number
                && let Some(ms) = sample(&stats)
                    .and_then(|s| s.passes.into_iter().find(|(n, _)| n == "readback"))
                    .map(|(_, ms)| ms)
            {
                return Ok(ms);
            }
            if Instant::now() > deadline {
                return Err(engine_error(
                    "render.stats",
                    format!("capture {number:?}'s readback time never arrived: {stats}"),
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Frames a play scene's game may be ahead of the GPU: those in flight, and the one it made last.
const GAME_AHEAD: usize = concordia_render::GAME_FRAMES_IN_FLIGHT + 1;

/// The samples of the frames queued so far, as they finish.
#[derive(Debug, Default)]
struct Samples {
    queued: usize,
    done: std::collections::BTreeMap<u64, FrameSample>,
}

impl Samples {
    /// How many queued frames haven't finished.
    fn waiting(&self) -> usize {
        self.queued.saturating_sub(self.done.len())
    }

    /// Takes finished frame `f` (`render.perf_results`); fails if it failed or wasn't awaited.
    fn take(&mut self, f: &Value) -> Result<(), PerfError> {
        if let Some(error) = f["error"].as_str() {
            let seq = &f["seq"];
            return Err(engine_error(
                "render.perf_frame",
                format!("frame {seq}: {error}"),
            ));
        }
        let seq = f["seq"].as_u64().filter(|seq| {
            usize::try_from(*seq).is_ok_and(|s| s < self.queued) && !self.done.contains_key(seq)
        });
        match (seq, sample(f)) {
            (Some(seq), Some(s)) => {
                self.done.insert(seq, s);
                Ok(())
            }
            _ => Err(engine_error(
                "render.perf_results",
                format!("unexpected {f}"),
            )),
        }
    }

    /// Every sample, in `seq` order.
    fn in_order(self) -> Vec<FrameSample> {
        self.done.into_values().collect()
    }
}

/// What a session measured: each frame, and each transfer timed apart (`name`, ms).
struct Measured {
    frames: Vec<FrameSample>,
    transfer: Vec<(String, f64)>,
}

/// The perf scene's camera at `pose`.
fn view(scene: &PerfScene, pose: CameraKey) -> Value {
    json!({"eye": pose.eye, "target": pose.target, "projection": {"Perspective": {
        "fov_y": scene.fov_y, "near": NEAR, "far": FAR}}})
}

/// The world a scene's frames draw: play when it measures play, else edit.
fn world(scene: &PerfScene) -> WorldSel {
    match scene.play {
        Some(_) => WorldSel::play,
        None => WorldSel::edit,
    }
}

fn engine_error(method: &str, message: String) -> PerfError {
    PerfError::Engine {
        method: method.into(),
        message,
    }
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// A frame's times from `render.stats` or `render.perf_results`, once they have all arrived.
fn sample(stats: &Value) -> Option<FrameSample> {
    let gpu_ms = stats["gpu_ms"].as_f64()?;
    let passes: Vec<(String, f64)> = stats["passes"]
        .as_array()?
        .iter()
        .filter_map(|p| Some((p["name"].as_str()?.to_owned(), p["gpu_ms"].as_f64()?)))
        .collect();
    let timed = stats["pass_timing"] == "measured";
    let number = |name: &str| stats[name].as_f64().unwrap_or(0.0);
    (!timed || !passes.is_empty()).then(|| FrameSample {
        gpu_ms,
        passes,
        cpu: CpuTimes {
            render_ms: number("render_ms"),
            ..CpuTimes::default()
        },
        finished_ms: number("finished_ms"),
    })
}

/// The tick keys go down at: the second, once the game has made its first.
const TAP_TICK: u64 = 2;

const NEAR: f32 = 0.1;
const FAR: f32 = 1000.0;
const STATS_TIMEOUT: Duration = Duration::from_secs(5);
/// Captures timed for readback after the frames (M8 8.13, Q3).
const READBACK_CAPTURES: u32 = 30;

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(seq: u64) -> Value {
        json!({"seq": seq, "gpu_ms": seq as f64, "passes": []})
    }

    #[test]
    fn samples_come_in_order_and_only_for_frames_awaited() {
        let mut samples = Samples {
            queued: 3,
            ..Samples::default()
        };
        samples.take(&finished(1)).unwrap();
        samples.take(&finished(0)).unwrap();
        assert_eq!(samples.waiting(), 1);
        for unexpected in [finished(1), finished(3), json!({"seq": 2})] {
            samples.take(&unexpected).unwrap_err();
        }
        let failed = json!({"seq": 2, "error": "no device"});
        assert!(
            samples
                .take(&failed)
                .unwrap_err()
                .to_string()
                .contains("no device")
        );
        samples.take(&finished(2)).unwrap();
        let gpu: Vec<f64> = samples.in_order().iter().map(|s| s.gpu_ms).collect();
        assert_eq!(gpu, [0.0, 1.0, 2.0]);
    }
}
