//! The M11 Sparx sample (`examples/m11-sparx`, phases 11.0 and 11.13) for its builder and the M11
//! gate: the scenes and their effects, the procedural flame flipbook, restoring generated files,
//! and a small GPU rig running gate effects through `concordia_render::sparx::SparxSim`.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_core::math::Mat4;
use concordia_gen::ProviderRegistry;
use concordia_render::sparx::pool::counter;
use concordia_render::sparx::{
    DefinitionId, FrameInput, SimInstance, SparxKernelCompiler, SparxSim,
};
use concordia_rhi::{
    Buffer, BufferDesc, BufferUsage, Command, CommandList, Device, MemoryLocation, QueueKind,
    Submit,
};
use concordia_sparx::Effect;
use concordia_sparx::codegen::{KernelInputs, KernelStore};
use concordia_sparx::engine::{EffectCull, ParticleStep, fixed_seed};
use concordia_sparx::format::{AttrType, Value};

/// The sample's effects (`vfx/<name>.vfx.ron`).
pub const EFFECTS: [&str; 7] = [
    "campfire",
    "comet_trail",
    "million_motes",
    "shard_burst",
    "smoke_column",
    "sparks_depth",
    "sparks_sdf",
];

/// One gate scene: its file stem and the effects its entities play.
#[derive(Debug, Clone, Copy)]
pub struct GateScene {
    /// `scenes/<name>.scene.ron`.
    pub name: &'static str,
    /// Effects played in it (by [`EFFECTS`] name).
    pub effects: &'static [&'static str],
    /// How many `VfxEffect` entities it holds.
    pub instances: usize,
}

/// The seven gate scenes (the outline's six and the refinement's glass and fog).
pub const SCENES: [GateScene; 7] = [
    GateScene {
        name: "campfire",
        effects: &["campfire"],
        instances: 1,
    },
    GateScene {
        name: "spark_fountain",
        effects: &["sparks_depth", "sparks_sdf"],
        instances: 2,
    },
    GateScene {
        name: "comet_trail",
        effects: &["comet_trail"],
        instances: 1,
    },
    GateScene {
        name: "shard_burst",
        effects: &["shard_burst"],
        instances: 1,
    },
    GateScene {
        name: "million_motes",
        effects: &["million_motes"],
        instances: 1,
    },
    GateScene {
        name: "brazier_hall",
        effects: &["campfire"],
        instances: BRAZIERS,
    },
    GateScene {
        name: "glass_and_fog",
        effects: &["smoke_column"],
        instances: 1,
    },
];

/// Campfires in the brazier hall.
pub const BRAZIERS: usize = 128;

/// The flame flipbook: `FLIPBOOK_CELLS`² frames of `FLIPBOOK_CELL` pixels.
pub const FLIPBOOK_CELLS: u32 = 4;
/// Pixels per flipbook frame (square).
pub const FLIPBOOK_CELL: u32 = 64;
/// The flipbook's path in the sample.
pub const FLIPBOOK: &str = "textures/flame_flipbook.png";

/// Threads a restore uses.
const RESTORE_THREADS: NonZeroUsize = NonZeroUsize::new(2).unwrap();

/// The sample's folder.
pub fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/m11-sparx")
}

/// `vfx/<name>.vfx.ron`, project-relative.
pub fn effect_path(name: &str) -> String {
    format!("vfx/{name}.vfx.ron")
}

