//! `.poselib.ron` (12.12): named poses of a rig's controls, checked against the rig, blended in
//! by a weight and mirrored by the rig's symmetry.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_reflect::Reflect;
use concordia_scene::SceneError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::format::Value;
use crate::validate::{RigDiagnostic, check_name, ptr, read_checked};

mod blend;
mod check;
mod mirror;

pub(crate) use blend::blend_value;
pub use blend::{Weight, blend_pose, current_values, initial_values, select};
pub use check::{validate_pose, validate_pose_library};
pub use mirror::{mirror_name, mirror_pose, mirror_value};

/// The only pose-library format version this crate reads and writes.
pub const POSE_LIBRARY_VERSION: u32 = 1;

/// The extension of pose-library files.
pub const POSE_LIBRARY_EXTENSION: &str = ".poselib.ron";

/// One pose: control values by control name, each in its control's space.
pub type ControlPose = BTreeMap<String, Value>;

/// Named poses of one rig's controls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PoseLibrary {
    /// Format version (1).
    #[reflect(range(min = 1.0, max = 1.0))]
    pub version: u32,
    /// The rig whose controls the poses set (`asset:<id>` of a `.rig.ron`).
    pub rig: AssetRef,
    /// Poses by name: control values by control name.
    #[serde(default)]
    pub poses: BTreeMap<String, ControlPose>,
}

impl PoseLibrary {
    /// An empty library for `rig`.
    pub fn new(rig: AssetRef) -> Self {
        Self {
            version: POSE_LIBRARY_VERSION,
            rig,
            poses: BTreeMap::new(),
        }
    }

    /// Pose `name`, or an error naming the nearest pose.
    pub fn pose(&self, name: &str) -> Result<&ControlPose, PoseError> {
        self.poses.get(name).ok_or_else(|| PoseError::UnknownPose {
            name: name.to_owned(),
            nearest: concordia_core::suggest::did_you_mean(
                name,
                self.poses.keys().map(String::as_str),
            )
            .first()
            .map(|n| (*n).to_owned()),
        })
    }
}

/// Why a pose operation was refused.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum PoseError {
    /// The library has no pose of that name.
    #[error("the library has no pose `{name}`{}", nearest.as_ref().map(|n| format!("; did you mean `{n}`?")).unwrap_or_default())]
    UnknownPose {
        /// The name asked for.
        name: String,
        /// The nearest pose name, if any is close.
        nearest: Option<String>,
    },
    /// A weight outside 0..=1 or not finite.
    #[error("weight {0} is outside 0..=1")]
    Weight(f32),
    /// Mirroring a rig without `symmetry`.
    #[error("the rig has no `symmetry`, so its poses can't be mirrored")]
    NoSymmetry,
    /// A symmetry whose side markers are empty or equal.
    #[error("the rig's symmetry markers `{left}` and `{right}` must be non-empty and differ")]
    BadSymmetry {
        /// The left marker.
        left: String,
        /// The right marker.
        right: String,
    },
}

/// Reads `.poselib.ron` text: its shape, version and pose names (control names and values are
/// checked against the rig by [`validate_pose_library`]), or every problem found.
pub fn read_pose_library(text: &str) -> Result<PoseLibrary, Vec<RigDiagnostic>> {
    read_checked(text, shape_problems)
}

/// Writes `library` as canonical `.poselib.ron` text (sorted keys).
pub fn write_pose_library(library: &PoseLibrary) -> Result<String, SceneError> {
    concordia_scene::write_document(library)
}

/// The problems checkable without the rig: pose names.
fn shape_problems(library: &PoseLibrary) -> Vec<RigDiagnostic> {
    let mut out = Vec::new();
    for name in library.poses.keys() {
        check_name(name, &ptr("/poses", name), &mut out);
    }
    out
}
