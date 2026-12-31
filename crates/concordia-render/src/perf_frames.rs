//! Queued perf frames (M8 8.13, ADR-0089 as amended): `render.perf_frame` queues an offscreen frame
//! on the render thread and returns at once, so a measuring caller keeps the GPU busy as a game
//! would; each frame's GPU and pass times land in a log by `seq`, which `render.perf_results`
//! drains. A frame's timing arrives after the next frame is recorded, so `render.stats` (the last
//! frame only) can't carry them.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use concordia_rhi::{GpuTimeCallback, GpuTiming};
use serde::{Deserialize, Serialize};

use crate::RenderRequest;
use crate::frame_log::unix_ms;
use crate::perf::{PassTime, pass_times};

/// Frames the log keeps waiting to be read; the oldest go first.
const KEPT: usize = 4096;

/// One queued frame while it renders.
#[derive(Debug, Default)]
struct Entry {
    seq: u64,
    names: Option<Vec<String>>,
    timing: Option<GpuTiming>,
    render_ms: Option<f64>,
    finished_ms: Option<f64>,
    error: Option<String>,
}

/// Queued perf frames, oldest first (shared with the render thread).
#[derive(Debug, Clone, Default)]
pub(crate) struct PerfLog(Arc<Mutex<Vec<Entry>>>);

impl PerfLog {
    fn with<T>(&self, f: impl FnOnce(&mut Vec<Entry>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Starts frame `seq`'s record.
    pub(crate) fn begin(&self, seq: u64) {
        self.with(|log| {
            if log.len() == KEPT {
                log.remove(0);
            }
            log.push(Entry {
                seq,
                ..Entry::default()
            });
        });
    }

    fn update(&self, seq: u64, f: impl FnOnce(&mut Entry)) {
        self.with(|log| {
            if let Some(e) = log.iter_mut().rev().find(|e| e.seq == seq) {
                f(e);
            }
        });
    }

    /// The callback that stores frame `seq`'s GPU timing when it finishes.
    pub(crate) fn gpu_callback(&self, seq: u64) -> GpuTimeCallback {
        let log = self.clone();
        Box::new(move |timing| {
            let now = unix_ms(SystemTime::now());
            log.update(seq, |e| {
                (e.timing, e.finished_ms) = (Some(timing), Some(now))
            });
        })
    }

    /// Frame `seq` was recorded with these timed passes (scope order), in `work` of the render
    /// thread's time.
    pub(crate) fn recorded(&self, seq: u64, names: Vec<String>, work: Duration) {
        let ms = work.as_secs_f64() * 1000.0;
        self.update(seq, |e| (e.names, e.render_ms) = (Some(names), Some(ms)));
    }

    /// Frame `seq` failed.
    pub(crate) fn failed(&self, seq: u64, error: String) {
        self.update(seq, |e| e.error = Some(error));
    }

    /// Takes every finished frame (timed, or failed), in queue order.
    fn take_finished(&self) -> Vec<PerfFrameResult> {
        self.with(|log| {
            let (done, waiting): (Vec<Entry>, Vec<Entry>) = std::mem::take(log)
                .into_iter()
                .partition(|e| e.error.is_some() || (e.names.is_some() && e.timing.is_some()));
            *log = waiting;
            done.into_iter().map(PerfFrameResult::from).collect()
        })
    }
}

/// One finished perf frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PerfFrameResult {
    /// The caller's tag.
    pub seq: u64,
    /// The frame's GPU time (ms); null if it failed.
    pub gpu_ms: Option<f64>,
    /// The render thread's work on it (ms), without waiting for the GPU; null if it failed.
    pub render_ms: Option<f64>,
    /// When its GPU time arrived (Unix ms); null if it failed. The gaps between frames are the rate
    /// a game would run at.
    pub finished_ms: Option<f64>,
    /// Each timed pass, in order.
    pub passes: Vec<PassTime>,
    /// Why the frame failed, if it did.
    pub error: Option<String>,
}

impl From<Entry> for PerfFrameResult {
    fn from(e: Entry) -> Self {
        let passes = match (&e.names, &e.timing) {
            (Some(names), Some(timing)) => pass_times(names, timing),
            _ => Vec::new(),
        };
        Self {
            seq: e.seq,
            gpu_ms: e.timing.and_then(|t| t.total_ms),
            render_ms: e.render_ms,
            finished_ms: e.finished_ms,
            passes,
            error: e.error,
        }
    }
}

/// Queue an offscreen frame for measuring (needs `[render] perf_mode`); returns at once. Read its
/// times with `render.perf_results`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderPerfFrame;

/// `render.perf_frame` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RenderPerfFrameParams {
    /// The viewpoint.
    pub view: crate::View,
    /// Width in pixels.
    #[reflect(range(min = 1.0, max = 8192.0))]
    pub width: u32,
    /// Height in pixels.
    #[reflect(range(min = 1.0, max = 8192.0))]
    pub height: u32,
    /// The caller's tag for the frame (its results carry it).
    pub seq: u64,
    /// Which world to draw: edit (default) or play, whose effects simulate (M11 11.13).
    #[serde(default)]
    pub world: Option<concordia_api::WorldSel>,
}