/// The text of effect `name`.
pub fn effect_text(name: &str) -> String {
    let file = project().join(effect_path(name));
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// Effect `name`, structurally valid.
pub fn effect(name: &str) -> Effect {
    concordia_sparx::read_effect(&effect_text(name)).unwrap_or_else(|d| panic!("{name}: {d:#?}"))
}

/// A 32-bit hash of a lattice point and a salt (deterministic integer arithmetic).
fn hash(x: i32, y: i32, salt: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ salt.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// Smooth value noise in [0, 1] at (x, y) (lattice spacing 1).
fn value_noise(x: f32, y: f32, salt: u32) -> f32 {
    let (xf, yf) = (x.floor(), y.floor());
    let (xi, yi) = (xf as i32, yf as i32);
    let (tx, ty) = (x - xf, y - yf);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let v = |dx: i32, dy: i32| (hash(xi + dx, yi + dy, salt) >> 8) as f32 / 16_777_216.0;
    let top = v(0, 0) + (v(1, 0) - v(0, 0)) * sx;
    let bottom = v(0, 1) + (v(1, 1) - v(0, 1)) * sx;
    top + (bottom - top) * sy
}

/// One flame frame's coverage at (u, v): u across in [-1, 1], v up in [0, 1].
fn flame(u: f32, v: f32, frame: u32) -> f32 {
    let phase = frame as f32 * 0.37;
    let wobble = (value_noise(v * 3.0 + phase, 1.5, 7) - 0.5) * 0.35 * v;
    let lick = value_noise(u * 2.5 + 4.0, v * 4.0 - phase * 2.0, 11);
    let width = 0.62 * (1.0 - v) * (0.55 + 0.45 * (1.0 - v)) + 0.02;
    let d = ((u - wobble) / width).abs();
    let body = (1.0 - d).clamp(0.0, 1.0);
    let tip = (1.0 - v).clamp(0.0, 1.0);
    // Faded in over the bottom fifth and out over the top tenth: the cell's edges are clear.
    let ends = smooth(v / 0.2) * smooth((1.0 - v) / 0.1);
    (body * (0.55 + 0.45 * lick) * (0.4 + 0.6 * tip) * 1.6 * ends).clamp(0.0, 1.0)
}

/// Smoothstep of `t` clamped to [0, 1].
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The flame flipbook's RGBA8 pixels (square, `FLIPBOOK_CELLS × FLIPBOOK_CELL` a side): frames in
/// rows from the top left, coverage in alpha, a deep red to pale yellow ramp in colour.
pub fn flame_flipbook() -> (u32, Vec<u8>) {
    let size = FLIPBOOK_CELLS * FLIPBOOK_CELL;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let frame = (y / FLIPBOOK_CELL) * FLIPBOOK_CELLS + x / FLIPBOOK_CELL;
            let u = ((x % FLIPBOOK_CELL) as f32 + 0.5) / FLIPBOOK_CELL as f32 * 2.0 - 1.0;
            let v = 1.0 - ((y % FLIPBOOK_CELL) as f32 + 0.5) / FLIPBOOK_CELL as f32;
            let c = flame(u, v, frame);
            let byte = |f: f32| (f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            rgba.extend([
                byte(0.55 + 0.45 * c),
                byte(0.12 + 0.8 * c * c),
                byte(0.02 + 0.55 * c * c * c),
                byte(c),
            ]);
        }
    }
    (size, rgba)
}

/// The flipbook as PNG bytes.
pub fn flame_flipbook_png() -> Vec<u8> {
    let (size, rgba) = flame_flipbook();
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("a PNG header");
        writer.write_image_data(&rgba).expect("PNG data");
    }
    out
}

/// Writes the flipbook into `project` unless an identical one is there.
pub fn write_flipbook(project: &Path) -> std::io::Result<()> {
    let file = project.join(FLIPBOOK);
    let png = flame_flipbook_png();
    if std::fs::read(&file).is_ok_and(|old| old == png) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().expect("a folder"))?;
    std::fs::write(file, png)
}

/// Remakes the sample's generated files: the flipbook, then every file with a recipe
/// (`gen.restore`: the shard mesh, the smoke texture).
pub fn restore(project: &Path) -> Result<(), String> {
    write_flipbook(project).map_err(|e| format!("{FLIPBOOK}: {e}"))?;
    let mut sources = Vec::new();
    for dir in ["textures", "meshes"] {
        let Ok(entries) = std::fs::read_dir(project.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(source) = name.strip_suffix(".import.ron") {
                sources.push(format!("{dir}/{source}"));
            }
        }
    }
    sources.sort();
    concordia_gen::restore::restore(
        project,
        &ProviderRegistry::procedural(),
        &sources,
        RESTORE_THREADS,
    )
    .map(|_| ())
    .map_err(|e| format!("gen.restore: {e}"))
}

/// The tests' GPU: a device and Sparx's simulation on it, or `None` where none opens and none is
/// required.
pub struct SparxRig {
    /// The device.
    pub device: Arc<dyn Device>,
    /// The simulation.
    pub sim: SparxSim,
    store: KernelStore,
    _dir: tempfile::TempDir,
}

