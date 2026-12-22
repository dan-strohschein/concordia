//! The 5.1 fold against ITU-R BS.775 (M21 21.98, ADR-0533). The mixer and buses are stereo end
//! to end, so a 5.1 source is folded on import. BS.775's 3/2 → 2/0 downmix is
//! `Lo = L + 0.7071·C + 0.7071·Ls`, `Ro = R + 0.7071·C + 0.7071·Rs`, with the LFE left out;
//! the engine scales both by `1 / (1 + 2·0.7071) = 0.41421` so a full-scale source can't clip.
//! A test signal of six sines (one frequency per channel, LFE included) folds to exactly that
//! scaled result, in both containers' channel orders.

use concordia_audio::{ChannelOrder, Downmix};

const H: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// BS.775 per frame of (L, R, C, LFE, Ls, Rs).
fn bs775(l: f32, r: f32, c: f32, ls: f32, rs: f32) -> (f32, f32) {
    (l + H * c + H * ls, r + H * c + H * rs)
}

/// 480 frames at 48 kHz of six sines, as (L, R, C, LFE, Ls, Rs).
fn signal() -> Vec<[f32; 6]> {
    let hz = [440.0, 554.0, 660.0, 50.0, 880.0, 990.0];
    (0..480)
        .map(|n| {
            let t = n as f32 / 48_000.0;
            hz.map(|f| 0.5 * (std::f32::consts::TAU * f * t).sin())
        })
        .collect()
}

/// The largest difference from the scaled BS.775 result for `order`, whose layout `pack` gives.
fn worst(order: ChannelOrder, pack: fn(&[f32; 6]) -> [f32; 6]) -> f32 {
    let fold = Downmix::new(6, order).unwrap();
    let k = 1.0 / (1.0 + 2.0 * H);
    let mut worst = 0.0f32;
    for s in signal() {
        let mut out = Vec::new();
        fold.apply(&pack(&s), &mut out);
        let [l, r, c, _lfe, ls, rs] = s;
        let (lo, ro) = bs775(l, r, c, ls, rs);
        worst = worst
            .max((out[0] - k * lo).abs())
            .max((out[1] - k * ro).abs());
    }
    worst
}

#[test]
fn a_five_one_fold_is_the_bs775_downmix_scaled_to_never_clip() {
    // Vorbis I §4.3.9: L, C, R, Ls, Rs, LFE.
    let vorbis = worst(ChannelOrder::Vorbis, |s| {
        [s[0], s[2], s[1], s[4], s[5], s[3]]
    });
    // WAVEFORMATEXTENSIBLE: L, R, C, LFE, Ls, Rs.
    let wav = worst(ChannelOrder::Wav, |s| *s);
    assert!(vorbis < 1e-6 && wav < 1e-6, "vorbis {vorbis}, wav {wav}");
}
