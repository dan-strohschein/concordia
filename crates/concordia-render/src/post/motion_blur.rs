//! Motion blur's passes (M16 16.5, ADR-0344; `motion_blur.slang`): tile max velocity, neighbour
//! max and McGuire et al.'s reconstruction gather, after the temporal resolve at the output size,
//! reading the internal-size motion and depth. The settings and the CPU reference of the tile
//! passes are `concordia_render_types::motion_blur`.

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_render_types::motion_blur::{BlurTerms, TILE, tile_count};
use concordia_rhi::{Command, Device, Format, Pipeline, SampleCount, TextureUsage};

use crate::RenderError;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::pipelines::{HDR, compute_pipeline};
use crate::renderer::desc;

/// The passes, in order.
pub(crate) const PASSES: [&str; 3] = [
    "post.motion_blur_tiles",
    "post.motion_blur_neighbours",
    "post.motion_blur_gather",
];

/// The tile textures' format: exact vectors in output pixels (they are tiny).
pub(crate) const TILES: Format = Format::Rgba32Float;

/// The frame interval the shutter assumes until a frame clock reaches the renderer: captures step
/// 1/60 s (only `target_fps` reads it).
pub(crate) const FRAME_SECONDS: f32 = 1.0 / 60.0;

/// The three compute pipelines, compiled on the first frame with motion blur.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MotionBlurPipelines {
    pub(crate) tiles: Pipeline,
    pub(crate) neighbours: Pipeline,
    pub(crate) gather: Pipeline,
}

impl MotionBlurPipelines {
    /// Compiles `motion_blur.slang`'s kernels.
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn concordia_shaders::ShaderCompiler,
    ) -> Result<Self, RenderError> {
        let kernel = |entry: &str| compute_pipeline(device, compiler, "motion_blur.slang", entry);
        Ok(Self {
            tiles: kernel("motion_blur_tiles")?,
            neighbours: kernel("motion_blur_neighbours")?,
            gather: kernel("motion_blur_gather")?,
        })
    }

    /// The pipelines in [`PASSES`] order.
    fn in_order(&self) -> [Pipeline; 3] {
        [self.tiles, self.neighbours, self.gather]
    }
}

/// A frame's motion blur: its terms at the output size, depth's linearizing terms and pipelines.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MotionBlurJob {
    pub(crate) pipelines: MotionBlurPipelines,
    pub(crate) terms: BlurTerms,
    /// Linearize reverse-Z depth (`temporal::depth_terms` of the projection).
    pub(crate) depth_terms: [f32; 4],
}

/// Push constants of every `motion_blur.slang` kernel (mirrors `MotionBlurPush`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MotionBlurPush {
    /// The HDR input, output size (sampled).
    pub color: u32,
    /// The internal depth, reverse-Z (sampled).
    pub depth: u32,
    /// The internal motion vectors (sampled).
    pub motion: u32,
    /// Each tile's longest radius vector.
    pub tiles: u32,
    /// Each tile's longest within reach, clamped.
    pub neighbours: u32,
    /// The blurred HDR.
    pub target: u32,
    /// The output width.
    pub width: u32,
    /// The output height.
    pub height: u32,
    /// The internal width.
    pub internal_width: u32,
    /// The internal height.
    pub internal_height: u32,
    /// Tiles across.
    pub tiles_width: u32,
    /// Tiles down.
    pub tiles_height: u32,
    /// How many tiles around its own a radius reaches.
    pub reach: u32,
    /// Padding.
    pub pad0: u32,
    /// Padding.
    pub pad1: u32,
    /// Padding.
    pub pad2: u32,
    /// Linearize reverse-Z depth.
    pub depth_terms: [f32; 4],
    /// Half the shutter (motion to radius).
    pub half_shutter: f32,
    /// The longest radius in output pixels.
    pub max_radius: f32,
    /// Padding.
    pub pad3: f32,
    /// Padding.
    pub pad4: f32,
}

