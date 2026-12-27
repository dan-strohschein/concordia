//! Colour grading in the tonemap pass (M16 16.3b, ADR-0342): the tonemap pipeline family's
//! features, its push constants, and one frame's grade data, which `grade.slang` reads. The CPU
//! reference is `concordia_render_types::grading`; a test keeps the GPU equal to it.
//!
//! The pass composes, in order: chromatic aberration (16.6), bloom's composite with lens dirt,
//! white balance and the grade (scene-referred, before the operator), the operator, the LUT
//! (display values, after it), then the vignette and grain (16.6). Each is a feature bit;
//! the family is one entry point (`tonemap_post`) specialised by `#define`s, cached by features
//! and format. With every feature off the plain `tonemap` entry runs, so the frame is bit for bit.

use std::collections::BTreeMap;

use concordia_assets::LutData;
use concordia_render_types::grading::GradeConstants;
use concordia_rhi::{Device, RhiError, Texture};

use crate::bloom::BloomCompositePush;
use crate::post::lens::LensConstants;

/// Which effects a tonemap pipeline composes (a bitset); none: the plain `tonemap` entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TonemapFeatures(u8);

impl TonemapFeatures {
    /// Bloom's composite (M16 16.1).
    pub(crate) const BLOOM: Self = Self(1);
    /// White balance and the grade, before the operator.
    pub(crate) const GRADE: Self = Self(2);
    /// The LUT, after the operator.
    pub(crate) const LUT: Self = Self(4);
    /// The lens effects (M16 16.6): chromatic aberration, dirt, vignette and grain.
    pub(crate) const LENS: Self = Self(8);
    /// The `bloom` view: bloom's chain alone in place of the frame (M16 16.7a; never with the
    /// others).
    pub(crate) const BLOOM_VIEW: Self = Self(16);
    /// The display adjustment after the LUT (M21 21.99, Godot's `adjustment_*`).
    pub(crate) const ADJUST: Self = Self(32);
    /// Each feature with its `tonemap.slang` define.
    const DEFINES: [(Self, &'static str); 6] = [
        (Self::BLOOM, "TONEMAP_BLOOM"),
        (Self::GRADE, "TONEMAP_GRADE"),
        (Self::LUT, "TONEMAP_LUT"),
        (Self::LENS, "TONEMAP_LENS"),
        (Self::BLOOM_VIEW, "TONEMAP_BLOOM_VIEW"),
        (Self::ADJUST, "TONEMAP_ADJUST"),
    ];

    /// These features plus `feature` when `on`.
    pub(crate) fn with(self, feature: Self, on: bool) -> Self {
        match on {
            true => Self(self.0 | feature.0),
            false => self,
        }
    }

    /// Whether every bit of `feature` is set.
    pub(crate) fn contains(self, feature: Self) -> bool {
        self.0 & feature.0 == feature.0
    }

    /// Whether no feature is set.
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The fragment entry point: the plain `tonemap` when empty, else `tonemap_post`.
    pub(crate) fn entry(self) -> &'static str {
        match self.is_empty() {
            true => "tonemap",
            false => "tonemap_post",
        }
    }

    /// The `#define`s specialising `tonemap_post` (none for the plain entry).
    pub(crate) fn defines(self) -> BTreeMap<String, String> {
        Self::DEFINES
            .iter()
            .filter(|(f, _)| !self.is_empty() && self.contains(*f))
            .map(|(_, name)| ((*name).to_owned(), "1".to_owned()))
            .collect()
    }

    /// Every combination a game draws, the empty one first: the frame's features in any mix,
    /// alone and with the display adjustment (the editor's `bloom` view left out; 19.2).
    pub(crate) fn played() -> impl Iterator<Item = Self> {
        (0..16).flat_map(|f| [Self(f), Self(f | Self::ADJUST.0)])
    }

    /// Every combination the renderer draws, the empty one first: the frame's features in any
    /// mix, then the `bloom` view alone, then the display adjustment alone and with every other
    /// frame feature.
    #[cfg(test)]
    pub(crate) fn every() -> impl Iterator<Item = Self> {
        (0..16)
            .map(Self)
            .chain([Self::BLOOM_VIEW, Self::ADJUST, Self(15 | Self::ADJUST.0)])
    }
}

