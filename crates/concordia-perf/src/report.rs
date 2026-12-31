//! `target/perf/<scene>.perf.ron`: what a run measured, per pass and for the frame.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{HostInfo, PerfError};

/// Statistics of one series of times (ms).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    /// Median.
    pub median_ms: f64,
    /// 95th percentile (nearest rank).
    pub p95_ms: f64,
    /// Fastest.
    pub min_ms: f64,
    /// Slowest.
    pub max_ms: f64,
}

impl Summary {
    /// The statistics of `samples` (None when empty or any is not finite).
    pub fn of(samples: &[f64]) -> Option<Self> {
        if samples.is_empty() || samples.iter().any(|s| !s.is_finite()) {
            return None;
        }
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        let n = sorted.len();
        let median_ms = match n % 2 {
            1 => sorted[n / 2],
            _ => (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0,
        };
        // Nearest rank: the smallest sample with at least 95% of samples at or below it.
        let rank = (0.95 * n as f64).ceil() as usize;
        Some(Self {
            median_ms,
            p95_ms: sorted[rank.clamp(1, n) - 1],
            min_ms: sorted[0],
            max_ms: sorted[n - 1],
        })
    }

    /// The median of each statistic over `runs` (None when empty).
    fn median_of(runs: &[Self]) -> Option<Self> {
        let of = |stat: fn(&Self) -> f64| {
            Some(Self::of(&runs.iter().map(stat).collect::<Vec<_>>())?.median_ms)
        };
        Some(Self {
            median_ms: of(|s| s.median_ms)?,
            p95_ms: of(|s| s.p95_ms)?,
            min_ms: of(|s| s.min_ms)?,
            max_ms: of(|s| s.max_ms)?,
        })
    }
}

/// One measured frame: its time on the GPU, in each timed pass, and on the CPU.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameSample {
    /// The whole frame (ms).
    pub gpu_ms: f64,
    /// Each pass (name, ms), in order.
    pub passes: Vec<(String, f64)>,
    /// Its time on the CPU.
    pub cpu: CpuTimes,
    /// When it finished (ms, from any start).
    pub finished_ms: f64,
}

/// A frame's work on the CPU (ms).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CpuTimes {
    /// The game's tick (0 when the scene doesn't play).
    pub simulate_ms: f64,
    /// Handing the world's changes to the render thread.
    pub extract_ms: f64,
    /// The render thread's work, without waiting for the GPU.
    pub render_ms: f64,
}

/// What a frame passes through; each works on its own frame at the same time.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Stream {
    /// The game's thread: the tick, then handing over its changes.
    game,
    /// The render thread.
    render,
    /// The GPU.
    gpu,
}

/// Whether a run met its budgets (the report's verdict, as text).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Status {
    /// On the reference machine, within every budget.
    pass,
    /// On the reference machine, over a budget.
    fail,
    /// Not the reference machine: measured and reported, never a pass.
    not_reference,
    /// No budget file for the scene yet.
    no_budget,
}

/// A run's measurements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PerfReport {
    /// The perf scene.
    pub scene: String,
    /// Where it ran.
    pub host: HostInfo,
    /// Frames measured (after warm-up).
    pub frames: u32,
    /// The whole frame's GPU time.
    pub frame: Summary,
    /// Each pass's GPU time, by name.
    pub passes: BTreeMap<String, Summary>,
    /// Transfers measured apart from the frame, by name (`readback`: copying a frame to the CPU;
    /// M8 8.13).
    #[serde(default)]
    pub transfer: BTreeMap<String, Summary>,
    /// Each part of a frame's work on the CPU, by name (`simulate`, `extract`, `render`; M7 7.0b).
    #[serde(default)]
    pub cpu: BTreeMap<String, Summary>,
    /// Time between frames finishing: the rate a game would run at (absent with one frame).
    #[serde(default)]
    pub interval: Option<Summary>,
    /// Which stream takes longest, and so holds the frame rate back.
    #[serde(default)]
    pub limited_by: Option<Stream>,
    /// How many runs these numbers are the median of.
    #[serde(default = "one")]
    pub runs: u32,
    /// How far apart the runs' median frames were, over their median.
    #[serde(default)]
    pub spread: f64,
    /// The verdict.
    pub status: Status,
    /// Why: each violation, or why this is not the reference machine.
    pub notes: Vec<String>,
}

impl PerfReport {
    /// A report of `samples` (status `no_budget` until judged).
    pub fn from_samples(
        scene: &str,
        host: HostInfo,
        samples: &[FrameSample],
        transfer: &[(String, f64)],
    ) -> Result<Self, PerfError> {
        let invalid = || PerfError::Invalid(format!("{scene}: no finite GPU times measured"));
        let frames: Vec<f64> = samples.iter().map(|s| s.gpu_ms).collect();
        let mut series: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for (name, ms) in samples.iter().flat_map(|s| &s.passes) {
            series.entry(name.clone()).or_default().push(*ms);
        }
        let passes = summaries(series, invalid)?;
        let mut moved: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for (name, ms) in transfer {
            moved.entry(name.clone()).or_default().push(*ms);
        }
        let transfer = summaries(moved, invalid)?;
        Ok(Self {
            scene: scene.to_owned(),
            host,
            frames: u32::try_from(samples.len()).map_err(|_| invalid())?,
            frame: Summary::of(&frames).ok_or_else(invalid)?,
            passes,
            transfer,
            cpu: cpu_summaries(samples).ok_or_else(invalid)?,
            interval: Summary::of(&intervals(samples)),
            limited_by: slowest(samples),
            runs: 1,
            spread: 0.0,
            status: Status::no_budget,
            notes: Vec::new(),
        })
    }

