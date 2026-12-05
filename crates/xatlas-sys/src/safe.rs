//! The checked wrapper: validates input, serialises calls, and copies xatlas's output out.

use std::mem::MaybeUninit;
use std::sync::Mutex;

use crate::XatlasError;
use crate::ffi::{self, xatlasAtlas, xatlasChartOptions, xatlasMeshDecl, xatlasPackOptions};

/// Which compiled copy of xatlas runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// `XA_MULTITHREADED=0`.
    SingleThreaded,
    /// `XA_MULTITHREADED=1` with this many threads (2..=256; xatlas always starts a worker).
    MultiThreaded(u32),
}

/// Unwrap settings mapped onto xatlas's options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Atlas resolution in texels (xatlas `PackOptions::resolution`; `texelsPerUnit` is derived).
    pub resolution: u32,
    /// Padding between charts in texels.
    pub padding: u32,
    /// The compiled copy and thread count.
    pub variant: Variant,
    /// xatlas `bruteForce` packing (slower, tighter).
    pub brute_force: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            resolution: 1024,
            padding: 2,
            variant: Variant::SingleThreaded,
            brute_force: false,
        }
    }
}

/// xatlas's output: a re-indexed mesh whose vertices carry UVs in [0,1] (atlas `k` is offset by `k` in u).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unwrapped {
    /// Per output vertex UV, normalised by the atlas size.
    pub uvs: Vec<[f32; 2]>,
    /// Per output vertex, the source vertex it was split from.
    pub xref: Vec<u32>,
    /// Per output vertex, its chart (global over atlases).
    pub chart: Vec<u32>,
    /// Output triangles (into `uvs`/`xref`).
    pub indices: Vec<u32>,
    /// Number of charts.
    pub charts: u32,
    /// Number of atlases (more than 1 means the charts didn't fit `resolution`).
    pub atlases: u32,
    /// Atlas width and height in texels.
    pub size: [u32; 2],
    /// xatlas's own utilisation of atlas 0.
    pub utilisation: f32,
    /// Output vertices xatlas left outside any chart (`chartIndex == -1`: faces it judged invalid).
    pub unparameterised: u32,
}

/// Serialises calls: the thread count and xatlas's print hook are process-global.
static LOCK: Mutex<()> = Mutex::new(());

/// Unwraps a triangle mesh with xatlas.
pub fn unwrap(
    positions: &[[f32; 3]],
    indices: &[u32],
    options: &Options,
) -> Result<Unwrapped, XatlasError> {
    validate(positions, indices, options)?;
    let api = Api::of(options.variant);
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: plain setters; the lock keeps the value stable for the atlas's whole life.
    unsafe {
        ffi::cm_xa_set_threads(threads(options.variant));
        (api.set_print)(None, false);
    }
    let atlas = Atlas::new(api)?;
    atlas.add(positions, indices)?;
    atlas.generate(options);
    atlas.read()
}

/// Checks every input xatlas would assert on, read out of bounds or mis-size.
fn validate(positions: &[[f32; 3]], indices: &[u32], options: &Options) -> Result<(), XatlasError> {
    if indices.is_empty() || !indices.len().is_multiple_of(3) {
        return Err(XatlasError::IndexCount(indices.len()));
    }
    for len in [positions.len(), indices.len()] {
        if u32::try_from(len).is_err() {
            return Err(XatlasError::TooLarge(len));
        }
    }
    if let Some(&index) = indices.iter().find(|&&i| i as usize >= positions.len()) {
        return Err(XatlasError::IndexRange {
            index,
            vertices: positions.len(),
        });
    }
    if let Some(i) = positions
        .iter()
        .position(|p| p.iter().any(|c| !c.is_finite()))
    {
        return Err(XatlasError::NonFinitePosition(i));
    }
    if !(16..=16384).contains(&options.resolution) {
        return Err(XatlasError::Resolution(options.resolution));
    }
    if options.padding > 64 {
        return Err(XatlasError::Padding(options.padding));
    }
    if let Variant::MultiThreaded(t) = options.variant
        && !(2..=256).contains(&t)
    {
        return Err(XatlasError::Threads(t));
    }
    Ok(())
}

/// The thread count xatlas should see.
fn threads(variant: Variant) -> u32 {
    match variant {
        Variant::SingleThreaded => 1,
        Variant::MultiThreaded(t) => t,
    }
}

/// One variant's entry points.
#[derive(Clone, Copy)]
struct Api {
    create: unsafe extern "C" fn() -> *mut xatlasAtlas,
    destroy: unsafe extern "C" fn(*mut xatlasAtlas),
    add_mesh: unsafe extern "C" fn(*mut xatlasAtlas, *const xatlasMeshDecl, u32) -> i32,
    generate:
        unsafe extern "C" fn(*mut xatlasAtlas, *const xatlasChartOptions, *const xatlasPackOptions),
    chart_init: unsafe extern "C" fn(*mut xatlasChartOptions),
    pack_init: unsafe extern "C" fn(*mut xatlasPackOptions),
    decl_init: unsafe extern "C" fn(*mut xatlasMeshDecl),
    set_print: unsafe extern "C" fn(ffi::xatlasPrintFunc, bool),
}