/// Push constants of `tonemap_post` (mirrors `tonemap.slang`): bloom's composite inputs (unused
/// without bloom), the grade buffer's index (unused without a grade or LUT) and the lens
/// settings (unused without the lens feature).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TonemapPostPush {
    /// The HDR texture.
    pub hdr: u32,
    /// The tonemapper's mode.
    pub mode: u32,
    /// Bloom's levels buffer.
    pub buffer: u32,
    /// Bloom's result's first texel.
    pub offset: u32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// The output's width.
    pub out_width: u32,
    /// Its height.
    pub out_height: u32,
    /// Unused (bloom's check kernel's output).
    pub out: u32,
    /// Bloom's mix.
    pub intensity: f32,
    /// Bloom's threshold.
    pub threshold: f32,
    /// Its knee.
    pub knee: f32,
    /// The tent's radius.
    pub radius: f32,
    /// 1 / bloom's level count.
    pub inv_levels: f32,
    /// The grade buffer (`grade_data`).
    pub grade: u32,
    /// The vignette's intensity.
    pub vignette: f32,
    /// Chromatic aberration's intensity.
    pub ca_intensity: f32,
    /// Its start offset.
    pub ca_start: f32,
    /// Grain's intensity.
    pub grain_intensity: f32,
    /// Its response.
    pub grain_response: f32,
    /// Its cell size in pixels.
    pub grain_size: u32,
    /// The frame index grain is seeded with.
    pub frame: u32,
    /// The dirt mask's bindless index.
    pub dirt: u32,
    /// The dirt's intensity.
    pub dirt_intensity: f32,
    /// Bloom's blend (`BloomBlend::index`; M21 21.99).
    pub blend: u32,
    /// Bloom's luminance cap.
    pub cap: f32,
    /// Bloom's whole-image share.
    pub whole: f32,
}

concordia_shaders::shader_struct!(TonemapPostPush {
    hdr,
    mode,
    buffer,
    offset,
    width,
    height,
    out_width,
    out_height,
    out,
    intensity,
    threshold,
    knee,
    radius,
    inv_levels,
    grade,
    vignette,
    ca_intensity,
    ca_start,
    grain_intensity,
    grain_response,
    grain_size,
    frame,
    dirt,
    dirt_intensity,
    blend,
    cap,
    whole
});

impl TonemapPostPush {
    /// The push for HDR texture `hdr` under tonemapper `mode`, with `bloom`'s composite (its
    /// indices filled in), grade buffer `grade` and the lens settings `lens`.
    pub(crate) fn new(
        (hdr, mode): (u32, u32),
        bloom: Option<BloomCompositePush>,
        grade: u32,
        lens: LensConstants,
    ) -> Self {
        let b = bloom.unwrap_or_default();
        Self {
            hdr,
            mode,
            buffer: b.buffer,
            offset: b.offset,
            width: b.width,
            height: b.height,
            out_width: b.out_width,
            out_height: b.out_height,
            out: 0,
            intensity: b.intensity,
            threshold: b.threshold,
            knee: b.knee,
            radius: b.radius,
            inv_levels: b.inv_levels,
            grade,
            vignette: lens.vignette,
            ca_intensity: lens.ca_intensity,
            ca_start: lens.ca_start,
            grain_intensity: lens.grain_intensity,
            grain_response: lens.grain_response,
            grain_size: lens.grain_size,
            frame: lens.frame,
            dirt: lens.dirt,
            dirt_intensity: lens.dirt_intensity,
            blend: b.blend,
            cap: b.cap,
            whole: b.whole,
        }
    }

    /// The lens settings it carries.
    fn lens(&self) -> LensConstants {
        LensConstants {
            vignette: self.vignette,
            ca_intensity: self.ca_intensity,
            ca_start: self.ca_start,
            grain_intensity: self.grain_intensity,
            grain_response: self.grain_response,
            grain_size: self.grain_size,
            frame: self.frame,
            dirt: self.dirt,
            dirt_intensity: self.dirt_intensity,
        }
    }

