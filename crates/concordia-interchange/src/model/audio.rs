//! Audio buses (since 1.3): the project's mixer layout.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// One mixer bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAudioBus {
    /// Unique name ("Master" is the root).
    pub name: String,
    /// Gain in decibels.
    #[serde(default)]
    pub volume_db: f64,
    /// Silenced.
    #[serde(default)]
    pub mute: bool,
    /// The bus it feeds (none: Master; Master itself has none).
    #[serde(default)]
    pub send: Option<String>,
    /// The effect chain in order (since 1.37, M21 21.48; Unreal's submix effect chain).
    #[serde(default)]
    pub effects: Vec<IxAudioBusEffect>,
}

/// One effect in a bus's chain (since 1.37, M21 21.48).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAudioBusEffect {
    /// The effect.
    pub effect: IxBusEffect,
    /// Passes the sound through unchanged.
    #[serde(default)]
    pub bypass: bool,
}

/// A bus effect (since 1.37, M21 21.48): Unreal's submix filter and pitch shifter presets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxBusEffect {
    /// A 12 dB/octave low-pass filter.
    LowPass {
        /// Cutoff in hertz.
        cutoff_hz: f64,
        /// Resonance Q (0.7071 is flat).
        q: f64,
    },
    /// A 12 dB/octave high-pass filter.
    HighPass {
        /// Cutoff in hertz.
        cutoff_hz: f64,
        /// Resonance Q (0.7071 is flat).
        q: f64,
    },
    /// Shifts pitch, keeping time, by a ratio (2 is an octave up).
    PitchShift {
        /// The pitch ratio.
        pitch_scale: f64,
    },
}
