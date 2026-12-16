//! Surround sources (3 to 8 channels) folded to stereo on decode (M21 21.42), with the ITU-R
//! BS.775 coefficients: front left/right at 1, the centre and the surrounds at −3 dB (1/√2), the
//! LFE left out; each output is then scaled by the sum of its coefficients so a full-scale source
//! can't clip. Channel orders are each container's documented default: Vorbis I §4.3.9 and WAV's
//! `WAVEFORMATEXTENSIBLE` speaker order.

use crate::error::AudioError;
use crate::sound::Channels;

/// The most channels a source may have.
pub const MAX_SOURCE_CHANNELS: u16 = 8;

/// −3 dB, the BS.775 weight of the centre and surround channels.
const MINUS_3DB: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Where one source channel plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Speaker {
    Left,
    Right,
    Centre,
    LeftSurround,
    RightSurround,
    BackCentre,
    Lfe,
}

/// A container's channel order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelOrder {
    /// Ogg Vorbis (Vorbis I specification §4.3.9).
    Vorbis,
    /// WAV (`WAVEFORMATEXTENSIBLE`'s default speaker order).
    Wav,
}

impl ChannelOrder {
    fn speakers(self, count: u16) -> Option<&'static [Speaker]> {
        use Speaker::*;
        Some(match (self, count) {
            (Self::Vorbis, 3) => &[Left, Centre, Right],
            (_, 4) => &[Left, Right, LeftSurround, RightSurround],
            (Self::Vorbis, 5) => &[Left, Centre, Right, LeftSurround, RightSurround],
            (Self::Vorbis, 6) => &[Left, Centre, Right, LeftSurround, RightSurround, Lfe],
            (Self::Vorbis, 7) => &[
                Left,
                Centre,
                Right,
                LeftSurround,
                RightSurround,
                BackCentre,
                Lfe,
            ],
            (Self::Vorbis, 8) => &[
                Left,
                Centre,
                Right,
                LeftSurround,
                RightSurround,
                LeftSurround,
                RightSurround,
                Lfe,
            ],
            (Self::Wav, 3) => &[Left, Right, Centre],
            (Self::Wav, 5) => &[Left, Right, Centre, LeftSurround, RightSurround],
            (Self::Wav, 6) => &[Left, Right, Centre, Lfe, LeftSurround, RightSurround],
            (Self::Wav, 7) => &[
                Left,
                Right,
                Centre,
                Lfe,
                BackCentre,
                LeftSurround,
                RightSurround,
            ],
            (Self::Wav, 8) => &[
                Left,
                Right,
                Centre,
                Lfe,
                LeftSurround,
                RightSurround,
                LeftSurround,
                RightSurround,
            ],
            _ => return None,
        })
    }
}

/// How a source's channels become the engine's mono or stereo.
#[derive(Debug, Clone, PartialEq)]
pub struct Downmix {
    source: u16,
    out: Channels,
    /// Per source channel, its (left, right) weights, already normalised (stereo folds only).
    weights: Vec<(f32, f32)>,
}

impl Downmix {
    /// The fold for `count` channels in `order`: mono and stereo pass through, 3 to 8 fold to
    /// stereo, anything else is an error.
    pub fn new(count: u16, order: ChannelOrder) -> Result<Self, AudioError> {
        if let Ok(out) = Channels::from_count(count) {
            return Ok(Self {
                source: count,
                out,
                weights: Vec::new(),
            });
        }
        let speakers = order.speakers(count).ok_or_else(|| {
            AudioError::Sound(format!(
                "{count} channels; the engine plays mono and stereo and folds up to \
                 {MAX_SOURCE_CHANNELS} channels to stereo"
            ))
        })?;
        let raw: Vec<(f32, f32)> = speakers.iter().map(|s| weight(*s)).collect();
        let left: f32 = raw.iter().map(|w| w.0).sum();
        let right: f32 = raw.iter().map(|w| w.1).sum();
        debug_assert!(left > 0.0 && right > 0.0);
        Ok(Self {
            source: count,
            out: Channels::Stereo,
            weights: raw.iter().map(|w| (w.0 / left, w.1 / right)).collect(),
        })
    }

