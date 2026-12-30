//! Networking marks (M22, ADR-0461): which fields replicate, how they are squeezed onto the wire,
//! and which types are remote procedure calls. The network crates map these to their own types.

use serde::{Deserialize, Serialize};

/// Who receives a replicated field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetCondition {
    /// Every client the entity is relevant to.
    #[default]
    All,
    /// Only the owning client.
    OwnerOnly,
    /// Every relevant client except the owner (the owner predicts it).
    SkipOwner,
    /// Sent once, when the entity first becomes relevant.
    InitialOnly,
}

/// How a replicated field is quantized on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetQuantize {
    /// Sent exactly.
    #[default]
    Exact,
    /// Each component clamped to `[min, max]` in `bits` bits.
    Range {
        /// Lower bound.
        min: f32,
        /// Upper bound.
        max: f32,
        /// Bits per component (1–32).
        bits: u8,
    },
    /// Each component in `[-1, 1]` in `bits` bits.
    Unit {
        /// Bits per component (1–32).
        bits: u8,
    },
    /// A unit quaternion, smallest-three, `bits` bits per component.
    Rotation {
        /// Bits per component (2–32).
        bits: u8,
    },
}

impl NetQuantize {
    /// Checks the bit counts and bounds.
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            Self::Exact => Ok(()),
            Self::Range { min, max, bits } => {
                if !(min.is_finite() && max.is_finite() && min < max) {
                    return Err(format!(
                        "quantize range [{min}, {max}] is empty or not finite"
                    ));
                }
                check_bits(bits, 1)
            }
            Self::Unit { bits } => check_bits(bits, 1),
            Self::Rotation { bits } => check_bits(bits, 2),
        }
    }
}

fn check_bits(bits: u8, min: u8) -> Result<(), String> {
    if (min..=32).contains(&bits) {
        Ok(())
    } else {
        Err(format!("quantize bits must be {min}–32, got {bits}"))
    }
}

/// `#[reflect(replicated(..))]` on a component field.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replicated {
    /// Who receives it.
    #[serde(default)]
    pub condition: NetCondition,
    /// How it is quantized.
    #[serde(default)]
    pub quantize: NetQuantize,
    /// How far (per number, in the field's unit) a client's prediction may be from the server's
    /// value before it is corrected (M22 22.3b); 0: not at all.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tolerance: f32,
}

impl Replicated {
    /// Checks the quantization and the tolerance.
    pub fn validate(&self) -> Result<(), String> {
        self.quantize.validate()?;
        match self.tolerance.is_finite() && self.tolerance >= 0.0 {
            true => Ok(()),
            false => Err(format!(
                "tolerance must be finite and at least 0, got {}",
                self.tolerance
            )),
        }
    }
}

/// Where an RPC runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RpcKind {
    /// Called by a client, runs on the server (validated, as `player:<n>`).
    Server,
    /// Called by the server, runs on the owning client.
    Client,
    /// Called by the server, runs on every client the target is relevant to.
    Multicast,
}

/// `#[reflect(rpc(..))]` on a signal type: it is sent across the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rpc {
    /// Where it runs.
    pub kind: RpcKind,
    /// Sent on the reliable ordered channel (`false`: may drop).
    #[serde(default = "yes")]
    pub reliable: bool,
    /// A server RPC the calling client also applies at once, as an input of its prediction
    /// (M22 22.3a).
    #[serde(default, skip_serializing_if = "is_false")]
    pub predicted: bool,
}

fn yes() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !value
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tolerance_that_makes_no_sense_is_refused_by_name() {
        for (tolerance, fine) in [(0.0, true), (1.5, true), (-1.0, false), (f32::NAN, false)] {
            let marks = Replicated {
                tolerance,
                ..Replicated::default()
            };
            match marks.validate() {
                Ok(()) => assert!(fine, "{tolerance}"),
                Err(why) => assert!(!fine && why.contains("tolerance"), "{why}"),
            }
        }
    }
}
