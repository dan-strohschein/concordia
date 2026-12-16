//! Property tracks (M21 21.20, ADR-0443): keys on one reflected component field of an entity
//! below the animated one, held by `ClipData` and `.clip.ron`. The key types (`Interp`,
//! `Tangent`) are the shared Hermite curves' and `EulerOrder` is the rig's; `concordia-anim`
//! evaluates and writes them.

use concordia_core::math::{EulerRot, Quat};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// How a key's segment (to the next key) is interpolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Reflect)]
pub enum Interp {
    /// Hold the key's value until the next key.
    Constant,
    /// A straight line to the next key.
    Linear,
    /// A cubic Hermite spline, shaped by both keys' tangents.
    #[default]
    Cubic,
}

/// A key's slopes into and out of it (value units per domain unit).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum Tangent {
    /// Smooth, clamped so the curve never overshoots its keys; flat at the ends and at extrema.
    #[default]
    Auto,
    /// Zero slope on both sides.
    Flat,
    /// Explicit slopes: (in, out).
    User(f32, f32),
}

/// The order Euler angles apply in (the first letter first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum EulerOrder {
    /// X, then Y, then Z.
    Xyz,
    /// X, then Z, then Y.
    Xzy,
    /// Y, then X, then Z.
    Yxz,
    /// Y, then Z, then X.
    Yzx,
    /// Z, then X, then Y.
    Zxy,
    /// Z, then Y, then X.
    Zyx,
}

impl EulerOrder {
    /// The rotation of `degrees` (about x, y and z) applied in this order.
    pub fn quat(self, [x, y, z]: [f32; 3]) -> Quat {
        let (x, y, z) = (
            Quat::from_rotation_x(x.to_radians()),
            Quat::from_rotation_y(y.to_radians()),
            Quat::from_rotation_z(z.to_radians()),
        );
        match self {
            Self::Xyz => z * y * x,
            Self::Xzy => y * z * x,
            Self::Yxz => z * x * y,
            Self::Yzx => x * z * y,
            Self::Zxy => y * x * z,
            Self::Zyx => x * y * z,
        }
    }

    /// `q` as degrees about x, y and z in this order ([`EulerOrder::quat`]'s inverse).
    pub fn degrees(self, q: Quat) -> [f32; 3] {
        // glam's intrinsic order is this fixed-axis order reversed.
        let (rot, swap): (EulerRot, Reorder) = match self {
            Self::Xyz => (EulerRot::ZYX, |[a, b, c]| [c, b, a]),
            Self::Xzy => (EulerRot::YZX, |[a, b, c]| [c, a, b]),
            Self::Yxz => (EulerRot::ZXY, |[a, b, c]| [b, c, a]),
            Self::Yzx => (EulerRot::XZY, |[a, b, c]| [a, c, b]),
            Self::Zxy => (EulerRot::YXZ, |[a, b, c]| [b, a, c]),
            Self::Zyx => (EulerRot::XYZ, |[a, b, c]| [a, b, c]),
        };
        let (a, b, c) = q.normalize().to_euler(rot);
        swap([a, b, c]).map(f32::to_degrees)
    }
}

/// Puts glam's three angles in x, y, z order.
type Reorder = fn([f32; 3]) -> [f32; 3];

/// One of three axes (an Euler angle's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum EulerAxis {
    /// About x.
    X,
    /// About y.
    Y,
    /// About z.
    Z,
}

impl EulerAxis {
    /// Its index in an `[x, y, z]` triple.
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

/// What a track's values are and how they reach the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Reflect)]
pub enum TrackKind {
    /// Numbers, interpolated one by one and written as they are (a number or an array).
    #[default]
    Numbers,
    /// A unit quaternion `x, y, z, w`, slerped along the shortest arc.
    Quaternion,
    /// Three Euler angles in degrees, interpolated one by one and written as a quaternion.
    Euler(EulerOrder),
    /// One Euler angle in degrees; the field's quaternion keeps its other two.
    EulerAngle(EulerOrder, EulerAxis),
    /// Held values that never interpolate or blend (bools, enum variants, text).
    Discrete,
}

impl TrackKind {
    /// Values per key, when the kind fixes it.
    pub fn width(self) -> Option<usize> {
        match self {
            Self::Quaternion => Some(4),
            Self::Euler(_) => Some(3),
            Self::EulerAngle(..) => Some(1),
            Self::Numbers | Self::Discrete => None,
        }
    }
}

/// A key's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TrackValue {
    /// One or more numbers (a scalar is one).
    Numbers(Vec<f32>),
    /// A bool; on a whole component (`field` empty), whether the entity has it.
    Bool(bool),
    /// Text, or an enum variant's name.
    Text(String),
}

/// One key of a property track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PropertyKey {
    /// Seconds from the clip's start (keys may lie outside it, to shape a loop's wrap).
    pub time: f32,
    /// The value.
    pub value: TrackValue,
    /// Each number's tangents (cubic tracks; empty: all `Auto`), in value units per second.
    #[serde(default)]
    pub tangents: Vec<Tangent>,
}