    /// The push constants' bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let words = [
            self.hdr,
            self.mode,
            self.buffer,
            self.offset,
            self.width,
            self.height,
            self.out_width,
            self.out_height,
            self.out,
        ];
        let floats = [
            self.intensity,
            self.threshold,
            self.knee,
            self.radius,
            self.inv_levels,
        ];
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .chain(floats.iter().flat_map(|f| f.to_le_bytes()))
            .chain(self.grade.to_le_bytes())
            .chain(self.lens().words().iter().flat_map(|w| w.to_le_bytes()))
            .chain(self.blend.to_le_bytes())
            .chain(self.cap.to_le_bytes())
            .chain(self.whole.to_le_bytes())
            .collect()
    }
}

/// A LUT uploaded as a bindless 3D texture, with what `lut_sample` needs to read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GpuLut {
    /// The texture (destroyed with the renderer's assets).
    pub(crate) texture: Texture,
    /// Its bindless index.
    pub(crate) index: u32,
    /// Its side.
    pub(crate) size: u32,
    /// The input domain's low end.
    pub(crate) min: [f32; 3],
    /// Its high end.
    pub(crate) max: [f32; 3],
}

impl GpuLut {
    /// Uploads `lut` through `up`.
    pub(crate) fn upload(
        device: &dyn Device,
        up: &mut crate::gpu::Uploads,
        lut: &LutData,
        label: &str,
    ) -> Result<Self, RhiError> {
        let texture = up.lut(device, lut, label)?;
        Ok(Self {
            texture,
            index: device.texture_index(texture)?.0,
            size: lut.size(),
            min: lut.domain_min(),
            max: lut.domain_max(),
        })
    }
}

/// The grade buffer's float4s: rows 0–2 the white balance matrix; 3–17 the shadows', midtones'
/// and highlights' saturation, contrast, gamma, gain and offset; 18 (shadows_max,
/// highlights_min, lut_intensity, 0); 19 and 20 the LUT's domain with its index and size as the
/// `w` bits; 21 the display adjustment (brightness, contrast, saturation, 0; M21 21.99).
/// `grade.slang` reads the same offsets.
pub(crate) fn grade_data(
    constants: &GradeConstants,
    lut: Option<(&GpuLut, f32)>,
    display: &concordia_render_types::DisplayAdjustment,
) -> Vec<u8> {
    let v = |xyz: [f32; 3], w: f32| [xyz[0], xyz[1], xyz[2], w];
    let mut rows: Vec<[f32; 4]> = constants.white_balance.map(|r| v(r, 0.0)).to_vec();
    for set in &constants.sets {
        rows.extend(
            [
                set.saturation,
                set.contrast,
                set.gamma,
                set.gain,
                set.offset,
            ]
            .map(|x| v(x, 0.0)),
        );
    }
    let (intensity, min, max, index, size) = match lut {
        Some((l, intensity)) => (intensity, l.min, l.max, l.index, l.size),
        None => (0.0, [0.0; 3], [1.0; 3], 0, 0),
    };
    rows.push([
        constants.shadows_max,
        constants.highlights_min,
        intensity,
        0.0,
    ]);
    rows.push(v(min, f32::from_bits(index)));
    rows.push(v(max, f32::from_bits(size)));
    rows.push([
        display.brightness,
        display.contrast,
        display.saturation,
        0.0,
    ]);
    debug_assert_eq!(rows.len(), GRADE_ROWS);
    rows.iter()
        .flatten()
        .flat_map(|f| f.to_le_bytes())
        .collect()
}

