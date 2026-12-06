//! The M15 reference corpus: meshes (positions and indices) to measure unwrappers on.
//!
//! Dev-only, behind the `corpus` feature. Entries backed by fetched files (Khronos samples)
//! report [`CorpusError::Missing`] when the files are absent instead of failing.

mod edge_cases;
mod generated;
mod gltf_file;
mod obj;

use std::path::{Path, PathBuf};

pub use obj::generate_obj;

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

impl CorpusError {
    fn load(name: &'static str, reason: impl std::fmt::Display) -> Self {
        Self::Load {
            name,
            reason: reason.to_string(),
        }
    }
}

/// The corpus, rooted at a workspace checkout.
#[derive(Debug, Clone)]
pub struct Corpus {
    root: PathBuf,
}

/// The Khronos sample manifest, for the pinned commit the samples are fetched at.
const SAMPLE_MANIFEST: &str =
    include_str!("../../../../tests/fixtures/gltf-sample-assets/manifest.ron");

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
        let name = NAMES
            .iter()
            .copied()
            .find(|n| *n == name)
            .ok_or_else(|| CorpusError::UnknownName(name.to_owned()))?;
        let (positions, indices) = self.build(name)?;
        Ok(CorpusMesh {
            name,
            positions,
            indices,
        })
    }

    /// Loads every entry in [`NAMES`] order.
    pub fn load_all(&self) -> Vec<Result<CorpusMesh, CorpusError>> {
        NAMES.iter().map(|n| self.load(n)).collect()
    }

    fn build(&self, name: &'static str) -> Result<(Vec<[f32; 3]>, Vec<u32>), CorpusError> {
        let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
        match name {
            "obj_rock" => obj::load(name, &own.join("rock.obj")),
            "obj_torus" => obj::load(name, &own.join("torus.obj")),
            "gen_sdf_rock" => generated::canyon_rock(name),
            "canyon_tile" => generated::canyon_tile(name),
            "fox" => self.sample(name, "Fox/glTF-Binary/Fox.glb"),
            "flight_helmet" => self.sample(name, "FlightHelmet/glTF/FlightHelmet.gltf"),
            "boom_box" => self.sample(name, "BoomBox/glTF-Binary/BoomBox.glb"),
            "lamplighter" => gltf_file::load(
                name,
                &self
                    .root
                    .join("examples/m2-lamplight/assets/characters/lamplighter.glb"),
                "part of the repository",
            ),
            _ => edge_cases::build(name),
        }
    }

    /// The path of Khronos sample file `rel` (e.g. `Fox/glTF-Binary/Fox.glb`) under
    /// `target/gltf-sample-assets/<commit>/Models`, whether or not it has been fetched.
    pub fn sample_path(&self, rel: &str) -> PathBuf {
        let commit = SAMPLE_MANIFEST
            .lines()
            .find_map(|l| l.trim().strip_prefix("commit: \"")?.strip_suffix("\","));
        debug_assert!(commit.is_some(), "the sample manifest names a commit");
        self.root
            .join("target/gltf-sample-assets")
            .join(commit.unwrap_or_default())
            .join("Models")
            .join(rel)
    }

    /// A Khronos sample under `target/gltf-sample-assets/<commit>/Models`.
    fn sample(
        &self,
        name: &'static str,
        rel: &str,
    ) -> Result<(Vec<[f32; 3]>, Vec<u32>), CorpusError> {
        gltf_file::load(name, &self.sample_path(rel), "run `just gltf-assets`")
    }
}
