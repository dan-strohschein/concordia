//! Auto-exposure (M16 16.2, ADR-0341): the `post.exposure_histogram` pass (`exposure.slang`)
//! meters the pre-exposed HDR image the tonemap reads, its bins go back to the CPU through the
//! view's [`ReadbackRing`], and [`ViewExposure`] adapts the EV the next frame renders at (the
//! existing `FrameExposure` rescales TAA history; GI caches are unexposed). The settings and the
//! CPU reference are `concordia-render-types::exposure`, re-exported here.

use std::sync::Arc;

use concordia_rhi::{
    Access, AccessFlags, Buffer, BufferBarrier, BufferDesc, BufferUsage, Command, Device, Layout,
    MemoryLocation, Pipeline, Stages,
};

pub use concordia_render_types::exposure::*;

use crate::RenderError;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::readback::ReadbackRing;

/// The metering pass's name (in `render.stats` and per-pass timing).
pub const PASS: &str = "post.exposure_histogram";

/// Bytes of the histogram (one word per bin).
pub(crate) const HISTOGRAM_BYTES: u64 = BINS as u64 * 4;

/// The histogram kernel's group side (16 × 16 threads).
const GROUP: u32 = 16;

/// The adaptation step of frames that aren't presented (captures, offscreen renders), seconds.
pub const CAPTURE_STEP: f32 = 1.0 / 60.0;

/// The longest adaptation step a presented frame takes (a hitch doesn't jump the exposure).
pub const MAX_STEP: f32 = 0.25;

/// Push constants of `exposure_clear` and `exposure_histogram` (mirrors `exposure.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ExposurePush {
    /// The HDR texture.
    pub hdr: u32,
    /// The bins' buffer.
    pub buffer: u32,
    /// The image's width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// 0 average, 1 centre-weighted, 2 spot.
    pub metering: u32,
    /// The frame's exposure (luminance is divided by it).
    pub exposure: f32,
}

concordia_shaders::shader_struct!(ExposurePush {
    hdr,
    buffer,
    width,
    height,
    metering,
    exposure
});

impl ExposurePush {
    /// The push constants' bytes.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        [
            self.hdr,
            self.buffer,
            self.width,
            self.height,
            self.metering,
        ]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .chain(self.exposure.to_le_bytes())
        .collect()
    }
}

/// The index `exposure.slang` switches on.
pub(crate) fn metering_index(metering: Metering) -> u32 {
    match metering {
        Metering::Average => 0,
        Metering::CenterWeighted => 1,
        Metering::Spot => 2,
    }
}

/// The metering kernels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExposurePipelines {
    pub(crate) clear: Pipeline,
    pub(crate) histogram: Pipeline,
}

/// The dispatches building `push`'s histogram in `bins`: clear, a barrier, then one thread per
/// pixel, and a barrier making the bins visible to the copy after.
pub(crate) fn commands(
    pipelines: ExposurePipelines,
    push: ExposurePush,
    bins: Buffer,
) -> Vec<Command> {
    let bytes = push.bytes();
    vec![
        Command::SetPipeline(pipelines.clear),
        Command::PushConstants(bytes.clone()),
        Command::Dispatch { groups: [1, 1, 1] },
        crate::scan::compute_barrier(&[bins]),
        Command::SetPipeline(pipelines.histogram),
        Command::PushConstants(bytes),
        Command::Dispatch {
            groups: [push.width.div_ceil(GROUP), push.height.div_ceil(GROUP), 1],
        },
        to_copy(bins),
    ]
}

/// Makes the kernel's writes visible to the copy into the readback ring.
fn to_copy(buffer: Buffer) -> Command {
    Command::Barrier {
        buffers: vec![BufferBarrier {
            buffer,
            before: Access {
                stages: Stages::COMPUTE,
                access: AccessFlags::SHADER_WRITE,
                layout: Layout::General,
            },
            after: Access {
                stages: Stages::COPY,
                access: AccessFlags::COPY_READ,
                layout: Layout::General,
            },
        }],
        textures: Vec::new(),
    }
}

/// The description of a frame's bins buffer.
pub(crate) fn bins_desc() -> BufferDesc {
    BufferDesc {
        size: std::num::NonZeroU64::new(HISTOGRAM_BYTES).unwrap_or(std::num::NonZeroU64::MIN),
        usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
        memory: MemoryLocation::GpuOnly,
        label: "exposure histogram".into(),
    }
}