/// One slice read back: counters and live particles (slot, attributes) in alive-list order.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceState {
    /// `alive`, `dead`, `spawned`, `killed`, `dropped` and the per-step scratch words.
    pub counters: [u32; 8],
    /// The dead stack.
    pub dead: Vec<u32>,
    /// Live particles in list order.
    pub particles: Vec<(u32, BTreeMap<String, Value>)>,
}

/// The test device on `device`'s backend, or `None` (asserting none is required).
pub fn test_device() -> Option<Arc<dyn Device>> {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).ok()?;
    match concordia_rhi_select::new_headless(backend) {
        Ok(d) => Some(d.into()),
        Err(e) => {
            assert!(!concordia_testkit::device_required(backend), "{e}");
            None
        }
    }
}

impl SparxRig {
    /// The simulation on the test device (`None` without one).
    pub fn new() -> Option<Self> {
        Self::on(test_device()?)
    }

    /// The simulation on `device`.
    pub fn on(device: Arc<dyn Device>) -> Option<Self> {
        let compiler = concordia_testkit::shaders::shader_compiler();
        let sim = SparxSim::new(device.clone(), &compiler).expect("Sparx's passes");
        let dir = tempfile::tempdir().expect("a temp dir");
        Some(Self {
            device,
            sim,
            store: KernelStore::new(dir.path().to_path_buf()),
            _dir: dir,
        })
    }

    /// Defines emitter `emitter` of gate effect `name`.
    pub fn define(&mut self, name: &str, effect: &Effect, emitter: &str) -> DefinitionId {
        let compiler = SparxKernelCompiler::new(concordia_testkit::shaders::shader_compiler());
        self.sim
            .define(
                &effect_path(name),
                effect,
                emitter,
                &KernelInputs::builtins(),
                &self.store,
                &compiler,
            )
            .unwrap_or_else(|e| panic!("{name}#{emitter}: {e}"))
    }

    /// Records, runs and waits for one frame; returns its commands' count.
    pub fn run(&mut self, input: &FrameInput) -> usize {
        let frame = self.sim.frame(input).expect("a Sparx frame");
        submit(self.device.as_ref(), &frame.commands);
        for b in frame.keep {
            self.device.destroy_buffer(b);
        }
        frame.commands.commands.len()
    }

    /// Slice 0 of `def`, read back (`None` before it has a pool).
    pub fn read(&self, def: DefinitionId) -> Option<SliceState> {
        let d = self.sim.definition(def)?;
        let pool = d.pool()?;
        let dev = self.device.as_ref();
        let items = u64::from(pool.capacity) * 4;
        let counters = download(dev, pool.counters, 32);
        let alive = download(dev, d.alive_list()?, items);
        let dead = download(dev, pool.dead, items);
        let attributes = download(dev, pool.attributes, pool.pool_bytes);
        let c: [u32; 8] = counters[..8].try_into().expect("8 counters");
        let layout = d.layout();
        let particles = alive[..c[counter::ALIVE] as usize]
            .iter()
            .map(|&slot| {
                let attrs = layout
                    .regions()
                    .iter()
                    .map(|r| {
                        let at = (r.offset + u64::from(slot) * u64::from(r.stride)) / 4;
                        (r.name.clone(), decode(r.ty, &attributes[at as usize..]))
                    })
                    .collect();
                (slot, attrs)
            })
            .collect();
        Some(SliceState {
            counters: c,
            dead: dead[..c[counter::DEAD] as usize].to_vec(),
            particles,
        })
    }
}

/// One instance of `def` at the origin with `params`, seeded from `seed` for `emitter`.
pub fn instance<'a>(
    key: u64,
    def: DefinitionId,
    emitter: &str,
    seed: u64,
    params: &'a BTreeMap<String, Value>,
) -> SimInstance<'a> {
    SimInstance {
        key,
        definition: def,
        world: Mat4::IDENTITY,
        params,
        seed: fixed_seed(seed, emitter),
        playing: true,
        prewarm: false,
        cull: EffectCull::Simulate,
        bursts: &[],
        first_id: 0,
        inputs: None,
        source: None,
    }
}

/// Particle steps `first..first + n` of `dt`, numbered as ticks.
pub fn steps(first: u64, n: u64, dt: f32) -> Vec<ParticleStep> {
    (first..first + n)
        .map(|k| ParticleStep {
            step: k,
            tick: k,
            dt,
        })
        .collect()
}

