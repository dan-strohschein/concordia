//! The M15 reference corpus: meshes (positions and indices) to measure unwrappers on.
//!
//! Dev-only, behind the `corpus` feature. Entries backed by fetched files (Khronos samples)
//! report [`CorpusError::Missing`] when the files are absent instead of failing.

use std::path::{Path, PathBuf};

/// One corpus mesh: positions and triangle indices, no UVs.
#[derive(Debug, Clone, PartialEq)]
pub struct CorpusMesh {
    /// The entry's name (see [`NAMES`]).
    pub name: &'static str,
    /// Vertex positions.
    pub positions: Vec<[f32; 3]>,
    /// Triangle list indices.
    pub indices: Vec<u32>,
}

/// Every corpus entry, in a fixed order.
pub const NAMES: &[&str] = &[
    "obj_rock",
    "obj_torus",
    "gen_sdf_rock",
    "canyon_tile",
    "fox",
    "flight_helmet",
    "boom_box",
    "lamplighter",
    "one_triangle",
    "plane_grid",
    "open_cylinder",
    "non_manifold_edge",
    "zero_area_triangles",
];

/// The OBJ text (positions and faces, no `vt`) for a generated OBJ entry (`obj_rock`, `obj_torus`).
pub fn generate_obj(name: &str) -> Result<String, CorpusError> {
    let _ = name;
    todo!("15.0a")
}

/// Why a corpus entry could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum CorpusError {
    /// No entry has this name.
    #[error("name: no corpus entry named {0:?}")]
    UnknownName(String),
    /// A fetched input is absent (e.g. `just gltf-assets` not run).
    #[error("{name}: {path} is missing ({hint})")]
    Missing {
        /// The entry.
        name: &'static str,
        /// The absent file.
        path: PathBuf,
        /// How to get it.
        hint: &'static str,
    },
    /// An input could not be read or parsed.
    #[error("{name}: {reason}")]
    Load {
        /// The entry.
        name: &'static str,
        /// What went wrong.
        reason: String,
    },
}

/// The corpus, rooted at a workspace checkout.
#[derive(Debug, Clone)]
pub struct Corpus {
    root: PathBuf,
}

impl Corpus {
    /// The corpus of this workspace checkout.
    pub fn workspace() -> Self {
        Self::at(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
    }

    /// The corpus of the workspace at `root`.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Loads one entry by name.
    pub fn load(&self, name: &str) -> Result<CorpusMesh, CorpusError> {
        let _ = (name, &self.root);
        todo!("15.0a")
    }

    /// Loads every entry in [`NAMES`] order.
    pub fn load_all(&self) -> Vec<Result<CorpusMesh, CorpusError>> {
        NAMES.iter().map(|n| self.load(n)).collect()
    }
}
