//! `render.stats` `post` (M16 16.7a): the post stack's passes and their GPU time against the
//! 0.8 ms `post` line (reported, never asserted), and the camera's live post settings.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::Bloom;
use crate::perf::PassTime;

/// The prefix every post pass's name starts with (`post.bloom`, …).
pub const PASS_PREFIX: &str = "post.";

/// The frame budget's `post` line (ms): what `gpu_ms` is reported against.
pub const LINE_MS: f64 = 0.8;

/// The pass the composite, grading and the operator run in (part of post's cost).
const TONEMAP_PASS: &str = "tonemap";

/// The camera's post settings a frame was drawn with.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct PostSettings {
    /// Bloom's settings.
    pub(crate) bloom: Bloom,
}

/// Bloom as the frame drew it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PostBloomStats {
    /// Whether bloom is on (`intensity` above 0).
    pub on: bool,
    /// The camera's bloom settings.
    pub settings: Bloom,
}

/// The post stack in `render.stats`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PostStats {
    /// Each `post.*` pass's GPU time, in run order (empty unless the frame was timed, or when no
    /// post pass ran).
    pub passes: Vec<PassTime>,
    /// The tonemap pass's GPU time (ms; it composites bloom); null until timed.
    pub tonemap_ms: Option<f64>,
    /// The `post.*` passes and the tonemap together (ms); null until timed.
    pub gpu_ms: Option<f64>,
    /// The `post` line `gpu_ms` is reported against (ms; never asserted).
    pub line_ms: f64,
    /// Bloom's live settings.
    pub bloom: PostBloomStats,
}

impl PostStats {
    /// The block for a frame drawn with `settings`, before its passes are timed.
    pub(crate) fn new(settings: &PostSettings) -> Self {
        Self {
            passes: Vec::new(),
            tonemap_ms: None,
            gpu_ms: None,
            line_ms: LINE_MS,
            bloom: PostBloomStats {
                on: settings.bloom.is_on(),
                settings: settings.bloom,
            },
        }
    }

    /// Fills the times from the frame's timed `passes` (none: the frame wasn't timed).
    pub(crate) fn time(&mut self, passes: &[PassTime]) {
        self.passes = passes
            .iter()
            .filter(|p| p.name.starts_with(PASS_PREFIX))
            .cloned()
            .collect();
        self.tonemap_ms = passes
            .iter()
            .find(|p| p.name == TONEMAP_PASS)
            .map(|p| p.gpu_ms);
        let post: f64 = self.passes.iter().map(|p| p.gpu_ms).sum();
        let timed = !self.passes.is_empty() || self.tonemap_ms.is_some();
        self.gpu_ms = timed.then(|| post + self.tonemap_ms.unwrap_or(0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(name: &str, gpu_ms: f64) -> PassTime {
        PassTime {
            name: name.to_owned(),
            start_ms: 0.0,
            gpu_ms,
        }
    }

    fn glowing() -> PostSettings {
        PostSettings {
            bloom: Bloom {
                intensity: 0.3,
                threshold: 1.5,
                ..Bloom::default()
            },
        }
    }

    #[test]
    fn untimed_frames_report_the_settings_and_the_line_but_no_times() {
        let stats = PostStats::new(&glowing());
        assert!(stats.passes.is_empty());
        assert_eq!((stats.tonemap_ms, stats.gpu_ms), (None, None));
        assert_eq!(stats.line_ms, LINE_MS);
        assert_eq!(LINE_MS, 0.8);
        assert!(stats.bloom.on);
        assert_eq!(stats.bloom.settings, glowing().bloom);
        let off = PostStats::new(&PostSettings::default());
        assert!(!off.bloom.on, "bloom is off at intensity 0");
    }

    #[test]
    fn post_block_takes_the_post_passes_and_totals_them_with_the_tonemap() {
        let mut stats = PostStats::new(&glowing());
        stats.time(&[
            pass("forward", 2.0),
            pass("post.bloom", 0.25),
            pass("post.later", 0.125),
            pass("tonemap", 0.0625),
            pass("readback", 1.0),
        ]);
        let names: Vec<&str> = stats.passes.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["post.bloom", "post.later"]);
        assert_eq!(stats.tonemap_ms, Some(0.0625));
        assert_eq!(stats.gpu_ms, Some(0.4375));
    }

    #[test]
    fn post_block_is_empty_of_passes_when_no_post_pass_ran() {
        let mut stats = PostStats::new(&PostSettings::default());
        stats.time(&[pass("forward", 2.0), pass("tonemap", 0.0625)]);
        assert!(stats.passes.is_empty());
        assert_eq!(stats.tonemap_ms, Some(0.0625));
        assert_eq!(stats.gpu_ms, Some(0.0625));
    }

    /// A frame timed without a tonemap pass (none ran) still totals its post passes.
    #[test]
    fn post_passes_total_without_a_tonemap_time() {
        let mut stats = PostStats::new(&glowing());
        stats.time(&[pass("post.bloom", 0.25)]);
        assert_eq!(stats.tonemap_ms, None);
        assert_eq!(stats.gpu_ms, Some(0.25));
    }
}
