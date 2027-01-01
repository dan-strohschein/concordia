//! Helpers the Sparx Slang and GPU tests share: the kernel compiler over `concordia-shaders`,
//! the shared shader cache, the test device and buffers.
#![allow(dead_code)]

use std::path::PathBuf;

use concordia_shaders::{CompileRequest, ShaderCompiler, ShaderError, ShaderModule, Target};
use concordia_sparx::codegen::{
    KernelCompiler, KernelError, KernelRequest, KernelStore, KernelTarget,
};

/// The engine's built-in shaders, `concordia-bvh`'s and `concordia-render`'s (where
/// `clipmap.slang`, which the `scene_sdf` API imports, lives; it walks the former's trees), as `concordia-render::sparx`'s compiler adapter passes them.
pub fn shader_dirs() -> Vec<PathBuf> {
    vec![
        concordia_shaders::builtin_dir(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../concordia-bvh/shaders"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../concordia-render/shaders"),
    ]
}

/// A [`KernelCompiler`] over a `concordia-shaders` compiler, as `concordia-render::sparx`'s
/// adapter is in the engine (this crate can't depend on the shader toolchain).
#[derive(Debug)]
pub struct Slang<C>(pub C);

impl<C: ShaderCompiler> KernelCompiler for Slang<C> {
    type Module = ShaderModule;

    fn compile_kernel(&self, kernel: &KernelRequest) -> Result<ShaderModule, Vec<KernelError>> {
        let request = CompileRequest {
            path: kernel.path.clone(),
            entry: kernel.entry.clone(),
            stage: concordia_shaders::Stage::Compute,
            target: match kernel.target {
                KernelTarget::Msl => Target::Msl,
                KernelTarget::SpirV => Target::SpirV,
            },
            defines: kernel.defines.clone(),
            include_dirs: shader_dirs(),
        };
        self.0.compile(&request).map_err(|e| match e {
            ShaderError::Compile { diagnostics, .. } => diagnostics
                .into_iter()
                .map(|d| KernelError {
                    file: d.file.display().to_string(),
                    line: d.line,
                    col: d.col,
                    message: d.message,
                })
                .collect(),
            other => vec![KernelError {
                file: String::new(),
                line: 0,
                col: 0,
                message: other.to_string(),
            }],
        })
    }
}

/// The tests' shared shader cache (as the other Slang tests use) and a store beside it.
pub fn shared() -> (
    Slang<concordia_testkit::shaders::TestShaderCompiler>,
    KernelStore,
) {
    let store =
        KernelStore::new(concordia_testkit::shaders::shader_ddc_dir().join("sparx-kernels"));
    (Slang(concordia_testkit::shaders::shader_compiler()), store)
}

/// The test device, or `None` (skipping) where none is required and none opens.
pub fn test_device() -> Option<Box<dyn concordia_rhi::Device>> {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).ok()?;
    match concordia_rhi_select::new_headless(backend) {
        Ok(d) => Some(d),
        Err(e) => {
            assert!(!concordia_testkit::device_required(backend), "{e}");
            eprintln!("no {backend:?} device ({e}); the GPU part is skipped");
            None
        }
    }
}

/// A bindless storage buffer holding `bytes`.
pub fn storage(device: &dyn concordia_rhi::Device, bytes: &[u8]) -> concordia_rhi::Buffer {
    use concordia_rhi::{BufferDesc, BufferUsage, MemoryLocation};
    let size = std::num::NonZeroU64::new(bytes.len().max(16) as u64).unwrap();
    let mut data = bytes.to_vec();
    data.resize(size.get() as usize, 0);
    let buffer = device
        .create_buffer(&BufferDesc {
            size,
            usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
            memory: MemoryLocation::Upload,
            label: "sparx codegen test".into(),
        })
        .unwrap();
    device.write_buffer(buffer, 0, &data).unwrap();
    buffer
}

