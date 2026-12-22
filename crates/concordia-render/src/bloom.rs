//! Bloom (M16 16.1, ADR-0340): the `post.bloom` compute chain (`bloom.slang`) over the
//! pre-exposed HDR image, composited by the tonemap pass's `tonemap_post` family (`TONEMAP_BLOOM`). The CPU
//! reference and the settings are `concordia-render-types::bloom`, re-exported here; with bloom
//! off nothing here runs and the tonemap pass is today's.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use concordia_rhi::{
    Access, AccessFlags, Buffer, BufferBarrier, BufferDesc, BufferUsage, Command, Device, Layout,
    MemoryLocation, Pipeline, Stages,
};

pub use concordia_render_types::bloom::*;

use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::scan::compute_barrier;

/// The bloom pass's name (in `render.stats` and per-pass timing).
pub const PASS: &str = "post.bloom";

/// Threads per group side of the kernels (8 × 8).
const GROUP: u32 = 8;
/// Words per texel (float4).
const TEXEL_WORDS: u32 = 4;

/// Where the chain's levels lie in its buffer: every down level, then the upsampled levels
/// 0..levels − 1 (the smallest level's upsample is its down level).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BloomLayout {
    /// The input's size.
    pub(crate) input: [u32; 2],
    /// Each level's size, largest first.
    pub(crate) levels: Vec<[u32; 2]>,
    /// Each down level's first texel.
    pub(crate) down: Vec<u32>,
    /// Each upsampled level's first texel (one fewer than `levels`).
    pub(crate) up: Vec<u32>,
}

impl BloomLayout {
    /// The layout over a `width` × `height` input, or `None` when it is too small for a level.
    pub(crate) fn new(width: NonZeroU32, height: NonZeroU32) -> Option<Self> {
        let levels = level_sizes(width, height);
        if levels.is_empty() {
            return None;
        }
        let mut next = 0;
        let mut place = |[w, h]: [u32; 2]| {
            let at = next;
            next += w * h;
            at
        };
        let down: Vec<u32> = levels.iter().map(|&l| place(l)).collect();
        let up: Vec<u32> = levels[..levels.len() - 1]
            .iter()
            .map(|&l| place(l))
            .collect();
        Some(Self {
            input: [width.get(), height.get()],
            levels,
            down,
            up,
        })
    }

    /// Texels in every level together.
    pub(crate) fn texels(&self) -> u32 {
        let all: u32 = self.levels.iter().map(|[w, h]| w * h).sum();
        let last = self.levels[self.levels.len() - 1];
        2 * all - last[0] * last[1]
    }

    /// Where the chain's result (level 0, upsampled) starts.
    pub(crate) fn result(&self) -> u32 {
        self.up.first().copied().unwrap_or(self.down[0])
    }

    /// The buffer's size in bytes.
    pub(crate) fn bytes(&self) -> NonZeroU64 {
        NonZeroU64::new(u64::from(self.texels()) * u64::from(TEXEL_WORDS) * 4)
            .unwrap_or(NonZeroU64::MIN)
    }
}

/// Push constants of `bloom_down` and `bloom_up` (mirrors `bloom.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BloomPush {
    /// The HDR input texture.
    pub hdr: u32,
    /// The levels' buffer.
    pub buffer: u32,
    /// 1 for the first level (reads `hdr`, prefilters, Karis-averages).
    pub first: u32,
    /// The level read's first texel.
    pub src_offset: u32,
    /// Its width.
    pub src_width: u32,
    /// Its height.
    pub src_height: u32,
    /// The level written's first texel.
    pub dst_offset: u32,
    /// Its width.
    pub dst_width: u32,
    /// Its height.
    pub dst_height: u32,
    /// The down level an upsample adds to.
    pub add_offset: u32,
    /// The prefilter's threshold.
    pub threshold: f32,
    /// Its knee.
    pub knee: f32,
    /// The tent's radius.
    pub radius: f32,
    /// The luminance cap on the first level's input (0: none; M21 21.99).
    pub cap: f32,
    /// The share of the whole image that blooms (M21 21.99).
    pub whole: f32,
    /// The weight of the down level an upsample adds (M21 21.99).
    pub add_weight: f32,
    /// The weight of the level an upsample reads (the smallest level's; else 1).
    pub src_weight: f32,
}