    /// The source's channel count.
    pub fn source_channels(&self) -> u16 {
        self.source
    }

    /// What the engine plays.
    pub fn channels(&self) -> Channels {
        self.out
    }

    /// Whether the source is folded (more than two channels).
    pub fn folds(&self) -> bool {
        !self.weights.is_empty()
    }

    /// Appends `interleaved` (whole source frames) to `out` in the engine's channels.
    pub fn apply(&self, interleaved: &[f32], out: &mut Vec<f32>) {
        if !self.folds() {
            out.extend_from_slice(interleaved);
            return;
        }
        let n = usize::from(self.source);
        out.reserve(interleaved.len() / n * 2);
        for frame in interleaved.chunks_exact(n) {
            let (mut l, mut r) = (0.0f32, 0.0f32);
            for (s, (wl, wr)) in frame.iter().zip(&self.weights) {
                l += s * wl;
                r += s * wr;
            }
            out.push(l);
            out.push(r);
        }
    }

    /// One line on the fold, for import notes (none when nothing folds).
    pub fn note(&self) -> Option<String> {
        self.folds().then(|| {
            format!(
                "downmixed {} channels{} to stereo (ITU-R BS.775: centre and surrounds at -3 dB, \
                 LFE left out, normalised so it can't clip)",
                self.source,
                match self.source {
                    6 => " (5.1)",
                    8 => " (7.1)",
                    _ => "",
                }
            )
        })
    }
}

/// A speaker's (left, right) weight before normalising.
fn weight(s: Speaker) -> (f32, f32) {
    match s {
        Speaker::Left => (1.0, 0.0),
        Speaker::Right => (0.0, 1.0),
        Speaker::Centre | Speaker::BackCentre => (MINUS_3DB, MINUS_3DB),
        Speaker::LeftSurround => (MINUS_3DB, 0.0),
        Speaker::RightSurround => (0.0, MINUS_3DB),
        Speaker::Lfe => (0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_one_vorbis_folds_with_bs775_weights_normalised() {
        let d = Downmix::new(6, ChannelOrder::Vorbis).unwrap();
        assert!(d.folds() && d.channels() == Channels::Stereo);
        let mut out = Vec::new();
        // FL, C, FR, RL, RR, LFE.
        d.apply(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0], &mut out);
        d.apply(&[0.0, 1.0, 0.0, 0.0, 0.0, 0.0], &mut out);
        d.apply(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0], &mut out);
        let sum = 1.0 + 2.0 * MINUS_3DB;
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(close(out[0], 1.0 / sum) && close(out[1], 0.0), "{out:?}");
        assert!(close(out[2], MINUS_3DB / sum) && close(out[3], MINUS_3DB / sum));
        assert!(
            close(out[4], 1.0) && close(out[5], 1.0),
            "full scale stays at 1"
        );
    }

    #[test]
    fn wav_order_puts_the_centre_third() {
        let d = Downmix::new(6, ChannelOrder::Wav).unwrap();
        let mut out = Vec::new();
        // FL, FR, FC, LFE, BL, BR: only the right front.
        d.apply(&[0.0, 1.0, 0.0, 0.0, 0.0, 0.0], &mut out);
        assert!(out[0].abs() < 1e-6 && out[1] > 0.4, "{out:?}");
    }

    #[test]
    fn mono_and_stereo_pass_through_and_nine_channels_are_refused() {
        let d = Downmix::new(2, ChannelOrder::Vorbis).unwrap();
        let mut out = Vec::new();
        d.apply(&[0.25, -0.5], &mut out);
        assert_eq!(out, vec![0.25, -0.5]);
        assert!(d.note().is_none());
        assert!(Downmix::new(9, ChannelOrder::Vorbis).is_err());
        assert!(Downmix::new(0, ChannelOrder::Wav).is_err());
    }
}