/// How many float4s `grade_data` writes.
pub(crate) const GRADE_ROWS: usize = 22;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipelines::{OUTPUT, Pipelines};
    use crate::test_gpu;
    use concordia_render_types::grading::{ColorCorrection, Grading, WhiteBalance};
    use concordia_rhi::{BufferDesc, BufferUsage, Command, Format, MemoryLocation};

    /// Grades exercising every operator, each range and the white balance's extremes.
    fn gradings() -> Vec<(&'static str, Grading)> {
        let correction = |k: f32| ColorCorrection {
            saturation: [1.0 + 0.3 * k, 1.0, 1.0 - 0.2 * k, 1.1],
            contrast: [1.0, 1.0 + 0.4 * k, 1.0, 0.9],
            gamma: [1.0 - 0.3 * k, 1.0, 1.0 + 0.5 * k, 1.0],
            gain: [1.0, 1.0 - 0.1 * k, 1.0 + 0.2 * k, 1.05],
            offset: [0.01 * k, 0.0, -0.02 * k, 0.005],
        };
        vec![
            (
                "white balance 3200 K, tint",
                Grading {
                    white_balance: WhiteBalance {
                        temperature: 3200.0,
                        tint: 0.4,
                    },
                    ..Grading::default()
                },
            ),
            (
                "every range",
                Grading {
                    white_balance: WhiteBalance {
                        temperature: 12000.0,
                        tint: -0.3,
                    },
                    global: correction(0.5),
                    shadows: correction(1.0),
                    midtones: correction(-1.0),
                    highlights: correction(0.7),
                    shadows_max: 0.2,
                    highlights_min: 0.6,
                    ..Grading::default()
                },
            ),
            (
                "contrast past the half-float range, then gamma",
                Grading {
                    global: ColorCorrection {
                        contrast: [2.0, 2.0, 2.0, 1.0],
                        gamma: [2.0, 2.0, 2.0, 1.0],
                        ..ColorCorrection::default()
                    },
                    ..Grading::default()
                },
            ),
            (
                "extremes",
                Grading {
                    global: ColorCorrection {
                        saturation: [2.0, 0.0, 1.0, 1.0],
                        contrast: [2.0, 0.01, 1.0, 1.0],
                        gamma: [0.01, 2.0, 1.0, 1.0],
                        gain: [2.0, 0.0, 1.0, 1.0],
                        offset: [-1.0, 1.0, 0.0, 0.0],
                    },
                    ..Grading::default()
                },
            ),
        ]
    }

    /// Black, a few values far past 64 (where a power can leave the half-float range), then
    /// colours from 1e-4 to 64 (four decades plus HDR), hashed into hues.
    fn points() -> Vec<[f32; 3]> {
        [[0.0; 3], [1e3; 3], [1e4; 3], [3e4; 3], [6e4, 1e4, 500.0]]
            .into_iter()
            .chain((0..1023u32).map(|i| {
                let h = i.wrapping_mul(2_654_435_761);
                let t = [h & 0x3ff, (h >> 10) & 0x3ff, (h >> 20) & 0x3ff];
                t.map(|v| 1e-4 * 640_000f32.powf(v as f32 / 1023.0))
            }))
            .collect()
    }

    /// `grade.slang`'s `grade_hdr` of `points` under `constants`, on the GPU.
    fn gpu_grade(
        device: &dyn Device,
        constants: &GradeConstants,
        points: &[[f32; 3]],
    ) -> Vec<[f32; 3]> {
        gpu_run(
            device,
            "grade_check",
            &grade_data(constants, None, &Default::default()),
            points,
        )
    }

    /// `entry` of `grade.slang` over `points` with grade buffer `data`, on the GPU.
    fn gpu_run(
        device: &dyn Device,
        entry: &str,
        data: &[u8],
        points: &[[f32; 3]],
    ) -> Vec<[f32; 3]> {
        let upload =
            |bytes: &[u8], label| concordia_rhi::transfer::upload(device, bytes, label).unwrap();
        let grade = upload(data, "grade data");
        let bytes: Vec<u8> = points
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 0.0])
            .flat_map(f32::to_le_bytes)
            .collect();
        let input = upload(&bytes, "grade points");
        let size = bytes.len() as u64;
        let out = device
            .create_buffer(&BufferDesc {
                size: std::num::NonZeroU64::new(size).unwrap(),
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
                memory: MemoryLocation::GpuOnly,
                label: "grade out".into(),
            })
            .unwrap();
        let index = |b| device.buffer_index(b).unwrap().0;
        let push = [index(grade), index(input), index(out), points.len() as u32]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let pipeline = test_gpu::compute(device, "grade.slang", entry);
        test_gpu::run_commands(
            device,
            [
                Command::SetPipeline(pipeline),
                Command::PushConstants(push),
                Command::Dispatch {
                    groups: [(points.len() as u32).div_ceil(64), 1, 1],
                },
            ],
        );
        let got = test_gpu::download(device, out, size);
        [grade, input, out]
            .into_iter()
            .for_each(|b| device.destroy_buffer(b));
        got.as_chunks::<4>()
            .0
            .iter()
            .map(|w| [w[0], w[1], w[2]].map(f32::from_bits))
            .collect()
    }

    #[test]
    fn grade_gpu_matches_cpu_reference() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let points = points();
        for (name, grading) in gradings() {
            grading.validate().unwrap();
            let constants = grading.constants();
            let gpu = gpu_grade(device.as_ref(), &constants, &points);
            let wrong: Vec<_> = points
                .iter()
                .zip(&gpu)
                .map(|(p, g)| (*p, *g, constants.apply(*p)))
                .filter(|(_, g, c)| {
                    (0..3).any(|k| {
                        // GPU pow, exp2 and log2 are a few ulp off: relative 2e-4.
                        let off = (g[k] - c[k]).abs();
                        off.is_nan() || off > 2e-4 * c[k].abs().max(1.0)
                    })
                })
                .collect();
            assert!(
                wrong.is_empty(),
                "{name}: {} of {} off, e.g. (point, gpu, cpu) {:?}",
                wrong.len(),
                points.len(),
                &wrong[..wrong.len().min(3)]
            );
        }
    }

    /// `grade_lut` against `apply_lut` (the LUT on sRGB-encoded values, decoded back), compared
    /// in encoded space with 16.3a's filtering tolerance; dark values exercise the sRGB curves'
    /// linear segments (mutant follow-up).
    #[test]
    fn grade_lut_matches_cpu_reference() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let warm = concordia_assets::parse_cube(include_str!(
            "../../../../tests/fixtures/lut/warm_17.cube"
        ))
        .unwrap();
        let identity = LutData::identity(33).unwrap();
        let points: Vec<[f32; 3]> = (0..256u32)
            .map(|i| {
                let t = i as f32 / 255.0;
                // Half the points in the darks (encoded below 0.05), half over the range.
                match i % 2 {
                    0 => [t * 0.004, t * 0.002, t * 0.003],
                    _ => [t, t * t, 1.0 - t],
                }
            })
            .collect();
        for (name, lut, step) in [("warm", &warm, 0.07), ("identity", &identity, 1.0 / 32.0)] {
            let mut up = crate::gpu::Uploads::new();
            let gpu_lut = GpuLut::upload(device, &mut up, lut, name).unwrap();
            up.flush(device).unwrap();
            for intensity in [1.0, 0.5] {
                let data = grade_data(
                    &Grading::default().constants(),
                    Some((&gpu_lut, intensity)),
                    &Default::default(),
                );
                let gpu = gpu_run(device, "grade_lut_check", &data, &points);
                let tolerance = 3.0 * step / 256.0 + 1e-4;
                let enc = concordia_render_types::tonemap::srgb_encode;
                for (p, g) in points.iter().zip(&gpu) {
                    let c = concordia_render_types::grading::apply_lut(lut, intensity, *p);
                    let off = (0..3)
                        .map(|k| (enc(g[k]) - enc(c[k])).abs())
                        .fold(0.0, f32::max);
                    assert!(
                        off <= tolerance,
                        "{name} at {intensity}: {p:?} gpu {g:?} cpu {c:?}"
                    );
                }
            }
            device.destroy_texture(gpu_lut.texture);
        }
    }

    #[test]
    fn grade_data_places_every_row() {
        let grading = &gradings()[1].1;
        let constants = grading.constants();
        let lut = GpuLut {
            texture: Texture::from_raw(7, 1),
            index: 42,
            size: 17,
            min: [-0.5, 0.0, 0.25],
            max: [1.0, 2.0, 3.0],
        };
        let bytes = grade_data(&constants, Some((&lut, 0.75)), &Default::default());
        assert_eq!(bytes.len(), GRADE_ROWS * 16);
        let f: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let row = |i: usize| [f[i * 4], f[i * 4 + 1], f[i * 4 + 2], f[i * 4 + 3]];
        assert_eq!(row(1)[..3], constants.white_balance[1]);
        assert_eq!(
            [row(0)[3], row(1)[3], row(2)[3]],
            [0.0; 3],
            "the matrix rows' w is 0"
        );
        let highlights = constants.sets[2];
        assert_eq!(row(3 + 10 + 2)[..3], highlights.gamma);
        assert_eq!(row(3 + 10 + 4)[..3], highlights.offset);
        assert_eq!(row(18), [0.2, 0.6, 0.75, 0.0]);
        assert_eq!(row(19)[..3], lut.min);
        assert_eq!((row(19)[3].to_bits(), row(20)[3].to_bits()), (42, 17));
        assert_eq!(row(20)[..3], lut.max);
    }

    #[test]
    fn tonemap_features_name_entries_and_defines() {
        use TonemapFeatures as F;
        assert_eq!(F::default().entry(), "tonemap");
        assert!(
            F::default().defines().is_empty(),
            "off is the plain entry, no defines"
        );
        let all = F::default()
            .with(F::BLOOM, true)
            .with(F::GRADE, true)
            .with(F::LUT, true)
            .with(F::LENS, true);
        assert_eq!(all.entry(), "tonemap_post");
        assert_eq!(
            all.defines().keys().cloned().collect::<Vec<_>>(),
            [
                "TONEMAP_BLOOM",
                "TONEMAP_GRADE",
                "TONEMAP_LENS",
                "TONEMAP_LUT"
            ]
        );
        let lut = F::default().with(F::LUT, true).with(F::GRADE, false);
        assert_eq!(lut.defines().len(), 1);
        assert!(lut.contains(F::LUT) && !lut.contains(F::GRADE));
        assert_eq!(
            F::every().count(),
            19,
            "16 mixes, the bloom view (M16 16.7a) and the display adjustment alone and with all"
        );
        let view = F::default().with(F::BLOOM_VIEW, true);
        assert_eq!(view.entry(), "tonemap_post");
        assert_eq!(
            view.defines().keys().cloned().collect::<Vec<_>>(),
            ["TONEMAP_BLOOM_VIEW"]
        );
        let bloom = F::default().with(F::BLOOM, true);
        assert!(!bloom.is_empty());
        assert_eq!(bloom.entry(), "tonemap_post", "bloom alone uses the family");
        assert_eq!(
            bloom.defines().keys().cloned().collect::<Vec<_>>(),
            ["TONEMAP_BLOOM"]
        );
    }

    /// Every features × format combination compiles from the one family, each once (cached), and
    /// with no feature the plain `tonemap` entry runs.
    #[test]
    fn tonemap_variants_share_one_family() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let mut pipelines = Pipelines::new(device, Box::new(test_gpu::compiler())).unwrap();
        let mut seen = Vec::new();
        for format in [OUTPUT, Format::Bgra8UnormSrgb] {
            for features in TonemapFeatures::every() {
                let p = pipelines
                    .tonemap(device, format, features)
                    .unwrap_or_else(|e| panic!("{features:?} {format:?}: {e}"));
                assert_eq!(
                    pipelines.tonemap(device, format, features).unwrap(),
                    p,
                    "cached"
                );
                assert!(
                    !seen.contains(&p),
                    "{features:?} {format:?} has its own pipeline"
                );
                seen.push(p);
            }
        }
        assert_eq!(
            seen.len(),
            38,
            "19 feature sets (16 mixes, the bloom view, the adjustment twice) × 2 formats"
        );
        assert_eq!(
            pipelines
                .tonemap_fragment(device, TonemapFeatures::default())
                .unwrap(),
            pipelines.plain_tonemap_fragment(),
            "off is today's entry"
        );
    }
}
