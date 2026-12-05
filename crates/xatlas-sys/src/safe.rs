//! The checked wrapper: validates input, serialises calls, and copies xatlas's output out.


use crate::XatlasError;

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
        Self { resolution: 1024, padding: 2, variant: Variant::SingleThreaded, brute_force: false }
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
}

/// Unwraps a triangle mesh with xatlas.
pub fn unwrap(positions: &[[f32; 3]], indices: &[u32], options: &Options) -> Result<Unwrapped, XatlasError> {
    let _ = (positions, indices, options);
    todo!()
}