/// The bins read back from a slot's bytes.
pub(crate) fn histogram_from_bytes(bytes: &[u8]) -> Option<Histogram> {
    let words = bytes.as_chunks::<4>().0;
    if words.len() < BINS {
        return None;
    }
    let mut histogram = Histogram::default();
    for (bin, word) in histogram.bins.iter_mut().zip(words) {
        *bin = u32::from_le_bytes(*word);
    }
    Some(histogram)
}

/// One frame's metering: the settings, the frame's exposure, the kernels and the buffers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MeterFrame {
    pub(crate) metering: Metering,
    pub(crate) exposure: f32,
    pub(crate) pipelines: ExposurePipelines,
    /// The bins (a frame buffer).
    pub(crate) bins: Buffer,
    /// The view's ring slot they are copied into.
    pub(crate) slot: Buffer,
}

impl MeterFrame {
    /// Adds the `post.exposure_histogram` pass reading `input` (the pre-exposed HDR the tonemap
    /// reads) at `size`.
    pub(crate) fn add_pass(
        self,
        graph: &mut RenderGraph,
        input: GraphTexture,
        size: (u32, u32),
        device: Arc<dyn Device>,
    ) {
        graph.add_pass_recorded(
            PASS,
            |p| {
                p.uses(input, Use::SampledRead);
                p.side_effect();
            },
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                let push = ExposurePush {
                    hdr: device.texture_index(ctx.texture(input))?.0,
                    buffer: device.buffer_index(self.bins)?.0,
                    width: size.0,
                    height: size.1,
                    metering: metering_index(self.metering),
                    exposure: self.exposure,
                };
                ctx.commands
                    .commands
                    .extend(commands(self.pipelines, push, self.bins));
                ctx.commands.commands.push(Command::CopyBuffer {
                    src: self.bins,
                    src_offset: 0,
                    dst: self.slot,
                    dst_offset: 0,
                    size: HISTOGRAM_BYTES,
                });
                Ok(())
            })),
        );
    }
}

/// A view's auto-exposure state: its readback ring and the EV it adapts.
#[derive(Debug)]
pub(crate) struct ViewExposure {
    pub(crate) ring: ReadbackRing<()>,
    /// The EV100 the view last rendered at (before compensation); `None` until primed.
    pub(crate) ev100: Option<f32>,
    /// The EV100 adaptation heads for (the latest metering's).
    pub(crate) target: Option<f32>,
    /// The latest metering read back (the `exposure_histogram` view draws it, M16 16.7a).
    pub(crate) last: Option<Histogram>,
    /// The camera metered (another camera is a cut).
    pub(crate) camera: Option<concordia_core::id::EntityId>,
    /// When the view was last presented (its adaptation step).
    pub(crate) presented: Option<std::time::Instant>,
}

impl Default for ViewExposure {
    fn default() -> Self {
        Self {
            ring: ReadbackRing::new("exposure histogram"),
            ev100: None,
            target: None,
            last: None,
            camera: None,
            presented: None,
        }
    }
}

impl ViewExposure {
    /// Starts over: the next frame primes (a fresh view or a cut).
    pub(crate) fn forget(&mut self) {
        self.ring.discard();
        self.ev100 = None;
        self.target = None;
        self.last = None;
        self.camera = None;
        self.presented = None;
    }

    /// Whether the next frame of `camera` must prime first.
    pub(crate) fn needs_priming(&self, camera: concordia_core::id::EntityId) -> bool {
        self.ev100.is_none() || self.camera != Some(camera)
    }

    /// The adaptation step of a frame: the time since the view was last presented for
    /// `presented` frames (at most [`MAX_STEP`]), else [`CAPTURE_STEP`].
    pub(crate) fn step(&mut self, presented: bool) -> f32 {
        if !presented {
            return CAPTURE_STEP;
        }
        let now = std::time::Instant::now();
        let dt = self
            .presented
            .map_or(CAPTURE_STEP, |t| (now - t).as_secs_f32().min(MAX_STEP));
        self.presented = Some(now);
        dt
    }

