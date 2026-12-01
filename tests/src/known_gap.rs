//! Known gaps in a gate (M9 9.6c): views that miss one of the plan's bars today, recorded in a
//! text file beside the bar with the value measured and the plan step that owns the fix. The gate
//! still checks every view: a gap may not get worse than its record (plus a noise margin), and a
//! gap that now meets the bar fails until it is removed, so the list can't go stale. A gap is
//! recorded per tracing path, or for one backend only (e.g. a golden blessed on Metal that Vulkan
//! renders differently).

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A view that misses a bar: what it measured and where the fix is planned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct KnownGap {
    /// The value recorded when the gap was found.
    pub measured: f32,
    /// The plan step that owns it (e.g. "M7 7.0d").
    pub plan: String,
}

/// One bar of a gate (value ≤ limit), with its known gaps per tracing path or per backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GapBar {
    /// The plan's limit: a view passes when its value is at most this.
    pub limit: f32,
    /// Known gaps with hardware ray tracing, by view.
    #[serde(default)]
    pub hardware: BTreeMap<String, KnownGap>,
    /// Known gaps on the software path (ray tracing masked), by view.
    #[serde(default)]
    pub software: BTreeMap<String, KnownGap>,
    /// Known gaps on one backend only, by backend name (as in `tolerances.ron`), then by view.
    #[serde(default)]
    pub backends: BTreeMap<String, BTreeMap<String, KnownGap>>,
}

/// A gate's gaps file: the noise margin and each bar, by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GateGaps {
    /// How much worse than its record a known gap may score (run-to-run noise).
    pub margin: f32,
    /// The bars, by name.
    pub bars: BTreeMap<String, GapBar>,
}

impl GateGaps {
    /// Parses a gaps file (RON), refusing a margin or limit that isn't finite.
    pub fn from_text(text: &str) -> Result<Self, String> {
        let gaps: Self =
            concordia_scene::read_document(text).map_err(|e| format!("gaps file: {e}"))?;
        if !(gaps.margin.is_finite() && gaps.margin >= 0.0) {
            return Err(format!("gaps file: margin {} must be ≥ 0", gaps.margin));
        }
        if let Some((name, _)) = gaps.bars.iter().find(|(_, b)| !b.limit.is_finite()) {
            return Err(format!("gaps file: bar {name}'s limit must be finite"));
        }
        for (name, bar) in &gaps.bars {
            for backend in bar.backends.keys() {
                backend
                    .parse::<concordia_rhi::Backend>()
                    .map_err(|e| format!("gaps file: bar {name}: {e}"))?;
            }
        }
        Ok(gaps)
    }

    /// Bar `name`, or an error naming the bars there are.
    pub fn bar(&self, name: &str) -> Result<&GapBar, String> {
        self.bars.get(name).ok_or_else(|| {
            let known: Vec<&String> = self.bars.keys().collect();
            format!("gaps file has no bar {name} (has {known:?})")
        })
    }
}

impl GapBar {
    /// The known gaps for one tracing path (`hardware`: ray tracing in hardware).
    pub fn gaps(&self, hardware: bool) -> &BTreeMap<String, KnownGap> {
        match hardware {
            true => &self.hardware,
            false => &self.software,
        }
    }

    /// The known gaps on `backend` (its name, e.g. `vulkan`); empty if it has none.
    pub fn on_backend(&self, backend: &str) -> &BTreeMap<String, KnownGap> {
        static NONE: BTreeMap<String, KnownGap> = BTreeMap::new();
        self.backends.get(backend).unwrap_or(&NONE)
    }
}

