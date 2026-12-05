//! The unwrapper's input mesh, settings and errors, validated at the boundary.

/// A triangle mesh to unwrap: positions and a triangle list.
#[derive(Debug, Clone, Copy)]
pub struct UnwrapInput<'a> {
    /// Vertex positions in 3D.
    pub positions: &'a [[f32; 3]],
    /// Triangle list indices into `positions`.
    pub indices: &'a [u32],
}

/// Settings for [`crate::unwrap`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnwrapSettings {
    /// Atlas resolution in texels per side the packing is laid out for.
    pub resolution: u32,
    /// Empty texels kept around each chart.
    pub padding_texels: u32,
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
    /// Relative residual at which the LSCM conjugate-gradient solve stops.
    pub solver_tolerance: f64,
    /// Iteration cap of the LSCM conjugate-gradient solve.
    pub solver_max_iterations: u32,
}

impl Default for UnwrapSettings {
    fn default() -> Self {
        Self {
            resolution: 1024,
            padding_texels: 2,
            max_chart_angle_degrees: 60.0,
            chart_compactness: f64::INFINITY,
            max_stretch: 2.0,
            min_hull_fill: 0.7,
            hull_fill_min_share: 0.002,
            solver_tolerance: 1e-9,
            solver_max_iterations: 2000,
        }
    }
}

/// Why an unwrap was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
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
    if !(s.max_chart_angle_degrees > 0.0 && s.max_chart_angle_degrees < 90.0) {
        return bad("max_chart_angle_degrees", "must be in (0, 90)");
    }
    if s.chart_compactness.is_nan() || s.chart_compactness < 1.0 {
        return bad(
            "chart_compactness",
            "must be at least 1 (infinity disables)",
        );
    }
    if s.max_stretch.is_nan() || s.max_stretch < 1.0 {
        return bad(
            "max_stretch",
            "must be at least 1 (infinity disables splitting)",
        );
    }
    if !(0.0..1.0).contains(&s.min_hull_fill) {
        return bad("min_hull_fill", "must be in [0, 1)");
    }
    if !(0.0..=1.0).contains(&s.hull_fill_min_share) {
        return bad("hull_fill_min_share", "must be in [0, 1]");
    }
    if !(s.solver_tolerance > 0.0 && s.solver_tolerance < 1.0) {
        return bad("solver_tolerance", "must be in (0, 1)");
    }
    if s.solver_max_iterations == 0 {
        return bad("solver_max_iterations", "must be at least 1");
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
            max_chart_angle_degrees: 95.0,
            ..Default::default()
        };
        assert!(
            validate_settings(&s)
                .unwrap_err()
                .to_string()
                .contains("max_chart_angle_degrees")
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
}