impl Api {
    fn of(variant: Variant) -> Self {
        macro_rules! api {
            ($m:ident) => {
                Api {
                    create: ffi::$m::create,
                    destroy: ffi::$m::destroy,
                    add_mesh: ffi::$m::add_mesh,
                    generate: ffi::$m::generate,
                    chart_init: ffi::$m::chart_options_init,
                    pack_init: ffi::$m::pack_options_init,
                    decl_init: ffi::$m::mesh_decl_init,
                    set_print: ffi::$m::set_print,
                }
            };
        }
        match variant {
            Variant::SingleThreaded => api!(st),
            Variant::MultiThreaded(_) => api!(mt),
        }
    }
}

/// An owned `xatlasAtlas`, destroyed on drop.
struct Atlas {
    api: Api,
    ptr: *mut xatlasAtlas,
}

impl Atlas {
    fn new(api: Api) -> Result<Self, XatlasError> {
        // SAFETY: no preconditions.
        let ptr = unsafe { (api.create)() };
        if ptr.is_null() {
            return Err(XatlasError::Empty);
        }
        Ok(Self { api, ptr })
    }

    fn add(&self, positions: &[[f32; 3]], indices: &[u32]) -> Result<(), XatlasError> {
        let mut decl = MaybeUninit::<xatlasMeshDecl>::zeroed();
        // SAFETY: init writes every field.
        let mut decl = unsafe {
            (self.api.decl_init)(decl.as_mut_ptr());
            decl.assume_init()
        };
        decl.vertexPositionData = positions.as_ptr().cast();
        decl.vertexCount = positions.len() as u32;
        decl.vertexPositionStride = size_of::<[f32; 3]>() as u32;
        decl.indexData = indices.as_ptr().cast();
        decl.indexCount = indices.len() as u32;
        decl.indexFormat = ffi::XATLAS_INDEX_FORMAT_UINT32;
        // SAFETY: validated lengths, ranges and finiteness; xatlas copies the data.
        let code = unsafe { (self.api.add_mesh)(self.ptr, &decl, 1) };
        if code != ffi::XATLAS_ADD_MESH_ERROR_SUCCESS {
            return Err(XatlasError::AddMesh(code));
        }
        Ok(())
    }

    fn generate(&self, options: &Options) {
        let mut chart = MaybeUninit::<xatlasChartOptions>::zeroed();
        let mut pack = MaybeUninit::<xatlasPackOptions>::zeroed();
        // SAFETY: init writes every field.
        let (chart, mut pack) = unsafe {
            (self.api.chart_init)(chart.as_mut_ptr());
            (self.api.pack_init)(pack.as_mut_ptr());
            (chart.assume_init(), pack.assume_init())
        };
        pack.resolution = options.resolution;
        pack.padding = options.padding;
        pack.texelsPerUnit = 0.0;
        pack.bruteForce = options.brute_force;
        // SAFETY: the atlas has one mesh; the options are initialised.
        unsafe { (self.api.generate)(self.ptr, &chart, &pack) };
    }

    fn read(&self) -> Result<Unwrapped, XatlasError> {
        // SAFETY: the atlas is live; xatlas fills meshes after generate.
        let a = unsafe { *self.ptr };
        if a.meshCount != 1 || a.meshes.is_null() || a.width == 0 || a.height == 0 {
            return Err(XatlasError::Empty);
        }
        // SAFETY: meshCount is 1.
        let m = unsafe { *a.meshes };
        // SAFETY: xatlas owns these arrays with the stated counts until destroy.
        let (vertices, indices) = unsafe {
            (
                std::slice::from_raw_parts(m.vertexArray, m.vertexCount as usize),
                std::slice::from_raw_parts(m.indexArray, m.indexCount as usize),
            )
        };
        let (w, h) = (a.width as f32, a.height as f32);
        let utilisation = if a.utilization.is_null() || a.atlasCount == 0 {
            0.0
        } else {
            // SAFETY: one entry per atlas.
            unsafe { *a.utilization }
        };
        Ok(Unwrapped {
            uvs: vertices
                .iter()
                .map(|v| [v.uv[0] / w + v.atlasIndex.max(0) as f32, v.uv[1] / h])
                .collect(),
            xref: vertices.iter().map(|v| v.xref).collect(),
            chart: vertices
                .iter()
                .map(|v| v.chartIndex.max(0) as u32)
                .collect(),
            indices: indices.to_vec(),
            charts: m.chartCount,
            atlases: a.atlasCount,
            size: [a.width, a.height],
            utilisation,
            unparameterised: vertices.iter().filter(|v| v.chartIndex < 0).count() as u32,
        })
    }
}

impl Drop for Atlas {
    fn drop(&mut self) {
        // SAFETY: created by this variant's create and destroyed once.
        unsafe { (self.api.destroy)(self.ptr) };
    }
}