concordia_shaders::shader_struct!(BloomPush {
    hdr,
    buffer,
    first,
    src_offset,
    src_width,
    src_height,
    dst_offset,
    dst_width,
    dst_height,
    add_offset,
    threshold,
    knee,
    radius,
    cap,
    whole,
    add_weight,
    src_weight
});

impl BloomPush {
    fn bytes(&self) -> Vec<u8> {
        let words = [
            self.hdr,
            self.buffer,
            self.first,
            self.src_offset,
            self.src_width,
            self.src_height,
            self.dst_offset,
            self.dst_width,
            self.dst_height,
            self.add_offset,
        ];
        let floats = [
            self.threshold,
            self.knee,
            self.radius,
            self.cap,
            self.whole,
            self.add_weight,
            self.src_weight,
        ];
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .chain(floats.iter().flat_map(|f| f.to_le_bytes()))
            .collect()
    }
}

/// Push constants of `bloom_composite_check`, and bloom's part of `tonemap_post`'s (mirrors `bloom.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BloomCompositePush {
    /// The HDR texture.
    pub hdr: u32,
    /// The tonemapper's mode (the tonemap pass).
    pub mode: u32,
    /// The levels' buffer.
    pub buffer: u32,
    /// The chain's result's first texel.
    pub offset: u32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// The output's width.
    pub out_width: u32,
    /// Its height.
    pub out_height: u32,
    /// The check kernel's output buffer.
    pub out: u32,
    /// The mix.
    pub intensity: f32,
    /// The prefilter's threshold.
    pub threshold: f32,
    /// Its knee.
    pub knee: f32,
    /// The tent's radius.
    pub radius: f32,
    /// 1 / the level count (times the only level's weight).
    pub inv_levels: f32,
    /// The blend (`BloomBlend::index`; M21 21.99).
    pub blend: u32,
    /// The luminance cap (0: none; M21 21.99).
    pub cap: f32,
    /// The share of the whole image that blooms (M21 21.99).
    pub whole: f32,
}

concordia_shaders::shader_struct!(BloomCompositePush {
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
    blend,
    cap,
    whole
});

impl BloomCompositePush {
    /// The composite of `layout`'s chain under `settings` (indices filled in when recorded).
    pub(crate) fn new(layout: &BloomLayout, settings: &Bloom) -> Self {
        Self {
            offset: layout.result(),
            width: layout.levels[0][0],
            height: layout.levels[0][1],
            out_width: layout.input[0],
            out_height: layout.input[1],
            intensity: settings.intensity,
            threshold: settings.threshold,
            knee: settings.knee,
            radius: settings.radius,
            inv_levels: glow_scale(layout.levels.len(), settings),
            blend: settings.blend.index(),
            cap: settings.luminance_cap,
            whole: settings.whole_image,
            ..Self::default()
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
        let tail = [
            self.blend.to_le_bytes(),
            self.cap.to_le_bytes(),
            self.whole.to_le_bytes(),
        ];
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .chain(floats.iter().flat_map(|f| f.to_le_bytes()))
            .chain(tail.into_iter().flatten())
            .collect()
    }
}

/// The chain's compute pipelines.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BloomPipelines {
    pub(crate) down: Pipeline,
    pub(crate) up: Pipeline,
}

/// The chain's dispatches over `layout` (`hdr` and `buffer` are bindless indices): each level
/// down, then each up, a barrier after each, and one before the tonemap pass reads the result.
pub(crate) fn commands(
    layout: &BloomLayout,
    pipelines: BloomPipelines,
    (hdr, buffer): (u32, u32),
    settings: &Bloom,
    storage: Buffer,
) -> Vec<Command> {
    let base = BloomPush {
        hdr,
        buffer,
        threshold: settings.threshold,
        knee: settings.knee,
        radius: settings.radius,
        cap: settings.luminance_cap,
        whole: settings.whole_image,
        add_weight: 1.0,
        src_weight: 1.0,
        ..BloomPush::default()
    };
    let mut out = Vec::with_capacity(layout.levels.len() * 8 + 1);
    let mut dispatch = |pipeline, push: BloomPush| {
        out.extend([
            Command::SetPipeline(pipeline),
            Command::PushConstants(push.bytes()),
            Command::Dispatch {
                groups: [
                    push.dst_width.div_ceil(GROUP),
                    push.dst_height.div_ceil(GROUP),
                    1,
                ],
            },
            compute_barrier(&[storage]),
        ]);
    };
    let mut src = (0, layout.input);
    for (level, &[w, h]) in layout.levels.iter().enumerate() {
        dispatch(
            pipelines.down,
            BloomPush {
                first: u32::from(level == 0),
                src_offset: src.0,
                src_width: src.1[0],
                src_height: src.1[1],
                dst_offset: layout.down[level],
                dst_width: w,
                dst_height: h,
                ..base
            },
        );
        src = (layout.down[level], [w, h]);
    }
    for level in (0..layout.up.len()).rev() {
        let small = level + 1;
        let small_at = layout.up.get(small).copied().unwrap_or(layout.down[small]);
        let ([sw, sh], [w, h]) = (layout.levels[small], layout.levels[level]);
        dispatch(
            pipelines.up,
            BloomPush {
                src_offset: small_at,
                src_width: sw,
                src_height: sh,
                dst_offset: layout.up[level],
                dst_width: w,
                dst_height: h,
                add_offset: layout.down[level],
                add_weight: settings.level_weights[level],
                src_weight: match layout.up.get(small) {
                    Some(_) => 1.0,
                    None => settings.level_weights[small],
                },
                ..base
            },
        );
    }
    out.push(to_readers(storage));
    out
}