/// An attribute's value from its words.
pub fn decode(ty: AttrType, w: &[u32]) -> Value {
    let f = |i: usize| f32::from_bits(w[i]);
    match ty {
        AttrType::F32 => Value::F32(f(0)),
        AttrType::Float2 => Value::Float2([f(0), f(1)]),
        AttrType::Float3 => Value::Float3([f(0), f(1), f(2)]),
        AttrType::Float4 => Value::Float4([f(0), f(1), f(2), f(3)]),
        AttrType::U32 => Value::U32(w[0]),
        AttrType::I32 => Value::I32(w[0] as i32),
    }
}

/// A value's components as `f64`.
pub fn components(v: &Value) -> Vec<f64> {
    match v {
        Value::F32(x) => vec![f64::from(*x)],
        Value::Float2(x) => x.iter().map(|c| f64::from(*c)).collect(),
        Value::Float3(x) => x.iter().map(|c| f64::from(*c)).collect(),
        Value::Float4(x) => x.iter().map(|c| f64::from(*c)).collect(),
        Value::U32(x) => vec![f64::from(*x)],
        Value::I32(x) => vec![f64::from(*x)],
    }
}

/// Submits `list` on the graphics queue and waits for the device.
pub fn submit(device: &dyn Device, list: &CommandList) {
    device
        .submit(Submit {
            queue: QueueKind::Graphics,
            commands: list,
            wait: &[],
            signal: &[],
        })
        .expect("a submit");
    device.wait_idle().expect("the device idles");
}

/// The first `bytes` of `buffer`, as words.
pub fn download(device: &dyn Device, buffer: Buffer, bytes: u64) -> Vec<u32> {
    let size = std::num::NonZeroU64::new(bytes.max(4)).expect("non-zero");
    let readback = device
        .create_buffer(&BufferDesc {
            size,
            usage: BufferUsage::COPY_DST,
            memory: MemoryLocation::Readback,
            label: "m11 gate readback".into(),
        })
        .expect("a readback buffer");
    let mut list = CommandList::new("m11 gate readback");
    list.push(Command::CopyBuffer {
        src: buffer,
        src_offset: 0,
        dst: readback,
        dst_offset: 0,
        size: size.get(),
    });
    submit(device, &list);
    let bytes = device.read_buffer(readback, 0, size.get()).expect("a read");
    device.destroy_buffer(readback);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flipbook is the same bytes every time, and holds a flame in every frame.
    #[test]
    fn flame_flipbook_is_deterministic_and_covers_every_frame() {
        assert_eq!(flame_flipbook_png(), flame_flipbook_png());
        let (size, rgba) = flame_flipbook();
        assert_eq!(size, FLIPBOOK_CELLS * FLIPBOOK_CELL);
        for frame in 0..FLIPBOOK_CELLS * FLIPBOOK_CELLS {
            let (cx, cy) = (frame % FLIPBOOK_CELLS, frame / FLIPBOOK_CELLS);
            let covered = (0..FLIPBOOK_CELL)
                .flat_map(|y| (0..FLIPBOOK_CELL).map(move |x| (x, y)))
                .filter(|(x, y)| {
                    let px = (cy * FLIPBOOK_CELL + y) * size + cx * FLIPBOOK_CELL + x;
                    rgba[px as usize * 4 + 3] > 128
                })
                .count();
            assert!(covered > 200, "frame {frame}: {covered} covered pixels");
        }
    }

    /// Every frame fades to clear at its cell's border, so a flame sprite shows no hard edge
    /// (M11 post-close fix): no pixel of a cell's outermost ring is more than 2 % covered.
    #[test]
    fn flame_flipbook_frames_are_clear_at_their_borders() {
        let (size, rgba) = flame_flipbook();
        let last = FLIPBOOK_CELL - 1;
        for frame in 0..FLIPBOOK_CELLS * FLIPBOOK_CELLS {
            let (cx, cy) = (frame % FLIPBOOK_CELLS, frame / FLIPBOOK_CELLS);
            let ring = (0..FLIPBOOK_CELL)
                .flat_map(|i| [(i, 0), (i, last), (0, i), (last, i)])
                .map(|(x, y)| {
                    let px = (cy * FLIPBOOK_CELL + y) * size + cx * FLIPBOOK_CELL + x;
                    rgba[px as usize * 4 + 3]
                })
                .max()
                .unwrap();
            assert!(ring <= 5, "frame {frame}: alpha {ring} on the border");
        }
    }
}
