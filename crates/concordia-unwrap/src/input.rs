//! The unwrapper's input mesh, settings and errors, validated at the boundary.

/// A triangle mesh to unwrap: positions and a triangle list.
#[derive(Debug, Clone, Copy)]
pub struct UnwrapInput<'a> {
    /// Vertex positions in 3D.
    pub positions: &'a [[f32; 3]],
    /// Triangle list indices into `positions`.
    pub indices: &'a [u32],
}

/// Settings for [`crate::unwrap`]: the atlas the charts are packed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnwrapSettings {
    /// Atlas resolution in texels per side the packing is laid out for (16..=16384; default 1024).
    pub resolution: u32,
    /// Empty texels kept around each chart (at most `resolution / 8`; default 2).
    pub padding_texels: u32,
}

impl Default for UnwrapSettings {
    fn default() -> Self {
        Self {
            resolution: 1024,
            padding_texels: 2,
        }
    }
}

/// The algorithm's internal knobs; fixed per [`crate::ALGORITHM_VERSION`], not user settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tuning {
    /// Largest angle, in degrees, between a face normal and its chart's average normal.
    pub max_chart_angle_degrees: f64,
    /// A face joins a chart only within this many radii (of a disk with the chart's area) of the seed; infinity disables.
    pub chart_compactness: f64,
    /// Worst-triangle stretch (Sander et al. 2001's Γ) above which a chart is split.
    pub max_stretch: f64,
    /// Smallest UV-area / convex-hull-area ratio a chart keeps before it is split (packability).
    pub min_hull_fill: f64,
    /// Charts below this share of the mesh's area skip the hull-fill split.
    pub hull_fill_min_share: f64,
    /// Splits of one chart deeper than this keep any valid piece (stretch and hull fill no longer split it).
    pub max_split_depth: u32,
    /// Largest area-weighted L2 stretch a merged chart may have.
    pub merge_max_l2_stretch: f64,
    /// Most faces a merged chart may have; bounds the cost of each merge's solve (0 turns merging off).
    pub merge_max_faces: usize,
    /// Utilisation (plan R4's bar) below which merge rounds are undone, unless the unmerged layout is lower still.
    pub min_utilisation: f64,
    /// Relative residual at which the LSCM conjugate-gradient solve stops.
    pub solver_tolerance: f64,
    /// Iteration cap of the LSCM conjugate-gradient solve.
    pub solver_max_iterations: u32,
}

/// The tuning every unwrap uses.
pub(crate) const TUNING: Tuning = Tuning {
    max_chart_angle_degrees: 60.0,
    chart_compactness: f64::INFINITY,
    max_stretch: 2.0,
    min_hull_fill: 0.7,
    hull_fill_min_share: 0.002,
    max_split_depth: 16,
    merge_max_l2_stretch: 1.05,
    merge_max_faces: 4096,
    min_utilisation: 0.60,
    solver_tolerance: 1e-9,
    solver_max_iterations: 2000,
};

/// Why an unwrap (or a [`crate::remap`]) was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum UnwrapError {
    /// `indices.len()` is not a multiple of three.
    #[error("indices: length {0} is not a multiple of 3")]
    IndicesNotTriangles(usize),
    /// An index points past the end of `positions`.
    #[error("indices[{at}]: {index} is out of range for {vertices} positions")]
    IndexOutOfRange {
        /// Offset into `indices`.
        at: usize,
        /// The bad index.
        index: u32,
        /// `positions.len()`.
        vertices: usize,
    },
    /// A position is NaN or infinite.
    #[error("positions[{0}]: not finite")]
    NonFinitePosition(usize),
    /// More vertices than a `u32` index can address.
    #[error("positions: {0} vertices exceed the u32 index range")]
    TooManyVertices(usize),
    /// A setting is out of range.
    #[error("settings.{field}: {reason}")]
    BadSetting {
        /// The setting's field name.
        field: &'static str,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// An `xref` entry points past the end of the stream being remapped.
    #[error("xref[{at}]: source vertex {source_vertex} is out of range for a stream of {len}")]
    XrefOutOfRange {
        /// Offset into `xref`.
        at: usize,
        /// The bad source vertex.
        source_vertex: u32,
        /// The stream's length.
        len: usize,
    },
    /// The charts cannot fit the atlas at the requested padding.
    #[error("packing: {charts} charts do not fit a {resolution}² atlas at padding {padding}")]
    DoesNotFit {
        /// Number of charts.
        charts: usize,
        /// `settings.resolution`.
        resolution: u32,
        /// `settings.padding_texels`.
        padding: u32,
    },
}

