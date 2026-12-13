//! Animated text effects in the draw list (M21 21.43; Godot's BBCode `[wave]`, `[shake]`,
//! `[rainbow]`, `[pulse]`, `[fade]`, Unreal's rich-text decorators). Frame scale 1 on a
//! 400 × 300 root, so pixels are UI units; the time is the play world's `SimClock`.
//!
//! - **Wave** (amplitude 4 px, 1 Hz): every glyph sits 4·sin(2π(t + x/λ)) below its pen, so at
//!   t = 0 and t = 0.25 s the same glyph's quad moves by up to 4 px while x stays put.
//! - **Shake** (level 3 px, 10 Hz): quads move between steps of 0.1 s, never more than 3 px.
//! - **Rainbow**: glyph colours differ along the line and over time; alpha stays the run's.
//! - **Pulse** (peak alpha 0.25, 1 Hz): opaque at t = 0, a quarter at t = 0.5 s.
//! - **Fade** (from glyph 1 over 2): alphas 1, 1, 0.5, 0.
//! - A plain run beside an effect run never moves, and frames at equal times are equal.

mod common;

use common::Tree;
use concordia_api::{UiDrawList, UiFrame, UiPaint};
use concordia_core::time::TickRate;
use concordia_terra::SimClock;
use concordia_ui::*;

const WHITE: [f32; 4] = [1.0; 4];

/// A 24 px white label of `runs` drawn at simulated second `time`.
fn label(runs: Vec<TextRun>, time: f64) -> UiDrawList {
    let mut t = Tree::new();
    let root = t.root(
        UiRoot {
            canvas: [400.0, 300.0],
            ..UiRoot::default()
        },
        UiNode::default(),
    );
    let id = t.child(
        root,
        UiNode {
            position: Position::Anchored(Anchored {
                offsets: Edges::new(10.0, 10.0, 390.0, 80.0),
                ..Anchored::default()
            }),
            ..UiNode::default()
        },
    );
    let text = UiText {
        runs,
        ..UiText::default()
    };
    t.world.insert(id, text).unwrap();
    let style = UiStyle {
        font_size: Some(24.0),
        color: Some(WHITE),
        ..UiStyle::default()
    };
    t.world.insert(id, style).unwrap();
    let mut clock = SimClock::new(TickRate::HZ_60);
    clock.time = time;
    t.world.insert_resource(clock);
    UiContext::default().draw(
        &t.world,
        &mut MemoryAssets::default(),
        &UiFrame::new(400, 300),
    )
}

fn run(text: &str, effects: Vec<TextEffect>) -> TextRun {
    TextRun {
        text: text.into(),
        effects,
        ..TextRun::default()
    }
}

/// The glyph quads, in order: (rect, color).
fn glyphs(list: &UiDrawList) -> Vec<([f32; 4], [f32; 4])> {
    list.quads
        .iter()
        .filter_map(|q| match q.paint {
            UiPaint::Glyph { color, .. } => Some((q.rect, color)),
            _ => None,
        })
        .collect()
}

fn wave() -> TextEffect {
    TextEffect::Wave {
        amplitude: 4.0,
        frequency: 1.0,
        wavelength: 100.0,
    }
}

#[test]
fn a_wave_moves_glyphs_up_and_down_over_time_and_leaves_plain_runs_alone() {
    let runs = || vec![run("AB", vec![]), run("CDEF", vec![wave()])];
    let still = glyphs(&label(vec![run("AB", vec![]), run("CDEF", vec![])], 0.0));
    let a = glyphs(&label(runs(), 0.0));
    let b = glyphs(&label(runs(), 0.25));
    assert_eq!(a.len(), 6);
    assert_eq!(a[..2], still[..2], "the plain run never moves");
    assert_eq!(b[..2], still[..2]);
    let mut moved = false;
    for i in 2..6 {
        let (ra, rb, rs) = (a[i].0, b[i].0, still[i].0);
        assert_eq!(ra[0], rs[0], "x stays put");
        assert_eq!(rb[0], rs[0]);
        assert!((ra[1] - rs[1]).abs() <= 4.0 + 1e-3, "{ra:?} vs {rs:?}");
        assert!((rb[1] - rs[1]).abs() <= 4.0 + 1e-3, "{rb:?} vs {rs:?}");
        moved |= (ra[1] - rb[1]).abs() > 0.5;
    }
    assert!(moved, "{a:?}\n{b:?}");
    assert_eq!(
        a,
        glyphs(&label(runs(), 0.0)),
        "equal times draw equal frames"
    );
}

#[test]
fn shake_jitters_within_its_level_in_steps() {
    let shake = TextEffect::Shake {
        level: 3.0,
        rate: 10.0,
    };
    let runs = || vec![run("SHAKE", vec![shake])];
    let still = glyphs(&label(vec![run("SHAKE", vec![])], 0.0));
    let a = glyphs(&label(runs(), 0.31));
    assert_eq!(a, glyphs(&label(runs(), 0.38)), "the same 0.1 s step");
    assert_ne!(a, glyphs(&label(runs(), 0.42)), "the next step");
    for (g, s) in a.iter().zip(&still) {
        assert!((g.0[0] - s.0[0]).abs() <= 3.0 + 1e-3 && (g.0[1] - s.0[1]).abs() <= 3.0 + 1e-3);
    }
}

#[test]
fn rainbow_and_pulse_colour_glyphs_over_time() {
    let rainbow = TextEffect::Rainbow {
        frequency: 1.0,
        wavelength: 60.0,
        saturation: 1.0,
        value: 1.0,
    };
    let r0 = glyphs(&label(vec![run("RAINBOW", vec![rainbow])], 0.0));
    let r1 = glyphs(&label(vec![run("RAINBOW", vec![rainbow])], 0.3));
    assert_ne!(r0[0].1, r0[3].1, "hues differ along the line");
    assert_ne!(r0[0].1, r1[0].1, "and over time");
    assert!(r0.iter().all(|g| g.1[3] == 1.0), "alpha is the run's");

    let pulse = TextEffect::Pulse {
        frequency: 1.0,
        color: [1.0, 1.0, 1.0, 0.25],
    };
    let p0 = glyphs(&label(vec![run("P", vec![pulse])], 0.0));
    let p1 = glyphs(&label(vec![run("P", vec![pulse])], 0.5));
    assert_eq!(p0[0].1, WHITE);
    assert!((p1[0].1[3] - 0.25).abs() < 1e-5, "{:?}", p1[0].1);
    assert_eq!(p0[0].0, p1[0].0, "a pulse never moves glyphs");
}

#[test]
fn fade_clears_glyphs_along_the_run() {
    let fade = TextEffect::Fade {
        start: 1,
        length: 2,
    };
    let g = glyphs(&label(vec![run("WXYZ", vec![fade])], 0.0));
    let alphas: Vec<f32> = g.iter().map(|g| g.1[3]).collect();
    assert_eq!(alphas, vec![1.0, 1.0, 0.5, 0.0]);
}

#[test]
fn bad_effects_are_refused_naming_the_field() {
    let text = UiText {
        runs: vec![run(
            "x",
            vec![TextEffect::Wave {
                amplitude: 1.0,
                frequency: 1.0,
                wavelength: 0.0,
            }],
        )],
        ..UiText::default()
    };
    let e = text.check().unwrap_err();
    assert!(e.to_string().contains("runs/0/effects/0/wavelength"), "{e}");
}