/// The verdict on view `name` scoring `value` against `limit`, given its known gap (if any) and
/// the noise `margin`: `Ok` with a line for the log, or `Err` with why the gate fails.
pub fn judge(
    name: &str,
    value: f32,
    limit: f32,
    gap: Option<&KnownGap>,
    margin: f32,
) -> Result<String, String> {
    if !value.is_finite() {
        return Err(format!("{name}: scored {value}, not a number"));
    }
    let meets = value <= limit;
    match (gap, meets) {
        (None, true) => Ok(format!("{name}: {value:.4} meets {limit}")),
        (None, false) => Err(format!("{name}: {value:.4} is over the limit {limit}")),
        (Some(g), true) => Err(format!(
            "{name}: known gap now passes: remove it ({value:.4} meets {limit}; {} owned it)",
            g.plan
        )),
        (Some(g), false) if value <= g.measured + margin => Ok(format!(
            "{name}: {value:.4} over {limit}, a known gap ({}; recorded {:.4})",
            g.plan, g.measured
        )),
        (Some(g), false) => Err(format!(
            "{name}: known gap regressed: {value:.4} against its recorded {} + {margin} ({})",
            g.measured, g.plan
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gap(measured: f32) -> KnownGap {
        KnownGap {
            measured,
            plan: "M7 7.0d".to_owned(),
        }
    }

    #[test]
    fn a_view_without_a_gap_passes_under_the_limit() {
        assert!(judge("v", 0.05, 0.08, None, 0.01).is_ok());
    }

    #[test]
    fn a_view_without_a_gap_over_the_limit_fails() {
        let err = judge("v", 0.09, 0.08, None, 0.01).unwrap_err();
        assert!(err.contains("v") && err.contains("0.08"), "{err}");
    }

    #[test]
    fn a_known_gap_within_its_margin_passes_and_says_so() {
        let note = judge("v", 0.145, 0.08, Some(&gap(0.136)), 0.01).unwrap();
        assert!(
            note.contains("known gap") && note.contains("M7 7.0d"),
            "{note}"
        );
    }

    #[test]
    fn a_known_gap_that_regressed_fails() {
        let err = judge("v", 0.147, 0.08, Some(&gap(0.136)), 0.01).unwrap_err();
        assert!(err.contains("regressed") && err.contains("0.136"), "{err}");
    }

    #[test]
    fn a_known_gap_that_now_meets_the_limit_fails() {
        let err = judge("v", 0.07, 0.08, Some(&gap(0.136)), 0.01).unwrap_err();
        assert!(err.contains("known gap now passes: remove it"), "{err}");
    }

    #[test]
    fn a_value_that_is_not_a_number_fails() {
        assert!(judge("v", f32::NAN, 0.08, None, 0.01).is_err());
        assert!(judge("v", f32::NAN, 0.08, Some(&gap(0.136)), 0.01).is_err());
    }

    #[test]
    fn a_gaps_file_parses_and_refuses_a_bad_margin() {
        let text = r#"GateGaps(
            margin: 0.01,
            bars: {
                "indirect": (
                    limit: 0.08,
                    hardware: { "a": (measured: 0.136, plan: "M7 7.0d") },
                ),
            },
        )"#;
        let gaps = GateGaps::from_text(text).unwrap();
        let bar = gaps.bar("indirect").unwrap();
        assert_eq!(bar.gaps(true)["a"], gap(0.136));
        assert!(bar.gaps(false).is_empty());
        assert!(gaps.bar("contact").unwrap_err().contains("indirect"));
        assert!(GateGaps::from_text(&text.replace("0.01", "-1.0")).is_err());
    }

    #[test]
    fn a_gap_can_be_recorded_for_one_backend_only() {
        let text = r#"GateGaps(
            margin: 0.001,
            bars: {
                "flip_mean": (
                    limit: 0.02,
                    backends: { "vulkan": { "a": (measured: 0.0239, plan: "M7 7.0d") } },
                ),
            },
        )"#;
        let gaps = GateGaps::from_text(text).unwrap();
        let bar = gaps.bar("flip_mean").unwrap();
        assert_eq!(bar.on_backend("vulkan").get("a"), Some(&gap(0.0239)));
        assert!(bar.on_backend("metal").is_empty());
        assert!(bar.gaps(true).is_empty() && bar.gaps(false).is_empty());
        let err = GateGaps::from_text(&text.replace("vulkan", "vulcan")).unwrap_err();
        assert!(err.contains("vulcan"), "{err}");
    }
}