    /// Takes the latest finished metering into the target, then adapts one `dt` step toward it.
    pub(crate) fn advance(
        &mut self,
        device: &dyn Device,
        auto: &AutoExposure,
        dt: f32,
        finished: impl Fn(u64) -> bool,
    ) -> Result<f32, RenderError> {
        if let Some(metered) = self.metered(device, auto, finished)? {
            self.target = Some(metered);
        }
        let current = self.ev100.unwrap_or_else(|| auto.start_ev100());
        let target = self.target.unwrap_or(current);
        let ev = auto.adapt(current, target, dt).map_err(invalid)?;
        self.ev100 = Some(ev);
        Ok(ev)
    }

    /// Sets the EV straight to the latest finished metering's target (priming).
    pub(crate) fn settle(
        &mut self,
        device: &dyn Device,
        auto: &AutoExposure,
        camera: concordia_core::id::EntityId,
        finished: impl Fn(u64) -> bool,
    ) -> Result<f32, RenderError> {
        let ev = self
            .metered(device, auto, finished)?
            .unwrap_or_else(|| auto.start_ev100());
        self.target = Some(ev);
        self.ev100 = Some(ev);
        self.camera = Some(camera);
        Ok(ev)
    }

    /// The target EV100 of the newest finished metering not yet read, if any.
    fn metered(
        &mut self,
        device: &dyn Device,
        auto: &AutoExposure,
        finished: impl Fn(u64) -> bool,
    ) -> Result<Option<f32>, RenderError> {
        let Some(read) = self.ring.read_newest(device, finished)? else {
            return Ok(None);
        };
        let histogram = histogram_from_bytes(&read.bytes);
        let metered = histogram
            .as_ref()
            .and_then(|h| h.metered_ev100(auto.low_percent, auto.high_percent))
            .map(|ev| auto.target_ev100(ev));
        self.last = histogram;
        Ok(metered)
    }
}