/// `render.perf_frame` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderPerfFrameResult {
    /// The queued frame's tag.
    pub seq: u64,
}

impl Method for RenderPerfFrame {
    const NAME: &'static str = "render.perf_frame";
    const MUTATES: bool = false;
    type Params = RenderPerfFrameParams;
    type Result = RenderPerfFrameResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: RenderPerfFrameParams,
    ) -> Result<RenderPerfFrameResult, ApiError> {
        crate::module::check_view(&p.view)?;
        let (perf_mode, log) = crate::module::perf_state(engine)?;
        if !perf_mode {
            return Err(ApiError::new(
                ApiErrorKind::InvalidParams,
                "render.perf_frame times frames: turn on [render] perf_mode",
            ));
        }
        let request = RenderRequest {
            camera: None,
            view: Some(p.view),
            width: p.width,
            height: p.height,
            overlays: None,
            view_mode: crate::ViewMode::lit,
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        };
        let scene = crate::module::scene_update(engine, p.world.unwrap_or_default(), None)?;
        let slot = scene.slot;
        log.begin(p.seq);
        let queued = crate::module::render_thread(engine).and_then(|t| {
            t.perf_frame(scene, request, p.seq, log.clone())
                .map_err(crate::module::api_error)
        });
        if let Err(e) = queued {
            crate::module::forget_scene(engine, slot);
            log.failed(p.seq, e.message.clone());
            return Err(e);
        }
        Ok(RenderPerfFrameResult { seq: p.seq })
    }
}

/// Take the perf frames that have finished since the last call (oldest first).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderPerfResults;

/// `render.perf_results` params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RenderPerfResultsParams {}

/// `render.perf_results` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderPerfResultsResult {
    /// Finished frames, each once.
    pub frames: Vec<PerfFrameResult>,
}

impl Method for RenderPerfResults {
    const NAME: &'static str = "render.perf_results";
    const MUTATES: bool = false;
    type Params = RenderPerfResultsParams;
    type Result = RenderPerfResultsResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: RenderPerfResultsParams,
    ) -> Result<RenderPerfResultsResult, ApiError> {
        let (_, log) = crate::module::perf_state(engine)?;
        Ok(RenderPerfResultsResult {
            frames: log.take_finished(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(total: f64) -> GpuTiming {
        GpuTiming {
            total_ms: Some(total),
            ..GpuTiming::default()
        }
    }

    #[test]
    fn frames_finish_when_timed_and_recorded_or_failed_and_are_taken_once() {
        let log = PerfLog::default();
        for seq in 1..=3 {
            log.begin(seq);
        }
        log.gpu_callback(1)(timing(2.0));
        log.recorded(1, vec![], Duration::from_millis(3));
        log.recorded(2, vec![], Duration::ZERO);
        log.failed(3, "lost".into());
        let done = log.take_finished();
        assert_eq!(done.iter().map(|f| f.seq).collect::<Vec<_>>(), [1, 3]);
        assert_eq!((done[0].gpu_ms, done[0].render_ms), (Some(2.0), Some(3.0)));
        assert!(done[0].finished_ms.is_some());
        assert_eq!(done[1].error.as_deref(), Some("lost"));
        assert!(
            log.take_finished().is_empty(),
            "2 is still waiting for its timing"
        );
        log.gpu_callback(2)(timing(1.0));
        assert_eq!(log.take_finished().len(), 1);
    }

    #[test]
    fn the_log_keeps_the_newest_frames() {
        let log = PerfLog::default();
        for seq in 0..(KEPT as u64 + 5) {
            log.begin(seq);
            log.failed(seq, String::new());
        }
        let done = log.take_finished();
        assert_eq!(done.len(), KEPT);
        assert_eq!(done[0].seq, 5);
    }
}
