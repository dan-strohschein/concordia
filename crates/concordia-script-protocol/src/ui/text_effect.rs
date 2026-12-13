//! Animated per-glyph text effects (M21 21.43): Unreal's `URichTextBlock` decorators (custom
//! inline runs), Godot's `RichTextLabel` BBCode effects `[wave]`, `[tornado]`, `[shake]`,
//! `[rainbow]`, `[pulse]` and `[fade]`. They move and colour glyphs as they draw, from the
//! simulation clock, never the layout.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::ui::error::{UiError, finite, in_range};

/// The most effects one run carries.
pub const MAX_TEXT_EFFECTS: usize = 4;
/// The largest offset an effect moves a glyph, in logical pixels.
pub const MAX_EFFECT_OFFSET: f32 = 512.0;
/// The fastest an effect cycles, in hertz.
pub const MAX_EFFECT_RATE: f32 = 240.0;

/// One animated effect on a run's glyphs. Rates are in hertz (cycles per second of simulated
/// time); lengths are logical pixels; a glyph's phase follows its pen position along the line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TextEffect {
    /// Up and down along a sine wave (`[wave]`).
    Wave {
        /// Peak offset (pixels).
        amplitude: f32,
        /// Cycles per second.
        frequency: f32,
        /// Distance along the line for one cycle (pixels).
        wavelength: f32,
    },
    /// Round a circle (`[tornado]`).
    Tornado {
        /// The circle's radius (pixels).
        radius: f32,
        /// Turns per second.
        frequency: f32,
        /// Distance along the line for one turn (pixels).
        wavelength: f32,
    },
    /// Jitter by a fresh pseudo-random offset per glyph `rate` times a second (`[shake]`).
    Shake {
        /// The largest offset on each axis (pixels).
        level: f32,
        /// New offsets per second.
        rate: f32,
    },
    /// Hue cycling along the line and over time (`[rainbow]`); alpha is the run's.
    Rainbow {
        /// Hue cycles per second.
        frequency: f32,
        /// Distance along the line for one hue cycle (pixels).
        wavelength: f32,
        /// HSV saturation, 0..=1.
        saturation: f32,
        /// HSV value, 0..=1.
        value: f32,
    },
    /// Eases the colour to the run's colour times `color` and back (`[pulse]`).
    Pulse {
        /// Pulses per second.
        frequency: f32,
        /// The multiplier at the pulse's peak (linear RGBA).
        color: [f32; 4],
    },
    /// Fades glyphs out along the run (`[fade]`): glyph `start` is opaque and glyph
    /// `start + length` and later are clear.
    Fade {
        /// The first fading glyph, counted from the run's start.
        start: u32,
        /// Glyphs over which alpha falls to zero (at least 1).
        length: u32,
    },
}

impl TextEffect {
    /// Checks the parameters, naming the field under `field` (e.g. `runs/0/effects/1`).
    pub fn check(&self, component: &'static str, field: &str) -> Result<(), UiError> {
        let px = |name: &str, v: f32| {
            in_range(
                component,
                &format!("{field}/{name}"),
                v,
                0.0,
                MAX_EFFECT_OFFSET,
            )
        };
        let rate = |name: &str, v: f32| {
            in_range(
                component,
                &format!("{field}/{name}"),
                v,
                0.0,
                MAX_EFFECT_RATE,
            )
        };
        let length = |name: &str, v: f32| match v.is_finite() && v >= 1.0 {
            true => Ok(()),
            false => Err(UiError::field(
                component,
                format!("{field}/{name}"),
                format!("{v} must be at least 1 pixel"),
            )),
        };
        match *self {
            Self::Wave {
                amplitude,
                frequency,
                wavelength,
            } => px("amplitude", amplitude)
                .and(rate("frequency", frequency))
                .and(length("wavelength", wavelength)),
            Self::Tornado {
                radius,
                frequency,
                wavelength,
            } => px("radius", radius)
                .and(rate("frequency", frequency))
                .and(length("wavelength", wavelength)),
            Self::Shake { level, rate: r } => px("level", level).and(rate("rate", r)),
            Self::Rainbow {
                frequency,
                wavelength,
                saturation,
                value,
            } => rate("frequency", frequency)
                .and(length("wavelength", wavelength))
                .and(in_range(
                    component,
                    &format!("{field}/saturation"),
                    saturation,
                    0.0,
                    1.0,
                ))
                .and(in_range(
                    component,
                    &format!("{field}/value"),
                    value,
                    0.0,
                    1.0,
                )),
            Self::Pulse { frequency, color } => rate("frequency", frequency).and(finite(
                component,
                &format!("{field}/color"),
                &color,
            )),
            Self::Fade { length: 0, .. } => Err(UiError::field(
                component,
                format!("{field}/length"),
                "must be at least 1 glyph",
            )),
            Self::Fade { .. } => Ok(()),
        }
    }
}

/// Checks a run's effects: at most [`MAX_TEXT_EFFECTS`], each valid.
pub fn check_effects(
    component: &'static str,
    field: &str,
    effects: &[TextEffect],
) -> Result<(), UiError> {
    if effects.len() > MAX_TEXT_EFFECTS {
        return Err(UiError::field(
            component,
            field,
            format!("{} effects; at most {MAX_TEXT_EFFECTS}", effects.len()),
        ));
    }
    effects
        .iter()
        .enumerate()
        .try_for_each(|(i, e)| e.check(component, &format!("{field}/{i}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_name_the_bad_field() {
        let wave = TextEffect::Wave {
            amplitude: f32::NAN,
            frequency: 1.0,
            wavelength: 40.0,
        };
        let e = wave.check("UiText", "runs/0/effects/0").unwrap_err();
        assert!(e.to_string().contains("runs/0/effects/0/amplitude"), "{e}");
        let fade = TextEffect::Fade {
            start: 2,
            length: 0,
        };
        assert!(fade.check("UiText", "f").is_err());
        let ok = TextEffect::Rainbow {
            frequency: 1.0,
            wavelength: 100.0,
            saturation: 0.8,
            value: 0.8,
        };
        assert!(ok.check("UiText", "f").is_ok());
        assert!(check_effects("UiText", "e", &[ok; 5]).is_err());
        assert!(check_effects("UiText", "e", &[ok; 4]).is_ok());
    }
}
