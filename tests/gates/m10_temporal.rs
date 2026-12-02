//! M10 gate item 4 (temporal): the trail TAA leaves behind a moving shadow (S7). A mover slides
//! for 12 frames and stops; 4 frames later the error along the path its shadow swept, against the
//! converged image, must be within 3× a control run's (the same frames with the mover at its end
//! all along), on VSM and on CSM. Measured, as M4 4.7b's `trailing_error`, on the gate scenes: a
//! walker under a lantern (lantern hall), a character among the spell lights (spell arena), and the
//! crate in the glass hall's open sunbeam (the only sun shadow, so the only one CSM draws). 10.5's
//! still rejection fixed most of the sun's trail; what is left is recorded as known gaps in
//! `tests/golden/m4_reference/m10_taa_trail_gaps.ron` (bar `gate_scenes`).

use concordia_testkit::golden::RgbaImage;
use concordia_tests::known_gap::{GateGaps, judge};
use concordia_tests::shadow_gate::{
    GateScene, Opened, Settings, gpu, skip_on_csm, vsm_unavailable,
};

/// The frames' size.
const SIZE: (u32, u32) = (320, 180);
/// Frames the mover slides.
const SLIDE: u32 = 12;
/// Frames still before the converged image is taken.
const CONVERGE: u32 = 40;
/// S7's bound: the trail 4 frames after the stop within this many times the control's error.
const BOUND: f32 = 3.0;
/// The offscreen view whose temporal history the frames continue (captures otherwise settle a
/// fresh history each).
const VIEW: u64 = 1;
/// A channel sum that counts as a change between the mover's two places.
const CHANGED: u16 = 24;

/// A measured trail: the error 4 and 8 frames after the stop, and the control's after 4.
#[derive(Debug, Clone, Copy)]
struct Trail {
    after4: f32,
    after8: f32,
    control: f32,
}

/// One case: a scene, the mover and where it slides from and to, and the technique.
struct Case {
    scene: GateScene,
    mover: &'static str,
    from: [f32; 3],
    to: [f32; 3],
    shadows: &'static str,
}

impl Case {
    /// Its name in the gaps file: `<scene>_<mover>_<technique>`, lower case, `_` for spaces.
    fn name(&self) -> String {
        let mover = self.mover.to_lowercase().replace(' ', "_");
        format!("{}_{mover}_{}", self.scene.name(), self.shadows)
    }
}

fn open(case: &Case, temporal: &'static str) -> Opened {
    let settings = Settings {
        shadows: case.shadows,
        temporal,
        ..Settings::default()
    };
    Opened::open(case.scene, &settings).unwrap()
}

/// The pixels whose lit colour changes between the mover's two places while its own surface
/// (the `albedo` view) does not: where its shadow moved.
fn shadow_path(case: &Case) -> Vec<usize> {
    let mut plain = open(case, "off");
    let mut shot = |at: [f32; 3]| {
        plain.place(case.mover, at).unwrap();
        let lit = plain.frame(SIZE, None, None).unwrap();
        let albedo = plain.frame(SIZE, None, Some("albedo")).unwrap();
        (lit, albedo)
    };
    let (lit_a, albedo_a) = shot(case.from);
    let (lit_b, albedo_b) = shot(case.to);
    let sum = |a: &RgbaImage, b: &RgbaImage, i: usize| -> u16 {
        (0..3)
            .map(|c| u16::from(a.pixels()[i * 4 + c].abs_diff(b.pixels()[i * 4 + c])))
            .sum()
    };
    (0..(SIZE.0 * SIZE.1) as usize)
        .filter(|&i| sum(&lit_a, &lit_b, i) > CHANGED && sum(&albedo_a, &albedo_b, i) == 0)
        .collect()
}

/// The mean channel error over `path` of `image` against `truth`.
fn error(path: &[usize], image: &RgbaImage, truth: &RgbaImage) -> f32 {
    let total: f32 = path
        .iter()
        .map(|i| {
            (0..3)
                .map(|c| f32::from(image.pixels()[i * 4 + c].abs_diff(truth.pixels()[i * 4 + c])))
                .sum::<f32>()
        })
        .sum();
    total / path.len().max(1) as f32
}

