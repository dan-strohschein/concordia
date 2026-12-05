//! Why the checked wrapper refused a call.

/// An input xatlas would reject or read out of bounds, or a failed run.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum XatlasError {
    /// The index count isn't a non-zero multiple of 3.
    #[error("indices: count {0} is not a non-zero multiple of 3")]
    IndexCount(usize),
    /// An index points past the vertex array.
    #[error("indices: index {index} is out of range for {vertices} vertices")]
    IndexRange {
        /// The offending index.
        index: u32,
        /// The number of vertices.
        vertices: usize,
    },
    /// A position has a NaN or infinite coordinate.
    #[error("positions: position {0} is not finite")]
    NonFinitePosition(usize),
    /// The mesh is larger than xatlas's 32-bit counts.
    #[error("positions/indices: {0} elements exceed u32")]
    TooLarge(usize),
    /// `resolution` is outside 16..=16384.
    #[error("resolution: {0} is outside 16..=16384")]
    Resolution(u32),
    /// `padding` is larger than 64 texels.
    #[error("padding: {0} exceeds 64 texels")]
    Padding(u32),
    /// The multi-threaded variant needs 2..=256 threads (xatlas always starts at least one worker).
    #[error("threads: {0} is outside 2..=256 for the multi-threaded variant")]
    Threads(u32),
    /// xatlas refused the mesh.
    #[error("xatlas add mesh failed with code {0}")]
    AddMesh(i32),
    /// xatlas produced no atlas.
    #[error("xatlas produced an empty atlas")]
    Empty,
}