/// Wraps a settings error as the renderer's.
pub(crate) fn invalid(e: ExposureError) -> RenderError {
    RenderError::InvalidCamera(e.to_string())
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use concordia_rhi::{Format, SampleCount, Texture, TextureDesc, TextureUsage};

    use super::*;
    use crate::test_gpu;

    fn nz(v: u32) -> NonZeroU32 {
        NonZeroU32::new(v).unwrap()
    }

    /// An RGBA32F texture holding `pixels`, and its staging buffer.
    fn upload(device: &dyn Device, (w, h): (u32, u32), pixels: &[[f32; 3]]) -> (Texture, Buffer) {
        let texture = device
            .create_texture(&TextureDesc {
                width: nz(w),
                height: nz(h),
                mip_levels: nz(1),
                samples: SampleCount::X1,
                format: Format::Rgba32Float,
                usage: TextureUsage::SAMPLED | TextureUsage::BINDLESS | TextureUsage::COPY_DST,
                label: "exposure input".into(),
                ..Default::default()
            })
            .unwrap();
        let bytes: Vec<u8> = pixels
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 1.0])
            .flat_map(f32::to_le_bytes)
            .collect();
        let staging = device
            .create_buffer(&BufferDesc {
                size: NonZeroU64::new(bytes.len() as u64).unwrap(),
                usage: BufferUsage::COPY_SRC,
                memory: MemoryLocation::Upload,
                label: "exposure input values".into(),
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

    /// Bins read back little-endian, one word each; a short readout is no histogram.
    #[test]
    fn histogram_bytes_are_little_endian_words() {
        let bytes: Vec<u8> = (0..BINS as u32)
            .flat_map(|i| (i * 1000 + 1).to_le_bytes())
            .collect();
        let h = histogram_from_bytes(&bytes).unwrap();
        assert_eq!((h.bins[0], h.bins[1], h.bins[63]), (1, 1001, 63_001));
        assert_eq!(histogram_from_bytes(&bytes[..bytes.len() - 4]), None);
    }

    /// A view primes on its first frame and on another camera, not on its own camera's next frame.
    #[test]
    fn another_camera_is_a_cut() {
        let (a, b) = (
            "0193a1c2-7e40-7000-8000-000000000001".parse().unwrap(),
            "0193a1c2-7e40-7000-8000-000000000002".parse().unwrap(),
        );
        let mut view = ViewExposure::default();
        assert!(view.needs_priming(a), "a fresh view");
        view.ev100 = Some(8.0);
        view.camera = Some(a);
        assert!(!view.needs_priming(a));
        assert!(view.needs_priming(b), "another camera");
        view.forget();
        assert!(view.needs_priming(a), "a forgotten view");
    }

    /// Captures step 1/60 s; presented frames step by the time since the last present, at most
    /// `MAX_STEP` (a hitch doesn't jump the exposure), and 1/60 s on their first.
    #[test]
    fn presented_steps_follow_the_clock_up_to_the_cap() {
        let mut view = ViewExposure::default();
        assert_eq!(view.step(false), CAPTURE_STEP);
        assert_eq!(view.presented, None, "captures don't start the clock");
        assert_eq!(view.step(true), CAPTURE_STEP, "the first present");
        view.presented = Some(std::time::Instant::now() - std::time::Duration::from_secs(3));
        assert_eq!(view.step(true), MAX_STEP, "a 3 s hitch steps 0.25 s");
        view.presented = Some(std::time::Instant::now() - std::time::Duration::from_millis(100));
        let dt = view.step(true);
        assert!((0.1..0.2).contains(&dt), "100 ms later: {dt}");
    }

    /// Pixels spread over the whole histogram range and beyond, with black, NaN and infinite ones.
    fn pixels((w, h): (u32, u32), exposure: f32) -> Vec<[f32; 3]> {
        (0..w * h)
            .map(|i| {
                let r = (i.wrapping_mul(2_654_435_761) >> 8) as f32 / 16_777_216.0;
                let log2 = LOG2_MIN - 2.0 + r * (LOG2_MAX - LOG2_MIN + 4.0);
                let l = 2f32.powf(log2) * exposure;
                match i % 211 {
                    0 => [0.0; 3],
                    1 => [f32::NAN; 3],
                    2 => [f32::INFINITY, 0.0, 0.0],
                    _ => [l * 1.2, l, l * 0.7],
                }
            })
            .collect()
    }

    /// The GPU histogram equals the CPU reference's for each metering mode on odd and even sizes
    /// (a pixel whose log2 rounds across a bin edge may land one bin over: at most 0.1 % of the
    /// weight moves, and the metered EV agrees to 0.01).
    #[test]
    fn histogram_gpu_matches_cpu_reference() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let pipelines = ExposurePipelines {
            clear: test_gpu::compute(device, "exposure.slang", "exposure_clear"),
            histogram: test_gpu::compute(device, "exposure.slang", "exposure_histogram"),
        };
        let bins = device
            .create_buffer(&BufferDesc {
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
                ..bins_desc()
            })
            .unwrap();
        let exposure = 0.003;
        for (w, h) in [(64, 48), (37, 23), (203, 117)] {
            let image = pixels((w, h), exposure);
            let (texture, staging) = upload(device, (w, h), &image);
            for metering in [Metering::Average, Metering::CenterWeighted, Metering::Spot] {
                let push = ExposurePush {
                    hdr: device.texture_index(texture).unwrap().0,
                    buffer: device.buffer_index(bins).unwrap().0,
                    width: w,
                    height: h,
                    metering: metering_index(metering),
                    exposure,
                };
                test_gpu::run_commands(device, commands(pipelines, push, bins));
                let words = test_gpu::download(device, bins, HISTOGRAM_BYTES);
                let gpu = Histogram {
                    bins: std::array::from_fn(|i| words[i]),
                };
                let cpu =
                    Histogram::from_pixels(&image, (nz(w), nz(h)), exposure, metering).unwrap();
                let what = format!("{w}×{h} {metering:?}");
                assert!(cpu.total() > 0, "{what}: the reference weighed nothing");
                assert_eq!(gpu.total(), cpu.total(), "{what}: total weight");
                let moved: u64 = gpu
                    .bins
                    .iter()
                    .zip(&cpu.bins)
                    .map(|(g, c)| u64::from(g.abs_diff(*c)))
                    .sum();
                assert!(
                    moved * 1000 <= cpu.total() * 2,
                    "{what}: {moved} of {} moved bins\ngpu {:?}\ncpu {:?}",
                    cpu.total(),
                    gpu.bins,
                    cpu.bins
                );
                let (g, c) = (gpu.metered_ev100(80.0, 95.0), cpu.metered_ev100(80.0, 95.0));
                assert!(
                    matches!((g, c), (Some(g), Some(c)) if (g - c).abs() < 0.01),
                    "{what}: metered {g:?} vs {c:?}"
                );
            }
            device.destroy_texture(texture);
            device.destroy_buffer(staging);
        }
        device.destroy_buffer(bins);
    }
}
