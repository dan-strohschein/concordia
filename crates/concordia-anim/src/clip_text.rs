//! `.clip.ron` (M12 12.10a, ADR-0264): control curves keyed at integer frames, sampled bone
//! tracks and events, read and written as canonical text and validated with every problem's path.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_reflect::{Reflect, ReflectError, validate_json_all};
use concordia_scene::SceneError;
use serde::{Deserialize, Serialize};

use crate::curve::{Interp, Tangent};

mod bones;
mod channel;
mod sample;
mod validate;

pub use channel::{Axis, ChannelName, ChannelNameError, ControlField};
pub use sample::ClipCurves;
pub(crate) use validate::describe;
pub use validate::{ClipDiagnostic, ClipDiagnosticKind};

/// The `.clip.ron` format version this build reads and writes.
pub const CLIP_VERSION: u32 = 1;

/// A clip as text: control curves (baked through the clip's rig), bone tracks and events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// The format version ([`CLIP_VERSION`]).
    pub version: u32,
    /// Frames per second.
    pub rate: u32,
    /// Length in frames (`frames / rate` seconds).
    pub frames: u32,
    /// Whether it loops; a looping clip's last frame is its frame 0.
    pub looping: bool,
    /// The rig whose controls `curves` key (needed when there are curves).
    #[serde(default)]
    pub rig: Option<AssetRef>,
    /// Control channels (`"<control>.<field>[.<axis>]"`) and their keys, by frame.
    #[serde(default)]
    pub curves: BTreeMap<String, Vec<Key>>,
    /// Sampled bone tracks by bone name, one sample per frame (`frames + 1` each).
    #[serde(default)]
    pub bones: BTreeMap<String, BoneTrack>,
    /// Events by name, at the frames they fire.
    #[serde(default)]
    pub events: BTreeMap<String, Vec<u32>>,
}

/// One key of a control channel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// The frame (0..=frames).
    pub frame: u32,
    /// The value (degrees for rotation axes).
    pub value: f32,
    /// How the segment after this key is interpolated.
    #[serde(default)]
    pub interp: Interp,
    /// Its tangents, as slopes in value units per frame.
    #[serde(default)]
    pub tangent: Tangent,
}

/// One bone's sampled local transform; an empty list leaves that part at rest.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct BoneTrack {
    /// Translations, one per frame.
    pub translation: Vec<[f32; 3]>,
    /// Rotations (quaternions `x, y, z, w`), one per frame.
    pub rotation: Vec<[f32; 4]>,
    /// Scales, one per frame.
    pub scale: Vec<[f32; 3]>,
}

impl Clip {
    /// Length in seconds (0 when the rate is 0).
    pub fn duration(&self) -> f32 {
        if self.rate == 0 {
            return 0.0;
        }
        self.frames as f32 / self.rate as f32
    }

    /// Every problem in the clip that needs no rig, sorted by path.
    pub fn validate(&self) -> Vec<ClipDiagnostic> {
        validate::clip(self)
    }

    /// Every problem, including channels naming controls outside `controls`, sorted by path.
    pub fn validate_against<'a>(
        &self,
        controls: impl IntoIterator<Item = &'a str>,
    ) -> Vec<ClipDiagnostic> {
        let controls: Vec<&str> = controls.into_iter().collect();
        let mut out = validate::clip(self);
        out.extend(validate::controls(self, &controls));
        validate::sorted(out)
    }
}

/// Reads `.clip.ron` text into a valid clip, or every problem found.
pub fn read_clip(text: &str) -> Result<Clip, Vec<ClipDiagnostic>> {
    let json = concordia_scene::document_json::<Clip>(text).map_err(|e| vec![from_scene(&e)])?;
    let shape: Vec<_> = validate_json_all(&json, Clip::type_info())
        .iter()
        .map(from_reflect)
        .collect();
    if !shape.is_empty() {
        return Err(shape);
    }
    let clip: Clip = serde_json::from_value(json).map_err(|e| {
        vec![ClipDiagnostic::new(
            ClipDiagnosticKind::Schema,
            "",
            format!("Clip: {e}"),
        )]
    })?;
    match clip.validate() {
        problems if problems.is_empty() => Ok(clip),
        problems => Err(problems),
    }
}

/// Writes a valid clip as canonical `.clip.ron` text, or returns its problems.
pub fn write_clip(clip: &Clip) -> Result<String, Vec<ClipDiagnostic>> {
    let problems = clip.validate();
    if !problems.is_empty() {
        return Err(problems);
    }
    concordia_scene::write_document(clip).map_err(|e| vec![from_scene(&e)])
}

fn from_scene(e: &SceneError) -> ClipDiagnostic {
    let path = match e {
        SceneError::InvalidValue { pointer, .. } => pointer.clone(),
        _ => String::new(),
    };
    ClipDiagnostic::new(ClipDiagnosticKind::Schema, path, e.to_string())
}

fn from_reflect(e: &ReflectError) -> ClipDiagnostic {
    let path = match e {
        ReflectError::Invalid { pointer, .. }
        | ReflectError::MissingField { pointer, .. }
        | ReflectError::UnknownField { pointer, .. }
        | ReflectError::OutOfRange { pointer, .. } => pointer.clone(),
        _ => String::new(),
    };
    let fix = match e {
        ReflectError::UnknownField {
            field, expected, ..
        } => concordia_core::suggest::did_you_mean(field, expected.iter().copied())
            .first()
            .map(|f| (*f).to_owned()),
        _ => None,
    };
    ClipDiagnostic::new(ClipDiagnosticKind::Schema, path, e.to_string()).suggesting(fix)
}
