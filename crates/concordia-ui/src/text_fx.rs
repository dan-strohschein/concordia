//! Evaluates [`TextEffect`]s for one glyph at a time (M21 21.43): a pure function of the effect,
//! the glyph's place in its run and on its line, and simulated seconds, so a frame at the same
//! time draws the same glyphs.

use std::f32::consts::TAU;

use crate::text_effect::TextEffect;

/// Where one glyph sits, for its effects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphAt {
    /// Its index in its run, in drawing order.
    pub index: u32,
    /// Its pen x in the block (logical pixels).
    pub x: f32,
    /// Simulated seconds.
    pub time: f32,
}

/// What effects do to one glyph: a shift and a colour change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphFx {
    /// Shift in logical pixels (y down).
    pub offset: [f32; 2],
    /// A colour replacing the run's RGB (alpha kept), when set.
    pub rgb: Option<[f32; 3]>,
    /// Multiplies the colour (and alpha), after `rgb`.
    pub tint: [f32; 4],
}

impl Default for GlyphFx {
    fn default() -> Self {
        Self {
            offset: [0.0; 2],
            rgb: None,
            tint: [1.0; 4],
        }
    }
}

impl GlyphFx {
    /// The fill colour from the run's `color`.
    pub fn fill(&self, color: [f32; 4]) -> [f32; 4] {
        let [r, g, b] = self.rgb.unwrap_or([color[0], color[1], color[2]]);
        let t = self.tint;
        [r * t[0], g * t[1], b * t[2], color[3] * t[3]]
    }

    /// A shadow or outline layer's colour: only the alpha follows the effects.
    pub fn layer(&self, color: [f32; 4]) -> [f32; 4] {
        [color[0], color[1], color[2], color[3] * self.tint[3]]
    }
}

/// Every effect of a run applied to one glyph, in order.
pub fn glyph_fx(effects: &[TextEffect], at: GlyphAt) -> GlyphFx {
    effects
        .iter()
        .fold(GlyphFx::default(), |fx, e| apply(*e, at, fx))
}

fn apply(effect: TextEffect, at: GlyphAt, mut fx: GlyphFx) -> GlyphFx {
    match effect {
        TextEffect::Wave {
            amplitude,
            frequency,
            wavelength,
        } => fx.offset[1] += amplitude * phase(frequency, wavelength, at).sin(),
        TextEffect::Tornado {
            radius,
            frequency,
            wavelength,
        } => {
            let p = phase(frequency, wavelength, at);
            fx.offset[0] += radius * p.cos();
            fx.offset[1] += radius * p.sin();
        }
        TextEffect::Shake { level, rate } => {
            let step = (at.time * rate).floor() as i64 as u64;
            let [dx, dy] = jitter(at.index, step);
            fx.offset[0] += level * dx;
            fx.offset[1] += level * dy;
        }
        TextEffect::Rainbow {
            frequency,
            wavelength,
            saturation,
            value,
        } => {
            let hue = (frequency * at.time + at.x / wavelength).rem_euclid(1.0);
            fx.rgb = Some(hsv(hue, saturation, value));
        }
        TextEffect::Pulse { frequency, color } => {
            let k = 0.5 - 0.5 * (TAU * frequency * at.time).cos();
            for (t, c) in fx.tint.iter_mut().zip(color) {
                *t *= 1.0 + (c - 1.0) * k;
            }
        }
        TextEffect::Fade { start, length } => {
            let past = at.index.saturating_sub(start) as f32;
            fx.tint[3] *= (1.0 - past / length.max(1) as f32).clamp(0.0, 1.0);
        }
    }
    fx
}

/// The wave's angle for a glyph: time and position along the line.
fn phase(frequency: f32, wavelength: f32, at: GlyphAt) -> f32 {
    TAU * (frequency * at.time + at.x / wavelength.max(1.0))
}

/// Two values in [-1, 1] from a glyph index and a time step (SplitMix64).
fn jitter(index: u32, step: u64) -> [f32; 2] {
    let mut z = (u64::from(index) << 32 ^ step).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let unit = |bits: u64| (bits & 0xFFFF) as f32 / 32767.5 - 1.0;
    [unit(z), unit(z >> 16)]
}

/// HSV (each 0..=1) to RGB.
fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let sector = h * 6.0;
    let i = sector.floor();
    let f = sector - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(index: u32, x: f32, time: f32) -> GlyphAt {
        GlyphAt { index, x, time }
    }

    #[test]
    fn a_wave_peaks_a_quarter_cycle_in() {
        let wave = [TextEffect::Wave {
            amplitude: 4.0,
            frequency: 1.0,
            wavelength: 100.0,
        }];
        assert_eq!(glyph_fx(&wave, at(0, 0.0, 0.0)).offset, [0.0, 0.0]);
        let peak = glyph_fx(&wave, at(0, 0.0, 0.25)).offset[1];
        assert!((peak - 4.0).abs() < 1e-5, "{peak}");
        let along = glyph_fx(&wave, at(0, 25.0, 0.0)).offset[1];
        assert!((along - 4.0).abs() < 1e-5, "{along}");
    }

    #[test]
    fn shake_holds_between_steps_and_stays_in_level() {
        let shake = [TextEffect::Shake {
            level: 3.0,
            rate: 10.0,
        }];
        let a = glyph_fx(&shake, at(2, 0.0, 0.31)).offset;
        assert_eq!(a, glyph_fx(&shake, at(2, 0.0, 0.39)).offset);
        assert_ne!(a, glyph_fx(&shake, at(2, 0.0, 0.41)).offset);
        assert_ne!(a, glyph_fx(&shake, at(3, 0.0, 0.31)).offset);
        assert!(a.iter().all(|v| v.abs() <= 3.0), "{a:?}");
    }

    #[test]
    fn rainbow_pulse_and_fade_colour_glyphs() {
        let rainbow = [TextEffect::Rainbow {
            frequency: 0.0,
            wavelength: 60.0,
            saturation: 1.0,
            value: 1.0,
        }];
        let white = [1.0; 4];
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        let red = glyph_fx(&rainbow, at(0, 0.0, 0.0)).fill(white);
        assert!(near(red, [1.0, 0.0, 0.0, 1.0]), "{red:?}");
        let green = glyph_fx(&rainbow, at(0, 20.0, 0.0)).fill(white);
        assert!(near(green, [0.0, 1.0, 0.0, 1.0]), "{green:?}");
        let pulse = [TextEffect::Pulse {
            frequency: 1.0,
            color: [1.0, 1.0, 1.0, 0.25],
        }];
        assert_eq!(glyph_fx(&pulse, at(0, 0.0, 0.0)).fill(white), white);
        let mid = glyph_fx(&pulse, at(0, 0.0, 0.5)).fill(white);
        assert!((mid[3] - 0.25).abs() < 1e-6, "{mid:?}");
        let fade = [TextEffect::Fade {
            start: 2,
            length: 4,
        }];
        let alpha = |i| glyph_fx(&fade, at(i, 0.0, 0.0)).fill(white)[3];
        assert_eq!(
            [alpha(0), alpha(2), alpha(4), alpha(6), alpha(9)],
            [1.0, 1.0, 0.5, 0.0, 0.0]
        );
        assert_eq!(
            glyph_fx(&fade, at(4, 0.0, 0.0)).layer([0.0, 0.0, 0.0, 1.0])[3],
            0.5
        );
    }
}
