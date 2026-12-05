//! Lens effects in the tonemap pass (M16 16.6): the settings the family's push carries, which
//! `lens.slang` reads. The CPU reference is `concordia_render_types::lens`; a test keeps the GPU
//! equal to it. The pass's `TONEMAP_LENS` feature is on only while an effect changes the frame,
//! so with every effect off the plain entry runs (bit for bit).

use concordia_render_types::Lens;

/// One frame's lens settings as `lens.slang`'s `LensSettings` (an effect at 0 is off).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct LensConstants {
    /// The vignette's intensity.
    pub(crate) vignette: f32,
    /// Chromatic aberration's intensity.
    pub(crate) ca_intensity: f32,
    /// Its start offset.
    pub(crate) ca_start: f32,
    /// Grain's intensity.
    pub(crate) grain_intensity: f32,
    /// Its response.
    pub(crate) grain_response: f32,
    /// Its cell size in pixels.
    pub(crate) grain_size: u32,
    /// The frame index grain is seeded with.
    pub(crate) frame: u32,
    /// The dirt mask's bindless index.
    pub(crate) dirt: u32,
    /// The dirt's intensity (0 without a mask or bloom).
    pub(crate) dirt_intensity: f32,
}

impl LensConstants {
    /// `lens` at frame `frame`, with the dirt mask's bindless index when it is drawn (it needs
    /// bloom and a loaded mask).
    pub(crate) fn new(lens: &Lens, frame: u32, dirt: Option<u32>) -> Self {
        let ca = &lens.chromatic_aberration;
        let on = |on: bool, v: f32| if on { v } else { 0.0 };
        Self {
            vignette: lens.vignette.intensity,
            ca_intensity: on(ca.is_on(), ca.intensity),
            ca_start: ca.start_offset,
            grain_intensity: lens.grain.intensity,
            grain_response: lens.grain.response,
            grain_size: lens.grain.size,
            frame,
            dirt: dirt.unwrap_or(0),
            dirt_intensity: on(dirt.is_some(), lens.dirt.intensity),
        }
    }

