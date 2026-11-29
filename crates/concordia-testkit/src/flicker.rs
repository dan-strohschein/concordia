//! A temporal flicker metric (M9 9.7c): how much a surface point's brightness jitters from frame
//! to frame while the camera moves. Each track is one world point's value in consecutive frames
//! (the caller reprojects); smooth change, such as view-dependent reflections sliding as the
//! camera moves, has a small second difference, while noise that changes every frame has a large
//! one. The metric is the mean |x(t+1) − 2 x(t) + x(t−1)| over every track and interior frame,
//! divided by the mean |x|.

/// Why a flicker measurement was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FlickerError {
    /// There were no tracks.
    #[error("flicker needs at least one track")]
    NoTracks,
    /// A track had fewer than three frames.
    #[error("track {track} has {len} frames; flicker needs at least 3")]
    ShortTrack {
        /// The track's index.
        track: usize,
        /// Its length.
        len: usize,
    },
    /// A value was NaN or infinite.
    #[error("track {track} frame {frame} is not finite")]
    NotFinite {
        /// The track's index.
        track: usize,
        /// The frame's index.
        frame: usize,
    },
    /// Every value was zero, so there is nothing to compare the flicker with.
    #[error("every value is zero")]
    Black,
}

/// The mean absolute second difference over `tracks`, relative to their mean absolute value.
pub fn temporal_flicker(tracks: &[Vec<f32>]) -> Result<f32, FlickerError> {
    validate(tracks)?;
    let (mut jitter, mut steps, mut level, mut values) = (0.0f64, 0usize, 0.0f64, 0usize);
    for track in tracks {
        for w in track.windows(3) {
            jitter += f64::from((w[2] - 2.0 * w[1] + w[0]).abs());
            steps += 1;
        }
        level += track.iter().map(|x| f64::from(x.abs())).sum::<f64>();
        values += track.len();
    }
    let mean = level / values as f64;
    if mean <= 0.0 {
        return Err(FlickerError::Black);
    }
    Ok((jitter / steps as f64 / mean) as f32)
}

/// Every track long enough and finite.
fn validate(tracks: &[Vec<f32>]) -> Result<(), FlickerError> {
    if tracks.is_empty() {
        return Err(FlickerError::NoTracks);
    }
    for (track, values) in tracks.iter().enumerate() {
        if values.len() < 3 {
            return Err(FlickerError::ShortTrack {
                track,
                len: values.len(),
            });
        }
        if let Some(frame) = values.iter().position(|v| !v.is_finite()) {
            return Err(FlickerError::NotFinite { track, frame });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_change_does_not_flicker() {
        let ramp: Vec<f32> = (0..10).map(|t| 1.0 + 0.1 * t as f32).collect();
        let flat = vec![2.0; 10];
        assert!(temporal_flicker(&[ramp, flat]).unwrap() < 1e-6);
    }

    #[test]
    fn alternating_values_flicker_by_their_jump() {
        // 1, 1.2, 1, 1.2, …: each second difference is 0.4, the mean 1.1.
        let track: Vec<f32> = (0..8).map(|t| if t % 2 == 0 { 1.0 } else { 1.2 }).collect();
        let f = temporal_flicker(&[track]).unwrap();
        assert!((f - 0.4 / 1.1).abs() < 1e-3, "{f}");
    }

    #[test]
    fn flicker_is_relative_to_brightness() {
        let track = vec![1.0, 1.5, 1.0, 1.5];
        let bright: Vec<f32> = track.iter().map(|x| x * 10.0).collect();
        let (a, b) = (
            temporal_flicker(&[track]).unwrap(),
            temporal_flicker(&[bright]).unwrap(),
        );
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }

    #[test]
    fn bad_tracks_are_refused() {
        assert_eq!(temporal_flicker(&[]), Err(FlickerError::NoTracks));
        assert_eq!(
            temporal_flicker(&[vec![1.0; 3], vec![1.0, 2.0]]),
            Err(FlickerError::ShortTrack { track: 1, len: 2 })
        );
        assert_eq!(
            temporal_flicker(&[vec![1.0, f32::NAN, 1.0]]),
            Err(FlickerError::NotFinite { track: 0, frame: 1 })
        );
        assert_eq!(temporal_flicker(&[vec![0.0; 4]]), Err(FlickerError::Black));
    }
}