concordia_shaders::shader_struct!(MotionBlurPush {
    color,
    depth,
    motion,
    tiles,
    neighbours,
    target,
    width,
    height,
    internal_width,
    internal_height,
    tiles_width,
    tiles_height,
    reach,
    pad0,
    pad1,
    pad2,
    depth_terms,
    half_shutter,
    max_radius,
    pad3,
    pad4
});

impl MotionBlurPush {
    /// The little-endian bytes the shaders read.
    pub fn bytes(&self) -> Vec<u8> {
        let words = [
            self.color,
            self.depth,
            self.motion,
            self.tiles,
            self.neighbours,
            self.target,
            self.width,
            self.height,
            self.internal_width,
            self.internal_height,
            self.tiles_width,
            self.tiles_height,
            self.reach,
            self.pad0,
            self.pad1,
            self.pad2,
        ];
        let floats = self.depth_terms.into_iter().chain([
            self.half_shutter,
            self.max_radius,
            self.pad3,
            self.pad4,
        ]);
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .chain(floats.flat_map(f32::to_le_bytes))
            .collect()
    }

    /// The sizes and terms of a frame (texture indices are bound per pass).
    pub(crate) fn new(
        job: &MotionBlurJob,
        output: (NonZeroU32, NonZeroU32),
        internal: (NonZeroU32, NonZeroU32),
    ) -> Self {
        let [tiles_width, tiles_height] = tile_count([output.0, output.1]);
        Self {
            width: output.0.get(),
            height: output.1.get(),
            internal_width: internal.0.get(),
            internal_height: internal.1.get(),
            tiles_width,
            tiles_height,
            reach: job.terms.reach(),
            depth_terms: job.depth_terms,
            half_shutter: job.terms.half_shutter,
            max_radius: job.terms.max_radius,
            ..Self::default()
        }
    }
}

/// The graph textures the passes share.
#[derive(Debug, Clone, Copy)]
struct Textures {
    color: GraphTexture,
    depth: GraphTexture,
    motion: GraphTexture,
    tiles: GraphTexture,
    neighbours: GraphTexture,
    target: GraphTexture,
}

/// The tiles over an output of `output` pixels.
fn tiles_size(output: (NonZeroU32, NonZeroU32)) -> (NonZeroU32, NonZeroU32) {
    let [w, h] = tile_count([output.0, output.1]);
    let n = |v: u32| NonZeroU32::new(v).unwrap_or(NonZeroU32::MIN);
    (n(w), n(h))
}