/// The trail `case` leaves under TAA (None: its shadow doesn't move on screen).
fn trail(case: &Case) -> Option<Trail> {
    let path = shadow_path(case);
    if path.len() < 50 {
        return None;
    }
    let mut converged = open(case, "own");
    converged.place(case.mover, case.to).unwrap();
    let truth = (0..CONVERGE)
        .map(|_| converged.next_frame(SIZE, None, VIEW).unwrap())
        .last()?;
    let mut control = open(case, "own");
    control.place(case.mover, case.to).unwrap();
    let still = (0..=SLIDE + 4)
        .map(|_| control.next_frame(SIZE, None, VIEW).unwrap())
        .last()?;
    let mut moved = open(case, "own");
    let mut after = Vec::new();
    for k in 0..=SLIDE + 8 {
        let t = k.min(SLIDE) as f32 / SLIDE as f32;
        let at = std::array::from_fn(|c| case.from[c] + (case.to[c] - case.from[c]) * t);
        moved.place(case.mover, at).unwrap();
        let image = moved.next_frame(SIZE, None, VIEW).unwrap();
        if k == SLIDE + 4 || k == SLIDE + 8 {
            after.push(error(&path, &image, &truth));
        }
    }
    Some(Trail {
        after4: after[0],
        after8: after[1],
        control: error(&path, &still, &truth),
    })
}

/// The cases: each scene's mover slid 1.5 m along its aisle or ring, on VSM, and the glass hall's
/// crate on CSM too.
fn cases() -> Vec<Case> {
    let walker = |shadows| Case {
        scene: GateScene::LanternHall,
        mover: "Walker 1",
        from: [-6.3, 0.85, -9.0],
        to: [-4.8, 0.85, -9.0],
        shadows,
    };
    let character = Case {
        scene: GateScene::SpellArena,
        mover: "Character 0",
        from: [5.0, 0.85, 0.0],
        to: [5.0, 0.85, 1.5],
        shadows: "vsm",
    };
    let crate_case = |shadows| Case {
        scene: GateScene::GlassHall,
        mover: "Moving crate",
        from: [1.4, 0.3, 1.3],
        to: [2.9, 0.3, 1.3],
        shadows,
    };
    vec![
        walker("vsm"),
        character,
        crate_case("vsm"),
        crate_case("csm"),
    ]
}

/// The gaps file: S7's bar on the swept path (value: the error 4 frames after the stop minus 3 ×
/// the control's; bar 0) and its known gaps, shared with `concordia-render`'s yard test (10.5).
fn gaps() -> GateGaps {
    let path =
        concordia_tests::repo_root().join("tests/golden/m4_reference/m10_taa_trail_gaps.ron");
    GateGaps::from_text(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The backend under test, as the gaps file keys it.
fn backend() -> String {
    let b = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    format!("{b:?}").to_lowercase()
}

/// The trail after 4 frames is within 3× the control's on every case, on VSM and on CSM, or a
/// known gap no worse than recorded. Where VSM is masked off only the CSM cases run.
#[test]
fn m10_moving_shadow_trail_is_within_the_bound() {
    if !gpu() {
        return;
    }
    let csm = vsm_unavailable();
    let gaps = gaps();
    let bar = gaps.bar("gate_scenes").unwrap();
    let mut over = Vec::new();
    for case in cases() {
        let name = case.name();
        if let (Some(reason), "vsm") = (csm, case.shadows) {
            skip_on_csm(&format!("trail case {name} (VSM's)"), reason);
            continue;
        }
        let Some(t) = trail(&case) else {
            over.push(format!("{name}: its shadow doesn't move on screen"));
            continue;
        };
        let value = t.after4 - BOUND * t.control;
        println!(
            "m10 item 4 trail {name}: {:.2} after 4 frames, {:.2} after 8; control {:.2} (bound {:.2}; over by {value:.4})",
            t.after4,
            t.after8,
            t.control,
            BOUND * t.control
        );
        if t.after4 == 0.0 && t.control == 0.0 {
            over.push(format!(
                "{name}: no error at all: the frames didn't keep a TAA history"
            ));
            continue;
        }
        let known = bar.on_backend(&backend()).get(&name);
        match judge(&name, value, bar.limit, known, gaps.margin) {
            Ok(note) => println!("m10 item 4 {note}"),
            Err(e) => over.push(e),
        }
    }
    assert!(
        over.is_empty(),
        "TAA trail behind moving shadows: {over:#?}"
    );
}
