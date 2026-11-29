//! Photon's renderer-free parts (M9, ADR-0200): the surface cache's cards, placed per mesh; its
//! atlas and per-frame capture budget; the global distance field's clipmap and its rebuilds. Pure CPU models, tested without a GPU; the passes that
//! use them live in `concordia-render` (it owns the frame graph and the GI technique seam).

pub mod atlas;
pub mod cards;
pub mod clipmap;
mod error;

pub use error::PhotonError;