/// Makes the chain's writes visible to the tonemap's fragment reads (and compute reads).
fn to_readers(buffer: Buffer) -> Command {
    Command::Barrier {
        buffers: vec![BufferBarrier {
            buffer,
            before: Access {
                stages: Stages::COMPUTE,
                access: AccessFlags::SHADER_WRITE,
                layout: Layout::General,
            },
            after: Access {
                stages: Stages::COMPUTE | Stages::FRAGMENT,
                access: AccessFlags::SHADER_READ,
                layout: Layout::General,
            },
        }],
        textures: Vec::new(),
    }
}

/// The description of a chain's buffer of `layout`.
pub(crate) fn buffer_desc(layout: &BloomLayout) -> BufferDesc {
    BufferDesc {
        size: layout.bytes(),
        usage: BufferUsage::STORAGE | BufferUsage::BINDLESS,
        memory: MemoryLocation::GpuOnly,
        label: "bloom levels".into(),
    }
}

/// What the tonemap pass shows of bloom's chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum BloomOutput {
    /// Composited over the frame (`TonemapFeatures::BLOOM`).
    Composite,
    /// Alone, in place of the frame: the `bloom` view (`TonemapFeatures::BLOOM_VIEW`, M16 16.7a).
    Alone,
}

impl BloomOutput {
    /// What a frame shows: the chain alone under the `bloom` view, whatever the intensity;
    /// composited while bloom is on in a tonemapped view; else nothing (no pass runs).
    pub(crate) fn for_frame(
        tonemapped: bool,
        on: bool,
        post_view: Option<crate::view_mode::PostView>,
    ) -> Option<Self> {
        match (tonemapped, post_view, on) {
            (true, Some(crate::view_mode::PostView::Bloom), _) => Some(Self::Alone),
            (true, None, true) => Some(Self::Composite),
            _ => None,
        }
    }
}

/// One frame's bloom: the chain over `input` into `buffer`, for the tonemap pass to composite.
#[derive(Debug, Clone)]
pub(crate) struct BloomFrame {
    pub(crate) layout: BloomLayout,
    pub(crate) settings: Bloom,
    pub(crate) buffer: Buffer,
    pub(crate) pipelines: BloomPipelines,
}