    /// The words in `LensSettings`' order.
    pub(crate) fn words(&self) -> [u32; 9] {
        [
            self.vignette.to_bits(),
            self.ca_intensity.to_bits(),
            self.ca_start.to_bits(),
            self.grain_intensity.to_bits(),
            self.grain_response.to_bits(),
            self.grain_size,
            self.frame,
            self.dirt,
            self.dirt_intensity.to_bits(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use super::*;
    use crate::bloom::tests::{storage, upload};
    use crate::post::grade::TonemapFeatures;
    use crate::test_gpu;
    use concordia_render_types::bloom::HdrImage;
    use concordia_render_types::lens::{self, ChromaticAberration, Grain, LensDirt, Vignette};
    use concordia_rhi::{Command, Device};

    fn nz(v: u32) -> NonZeroU32 {
        NonZeroU32::new(v).unwrap()
    }

    /// Every effect on, with odd settings.
    fn all_on() -> Lens {
        Lens {
            vignette: Vignette { intensity: 0.7 },
            chromatic_aberration: ChromaticAberration {
                intensity: 3.0,
                start_offset: 0.2,
            },
            grain: Grain {
                intensity: 0.3,
                response: 0.6,
                size: 2,
            },
            dirt: LensDirt {
                texture: Some("builtin:texture/white".parse().unwrap()),
                intensity: 2.5,
            },
        }
    }

    /// With every effect off (or dirt without bloom) the pass keeps the plain `tonemap` entry and
    /// no define, so the pipeline is today's; any effect on selects `TONEMAP_LENS`.
    #[test]
    fn lens_all_off_uses_plain_entry() {
        let key = |lens: &Lens, bloom: bool| {
            TonemapFeatures::default().with(TonemapFeatures::LENS, lens.is_on(bloom))
        };
        let off = key(&Lens::default(), true);
        assert_eq!(off.entry(), "tonemap");
        assert!(off.defines().is_empty());
        let dirt_only = Lens {
            dirt: all_on().dirt,
            ..Lens::default()
        };
        assert!(
            key(&dirt_only, false).is_empty(),
            "dirt without bloom is off"
        );
        assert!(key(&dirt_only, true).contains(TonemapFeatures::LENS));
        let zeroed = Lens {
            chromatic_aberration: ChromaticAberration {
                intensity: 0.0,
                start_offset: 0.5,
            },
            grain: Grain {
                intensity: 0.0,
                response: 1.0,
                size: 4,
            },
            ..Lens::default()
        };
        assert!(
            key(&zeroed, true).is_empty(),
            "settings at intensity 0 are off"
        );
        // Mutant follow-up: chromatic aberration with a start offset of 1, and a mask at dirt
        // intensity 0, change nothing, so they set no bit.
        let full_start = Lens {
            chromatic_aberration: ChromaticAberration {
                intensity: 2.0,
                start_offset: 1.0,
            },
            dirt: LensDirt {
                texture: Some("builtin:texture/white".parse().unwrap()),
                intensity: 0.0,
            },
            ..Lens::default()
        };
        assert!(
            key(&full_start, true).is_empty(),
            "nothing to shift or light"
        );
        let on = key(&all_on(), false);
        assert_eq!(on.entry(), "tonemap_post");
        assert_eq!(
            on.defines().keys().cloned().collect::<Vec<_>>(),
            ["TONEMAP_LENS"]
        );
    }

    #[test]
    fn lens_constants_carry_the_settings() {
        let c = LensConstants::new(&all_on(), 41, Some(9));
        assert_eq!(
            c,
            LensConstants {
                vignette: 0.7,
                ca_intensity: 3.0,
                ca_start: 0.2,
                grain_intensity: 0.3,
                grain_response: 0.6,
                grain_size: 2,
                frame: 41,
                dirt: 9,
                dirt_intensity: 2.5,
            }
        );
        let no_mask = LensConstants::new(&all_on(), 41, None);
        assert_eq!(
            (no_mask.dirt, no_mask.dirt_intensity),
            (0, 0.0),
            "no dirt without a mask"
        );
        assert_eq!(LensConstants::new(&Lens::default(), 3, None).vignette, 0.0);
        let full_start = Lens {
            chromatic_aberration: ChromaticAberration {
                intensity: 2.0,
                start_offset: 1.0,
            },
            ..all_on()
        };
        assert_eq!(
            LensConstants::new(&full_start, 3, None).ca_intensity,
            0.0,
            "chromatic aberration off at a start offset of 1 pushes no intensity"
        );
    }

    /// `lens_check`'s three float4s per pixel of `hdr` under `lens`, with mask `dirt`.
    fn gpu_lens(
        device: &dyn Device,
        hdr: &HdrImage,
        dirt: &HdrImage,
        lens: &Lens,
        frame: u32,
    ) -> Vec<[f32; 4]> {
        let (w, h) = (hdr.width(), hdr.height());
        let (input, staging) = upload(device, hdr);
        let (mask, mask_staging) = upload(device, dirt);
        let bytes = u64::from(w * h) * 48;
        let out = storage(device, NonZeroU64::new(bytes).unwrap());
        let mask_index = device.texture_index(mask).unwrap().0;
        let constants = LensConstants::new(lens, frame, Some(mask_index));
        let push: Vec<u8> = [
            device.texture_index(input).unwrap().0,
            device.buffer_index(out).unwrap().0,
            w,
            h,
        ]
        .into_iter()
        .chain(constants.words())
        .flat_map(u32::to_le_bytes)
        .collect();
        let pipeline = test_gpu::compute(device, "lens.slang", "lens_check");
        test_gpu::run_commands(
            device,
            [
                Command::SetPipeline(pipeline),
                Command::PushConstants(push),
                Command::Dispatch {
                    groups: [w.div_ceil(8), h.div_ceil(8), 1],
                },
            ],
        );
        let words = test_gpu::download(device, out, bytes);
        device.destroy_buffer(out);
        [staging, mask_staging]
            .into_iter()
            .for_each(|b| device.destroy_buffer(b));
        [input, mask]
            .into_iter()
            .for_each(|t| device.destroy_texture(t));
        words
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| c.map(f32::from_bits))
            .collect()
    }

    fn close(got: f32, want: f32) -> bool {
        // GPU pow is a few ulp off: relative 2e-4.
        (got - want).abs() <= 2e-4 * want.abs().max(1.0)
    }

    /// Each effect on the GPU equals the CPU reference: chromatic aberration's bilinear samples,
    /// the vignette's factor, grain on display values, and dirt through the mask.
    #[test]
    fn lens_gpu_matches_cpu_reference() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let settings = [
            all_on(),
            Lens {
                chromatic_aberration: ChromaticAberration {
                    intensity: 5.0,
                    start_offset: 0.0,
                },
                grain: Grain {
                    intensity: 1.0,
                    response: 0.0,
                    size: 3,
                },
                ..all_on()
            },
        ];
        for (w, h) in [(64, 48), (37, 23)] {
            let hdr = HdrImage::new(
                nz(w),
                nz(h),
                (0..w * h)
                    .map(|i| {
                        let r = (i.wrapping_mul(2_654_435_761) >> 8) as f32 / 16_777_216.0;
                        let spike = if i % 31 == 0 { 20.0 } else { 0.0 };
                        [r * 1.5 + spike, r * r, (1.0 - r) * 0.8]
                    })
                    .collect(),
            )
            .unwrap();
            let dirt = HdrImage::new(
                nz(w),
                nz(h),
                (0..w * h)
                    .map(|i| [(i % 7) as f32 / 7.0, (i % 5) as f32 / 5.0, 0.5])
                    .collect(),
            )
            .unwrap();
            for (n, lens) in settings.iter().enumerate() {
                let frame = 17 + n as u32;
                let gpu = gpu_lens(device, &hdr, &dirt, lens, frame);
                for y in 0..h {
                    for x in 0..w {
                        let at = ((y * w + x) * 3) as usize;
                        let (pixel, size) = ([x, y], [w, h]);
                        let c = hdr.pixels()[(y * w + x) as usize];
                        let ca =
                            lens::chromatic_aberration(&lens.chromatic_aberration, &hdr, pixel);
                        let v = lens::vignette(lens.vignette.intensity, lens::radius(pixel, size));
                        let grain =
                            lens::grain(&lens.grain, pixel, frame, c.map(|v| v.clamp(0.0, 1.0)));
                        let mask = lens::dirt_mask(&dirt, pixel, size);
                        let lit = lens::dirt(c, mask, lens.dirt.intensity);
                        let want = [
                            [ca[0], ca[1], ca[2], v],
                            [grain[0], grain[1], grain[2], 0.0],
                            [lit[0], lit[1], lit[2], 0.0],
                        ];
                        for (k, row) in want.iter().enumerate() {
                            let got = gpu[at + k];
                            assert!(
                                (0..4).all(|i| close(got[i], row[i])),
                                "{w}×{h} lens {n} pixel {pixel:?} row {k}: gpu {got:?} cpu {row:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