/// Adds the [`PASSES`] over `color` (`output` size) with the internal `depth` and `motion`
/// (`internal` size, single-sample); returns the blurred HDR (same size and format, alpha kept).
pub(crate) fn add_passes(
    graph: &mut RenderGraph,
    device: Arc<dyn Device>,
    job: &MotionBlurJob,
    (color, depth, motion): (GraphTexture, GraphTexture, GraphTexture),
    (output, internal): ((NonZeroU32, NonZeroU32), (NonZeroU32, NonZeroU32)),
) -> GraphTexture {
    debug_assert!(output.0.get().div_ceil(TILE) >= 1);
    let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE | TextureUsage::BINDLESS;
    let tiles = tiles_size(output);
    let t = Textures {
        color,
        depth,
        motion,
        tiles: graph.create_texture(desc(tiles, TILES, SampleCount::X1, usage, "motion tiles")),
        neighbours: graph.create_texture(desc(
            tiles,
            TILES,
            SampleCount::X1,
            usage,
            "motion neighbours",
        )),
        target: graph.create_texture(desc(output, HDR, SampleCount::X1, usage, "motion blur")),
    };
    let push = MotionBlurPush::new(job, output, internal);
    let pipelines = job.pipelines.in_order();
    let reads: [&[GraphTexture]; 3] = [
        &[t.motion],
        &[t.tiles],
        &[t.color, t.depth, t.motion, t.neighbours],
    ];
    let writes = [t.tiles, t.neighbours, t.target];
    let grids = [tiles, tiles, output];
    for i in 0..PASSES.len() {
        let (reads, write) = (reads[i].to_vec(), writes[i]);
        let (device, pipeline, grid) = (device.clone(), pipelines[i], grids[i]);
        graph.add_pass_recorded(
            PASSES[i],
            |p| {
                reads.iter().for_each(|&r| p.uses(r, Use::SampledRead));
                p.uses(write, Use::StorageWrite);
            },
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                let index = |g| device.texture_index(ctx.texture(g)).map(|i| i.0);
                let bound = MotionBlurPush {
                    color: index(t.color)?,
                    depth: index(t.depth)?,
                    motion: index(t.motion)?,
                    tiles: index(t.tiles)?,
                    neighbours: index(t.neighbours)?,
                    target: index(t.target)?,
                    ..push
                };
                ctx.commands.push(Command::SetPipeline(pipeline));
                ctx.commands.push(Command::PushConstants(bound.bytes()));
                ctx.commands.push(crate::temporal::own::dispatch(grid));
                Ok(())
            })),
        );
    }
    t.target
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use concordia_render_types::motion_blur::{
        GatherInputs, VectorField, neighbour_max, reconstruct, tile_max,
    };
    use concordia_rhi::{Buffer, BufferDesc, BufferUsage, MemoryLocation, Texture, TextureDesc};

    use super::*;
    use crate::test_gpu;

    fn nz(v: u32) -> NonZeroU32 {
        NonZeroU32::new(v).unwrap()
    }

    #[test]
    fn push_bytes_follow_the_struct() {
        let push = MotionBlurPush {
            color: 1,
            pad2: 16,
            depth_terms: [1.0, 2.0, 3.0, 4.0],
            pad4: 8.0,
            ..MotionBlurPush::default()
        };
        let bytes = push.bytes();
        assert_eq!(bytes.len(), std::mem::size_of::<MotionBlurPush>());
        assert_eq!(&bytes[..4], &1u32.to_le_bytes());
        assert_eq!(&bytes[60..64], &16u32.to_le_bytes());
        assert_eq!(&bytes[64..68], &1.0f32.to_le_bytes());
        assert_eq!(&bytes[92..96], &8.0f32.to_le_bytes());
    }

    #[test]
    fn push_carries_the_sizes_tiles_and_terms() {
        let stand_in = Pipeline::from_raw(1, 1);
        let job = MotionBlurJob {
            pipelines: MotionBlurPipelines {
                tiles: stand_in,
                neighbours: stand_in,
                gather: stand_in,
            },
            terms: BlurTerms {
                half_shutter: 0.25,
                max_radius: 48.0,
            },
            depth_terms: [1.0, 2.0, 3.0, 4.0],
        };
        let push = MotionBlurPush::new(&job, (nz(1920), nz(1080)), (nz(960), nz(540)));
        assert_eq!((push.width, push.height), (1920, 1080));
        assert_eq!((push.internal_width, push.internal_height), (960, 540));
        assert_eq!((push.tiles_width, push.tiles_height), (96, 54));
        assert_eq!(push.reach, 3);
        assert_eq!((push.half_shutter, push.max_radius), (0.25, 48.0));
        assert_eq!(push.depth_terms, [1.0, 2.0, 3.0, 4.0]);
        let (w, h) = tiles_size((nz(41), nz(1)));
        assert_eq!((w.get(), h.get()), (3, 1));
    }

    /// A texture of `size` with `usage`, RGBA32F.
    fn texture(device: &dyn Device, size: [u32; 2], usage: TextureUsage) -> Texture {
        device
            .create_texture(&TextureDesc {
                width: nz(size[0]),
                height: nz(size[1]),
                mip_levels: nz(1),
                samples: SampleCount::X1,
                format: TILES,
                usage: usage | TextureUsage::BINDLESS,
                label: "motion blur test".into(),
                ..Default::default()
            })
            .unwrap()
    }

    /// An RGBA32F texture of `size` holding `texels`.
    fn upload_texels(
        device: &dyn Device,
        size: [u32; 2],
        texels: &[[f32; 4]],
    ) -> (Texture, Buffer) {
        let tex = texture(device, size, TextureUsage::SAMPLED | TextureUsage::COPY_DST);
        let bytes: Vec<u8> = texels
            .iter()
            .flatten()
            .flat_map(|f| f.to_le_bytes())
            .collect();
        let staging = device
            .create_buffer(&BufferDesc {
                size: NonZeroU64::new(bytes.len() as u64).unwrap(),
                usage: BufferUsage::COPY_SRC,
                memory: MemoryLocation::Upload,
                label: "motion blur test values".into(),
            })
            .unwrap();
        device.write_buffer(staging, 0, &bytes).unwrap();
        test_gpu::run_commands(
            device,
            [Command::CopyBufferToTexture {
                src: staging,
                offset: 0,
                bytes_per_row: size[0] * 16,
                dst: tex,
                mip: 0,
                region: None,
            }],
        );
        (tex, staging)
    }

    /// An RGBA32F texture holding `field` (z and w zero).
    fn upload(device: &dyn Device, field: &VectorField) -> (Texture, Buffer) {
        let texels: Vec<[f32; 4]> = field
            .values()
            .iter()
            .map(|v| [v[0], v[1], 0.0, 0.0])
            .collect();
        upload_texels(device, [field.width(), field.height()], &texels)
    }

    /// `tex`'s `size` texels, read back.
    fn download_texels(device: &dyn Device, tex: Texture, size: [u32; 2]) -> Vec<[f32; 4]> {
        let bytes = u64::from(size[0] * size[1]) * 16;
        let buffer = device
            .create_buffer(&BufferDesc {
                size: NonZeroU64::new(bytes).unwrap(),
                usage: BufferUsage::COPY_DST | BufferUsage::COPY_SRC,
                memory: MemoryLocation::GpuOnly,
                label: "motion blur test readback".into(),
            })
            .unwrap();
        test_gpu::run_commands(
            device,
            [Command::CopyTextureToBuffer {
                src: tex,
                mip: 0,
                dst: buffer,
                offset: 0,
                bytes_per_row: size[0] * 16,
            }],
        );
        let words = test_gpu::download(device, buffer, bytes);
        device.destroy_buffer(buffer);
        words
            .chunks(4)
            .map(|t| [0, 1, 2, 3].map(|c| f32::from_bits(t[c])))
            .collect()
    }

    /// `tex`'s `size` texels' x and y, read back.
    fn download(device: &dyn Device, tex: Texture, size: [u32; 2]) -> Vec<[f32; 2]> {
        download_texels(device, tex, size)
            .into_iter()
            .map(|t| [t[0], t[1]])
            .collect()
    }

    fn assert_close(got: &[[f32; 2]], want: &[[f32; 2]], what: &str) {
        assert_eq!(got.len(), want.len(), "{what}");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            for c in 0..2 {
                let tolerance = 1e-4 * w[c].abs().max(1.0);
                assert!(
                    (g[c] - w[c]).abs() <= tolerance,
                    "{what} tile {i}: gpu {g:?} cpu {w:?}"
                );
            }
        }
    }

    /// Pseudo-random motion in UV units (a few pixels, with sparse long streaks), for `size`.
    fn motion(size: [u32; 2]) -> VectorField {
        let values = (0..size[0] * size[1])
            .map(|i| {
                let r = |salt: u32| {
                    ((i.wrapping_add(salt)).wrapping_mul(2_654_435_761) >> 8) as f32 / 16_777_216.0
                };
                let streak = if i % 113 == 0 { 0.4 } else { 0.03 };
                [(r(1) - 0.5) * streak, (r(7) - 0.5) * streak]
            })
            .collect();
        VectorField::new(nz(size[0]), nz(size[1]), values).unwrap()
    }

    /// The GPU's tile max and neighbour max equal the CPU reference's, on whole and partial tiles,
    /// at the output size and upscaled from half of it, with a reach of one tile and of three.
    #[test]
    fn motion_blur_gpu_matches_cpu_reference() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let pipelines = MotionBlurPipelines::new(device, &test_gpu::compiler()).unwrap();
        let cases = [
            ([64, 48], [64, 48], 0.5, 6.0),
            ([137, 75], [137, 75], 0.25, 50.0),
            ([200, 120], [100, 60], 0.5, 12.0),
        ];
        for (output, internal, half_shutter, max_radius) in cases {
            let terms = BlurTerms {
                half_shutter,
                max_radius,
            };
            let out = (nz(output[0]), nz(output[1]));
            let job = MotionBlurJob {
                pipelines,
                terms,
                depth_terms: [0.0; 4],
            };
            let field = motion(internal);
            let (input, staging) = upload(device, &field);
            let [tw, th] = tile_count([out.0, out.1]);
            let storage = TextureUsage::SAMPLED | TextureUsage::STORAGE | TextureUsage::COPY_SRC;
            let (tiles, neighbours) = (
                texture(device, [tw, th], storage),
                texture(device, [tw, th], storage),
            );
            let index = |t| device.texture_index(t).unwrap().0;
            let push = MotionBlurPush {
                motion: index(input),
                tiles: index(tiles),
                neighbours: index(neighbours),
                ..MotionBlurPush::new(&job, out, (nz(internal[0]), nz(internal[1])))
            };
            let grid = (nz(tw), nz(th));
            for pipeline in [pipelines.tiles, pipelines.neighbours] {
                test_gpu::run_commands(
                    device,
                    [
                        Command::SetPipeline(pipeline),
                        Command::PushConstants(push.bytes()),
                        crate::temporal::own::dispatch(grid),
                    ],
                );
            }
            let want_tiles = tile_max(&field, [out.0, out.1], &terms);
            let what = format!("{output:?} from {internal:?}, {terms:?}");
            assert_close(
                &download(device, tiles, [tw, th]),
                want_tiles.values(),
                &format!("{what} tile max"),
            );
            assert_close(
                &download(device, neighbours, [tw, th]),
                neighbour_max(&want_tiles, &terms).values(),
                &format!("{what} neighbour max"),
            );
            for t in [input, tiles, neighbours] {
                device.destroy_texture(t);
            }
            device.destroy_buffer(staging);
        }
    }

    /// The scene the gather test blurs, `size` pixels: stripes of colour and alpha; depth
    /// stepping between near, far and the sky (past `FAR_Z`, varying, or not positive); motion of
    /// a few pixels with every seventh pixel's past the longest radius, and a still band.
    fn gather_scene(size: [u32; 2]) -> (Vec<[f32; 4]>, Vec<f32>, VectorField) {
        let [w, h] = size;
        let hash = |i: u32, salt: u32| {
            (i.wrapping_add(salt).wrapping_mul(2_654_435_761) >> 8) as f32 / 16_777_216.0
        };
        let color = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let stripe = ((x / 3 + y / 5) % 4) as f32 / 3.0;
                [stripe, hash(i, 3), 1.0 - stripe, hash(i, 9)]
            })
            .collect();
        // z = 10 d + 1 for d in [0, 1); the top rows are sky: z from 2e6 up, or −1.
        let depth = (0..w * h)
            .map(|i| match (i / w, (i % w) / 6 % 3) {
                (0..=7, 0) => -0.2,
                (0..=7, _) => 2e5 * (1.0 + hash(i, 5)),
                (_, k) => 0.1 + 0.4 * k as f32 + 0.05 * hash(i, 1),
            })
            .collect();
        let motion = (0..w * h)
            .map(|i| match (i / w, i % 7) {
                (30..=35, _) => [0.0, 0.0],
                (_, 0) => [1.5 * (hash(i, 2) - 0.5), 1.5 * (hash(i, 4) - 0.5)],
                _ => [0.08 * (hash(i, 2) - 0.5), 0.08 * (hash(i, 4) - 0.5)],
            })
            .collect();
        let motion = VectorField::new(nz(w), nz(h), motion).unwrap();
        (color, depth, motion)
    }

    /// The GPU's whole reconstruction (tiles, neighbours, gather) equals the CPU reference's,
    /// colour and alpha, at the output size and upscaled; pixels where float rounding moves a tap
    /// across a pixel boundary are allowed, at most 0.2% of them.
    #[test]
    fn motion_blur_gather_matches_cpu_reference() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let pipelines = MotionBlurPipelines::new(device, &test_gpu::compiler()).unwrap();
        let depth_terms = [-10.0, -1.0, 0.0, 1.0];
        let cases = [
            ([96, 64], [96, 64], 0.5, 8.0),
            ([120, 80], [80, 54], 0.5, 30.0),
        ];
        for (output, internal, half_shutter, max_radius) in cases {
            let terms = BlurTerms {
                half_shutter,
                max_radius,
            };
            let out = (nz(output[0]), nz(output[1]));
            let job = MotionBlurJob {
                pipelines,
                terms,
                depth_terms,
            };
            let (color, _, _) = gather_scene(output);
            let (_, depth, motion) = gather_scene(internal);
            let depth_texels: Vec<[f32; 4]> = depth.iter().map(|&d| [d, 0.0, 0.0, 0.0]).collect();
            let (color_tex, s1) = upload_texels(device, output, &color);
            let (depth_tex, s2) = upload_texels(device, internal, &depth_texels);
            let (motion_tex, s3) = upload(device, &motion);
            let [tw, th] = tile_count([out.0, out.1]);
            let storage = TextureUsage::SAMPLED | TextureUsage::STORAGE | TextureUsage::COPY_SRC;
            let tiles = texture(device, [tw, th], storage);
            let neighbours = texture(device, [tw, th], storage);
            let target = texture(device, output, storage);
            let index = |t| device.texture_index(t).unwrap().0;
            let push = MotionBlurPush {
                color: index(color_tex),
                depth: index(depth_tex),
                motion: index(motion_tex),
                tiles: index(tiles),
                neighbours: index(neighbours),
                target: index(target),
                ..MotionBlurPush::new(&job, out, (nz(internal[0]), nz(internal[1])))
            };
            let grids = [(nz(tw), nz(th)), (nz(tw), nz(th)), out];
            for (pipeline, grid) in pipelines.in_order().into_iter().zip(grids) {
                test_gpu::run_commands(
                    device,
                    [
                        Command::SetPipeline(pipeline),
                        Command::PushConstants(push.bytes()),
                        crate::temporal::own::dispatch(grid),
                    ],
                );
            }
            let got = download_texels(device, target, output);
            let want = reconstruct(
                &GatherInputs {
                    color: &color,
                    output: [out.0, out.1],
                    depth: &depth,
                    motion: &motion,
                    depth_terms,
                },
                &terms,
            )
            .unwrap();
            let moved = want.iter().zip(&color).filter(|(w, c)| w != c).count();
            assert!(
                moved > got.len() / 2,
                "{output:?}: most pixels blur ({moved})"
            );
            let off: Vec<usize> = (0..got.len())
                .filter(|&i| (0..4).any(|c| (got[i][c] - want[i][c]).abs() > 1e-3))
                .collect();
            let first = off.first().map(|&i| (i, got[i], want[i]));
            assert!(
                off.len() * 500 <= got.len(),
                "{output:?} from {internal:?}: {} of {} pixels differ; first {first:?}",
                off.len(),
                got.len()
            );
            for t in [color_tex, depth_tex, motion_tex, tiles, neighbours, target] {
                device.destroy_texture(t);
            }
            for b in [s1, s2, s3] {
                device.destroy_buffer(b);
            }
        }
    }
}