impl BloomFrame {
    /// Adds the `post.bloom` pass reading `input` (the pre-exposed HDR the tonemap reads).
    pub(crate) fn add_pass(
        &self,
        graph: &mut RenderGraph,
        input: GraphTexture,
        device: Arc<dyn Device>,
    ) {
        let frame = self.clone();
        graph.add_pass_recorded(
            PASS,
            |p| {
                p.uses(input, Use::SampledRead);
                p.side_effect();
            },
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                let hdr = device.texture_index(ctx.texture(input))?.0;
                let buffer = device.buffer_index(frame.buffer)?.0;
                ctx.commands.commands.extend(commands(
                    &frame.layout,
                    frame.pipelines,
                    (hdr, buffer),
                    &frame.settings,
                    frame.buffer,
                ));
                Ok(())
            })),
        );
    }

    /// The tonemap variant's push constants (indices filled in when recorded).
    pub(crate) fn composite(&self) -> BloomCompositePush {
        BloomCompositePush::new(&self.layout, &self.settings)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_gpu;
    use concordia_rhi::{Format, SampleCount, Texture, TextureDesc, TextureUsage};

    fn nz(v: u32) -> NonZeroU32 {
        NonZeroU32::new(v).unwrap()
    }

    /// The `bloom` view shows the chain alone even with bloom off; otherwise only a tonemapped
    /// view with bloom on composites it (M16 16.7a).
    #[test]
    fn bloom_output_follows_the_view_and_the_setting() {
        use crate::view_mode::PostView;
        let alone = Some(BloomOutput::Alone);
        assert_eq!(
            BloomOutput::for_frame(true, false, Some(PostView::Bloom)),
            alone
        );
        assert_eq!(
            BloomOutput::for_frame(true, true, Some(PostView::Bloom)),
            alone
        );
        assert_eq!(
            BloomOutput::for_frame(true, true, None),
            Some(BloomOutput::Composite)
        );
        assert_eq!(BloomOutput::for_frame(true, false, None), None);
        assert_eq!(BloomOutput::for_frame(false, true, None), None);
        assert_eq!(
            BloomOutput::for_frame(false, true, Some(PostView::Bloom)),
            None
        );
    }

    #[test]
    fn bloom_layout_places_every_level_then_the_upsampled_ones() {
        assert_eq!(BloomLayout::new(nz(6), nz(6)), None);
        let one = BloomLayout::new(nz(8), nz(10)).unwrap();
        assert_eq!((one.levels.clone(), one.up.clone()), (vec![[4, 5]], vec![]));
        assert_eq!((one.result(), one.texels()), (0, 20));
        let l = BloomLayout::new(nz(64), nz(32)).unwrap();
        assert_eq!(l.levels, vec![[32, 16], [16, 8], [8, 4]]);
        assert_eq!(l.down, vec![0, 512, 640]);
        assert_eq!(l.up, vec![672, 1184]);
        assert_eq!((l.result(), l.texels()), (672, 1312));
        assert_eq!(l.bytes().get(), 1312 * 16);
    }

    /// An RGBA32F texture holding `image`.
    /// `image` as an RGBA32F bindless texture, with its staging buffer (other post tests reuse it).
    pub(crate) fn upload(device: &dyn Device, image: &HdrImage) -> (Texture, Buffer) {
        let (w, h) = (image.width(), image.height());
        let texture = device
            .create_texture(&TextureDesc {
                width: nz(w),
                height: nz(h),
                mip_levels: nz(1),
                samples: SampleCount::X1,
                format: Format::Rgba32Float,
                usage: TextureUsage::SAMPLED | TextureUsage::BINDLESS | TextureUsage::COPY_DST,
                label: "bloom input".into(),
                ..Default::default()
            })
            .unwrap();
        let bytes: Vec<u8> = image
            .pixels()
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 1.0])
            .flat_map(f32::to_le_bytes)
            .collect();
        let staging = device
            .create_buffer(&BufferDesc {
                size: NonZeroU64::new(bytes.len() as u64).unwrap(),
                usage: BufferUsage::COPY_SRC,
                memory: MemoryLocation::Upload,
                label: "bloom input values".into(),
            })
            .unwrap();
        device.write_buffer(staging, 0, &bytes).unwrap();
        test_gpu::run_commands(
            device,
            [Command::CopyBufferToTexture {
                src: staging,
                offset: 0,
                bytes_per_row: w * 16,
                dst: texture,
                mip: 0,
                region: None,
            }],
        );
        (texture, staging)
    }

    /// A GPU-only storage buffer of `size` bytes the test reads back.
    pub(crate) fn storage(device: &dyn Device, size: NonZeroU64) -> Buffer {
        device
            .create_buffer(&BufferDesc {
                size,
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
                memory: MemoryLocation::GpuOnly,
                label: "bloom test".into(),
            })
            .unwrap()
    }

    fn texels(words: &[u32], at: u32, count: u32) -> Vec<[f32; 3]> {
        (at..at + count)
            .map(|t| {
                let i = (t * TEXEL_WORDS) as usize;
                [0, 1, 2].map(|c| f32::from_bits(words[i + c]))
            })
            .collect()
    }

    fn assert_close(got: &[[f32; 3]], want: &[[f32; 3]], what: &str) {
        assert_eq!(got.len(), want.len(), "{what}");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            for c in 0..3 {
                let tolerance = 1e-4 * w[c].abs().max(1.0);
                assert!(
                    (g[c] - w[c]).abs() <= tolerance,
                    "{what} texel {i}: gpu {g:?} cpu {w:?}"
                );
            }
        }
    }

    /// The GPU chain's result and composite equal the CPU reference's, on even and odd sizes,
    /// with and without a threshold.
    #[test]
    fn bloom_gpu_matches_cpu_reference() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let pipelines = BloomPipelines {
            down: test_gpu::compute(device, "bloom.slang", "bloom_down"),
            up: test_gpu::compute(device, "bloom.slang", "bloom_up"),
        };
        let check = test_gpu::compute(device, "bloom.slang", "bloom_composite_check");
        let settings = [
            Bloom {
                intensity: 0.6,
                radius: 1.0,
                ..Bloom::default()
            },
            Bloom {
                intensity: 0.4,
                threshold: 1.5,
                knee: 0.5,
                radius: 2.0,
                ..Bloom::default()
            },
            // M21 21.99: Godot's glow: blends, level weights, the cap and the whole-image share.
            Bloom {
                intensity: 1.5,
                threshold: 1.0,
                blend: BloomBlend::Additive,
                level_weights: [0.0, 4.8, 2.4, 0.6, 0.0, 0.0],
                luminance_cap: 12.0,
                whole_image: 0.15,
                ..Bloom::default()
            },
            Bloom {
                intensity: 0.3,
                threshold: 1.4,
                blend: BloomBlend::Screen,
                level_weights: [0.0, 4.8, 2.4, 0.6, 0.0, 0.0],
                luminance_cap: 12.0,
                whole_image: 0.15,
                ..Bloom::default()
            },
            Bloom {
                intensity: 0.8,
                blend: BloomBlend::Softlight,
                level_weights: [2.0, 1.0, 0.5, 0.0, 0.0, 3.0],
                ..Bloom::default()
            },
            Bloom {
                intensity: 0.5,
                blend: BloomBlend::Replace,
                ..Bloom::default()
            },
            Bloom {
                intensity: 0.05,
                level_weights: [0.0, 1.44, 0.72, 0.18, 0.0, 0.0],
                whole_image: 0.5,
                luminance_cap: 4.0,
                ..Bloom::default()
            },
        ];
        for (w, h) in [(64, 48), (37, 23), (200, 120)] {
            let hdr = HdrImage::new(
                nz(w),
                nz(h),
                (0..w * h)
                    .map(|i| {
                        let r = (i.wrapping_mul(2_654_435_761) >> 8) as f32 / 16_777_216.0;
                        let spike = if i % 97 == 0 { 40.0 } else { 0.0 };
                        [r * 3.0 + spike, r * 0.5, (1.0 - r) * 2.0]
                    })
                    .collect(),
            )
            .unwrap();
            let (texture, staging) = upload(device, &hdr);
            let index = device.texture_index(texture).unwrap().0;
            for s in &settings {
                let layout = BloomLayout::new(nz(w), nz(h)).unwrap();
                let levels = storage(device, layout.bytes());
                let buffer = device.buffer_index(levels).unwrap().0;
                test_gpu::run_commands(
                    device,
                    commands(&layout, pipelines, (index, buffer), s, levels),
                );
                let words = test_gpu::download(device, levels, layout.bytes().get());
                let [lw, lh] = layout.levels[0];
                let want = chain(&hdr, s).unwrap();
                let what = format!("{w}×{h} {s:?} chain");
                assert_close(
                    &texels(&words, layout.result(), lw * lh),
                    want.pixels(),
                    &what,
                );
                let out = storage(device, NonZeroU64::new(u64::from(w * h) * 16).unwrap());
                let push = BloomCompositePush {
                    hdr: index,
                    buffer,
                    out: device.buffer_index(out).unwrap().0,
                    ..BloomCompositePush::new(&layout, s)
                };
                test_gpu::run_commands(
                    device,
                    [
                        Command::SetPipeline(check),
                        Command::PushConstants(push.bytes()),
                        Command::Dispatch {
                            groups: [w.div_ceil(GROUP), h.div_ceil(GROUP), 1],
                        },
                    ],
                );
                let words = test_gpu::download(device, out, u64::from(w * h) * 16);
                let what = format!("{w}×{h} {s:?} composite");
                assert_close(
                    &texels(&words, 0, w * h),
                    composite(&hdr, s).pixels(),
                    &what,
                );
                device.destroy_buffer(out);
                device.destroy_buffer(levels);
            }
            device.destroy_texture(texture);
            device.destroy_buffer(staging);
        }
    }
}
