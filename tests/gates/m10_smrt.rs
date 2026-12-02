//! M10 10.4 (S6, Q2, ADR-0222): shadow-map ray tracing (SMRT) for sized lights against the path
//! tracer on M4 4.7d's rubble case (`spell_arena_soft`: four spot and four point lights of radius
//! 0.4 m over the arena's rubble, both cameras). PCSS stays the default; SMRT is measured here,
//! and its cost is reported by `smrt_vs_pcss_cost_report` (ignored: perf runs alone).

use concordia_tests::has_device;
use concordia_tests::known_gap::{GateGaps, judge};
use concordia_tests::reference::render_scene_with_shadows;
use concordia_tests::shadow_gate::{skip_on_csm, vsm_unavailable};
use serde_json::{Value, json};

/// The rubble case's references.
const VIEWS: [&str; 2] = ["spell_arena_soft_iso", "spell_arena_soft_ground"];
/// The same arena with hard (zero-radius) lights: the baseline a soft shadow must beat.
const HARD_SCENE: &str = "scenes/spell_arena_direct.scene.ron";

/// The bars and known gaps (`tests/golden/m4_reference/m10_smrt_gaps.ron`).
fn gaps() -> GateGaps {
    let path = concordia_tests::repo_root().join("tests/golden/m4_reference/m10_smrt_gaps.ron");
    GateGaps::from_text(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// Mean FLIP of reference `name`'s view rendered with `render.set_shadows` params `shadows` (of
/// `scene` instead of the reference's own when given), kept for review as `label`.
fn flip(name: &str, scene: Option<&str>, shadows: Value, label: &str) -> f32 {
    let root = concordia_tests::repo_root();
    std::env::set_current_dir(&root).expect("the repository root");
    let (image, reference) =
        render_scene_with_shadows(name, scene, &root.join("tests/golden"), shadows)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    concordia_tests::reference::keep("m10_smrt", &format!("{name}_{label}"), &reference, &image);
    let score = concordia_testkit::golden::flip_score(&reference, &image).unwrap();
    println!(
        "{name} {label}: mean {:.4} p99 {:.4}",
        score.mean, score.p99
    );
    score.mean
}

/// SMRT's penumbrae match the path tracer's 0.4 m lights over the rubble: its FLIP is within the
/// direct-light bound (0.05) and beats the hard lights' by the courtyard's margin (bar
/// `smrt_over_hard`: FLIP(SMRT) / FLIP(hard) ≤ 0.8), which PCSS misses here (4.7d: soft ≈ hard).
/// Views over the bar are known gaps with their measured ratio. PCSS, fixed in 10.4 (the radius
/// reaches it; each tap allows for the receiver's slope), must beat hard lights too (bar
/// `pcss_over_hard`: ≤ 0.85; measured 0.82 and 0.78, and 0.88 without the filter's slope bias).
/// Skipped where VSM is masked off: the CSM fallback shadows no local light.
#[test]
fn sized_light_penumbra_matches_path_traced_rubble() {
    if !has_device() {
        return;
    }
    if let Some(reason) = vsm_unavailable() {
        skip_on_csm(
            "SMRT's and PCSS's local-light penumbrae against the path tracer",
            reason,
        );
        return;
    }
    let gaps = gaps();
    let backend = concordia_rhi_select::choose_from_env(Default::default())
        .unwrap()
        .to_string();
    let mut failed = Vec::new();
    for name in VIEWS {
        let smrt = flip(
            name,
            None,
            json!({"technique": "vsm", "soft_shadows": "smrt"}),
            "smrt",
        );
        let pcss = flip(
            name,
            None,
            json!({"technique": "vsm", "soft_shadows": "pcss"}),
            "pcss",
        );
        let hard = flip(name, Some(HARD_SCENE), json!({"technique": "vsm"}), "hard");
        println!(
            "{name}: smrt {smrt:.4}, pcss {pcss:.4}, hard {hard:.4}; smrt/hard {:.3}, pcss/hard {:.3}",
            smrt / hard,
            pcss / hard
        );
        assert!(smrt <= 0.05, "{name}: FLIP {smrt} over the direct bound");
        for (bar_name, value) in [
            ("smrt_over_hard", smrt / hard),
            ("pcss_over_hard", pcss / hard),
        ] {
            let bar = gaps.bar(bar_name).unwrap();
            let gap = bar
                .on_backend(&backend)
                .get(name)
                .or_else(|| bar.gaps(false).get(name));
            match judge(name, value, bar.limit, gap, gaps.margin) {
                Ok(note) => println!("{bar_name} {note}"),
                Err(e) => failed.push(format!("{bar_name}: {e}")),
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The cost comparison Q2 asks for, for the lead to run alone (perf only runs with one agent): the
/// rubble case through `concordia perf run`'s runner with PCSS and with SMRT
/// (`tests/perf/scenes/m10-rubble-{pcss,smrt}.perf.ron`), printing the frame, `forward` (where the
/// soft shadows are sampled) and every `vsm.*` pass, and SMRT's ratio to PCSS. Reported, never
/// asserted (S9). Run: `cargo nextest run -p concordia-tests --test integration --run-ignored only
/// -E 'test(smrt_vs_pcss_cost_report)' --no-capture` (release for numbers worth keeping).
#[test]
#[ignore = "perf: run alone, by the lead (M10 10.4, Q2)"]
fn smrt_vs_pcss_cost_report() {
    use concordia_perf::{RunOptions, machine::SystemProbe};
    if !has_device() {
        return;
    }
    let root = concordia_tests::repo_root();
    let mut medians = Vec::new();
    for method in ["pcss", "smrt"] {
        let file = root.join(format!("tests/perf/scenes/m10-rubble-{method}.perf.ron"));
        let run = concordia_perf::run(&file, &RunOptions::default(), &SystemProbe)
            .unwrap_or_else(|e| panic!("{method}: {e}"));
        let written = run.write(&root.join("target/perf/m10")).unwrap();
        let forward = run
            .report
            .passes
            .get("forward")
            .map_or(f64::NAN, |s| s.median_ms);
        println!(
            "m10 smrt cost {method}: frame median {:.2} ms, p95 {:.2} ms, forward {forward:.3} ms ({})",
            run.report.frame.median_ms,
            run.report.frame.p95_ms,
            written.display()
        );
        for (name, s) in run
            .report
            .passes
            .iter()
            .filter(|(n, _)| n.starts_with("vsm."))
        {
            println!(
                "m10 smrt cost {method} {name}: median {:.3} ms",
                s.median_ms
            );
        }
        medians.push((run.report.frame.median_ms, forward));
    }
    let ((pf, pfw), (sf, sfw)) = (medians[0], medians[1]);
    println!(
        "m10 smrt cost: SMRT/PCSS frame {:.3}, forward {:.3} (+{:.3} ms)",
        sf / pf,
        sfw / pfw,
        sfw - pfw
    );
}