/// Runs `list` with a copy of `buffer`'s first `size` bytes appended, and returns those bytes.
pub fn run_and_read(
    device: &dyn concordia_rhi::Device,
    mut list: concordia_rhi::CommandList,
    buffer: concordia_rhi::Buffer,
    size: u64,
) -> Vec<u8> {
    use concordia_rhi::{BufferDesc, BufferUsage, Command, MemoryLocation, QueueKind, Submit};
    let readback = device
        .create_buffer(&BufferDesc {
            size: std::num::NonZeroU64::new(size).unwrap(),
            usage: BufferUsage::COPY_DST,
            memory: MemoryLocation::Readback,
            label: "sparx codegen readback".into(),
        })
        .unwrap();
    list.push(Command::CopyBuffer {
        src: buffer,
        src_offset: 0,
        dst: readback,
        dst_offset: 0,
        size,
    });
    device
        .submit(Submit {
            queue: QueueKind::Graphics,
            commands: &list,
            wait: &[],
            signal: &[],
        })
        .unwrap();
    device.wait_idle().unwrap();
    let bytes = device.read_buffer(readback, 0, size).unwrap();
    device.destroy_buffer(readback);
    bytes
}

/// The kernel target of `device`'s backend.
pub fn kernel_target(device: &dyn concordia_rhi::Device) -> KernelTarget {
    match device.caps().backend {
        concordia_rhi::Backend::Metal => KernelTarget::Msl,
        concordia_rhi::Backend::Vulkan => KernelTarget::SpirV,
    }
}

/// A bindless sampled texture (2D, or 3D with `depth` > 1) of `format` holding `bytes`.
pub fn texture(
    device: &dyn concordia_rhi::Device,
    size: [u32; 3],
    format: concordia_rhi::Format,
    bytes: &[u8],
) -> concordia_rhi::Texture {
    use concordia_rhi::{
        BufferDesc, BufferUsage, Command, CommandList, MemoryLocation, TextureDesc,
        TextureDimension, TextureUsage, transfer,
    };
    use std::num::{NonZeroU32, NonZeroU64};
    let texture = device
        .create_texture(&TextureDesc {
            width: NonZeroU32::new(size[0]).unwrap(),
            height: NonZeroU32::new(size[1]).unwrap(),
            depth: NonZeroU32::new(size[2]).unwrap(),
            dimension: match size[2] {
                1 => TextureDimension::D2,
                _ => TextureDimension::D3,
            },
            format,
            usage: TextureUsage::SAMPLED | TextureUsage::BINDLESS | TextureUsage::COPY_DST,
            label: "sparx test texture".into(),
            ..TextureDesc::default()
        })
        .unwrap();
    let staging = device
        .create_buffer(&BufferDesc {
            size: NonZeroU64::new(bytes.len() as u64).unwrap(),
            usage: BufferUsage::COPY_SRC,
            memory: MemoryLocation::Upload,
            label: "sparx test texture staging".into(),
        })
        .unwrap();
    device.write_buffer(staging, 0, bytes).unwrap();
    let mut list = CommandList::new("sparx test texture");
    list.push(Command::CopyBufferToTexture {
        src: staging,
        offset: 0,
        bytes_per_row: size[0] * format.bytes_per_pixel(),
        dst: texture,
        mip: 0,
        region: None,
    });
    transfer::submit_and_wait(device, &list).unwrap();
    device.destroy_buffer(staging);
    texture
}

/// One clipmap level over [-2, 2]³ (voxel 0.25 m, 16³) holding the plane y = 0's distance.
pub fn floor_clipmap() -> concordia_sparx::interface::SdfClipmapInputs {
    let (voxel, res) = (0.25f32, 16u32);
    let mut values = vec![0.0; (res * res * res) as usize];
    for w in -8i32..8 {
        let i = w.rem_euclid(res as i32) as u32;
        let y = (w as f32 + 0.5) * voxel;
        for z in 0..res {
            for x in 0..res {
                values[((z * res + i) * res + x) as usize] = y;
            }
        }
    }
    concordia_sparx::interface::SdfClipmapInputs {
        levels: vec![concordia_sparx::interface::SdfClipLevel {
            voxel,
            res,
            trunc: 1.0,
            lo: [-2.0; 3],
            hi: [2.0; 3],
            cpu: Some(values),
        }],
    }
}

