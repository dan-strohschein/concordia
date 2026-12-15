//! Bus effect chains (M21 21.48; Unreal's submix effect chain with Submix Effect Filter and
//! pitch shifter presets, Godot's `AudioEffectLowPassFilter`, `AudioEffectHighPassFilter` and
//! `AudioEffectPitchShift`), on the mixer's offline output. Expected values, by hand, from the
//! RBJ cookbook biquads (48 kHz):
//! - A low-pass passes DC with gain (b0 + b1 + b2)/(1 + a1 + a2) = 1 and rejects Nyquist
//!   (b0 − b1 + b2 = 0); a high-pass rejects DC (b0 + b1 + b2 = 0) and passes Nyquist with gain 1.
//! - At the cutoff, an RBJ low-pass's gain is Q: 0.7071 at Q = 1/√2, so a 0.5 sine at 1 kHz
//!   through a 1 kHz low-pass settles at a 0.35355 peak.
//! - A pitch shift of 2 moves a 500 Hz sine to 1 kHz (Goertzel power at 1 kHz ≫ at 500 Hz);
//!   time doesn't change (the output is as long as the input).
//! - A bypassed slot, and a removed one, leave the output bit-identical to the dry mix.

mod common;

use std::f32::consts::TAU;

use common::*;
use concordia_audio::{
    AudioError, BusEffect, BusEffectDef, BusEffectSet, BusGraph, BusLayout, MASTER,
    MAX_BUS_EFFECTS, PlayRequest, read_buses, write_buses,
};

const RATE: f32 = 48_000.0;
const FLAT_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

fn low(cutoff_hz: f32) -> BusEffect {
    BusEffect::LowPass {
        cutoff_hz,
        q: FLAT_Q,
    }
}

fn high(cutoff_hz: f32) -> BusEffect {
    BusEffect::HighPass {
        cutoff_hz,
        q: FLAT_Q,
    }
}

fn active(effect: BusEffect) -> Option<BusEffectDef> {
    Some(BusEffectDef {
        effect,
        bypass: false,
    })
}

/// A looping mono sine of `hz` at amplitude 0.5, one second long (whole cycles).
fn sine(hz: f32) -> concordia_audio::LoadedSound {
    mono(
        48_000,
        (0..48_000)
            .map(|i| 0.5 * (TAU * hz * i as f32 / RATE).sin())
            .collect(),
    )
}

/// ±0.5 at every other frame: Nyquist.
fn nyquist() -> concordia_audio::LoadedSound {
    mono(
        48_000,
        (0..48_000)
            .map(|i| if i % 2 == 0 { 0.5 } else { -0.5 })
            .collect(),
    )
}

/// Renders `frames` of `sound` looping on SFX, after `setup` changes the chain.
fn through(
    sound: concordia_audio::LoadedSound,
    frames: usize,
    setup: impl FnOnce(&mut concordia_audio::MixerHandle, concordia_audio::BusIndex),
) -> Vec<f32> {
    let g = layout(0.0, 0.0, 0.0);
    let sfx = g.index("SFX").unwrap();
    let (mut m, mut h) = mixer(g, 4);
    setup(&mut h, sfx);
    h.play(PlayRequest {
        looping: true,
        ..PlayRequest::new(sound, sfx)
    })
    .unwrap();
    left(&mut m, frames)
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |p, s| p.max(s.abs()))
}

