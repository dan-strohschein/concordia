//! Physics errors.

/// Why a triangle mesh can't be a collider (`check_triangle_mesh`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeshError {
    /// Dynamic bodies need volume and mass; a mesh has neither.
    #[error("a triangle mesh has no volume, so its body can't be dynamic")]
    Dynamic,
    /// No triangles.
    #[error("a triangle mesh needs at least one triangle")]
    Empty,
    /// A vertex with a NaN or infinite coordinate.
    #[error("triangle mesh vertex {0} is not finite")]
    NonFinite(usize),
    /// A triangle names a vertex the mesh doesn't have.
    #[error("triangle {triangle} uses vertex {index}, past the mesh's {vertices} vertices")]
    IndexOutOfRange {
        /// The triangle.
        triangle: usize,
        /// The vertex index it uses.
        index: u32,
        /// How many vertices there are.
        vertices: usize,
    },
    /// A height field's grid doesn't fit its heights.
    #[error(
        "a height field needs 2..={max} samples a side and width × depth heights; got {width} × \
         {depth} with {heights} heights",
        max = crate::components::HEIGHT_FIELD_MAX
    )]
    HeightField {
        /// Samples along X.
        width: u32,
        /// Samples along Z.
        depth: u32,
        /// Heights given.
        heights: usize,
    },
    /// A height field's cell size isn't a positive number.
    #[error("a height field's cell size must be a positive number")]
    CellSize,
}

/// A physics operation failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PhysicsError {
    /// Jolt could not create the world (bad settings or initialization failure).
    #[error("could not create the physics world: {0}")]
    World(String),
    /// A step failed (Jolt reported errors such as too many contacts).
    #[error("physics step failed with Jolt error bits {0:#x}; raise the body or contact limits")]
    Step(u32),
    /// A component's value is out of range.
    #[error("{0}")]
    Invalid(String),
    /// A query can't be answered as a player saw the world (M22 22.3c).
    #[error(transparent)]
    Rewind(#[from] concordia_terra::RewindRefused),
    /// The points have no convex hull (fewer than 4, all in a plane, or not finite).
    #[error("these points have no convex hull: {0}")]
    Hull(String),
    /// Saved state could not be restored (different bodies, or corrupt data).
    #[error("physics state could not be restored; the body set must match the saved one")]
    Restore,
}