/// One direct dispatch of a generated kernel over one instance (slice 0), through
/// `sparx_sim.slang`'s ABI, without the simulation's other passes.
pub struct KernelRun<'a> {
    /// The stage (`Spawn` pops slots `count − 1 − j`; `Update` runs slots in order).
    pub stage: concordia_sparx::module::Stage,
    /// The compiled kernel.
    pub shader: &'a concordia_shaders::ShaderModule,
    /// The pool's bytes before the dispatch.
    pub pool: &'a [u8],
    /// The effect (for its parameter block).
    pub effect: &'a concordia_sparx::format::Effect,
    /// Particles to run (at most the capacity).
    pub count: u32,
    /// The record's tick, seed and step.
    pub tick: u32,
    /// The instance seed.
    pub seed: u64,
    /// The step in seconds.
    pub dt: f32,
    /// The bindless index of the interface buffer (0: none).
    pub interfaces: u32,
}

impl KernelRun<'_> {
    /// Runs it and returns the pool's bytes.
    pub fn run(&self, device: &dyn concordia_rhi::Device) -> Vec<u8> {
        use concordia_rhi::{Command, CommandList, ComputePipelineDesc};
        use concordia_sparx::module::Stage;
        let words = |w: &[u32]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let n = self.count;
        let pipeline = device
            .create_compute_pipeline(&ComputePipelineDesc {
                shader: self.shader.source(),
                threads_per_group: [64, 1, 1],
                label: "sparx test kernel".into(),
            })
            .unwrap();
        let params = concordia_sparx::codegen::param_words(self.effect, &Default::default());
        let record = [
            1,
            0,
            self.tick,
            self.seed as u32,
            (self.seed >> 32) as u32,
            self.dt.to_bits(),
            0.0f32.to_bits(),
            1.0f32.to_bits(),
        ];
        let mut counters = [0u32; 8];
        counters[1] = n;
        let buffers = [
            storage(device, self.pool),
            storage(device, &words(&params)),
            storage(device, &words(&record)),
            storage(device, &words(&counters)),
            storage(device, &words(&(0..n).collect::<Vec<_>>())),
            storage(device, &words(&(0..n).collect::<Vec<_>>())),
            storage(device, &vec![0; n as usize * 4]),
            storage(device, &words(&[0, n])),
        ];
        let [pool, params, records, counters, dead, alive, flags, prefix] = buffers;
        let i = |b| device.buffer_index(b).unwrap().0;
        let (spawn_prefix, work_prefix) = match self.stage {
            Stage::Spawn => (i(prefix), i(flags)),
            Stage::Update => (i(flags), i(prefix)),
        };
        let push = words(&[
            i(pool),
            i(params),
            i(records),
            i(counters),
            i(dead),
            i(alive),
            i(flags),
            i(flags),
            i(flags),
            i(flags),
            spawn_prefix,
            i(flags),
            work_prefix,
            i(flags),
            i(flags),
            self.interfaces,
            1,
            n,
            0,
            concordia_sparx::codegen::param_stride(self.effect),
        ]);
        let mut list = CommandList::new("sparx test kernel");
        list.push(Command::SetPipeline(pipeline))
            .push(Command::PushConstants(push))
            .push(Command::Dispatch {
                groups: [n.div_ceil(64), 1, 1],
            });
        let out = run_and_read(device, list, pool, self.pool.len() as u64);
        for b in buffers {
            device.destroy_buffer(b);
        }
        out
    }
}