/// Checks the mesh: whole triangles, in-range indices, finite positions.
pub(crate) fn validate_input(input: &UnwrapInput<'_>) -> Result<(), UnwrapError> {
    if !input.indices.len().is_multiple_of(3) {
        return Err(UnwrapError::IndicesNotTriangles(input.indices.len()));
    }
    if u32::try_from(input.positions.len()).is_err() {
        return Err(UnwrapError::TooManyVertices(input.positions.len()));
    }
    if let Some(at) = input
        .positions
        .iter()
        .position(|p| p.iter().any(|c| !c.is_finite()))
    {
        return Err(UnwrapError::NonFinitePosition(at));
    }
    let vertices = input.positions.len();
    match input.indices.iter().position(|&i| i as usize >= vertices) {
        Some(at) => Err(UnwrapError::IndexOutOfRange {
            at,
            index: input.indices[at],
            vertices,
        }),
        None => Ok(()),
    }
}

/// Checks every setting is in its usable range.
pub(crate) fn validate_settings(s: &UnwrapSettings) -> Result<(), UnwrapError> {
    let bad = |field, reason| Err(UnwrapError::BadSetting { field, reason });
    if !(16..=16384).contains(&s.resolution) {
        return bad("resolution", "must be in 16..=16384");
    }
    if s.padding_texels > s.resolution / 8 {
        return bad("padding_texels", "must be at most resolution / 8");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_meshes_are_refused_with_the_field_named() {
        let p = [[0.0f32; 3]; 3];
        let e = validate_input(&UnwrapInput {
            positions: &p,
            indices: &[0, 1],
        })
        .unwrap_err();
        assert_eq!(e, UnwrapError::IndicesNotTriangles(2));
        let e = validate_input(&UnwrapInput {
            positions: &p,
            indices: &[0, 1, 3],
        })
        .unwrap_err();
        assert!(e.to_string().starts_with("indices[2]"));
        let nan = [[0.0, f32::NAN, 0.0]];
        let e = validate_input(&UnwrapInput {
            positions: &nan,
            indices: &[],
        })
        .unwrap_err();
        assert_eq!(e, UnwrapError::NonFinitePosition(0));
    }

    #[test]
    fn bad_settings_are_refused_with_the_field_named() {
        let s = UnwrapSettings {
            padding_texels: 200,
            ..Default::default()
        };
        assert!(
            validate_settings(&s)
                .unwrap_err()
                .to_string()
                .contains("padding_texels")
        );
        let s = UnwrapSettings {
            resolution: 0,
            ..Default::default()
        };
        assert!(
            validate_settings(&s)
                .unwrap_err()
                .to_string()
                .contains("resolution")
        );
        assert!(validate_settings(&UnwrapSettings::default()).is_ok());
    }

    #[test]
    fn infinite_positions_are_refused_like_nan() {
        for bad in [f32::INFINITY, f32::NEG_INFINITY] {
            let p = [[0.0, 0.0, 0.0], [0.0, 0.0, bad]];
            let e = validate_input(&UnwrapInput {
                positions: &p,
                indices: &[],
            });
            assert_eq!(e, Err(UnwrapError::NonFinitePosition(1)));
        }
    }

    #[test]
    fn setting_limits_are_inclusive() {
        let ok = |resolution, padding_texels| {
            validate_settings(&UnwrapSettings {
                resolution,
                padding_texels,
            })
            .is_ok()
        };
        assert!(ok(16, 0) && ok(16384, 0));
        assert!(!ok(15, 0) && !ok(16385, 0));
        assert!(ok(64, 8), "padding exactly resolution / 8");
        assert!(!ok(64, 9));
    }

    #[test]
    fn any_partial_triangle_is_refused() {
        let p = [[0.0f32; 3]; 3];
        for n in [1, 2, 4, 5] {
            let indices = vec![0u32; n];
            let e = validate_input(&UnwrapInput {
                positions: &p,
                indices: &indices,
            });
            assert_eq!(e, Err(UnwrapError::IndicesNotTriangles(n)));
        }
    }
}
