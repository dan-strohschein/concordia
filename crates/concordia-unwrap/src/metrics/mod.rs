//! UV quality metrics: stretch (Sander et al. 2001), flips, overlaps, charts, utilisation, seams.

/// The stretch reported for a triangle with zero UV area and non-zero 3D area.
pub const STRETCH_CAP: f64 = 1.0e6;

/// A triangle mesh with one UV per vertex, borrowed for measuring.
#[derive(Debug, Clone, Copy)]
pub struct UvMesh<'a> {
    /// Vertex positions in 3D.
    pub positions: &'a [[f32; 3]],
    /// Triangle list indices into `positions` and `uvs`.
    pub indices: &'a [u32],
    /// One UV per vertex.
    pub uvs: &'a [[f32; 2]],
}

/// Settings for [`measure`]: the texture resolution and padding utilisation is judged at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetricSettings {
    /// Texture resolution in texels per side.
    pub resolution: u32,
    /// Padding around each chart, in texels.
    pub padding_texels: u32,
}

impl Default for MetricSettings {
    fn default() -> Self {
        Self {
            resolution: 1024,
            padding_texels: 2,
        }
    }
}

/// Quality measurements of one UV layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvMetrics {
    /// Area-weighted L2 stretch; 1.0 is ideal.
    pub l2_stretch: f64,
    /// Worst-triangle stretch (largest singular value); 1.0 is ideal.
    pub linf_stretch: f64,
    /// Triangles flipped against their chart's majority orientation, or degenerate in UV.
    pub flips: u32,
    /// Pairs of triangles whose UV interiors intersect.
    pub overlaps: u32,
    /// Connected UV charts.
    pub charts: u32,
    /// Fraction of the unit square covered by charts, dilated by the padding.
    pub utilisation: f64,
    /// Total 3D length of UV-discontinuous edges.
    pub seam_length: f64,
    /// Seam length divided by the square root of the total 3D area.
    pub seam_length_normalised: f64,
    /// Triangles with any UV outside [0, 1]².
    pub out_of_unit_square: u32,
}

/// Why [`measure`] refused its input.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MetricsError {
    /// `indices` is empty.
    #[error("indices: no triangles")]
    NoTriangles,
    /// `indices.len()` is not a multiple of three.
    #[error("indices: length {0} is not a multiple of 3")]
    IndicesNotTriangles(usize),
    /// An index is out of range.
    #[error("indices[{at}]: {index} is out of range for {vertices} vertices")]
    IndexOutOfRange {
        /// Position in `indices`.
        at: usize,
        /// The bad index.
        index: u32,
        /// Vertex count.
        vertices: usize,
    },
    /// `uvs` and `positions` differ in length.
    #[error("uvs: length {uvs} differs from positions length {positions}")]
    LengthMismatch {
        /// `positions.len()`.
        positions: usize,
        /// `uvs.len()`.
        uvs: usize,
    },
    /// A position is not finite.
    #[error("positions[{0}]: not finite")]
    NonFinitePosition(usize),
    /// A UV is not finite.
    #[error("uvs[{0}]: not finite")]
    NonFiniteUv(usize),
    /// The settings are invalid.
    #[error("settings.{field}: {reason}")]
    BadSettings {
        /// The settings field.
        field: &'static str,
        /// What is wrong with it.
        reason: &'static str,
    },
}

/// Measures a UV layout's quality.
pub fn measure(mesh: &UvMesh<'_>, settings: &MetricSettings) -> Result<UvMetrics, MetricsError> {
    let _ = (mesh, settings);
    todo!("15.0a")
}

/// BLAKE3 of the UVs' and indices' little-endian bytes, for determinism checks.
pub fn uv_hash(uvs: &[[f32; 2]], indices: &[u32]) -> [u8; 32] {
    let _ = (uvs, indices);
    todo!("15.0a")
}
