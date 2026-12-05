//! UV quality metrics: stretch (Sander et al. 2001), flips, overlaps, charts, utilisation, seams.

mod coverage;
mod layout;
mod overlap;
mod predicates;
mod stretch;
mod topology;

pub use layout::{ChartInfo, ChartLayout, chart_layout};
use predicates::{Orientation, orient};

/// The largest [`MetricSettings::resolution`] accepted.
pub const MAX_RESOLUTION: u32 = 8192;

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
    validate(mesh, settings)?;
    let tris = triangles(mesh);
    let topo = topology::Topology::build(mesh);
    let stretch = stretch::stretch(mesh, &tris);
    let total_area: f64 = tris.iter().map(|t| t.area3d).sum();
    let seam_length_normalised = if total_area > 0.0 {
        topo.seam_length / total_area.sqrt()
    } else {
        0.0
    };
    Ok(UvMetrics {
        l2_stretch: stretch.l2,
        linf_stretch: stretch.linf,
        flips: flips(&tris, &topo),
        overlaps: overlap::count(&tris),
        charts: topo.charts,
        utilisation: coverage::utilisation(&tris, settings),
        seam_length: topo.seam_length,
        seam_length_normalised,
        out_of_unit_square: out_of_unit_square(&tris),
    })
}

/// Utilisation alone, as [`measure`] reports it, after the same validation (cheaper: no stretch, overlaps or topology).
pub fn utilisation_of(mesh: &UvMesh<'_>, settings: &MetricSettings) -> Result<f64, MetricsError> {
    validate(mesh, settings)?;
    Ok(coverage::utilisation(&triangles(mesh), settings))
}

/// The texels of a `resolution²` grid over [0,1]² that UV triangles touch (utilisation's rule: the texel's closed
/// square meets the triangle's interior), row-major; refuses a resolution outside `1..=MAX_RESOLUTION` and non-finite
/// UVs (`NonFiniteUv` counts corners, three per triangle).
pub fn touched_texels(
    triangles: &[[[f32; 2]; 3]],
    resolution: u32,
) -> Result<Vec<bool>, MetricsError> {
    if !(1..=MAX_RESOLUTION).contains(&resolution) {
        return Err(MetricsError::BadSettings {
            field: "resolution",
            reason: "must be 1..=8192 texels",
        });
    }
    if let Some(at) = triangles
        .as_flattened()
        .iter()
        .position(|uv| !uv.iter().all(|c| c.is_finite()))
    {
        return Err(MetricsError::NonFiniteUv(at));
    }
    Ok(coverage::touched(triangles, resolution as usize))
}

/// BLAKE3 of the UVs' and indices' little-endian bytes, for determinism checks.
///
/// Hashes `uvs.len()` (u64), every UV's `f32` bits, `indices.len()` (u64), then every index.
pub fn uv_hash(uvs: &[[f32; 2]], indices: &[u32]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(&(uvs.len() as u64).to_le_bytes());
    for v in uvs.iter().flatten() {
        h.update(&v.to_le_bytes());
    }
    h.update(&(indices.len() as u64).to_le_bytes());
    for i in indices {
        h.update(&i.to_le_bytes());
    }
    *h.finalize().as_bytes()
}

/// One triangle as the metrics see it.
#[derive(Debug, Clone, Copy)]
struct Tri {
    /// Its three corners' indices.
    corners: [u32; 3],
    /// Its UVs.
    uv: [[f32; 2]; 3],
    /// Its exact UV winding.
    winding: Orientation,
    /// Its 3D area (0 for a degenerate triangle).
    area3d: f64,
}

impl Tri {
    /// Whether the triangle has 3D area (only those count for stretch and flips).
    fn is_solid(&self) -> bool {
        self.area3d > 0.0
    }

    /// Its UVs in counter-clockwise order, or `None` when they are collinear.
    fn ccw_uv(&self) -> Option<[[f32; 2]; 3]> {
        let [a, b, c] = self.uv;
        match self.winding {
            Orientation::Ccw => Some([a, b, c]),
            Orientation::Cw => Some([a, c, b]),
            Orientation::Collinear => None,
        }
    }
}

