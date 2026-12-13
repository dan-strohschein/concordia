//! WAV (hound) and Ogg Vorbis (lewton) to interleaved `f32`; integers scale by 2^(bits−1).
//! Sources of 3 to 8 channels fold to stereo ([`Downmix`], M21 21.42).

use std::io::Cursor;
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::downmix::{ChannelOrder, Downmix};
use crate::error::AudioError;
use crate::sound::{Channels, SoundData};

/// How a source file's channels play: its count and the fold to the engine's channels.
pub fn source_downmix(bytes: &[u8], is_ogg: bool) -> Result<Downmix, AudioError> {
    match is_ogg {
        true => Ok(OggStream::open(Arc::from(bytes))?.downmix),
        false => {
            let reader = hound::WavReader::new(Cursor::new(bytes)).map_err(wav)?;
            Downmix::new(reader.spec().channels, ChannelOrder::Wav)
        }
    }
}

/// Decodes a whole WAV file (8/16/24/32-bit integer or 32-bit float; mono, stereo, or 3 to 8
/// channels folded to stereo).
pub fn decode_wav(bytes: &[u8]) -> Result<SoundData, AudioError> {
    let reader = hound::WavReader::new(Cursor::new(bytes)).map_err(wav)?;
    let spec = reader.spec();
    let downmix = Downmix::new(spec.channels, ChannelOrder::Wav)?;
    let rate = NonZeroU32::new(spec.sample_rate).ok_or_else(|| AudioError::Decode {
        format: "wav",
        reason: "sample rate 0".into(),
    })?;
    let samples = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .into_samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(wav)?,
        hound::SampleFormat::Int => {
            let scale = int_scale(spec.bits_per_sample)?;
            reader
                .into_samples::<i32>()
                .map(|s| s.map(|s| (f64::from(s) * scale) as f32))
                .collect::<Result<Vec<_>, _>>()
                .map_err(wav)?
        }
    };
    let whole = samples.len() - samples.len() % usize::from(spec.channels);
    let mut out = Vec::with_capacity(whole);
    downmix.apply(&samples[..whole], &mut out);
    SoundData::new(rate, downmix.channels(), out)
}

/// 1 / 2^(bits−1) for 8–32-bit integers.
fn int_scale(bits: u16) -> Result<f64, AudioError> {
    if !(8..=32).contains(&bits) {
        return Err(AudioError::Decode {
            format: "wav",
            reason: format!("{bits}-bit samples are not supported"),
        });
    }
    Ok(1.0 / f64::from(1u32 << (bits - 1)))
}

fn wav(e: hound::Error) -> AudioError {
    AudioError::Decode {
        format: "wav",
        reason: e.to_string(),
    }
}

/// Decodes a whole Ogg Vorbis file.
pub fn decode_ogg(bytes: &[u8]) -> Result<SoundData, AudioError> {
    let mut stream = OggStream::open(Arc::from(bytes))?;
    let mut samples = Vec::new();
    while stream.read_packet(&mut samples)? {}
    let rate = NonZeroU32::new(stream.rate()).expect("checked when opened");
    SoundData::new(rate, stream.channels(), samples)
}

/// An Ogg Vorbis reader that decodes packet by packet (for streaming).
pub struct OggStream {
    reader: lewton::inside_ogg::OggStreamReader<Cursor<Arc<[u8]>>>,
    downmix: Downmix,
    frames: u64,
    /// One packet's samples before the fold.
    scratch: Vec<f32>,
}

impl std::fmt::Debug for OggStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OggStream")
            .field("rate", &self.reader.ident_hdr.audio_sample_rate)
            .field("channels", &self.downmix.channels())
            .field("source_channels", &self.downmix.source_channels())
            .finish()
    }
}

impl OggStream {
    /// Opens `bytes` and reads its headers.
    pub fn open(bytes: Arc<[u8]>) -> Result<Self, AudioError> {
        let reader = lewton::inside_ogg::OggStreamReader::new(Cursor::new(bytes)).map_err(ogg)?;
        let downmix = Downmix::new(
            u16::from(reader.ident_hdr.audio_channels),
            ChannelOrder::Vorbis,
        )?;
        if reader.ident_hdr.audio_sample_rate == 0 {
            return Err(AudioError::Decode {
                format: "ogg",
                reason: "sample rate 0".into(),
            });
        }
        Ok(Self {
            reader,
            downmix,
            frames: 0,
            scratch: Vec::new(),
        })
    }

    /// Frames per second.
    pub fn rate(&self) -> u32 {
        self.reader.ident_hdr.audio_sample_rate
    }

    /// Mono or stereo: what [`OggStream::read_packet`] appends.
    pub fn channels(&self) -> Channels {
        self.downmix.channels()
    }

    /// How the source's channels fold to [`OggStream::channels`].
    pub fn downmix(&self) -> &Downmix {
        &self.downmix
    }

    /// Appends the next packet's interleaved samples (in [`OggStream::channels`]) to `out`;
    /// false at the end of the stream. The final page's granule position trims the last block,
    /// so lengths are exact.
    pub fn read_packet(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError> {
        let Some(packet) = self.reader.read_dec_packet_itl().map_err(ogg)? else {
            return Ok(false);
        };
        let channels = usize::from(self.downmix.source_channels());
        let mut frames = (packet.len() / channels) as u64;
        if let Some(end) = self.reader.get_last_absgp() {
            frames = frames.min(end.saturating_sub(self.frames));
        }
        self.frames += frames;
        let keep = frames as usize * channels;
        let samples = packet[..keep].iter().map(|&s| f32::from(s) / 32768.0);
        match self.downmix.folds() {
            false => out.extend(samples),
            true => {
                self.scratch.clear();
                self.scratch.extend(samples);
                self.downmix.apply(&self.scratch, out);
            }
        }
        Ok(true)
    }
}

fn ogg(e: lewton::VorbisError) -> AudioError {
    AudioError::Decode {
        format: "ogg",
        reason: e.to_string(),
    }
}