/// Goertzel power of `hz` in `samples`.
fn power(samples: &[f32], hz: f32) -> f64 {
    let w = std::f64::consts::TAU * f64::from(hz) / f64::from(RATE);
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &x in samples {
        let s = f64::from(x) + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    s1 * s1 + s2 * s2 - c * s1 * s2
}

#[test]
fn low_pass_keeps_dc_and_rejects_nyquist() {
    let dc_out = through(dc(0.5, 48_000), 9_600, |h, b| {
        h.set_effect(b, 0, active(low(1_000.0))).unwrap()
    });
    close(&dc_out[9_000..], &[0.5; 600]);
    let ny = through(nyquist(), 9_600, |h, b| {
        h.set_effect(b, 0, active(low(1_000.0))).unwrap()
    });
    assert!(peak(&ny[9_000..]) < 1e-4, "{}", peak(&ny[9_000..]));
}

#[test]
fn high_pass_rejects_dc_and_keeps_nyquist() {
    let dc_out = through(dc(0.5, 48_000), 9_600, |h, b| {
        h.set_effect(b, 0, active(high(1_000.0))).unwrap()
    });
    assert!(peak(&dc_out[9_000..]) < 1e-4, "{}", peak(&dc_out[9_000..]));
    let ny = through(nyquist(), 9_600, |h, b| {
        h.set_effect(b, 0, active(high(1_000.0))).unwrap()
    });
    assert!(
        (peak(&ny[9_000..]) - 0.5).abs() < 1e-4,
        "{}",
        peak(&ny[9_000..])
    );
}

#[test]
fn a_low_pass_at_the_cutoff_gives_q() {
    let out = through(sine(1_000.0), 24_000, |h, b| {
        h.set_effect(b, 0, active(low(1_000.0))).unwrap()
    });
    let p = peak(&out[19_200..]);
    assert!((p - 0.5 * FLAT_Q).abs() < 0.5 * FLAT_Q * 0.01, "{p}");
}

#[test]
fn a_parameter_change_keeps_the_kind_and_takes_effect() {
    let g = layout(0.0, 0.0, 0.0);
    let sfx = g.index("SFX").unwrap();
    let (mut m, mut h) = mixer(g, 4);
    h.set_effect(sfx, 2, active(low(20_000.0))).unwrap();
    h.play(PlayRequest {
        looping: true,
        ..PlayRequest::new(sine(1_000.0), sfx)
    })
    .unwrap();
    let open = peak(&left(&mut m, 9_600)[4_800..]);
    assert!(open > 0.49, "an open low-pass passes 1 kHz: {open}");
    h.tune_effect(sfx, 2, active(low(100.0)).unwrap()).unwrap();
    let shut = peak(&left(&mut m, 9_600)[4_800..]);
    assert!(shut < 0.01, "a 100 Hz low-pass shuts 1 kHz out: {shut}");
}

#[test]
fn bypassed_and_removed_slots_leave_the_dry_mix() {
    let dry = through(sine(440.0), 4_800, |_, _| {});
    let bypassed = through(sine(440.0), 4_800, |h, b| {
        let def = BusEffectDef {
            effect: low(200.0),
            bypass: true,
        };
        h.set_effect(b, 0, Some(def)).unwrap()
    });
    assert_eq!(bypassed, dry);
    let removed = through(sine(440.0), 4_800, |h, b| {
        h.set_effect(b, 0, active(low(200.0))).unwrap();
        h.set_effect(b, 0, None).unwrap();
    });
    assert_eq!(removed, dry);
}

#[test]
fn pitch_shift_by_two_moves_500_hz_to_1_khz() {
    let shifted = through(sine(500.0), 24_000, |h, b| {
        let effect = BusEffect::PitchShift { pitch_scale: 2.0 };
        h.set_effect(b, 0, active(effect)).unwrap()
    });
    assert_eq!(shifted.len(), 24_000, "time keeps");
    let tail = &shifted[4_800..];
    let (up, base) = (power(tail, 1_000.0), power(tail, 500.0));
    assert!(up > 20.0 * base, "1 kHz {up} vs 500 Hz {base}");
    let again = through(sine(500.0), 24_000, |h, b| {
        let effect = BusEffect::PitchShift { pitch_scale: 2.0 };
        h.set_effect(b, 0, active(effect)).unwrap()
    });
    assert_eq!(shifted, again, "deterministic, bit for bit");
}

#[test]
fn a_chain_runs_in_slot_order_on_its_bus_only() {
    // High-pass then low-pass on SFX takes DC to zero; Music's DC passes untouched.
    let g = layout(0.0, 0.0, 0.0);
    let (sfx, music) = (g.index("SFX").unwrap(), g.index("Music").unwrap());
    let (mut m, mut h) = mixer(g, 4);
    h.set_effect(sfx, 0, active(high(500.0))).unwrap();
    h.set_effect(sfx, 1, active(low(5_000.0))).unwrap();
    for (bus, v) in [(sfx, 0.5), (music, 0.25)] {
        h.play(PlayRequest {
            looping: true,
            ..PlayRequest::new(dc(v, 48_000), bus)
        })
        .unwrap();
    }
    let out = left(&mut m, 9_600);
    close(&out[9_000..], &[0.25; 600]);
}

#[test]
fn bad_slots_and_parameters_are_refused() {
    let g = layout(0.0, 0.0, 0.0);
    let sfx = g.index("SFX").unwrap();
    let (_m, mut h) = mixer(g, 4);
    let slot = h.set_effect(sfx, MAX_BUS_EFFECTS, active(low(1_000.0)));
    assert!(matches!(slot, Err(AudioError::Request(_))), "{slot:?}");
    let cutoff = h.set_effect(sfx, 0, active(low(5.0)));
    assert!(matches!(cutoff, Err(AudioError::Request(_))), "{cutoff:?}");
    let pitch = BusEffect::PitchShift { pitch_scale: 0.0 };
    assert!(h.set_effect(sfx, 0, active(pitch)).is_err());
    let nan = BusEffect::HighPass {
        cutoff_hz: f32::NAN,
        q: 1.0,
    };
    assert!(nan.check().is_err());
    let nothing = BusEffectSet {
        slot: 0,
        ..Default::default()
    };
    assert!(nothing.check().is_err(), "a change must change something");
    let both = BusEffectSet {
        slot: 0,
        effect: Some(low(1_000.0)),
        remove: true,
        ..Default::default()
    };
    assert!(both.check().is_err());
}

#[test]
fn layouts_carry_effect_chains_through_buses_ron() {
    let mut sfx = bus("SFX", 0.0, Some(MASTER));
    sfx.effects = vec![
        BusEffectDef {
            effect: low(800.0),
            bypass: false,
        },
        BusEffectDef {
            effect: BusEffect::PitchShift { pitch_scale: 0.5 },
            bypass: true,
        },
    ];
    let layout = BusLayout {
        buses: vec![bus(MASTER, 0.0, None), sfx],
    };
    let text = write_buses(&layout).unwrap();
    assert_eq!(read_buses(&text).unwrap(), layout);
    let graph = BusGraph::new(&layout).unwrap();
    assert_eq!(graph.effects(graph.index("SFX").unwrap()).len(), 2);
    // A layout chain plays: the low-pass (800 Hz) on SFX passes DC.
    let (mut m, mut h) = mixer(graph.clone(), 2);
    h.play(PlayRequest {
        looping: true,
        ..PlayRequest::new(dc(0.5, 48_000), graph.index("SFX").unwrap())
    })
    .unwrap();
    close(&left(&mut m, 9_600)[9_000..], &[0.5; 600]);
    let mut too_many = layout.clone();
    too_many.buses[1].effects = vec![layout.buses[1].effects[0]; MAX_BUS_EFFECTS + 1];
    assert!(BusGraph::new(&too_many).is_err());
    let mut bad = layout;
    bad.buses[1].effects[0].effect = low(30_000.0);
    assert!(BusGraph::new(&bad).is_err());
}