fn validate(mesh: &UvMesh<'_>, settings: &MetricSettings) -> Result<(), MetricsError> {
    validate_settings(settings)?;
    let n = mesh.indices.len();
    if n == 0 {
        return Err(MetricsError::NoTriangles);
    }
    if !n.is_multiple_of(3) {
        return Err(MetricsError::IndicesNotTriangles(n));
    }
    if mesh.uvs.len() != mesh.positions.len() {
        return Err(MetricsError::LengthMismatch {
            positions: mesh.positions.len(),
            uvs: mesh.uvs.len(),
        });
    }
    if let Some(i) = mesh
        .positions
        .iter()
        .position(|p| !p.iter().all(|v| v.is_finite()))
    {
        return Err(MetricsError::NonFinitePosition(i));
    }
    if let Some(i) = mesh
        .uvs
        .iter()
        .position(|p| !p.iter().all(|v| v.is_finite()))
    {
        return Err(MetricsError::NonFiniteUv(i));
    }
    let vertices = mesh.positions.len();
    match mesh.indices.iter().position(|i| *i as usize >= vertices) {
        Some(at) => Err(MetricsError::IndexOutOfRange {
            at,
            index: mesh.indices[at],
            vertices,
        }),
        None => Ok(()),
    }
}

fn validate_settings(settings: &MetricSettings) -> Result<(), MetricsError> {
    if settings.resolution == 0 || settings.resolution > MAX_RESOLUTION {
        return Err(MetricsError::BadSettings {
            field: "resolution",
            reason: "must be 1..=8192 texels",
        });
    }
    if u64::from(settings.padding_texels) * 2 >= u64::from(settings.resolution) {
        return Err(MetricsError::BadSettings {
            field: "padding_texels",
            reason: "must be less than half the resolution",
        });
    }
    Ok(())
}

fn triangles(mesh: &UvMesh<'_>) -> Vec<Tri> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&corners| {
            let uv = corners.map(|i| mesh.uvs[i as usize]);
            Tri {
                corners,
                uv,
                winding: orient(uv[0], uv[1], uv[2]),
                area3d: area3d(corners.map(|i| mesh.positions[i as usize])),
            }
        })
        .collect()
}

/// A triangle's 3D area, in `f64`.
fn area3d(p: [[f32; 3]; 3]) -> f64 {
    let [a, b, c] = p.map(|q| q.map(f64::from));
    let u = sub3(b, a);
    let v = sub3(c, a);
    norm3(cross3(u, v)) * 0.5
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(u: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn dot3(u: [f64; 3], v: [f64; 3]) -> f64 {
    u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
}

fn norm3(u: [f64; 3]) -> f64 {
    dot3(u, u).sqrt()
}

/// Solid triangles whose UVs are collinear, or wound against their chart's majority.
fn flips(tris: &[Tri], topo: &topology::Topology) -> u32 {
    let mut balance = vec![0i64; topo.charts as usize];
    for (t, chart) in tris.iter().zip(&topo.chart_of) {
        if t.is_solid() {
            balance[*chart as usize] += match t.winding {
                Orientation::Ccw => 1,
                Orientation::Cw => -1,
                Orientation::Collinear => 0,
            };
        }
    }
    let flipped = tris.iter().zip(&topo.chart_of).filter(|(t, chart)| {
        let majority_ccw = balance[**chart as usize] >= 0;
        t.is_solid()
            && match t.winding {
                Orientation::Collinear => true,
                Orientation::Ccw => !majority_ccw,
                Orientation::Cw => majority_ccw,
            }
    });
    saturate(flipped.count())
}

fn out_of_unit_square(tris: &[Tri]) -> u32 {
    let outside = |t: &&Tri| t.uv.iter().flatten().any(|v| !(0.0..=1.0).contains(v));
    saturate(tris.iter().filter(outside).count())
}

/// A count as `u32`, saturating.
fn saturate(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod touched_texels_tests {
    use super::*;

    #[test]
    fn touched_texels_refuses_bad_input() {
        let t = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        assert!(matches!(
            touched_texels(&[t], 0),
            Err(MetricsError::BadSettings {
                field: "resolution",
                ..
            })
        ));
        assert!(touched_texels(&[t], MAX_RESOLUTION + 1).is_err());
        let bad = [[0.0, 0.0], [f32::NAN, 0.0], [0.0, 1.0]];
        assert_eq!(
            touched_texels(&[t, bad], 4),
            Err(MetricsError::NonFiniteUv(4))
        );
        assert_eq!(
            touched_texels(&[t], 2).unwrap(),
            vec![true, true, true, false]
        );
    }
}