    /// One report of several runs of a scene: the median of each statistic. A note says when the
    /// runs differ too much for the numbers to be trusted.
    pub fn of_runs(mut runs: Vec<Self>) -> Result<Self, PerfError> {
        let frames: Vec<f64> = runs.iter().map(|r| r.frame.median_ms).collect();
        let across =
            Summary::of(&frames).ok_or_else(|| PerfError::Invalid("no run to report".into()))?;
        let spread = (across.max_ms - across.min_ms) / across.median_ms;
        let named = |of: fn(&Self) -> &BTreeMap<String, Summary>| {
            let mut series: BTreeMap<String, Vec<Summary>> = BTreeMap::new();
            for (name, s) in runs.iter().flat_map(of) {
                series.entry(name.clone()).or_default().push(*s);
            }
            let merged = series.into_iter();
            merged
                .filter_map(|(name, s)| Some((name, Summary::median_of(&s)?)))
                .collect::<BTreeMap<_, _>>()
        };
        let frame: Vec<Summary> = runs.iter().map(|r| r.frame).collect();
        let interval: Vec<Summary> = runs.iter().filter_map(|r| r.interval).collect();
        let (passes, transfer, cpu) = (
            named(|r| &r.passes),
            named(|r| &r.transfer),
            named(|r| &r.cpu),
        );
        // The run in the middle speaks for what can't be averaged.
        runs.sort_by(|a, b| a.frame.median_ms.total_cmp(&b.frame.median_ms));
        let count = runs.len();
        let middle = runs.swap_remove(count / 2);
        Ok(Self {
            frame: Summary::median_of(&frame).unwrap_or(middle.frame),
            interval: Summary::median_of(&interval),
            passes,
            transfer,
            cpu,
            runs: u32::try_from(count).unwrap_or(u32::MAX),
            spread,
            ..middle
        })
    }

    /// Why these numbers can't be trusted, when the runs differ too much.
    fn unsteady(&self) -> Option<String> {
        (self.spread > STEADY).then(|| {
            format!(
                "unsteady: {} runs differ by {:.0}% (over {:.0}%); measure again on an idle machine",
                self.runs,
                self.spread * 100.0,
                STEADY * 100.0
            )
        })
    }

    /// Writes `verdict` into the report's status and notes.
    pub fn record(&mut self, verdict: &crate::Verdict) {
        use crate::Verdict;
        let shown = |v: &[crate::Violation]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
        (self.status, self.notes) = match verdict {
            Verdict::Pass => (Status::pass, Vec::new()),
            Verdict::Fail(v) => (Status::fail, shown(v)),
            Verdict::NotReference { reason, violations } => (
                Status::not_reference,
                std::iter::once(format!("not the reference machine: {reason}"))
                    .chain(shown(violations))
                    .collect(),
            ),
            Verdict::NoBudget => (Status::no_budget, vec!["no budget file".into()]),
        };
        self.notes.extend(self.unsteady());
    }

    /// The canonical text of this report.
    pub fn to_text(&self) -> Result<String, PerfError> {
        concordia_scene::write_document(self).map_err(|e| PerfError::Invalid(e.to_string()))
    }
}

/// Runs of one scene may differ by this share before their numbers are in doubt.
const STEADY: f64 = 0.1;

fn one() -> u32 {
    1
}

/// Each part of the CPU's work over `samples`.
fn cpu_summaries(samples: &[FrameSample]) -> Option<BTreeMap<String, Summary>> {
    let of = |part: fn(&CpuTimes) -> f64| {
        Summary::of(&samples.iter().map(|s| part(&s.cpu)).collect::<Vec<_>>())
    };
    Some(BTreeMap::from([
        ("simulate".to_owned(), of(|c| c.simulate_ms)?),
        ("extract".to_owned(), of(|c| c.extract_ms)?),
        ("render".to_owned(), of(|c| c.render_ms)?),
    ]))
}

/// The time between each frame finishing and the next.
fn intervals(samples: &[FrameSample]) -> Vec<f64> {
    let pairs = samples.windows(2);
    pairs.map(|w| w[1].finished_ms - w[0].finished_ms).collect()
}

/// The stream whose median is longest.
fn slowest(samples: &[FrameSample]) -> Option<Stream> {
    let median = |of: fn(&FrameSample) -> f64| {
        Summary::of(&samples.iter().map(of).collect::<Vec<_>>()).map(|s| s.median_ms)
    };
    let streams = [
        (
            Stream::game,
            median(|s| s.cpu.simulate_ms + s.cpu.extract_ms)?,
        ),
        (Stream::render, median(|s| s.cpu.render_ms)?),
        (Stream::gpu, median(|s| s.gpu_ms)?),
    ];
    let longest = streams.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
    longest.map(|(stream, _)| stream)
}

/// Each named series' summary; any non-finite series is `invalid`.
fn summaries(
    series: BTreeMap<String, Vec<f64>>,
    invalid: impl Fn() -> PerfError,
) -> Result<BTreeMap<String, Summary>, PerfError> {
    series
        .into_iter()
        .map(|(name, ms)| Ok((name, Summary::of(&ms).ok_or_else(&invalid)?)))
        .collect()
}