/// Keys on one reflected field of the animated entity or an entity below it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PropertyTrack {
    /// The entity, by `Name`s from the animated one (`/`-separated, `..` goes up; empty: itself).
    #[serde(default)]
    pub path: String,
    /// The component's name, e.g. `Transform`.
    pub component: String,
    /// JSON pointer to the field, e.g. `/translation` or `/translation/1`; empty with bool keys:
    /// the component's presence.
    #[serde(default)]
    pub field: String,
    /// What the values are.
    #[serde(default)]
    pub kind: TrackKind,
    /// How numbers between keys are found (discrete tracks always hold).
    #[serde(default)]
    pub interp: Interp,
    /// The numbers are angles in degrees, interpolated the short way round.
    #[serde(default)]
    pub wrap: bool,
    /// Keys at strictly increasing times.
    pub keys: Vec<PropertyKey>,
}

/// Why a property track is invalid.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PropertyTrackError {
    /// No component name.
    #[error("the track names no component")]
    NoComponent,
    /// The field isn't a JSON pointer.
    #[error("field {0:?} is not a JSON pointer (it starts with `/`)")]
    Field(String),
    /// A path segment is empty.
    #[error("path {0:?} has an empty segment")]
    Path(String),
    /// No keys.
    #[error("the track has no keys")]
    NoKeys,
    /// A key's time is not finite or not after the key before it.
    #[error("key {key} at {time} s is not finite and after the key before it")]
    Time {
        /// The key.
        key: usize,
        /// Its time.
        time: f32,
    },
    /// A key's value doesn't fit the kind or the other keys.
    #[error("key {key}: {reason}")]
    Value {
        /// The key.
        key: usize,
        /// What is wrong.
        reason: String,
    },
}

impl PropertyTrack {
    /// Checks the target, the key times, and that every value fits the kind and the first key.
    pub fn check(&self) -> Result<(), PropertyTrackError> {
        if self.component.is_empty() {
            return Err(PropertyTrackError::NoComponent);
        }
        if !(self.field.is_empty() || self.field.starts_with('/')) {
            return Err(PropertyTrackError::Field(self.field.clone()));
        }
        if !self.path.is_empty() && self.path.split('/').any(str::is_empty) {
            return Err(PropertyTrackError::Path(self.path.clone()));
        }
        let first = self.keys.first().ok_or(PropertyTrackError::NoKeys)?;
        for (key, k) in self.keys.iter().enumerate() {
            let after = key == 0 || self.keys[key - 1].time < k.time;
            if !(k.time.is_finite() && after) {
                return Err(PropertyTrackError::Time { key, time: k.time });
            }
            self.check_value(k, &first.value)
                .map_err(|reason| PropertyTrackError::Value { key, reason })?;
        }
        Ok(())
    }

    fn check_value(&self, k: &PropertyKey, first: &TrackValue) -> Result<(), String> {
        let (numbers, kind) = (&k.value, self.kind);
        match (numbers, first) {
            (TrackValue::Numbers(v), TrackValue::Numbers(f)) if v.len() != f.len() => {
                return Err(format!(
                    "{} numbers, the first key has {}",
                    v.len(),
                    f.len()
                ));
            }
            (TrackValue::Numbers(_), TrackValue::Numbers(_))
            | (TrackValue::Bool(_), TrackValue::Bool(_))
            | (TrackValue::Text(_), TrackValue::Text(_)) => {}
            _ => return Err("its value is not the same type as the first key's".to_owned()),
        }
        let TrackValue::Numbers(v) = numbers else {
            return match (kind, self.field.is_empty(), numbers) {
                (TrackKind::Discrete, false, _)
                | (TrackKind::Discrete, true, TrackValue::Bool(_)) => Ok(()),
                (TrackKind::Discrete, true, _) => {
                    Err("a whole component (no field) takes bool keys".to_owned())
                }
                _ => Err(format!("a {kind:?} track takes numbers")),
            };
        };
        if v.is_empty() || v.iter().any(|x| !x.is_finite()) {
            return Err("its numbers must be one or more, all finite".to_owned());
        }
        if self.field.is_empty() {
            return Err("numbers need a field".to_owned());
        }
        if let Some(w) = kind.width().filter(|w| *w != v.len()) {
            return Err(format!(
                "a {kind:?} track takes {w} numbers, not {}",
                v.len()
            ));
        }
        if kind == TrackKind::Quaternion && v.iter().all(|x| *x == 0.0) {
            return Err("a zero quaternion is not a rotation".to_owned());
        }
        let user_finite = |t: &Tangent| match t {
            Tangent::User(i, o) => i.is_finite() && o.is_finite(),
            Tangent::Auto | Tangent::Flat => true,
        };
        match k.tangents.len() {
            0 => {}
            n if n == v.len() && k.tangents.iter().all(user_finite) => {}
            n => {
                return Err(format!(
                    "{n} tangents for {} numbers (or not finite)",
                    v.len()
                ));
            }
        }
        Ok(())
    }
}
