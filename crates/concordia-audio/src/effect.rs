//! Bus effects (M21 21.48): the DSP behind each slot of a bus's effect chain. Filters are RBJ
//! cookbook biquads; the pitch shifter is a two-tap delay line whose taps sweep at the pitch
//! ratio under complementary sin² windows. Units are built on the engine thread and only run
//! (never allocate) on the audio thread.

use std::f64::consts::PI;

pub use concordia_script_protocol::audio::{
    BusEffect, BusEffectDef, BusEffectSet, MAX_BUS_EFFECTS, SetBusEffect,
};

/// The pitch shifter's window, in frames (≈43 ms at 48 kHz).
pub const PITCH_WINDOW_FRAMES: usize = 2048;
/// The pitch shifter's delay ring, in frames (a power of two above the window).
const RING_FRAMES: usize = 4096;

/// One slot's effect and its state.
#[derive(Debug)]
pub(crate) struct EffectUnit {
    pub(crate) def: BusEffectDef,
    rate: f64,
    dsp: Dsp,
}

#[derive(Debug)]
enum Dsp {
    Biquad(Biquad),
    Pitch(PitchShifter),
}

impl EffectUnit {
    /// A unit for `def` at `rate` frames per second (allocates: engine thread only).
    pub(crate) fn new(def: BusEffectDef, rate: u32) -> Self {
        let rate = f64::from(rate);
        let dsp = match def.effect {
            BusEffect::LowPass { .. } | BusEffect::HighPass { .. } => {
                Dsp::Biquad(Biquad::new(&def.effect, rate))
            }
            BusEffect::PitchShift { pitch_scale } => {
                Dsp::Pitch(PitchShifter::new(f64::from(pitch_scale)))
            }
        };
        Self { def, rate, dsp }
    }

    /// Changes parameters (same kind) and bypass, keeping the state. Never allocates.
    pub(crate) fn tune(&mut self, def: BusEffectDef) {
        debug_assert!(self.def.effect.same_kind(&def.effect));
        match (&mut self.dsp, def.effect) {
            (Dsp::Biquad(b), effect) => b.set(&effect, self.rate),
            (Dsp::Pitch(p), BusEffect::PitchShift { pitch_scale }) => {
                p.ratio = f64::from(pitch_scale)
            }
            (Dsp::Pitch(_), _) => {}
        }
        self.def = def;
    }

    /// Processes interleaved stereo in place, unless bypassed. Never allocates.
    pub(crate) fn process(&mut self, buf: &mut [f32]) {
        if self.def.bypass {
            return;
        }
        match &mut self.dsp {
            Dsp::Biquad(b) => b.process(buf),
            Dsp::Pitch(p) => p.process(buf),
        }
    }
}

/// A transposed direct form II biquad per channel, in `f64`.
#[derive(Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    fn new(effect: &BusEffect, rate: f64) -> Self {
        let mut b = Self {
            b: [1.0, 0.0, 0.0],
            a: [0.0, 0.0],
            z: [[0.0; 2]; 2],
        };
        b.set(effect, rate);
        b
    }

    /// The RBJ cookbook coefficients, normalised by a0; the cutoff stays below Nyquist.
    fn set(&mut self, effect: &BusEffect, rate: f64) {
        let (cutoff, q, high) = match *effect {
            BusEffect::LowPass { cutoff_hz, q } => (cutoff_hz, q, false),
            BusEffect::HighPass { cutoff_hz, q } => (cutoff_hz, q, true),
            BusEffect::PitchShift { .. } => return,
        };
        let f0 = f64::from(cutoff).min(rate * 0.49);
        let w0 = 2.0 * PI * f0 / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * f64::from(q));
        let a0 = 1.0 + alpha;
        let (b0, b1) = match high {
            false => ((1.0 - cos) / 2.0, 1.0 - cos),
            true => ((1.0 + cos) / 2.0, -(1.0 + cos)),
        };
        self.b = [b0 / a0, b1 / a0, b0 / a0];
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.as_chunks_mut::<2>().0 {
            for (s, z) in frame.iter_mut().zip(self.z.iter_mut()) {
                let x = f64::from(*s);
                let y = self.b[0] * x + z[0];
                z[0] = self.b[1] * x - self.a[0] * y + z[1];
                z[1] = self.b[2] * x - self.a[1] * y;
                *s = y as f32;
            }
        }
    }
}

/// A delay-line pitch shifter: two read taps a half window apart sweep through the delay at
/// `1 − ratio` frames per frame, each faded by sin² of its place in the window, so the taps' gains
/// always sum to one.
#[derive(Debug)]
struct PitchShifter {
    ratio: f64,
    ring: Vec<f32>,
    write: usize,
    phase: f64,
}

impl PitchShifter {
    fn new(ratio: f64) -> Self {
        Self {
            ratio,
            ring: vec![0.0; RING_FRAMES * 2],
            write: 0,
            phase: 0.0,
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        let window = PITCH_WINDOW_FRAMES as f64;
        let step = (1.0 - self.ratio) / window;
        for frame in buf.as_chunks_mut::<2>().0 {
            self.ring[self.write * 2] = frame[0];
            self.ring[self.write * 2 + 1] = frame[1];
            let mut out = [0.0f64; 2];
            for tap in [0.0, 0.5] {
                let p = (self.phase + tap).fract();
                let gain = (PI * p).sin().powi(2);
                let delay = p * window;
                for (c, o) in out.iter_mut().enumerate() {
                    *o += gain * self.read(delay, c);
                }
            }
            frame[0] = out[0] as f32;
            frame[1] = out[1] as f32;
            self.phase = (self.phase + step).rem_euclid(1.0);
            self.write = (self.write + 1) % RING_FRAMES;
        }
    }

    /// Channel `c`, `delay` frames behind the newest, linearly interpolated.
    fn read(&self, delay: f64, c: usize) -> f64 {
        let whole = delay.floor();
        let frac = delay - whole;
        let at = |back: usize| {
            let i = (self.write + RING_FRAMES - back % RING_FRAMES) % RING_FRAMES;
            f64::from(self.ring[i * 2 + c])
        };
        let n = whole as usize;
        at(n) * (1.0 - frac) + at(n + 1) * frac
    }
}
