//! Godot's non-bone tracks as interchange property tracks (M21 21.20): `value` tracks on the
//! properties that have an engine field (a `Node3D`'s `position`, `rotation`,
//! `rotation_degrees`, `scale`, `quaternion` and `visible`, a light's `light_energy` and
//! `light_color`, a particle system's `emitting`, and their `:x`/`:y`/`:z` parts), and
//! `position_3d`/`rotation_3d`/`scale_3d` tracks on plain nodes; material parameters are in
//! `material_track`. Paths stay relative to the player's `root_node`; they reach into
//! instanced scenes and models (flattened), and a path to a node the scene lacks is kept for
//! the properties every node has (it resolves when the clip plays, as Godot's does). Godot's
//! cubic interpolation becomes Hermite keys with its tangents (non-uniform Catmull-Rom, flat at
//! the ends), angle interpolation unwraps the short way round, and a looping clip's wrap
//! (`loop_wrap`) becomes keys one length before and after.

use concordia_assets::EulerOrder;
use concordia_interchange::{
    IxAnimProperty, IxLightType, IxLightUnit, IxPropertyKey, IxPropertyTrack, IxPropertyValue,
    IxTrackInterpolation, Severity,
};
use glam::DQuat;

use super::material_track::{material_target, param_numbers};
use crate::instance::SourceId;
use crate::map::animated_params::AnimatedParam;
use crate::map::mappers::GODOT_ENERGY;
use crate::map::value::{number, srgb_to_linear};
use crate::map::view::{NodeView, relative_path};
use crate::text::GodotVariant;

/// `Animation.InterpolationType`.
const NEAREST: i64 = 0;
const LINEAR: i64 = 1;
const CUBIC: i64 = 2;
const LINEAR_ANGLE: i64 = 3;
const CUBIC_ANGLE: i64 = 4;
/// `Animation.UpdateMode`.
const UPDATE_DISCRETE: i64 = 1;
const UPDATE_CAPTURE: i64 = 2;
/// `Node3D.rotation_order`'s default (YXZ).
const DEFAULT_ROTATION_ORDER: i64 = 2;

/// Where a player's tracks resolve: its `root_node` (default `..`).
pub(crate) struct TrackRoot<'p, 'v> {
    player: &'p NodeView<'v>,
    root: Option<String>,
}

impl<'p, 'v> TrackRoot<'p, 'v> {
    /// The root of `player`'s tracks.
    pub fn of(player: &'p NodeView<'v>) -> Self {
        let written = match player.get("root_node") {
            Some(GodotVariant::NodePath(p)) if !p.is_empty() => p.as_str(),
            _ => "..",
        };
        let root = relative_path(player.path, written).filter(|r| player.at(r).is_some());
        Self { player, root }
    }

    /// The node `path` names from the root.
    fn node(&self, path: &str) -> Result<NodeView<'v>, Miss> {
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| Miss::Unusable("the player's root_node names no node".to_owned()))?;
        if path.starts_with('%') || path.contains("/%") {
            return Err(Miss::Unusable(format!(
                "{path:?} uses a scene-unique name, which the import can't follow"
            )));
        }
        let full = relative_path(root, path).ok_or_else(|| {
            Miss::Unusable(format!(
                "{path:?} leaves the scene from the player's root_node"
            ))
        })?;
        self.player.at(&full).ok_or(Miss::Absent)
    }

    /// Whether the player and its clips come unchanged from a scene this one instances, whose own
    /// import reports them (no `libraries` or `root_node` value is written here).
    pub fn reported_by_instanced_scene(&self) -> bool {
        let keyed = |key: &str| key == "root_node" || key.starts_with("libraries");
        let mut written = self.player.properties.iter().filter(|p| keyed(&p.key));
        let first = written.next();
        first.is_some()
            && first
                .into_iter()
                .chain(written)
                .all(|p| p.source != SourceId(0))
    }
}

/// Why a track's node isn't found.
enum Miss {
    /// The path is fine but names no node the scene has (a script may add it).
    Absent,
    /// The path can't be followed.
    Unusable(String),
}

/// One track of an `Animation`, as written.
pub(crate) struct Track<'a> {
    /// `type`.
    pub kind: &'a str,
    /// `path`.
    pub path: &'a str,
    /// `interp`.
    pub interp: i64,
    /// `loop_wrap`.
    pub loop_wrap: bool,
    /// `keys`.
    pub keys: Option<&'a GodotVariant>,
}

/// The clip a track belongs to: its length and whether it loops.
#[derive(Clone, Copy)]
pub(crate) struct Timing {
    /// Seconds.
    pub length: f64,
    /// Loops.
    pub looping: bool,
}

/// What a mapped track becomes, with the approximations to report.
pub(crate) struct Mapped {
    /// The interchange track.
    pub track: IxPropertyTrack,
    /// Approximations, each one report entry.
    pub notes: Vec<String>,
    /// A difference worth knowing, one Info entry.
    pub info: Option<&'static str>,
    /// The track names a node the scene lacks (kept: it resolves by name when the clip plays).
    pub absent: bool,
    /// The per-instance material parameter it keys, to declare.
    pub param: Option<AnimatedParam>,
}

/// `t` as a property track, or why it can't be one (its severity and message).
pub(crate) fn property_track(
    t: &Track<'_>,
    timing: Timing,
    root: &TrackRoot<'_, '_>,
) -> Result<Mapped, (Severity, String)> {
    let dropped = |why: String| (Severity::Dropped, why);
    let (node_path, property, sub) = split(t);
    let mut notes = Vec::new();
    let node = match root.node(node_path) {
        Ok(node) => Some(node),
        Err(Miss::Absent) => None,
        Err(Miss::Unusable(why)) => return Err(dropped(why)),
    };
    let target = target(t.kind, node.as_ref(), property, sub).map_err(dropped)?;
    notes.extend(target.note.map(str::to_owned));
    let (times, values, discrete) = match t.kind {
        "value" => value_keys(t.keys, &target.conv, &mut notes),
        _ => transform_keys(t.keys, &target.conv),
    }
    .map_err(dropped)?;
    let (interpolation, angle) = interpolation(t.interp, discrete, &target, &mut notes);
    let mut keys = Keys { times, values };
    if timing.looping && t.loop_wrap {
        keys.wrap(timing.length);
    }
    if angle {
        keys.unwrap_angles();
    }
    if target.property == IxAnimProperty::Rotation {
        keys.align_quaternions();
    }
    let tangents = match interpolation {
        IxTrackInterpolation::Cubic => keys.slopes(),
        _ => Vec::new(),
    };
    Ok(Mapped {
        track: IxPropertyTrack {
            node: node_path.to_owned(),
            property: target.property,
            element: target.element,
            interpolation,
            angle,
            keys: keys.into_ix(tangents, target.conv == Conv::Bool),
        },
        notes,
        info: target.info,
        absent: node.is_none(),
        param: target.param,
    })
}

/// `node:property:sub` (transform tracks name only the node).
fn split<'a>(t: &Track<'a>) -> (&'a str, &'a str, Option<&'a str>) {
    let mut parts = t.path.splitn(3, ':');
    let node = parts.next().unwrap_or_default();
    (node, parts.next().unwrap_or_default(), parts.next())
}

/// How a Godot key value becomes interchange numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Conv {
    /// A `Vector3` (or one float of it), times a factor.
    Vector(f64),
    /// A `Quaternion`.
    Quaternion,
    /// A `bool`.
    Bool,
    /// A `Color`'s red, green and blue, made linear (or one of them).
    Color,
    /// A per-instance material parameter `width` numbers wide (a colour made linear when
    /// `srgb`, its alpha kept).
    Param {
        /// Numbers per key.
        width: u8,
        /// Whether the value is an sRGB colour.
        srgb: bool,
    },
}

/// The property, element and conversion a track keys.
pub(super) struct Target {
    pub property: IxAnimProperty,
    pub element: Option<u8>,
    pub conv: Conv,
    /// The per-instance material parameter it keys, to declare.
    pub param: Option<AnimatedParam>,
    /// An approximation to report.
    pub note: Option<&'static str>,
    /// A difference worth knowing (reported as Info).
    pub info: Option<&'static str>,
}

/// What `kind` keys of `property` (part `sub`) on `node` become (`None`: a node the scene
/// lacks, so only properties every node has map).
fn target(
    kind: &str,
    node: Option<&NodeView<'_>>,
    property: &str,
    sub: Option<&str>,
) -> Result<Target, String> {
    let whole = |property, conv| Target {
        property,
        element: None,
        conv,
        param: None,
        note: None,
        info: None,
    };
    match kind {
        "position_3d" => return Ok(whole(IxAnimProperty::Translation, Conv::Vector(1.0))),
        "rotation_3d" => return Ok(whole(IxAnimProperty::Rotation, Conv::Quaternion)),
        "scale_3d" => return Ok(whole(IxAnimProperty::Scale, Conv::Vector(1.0))),
        _ => {}
    }
    let typed = |what: &str| match node {
        Some(n) => Ok(n),
        None => Err(format!(
            "the node isn't in the scene, so the engine field of its {what} can't be known"
        )),
    };
    if !matches!(property, "position" | "scale" | "quaternion" | "visible")
        && let Some(found) = material_target(typed(property)?, property, sub)
    {
        return found;
    }
    let type_name = node.map_or("", |n| n.type_name);
    let (mapped, conv) = match (property, light_type(type_name)) {
        ("position", _) => (IxAnimProperty::Translation, Conv::Vector(1.0)),
        ("scale", _) => (IxAnimProperty::Scale, Conv::Vector(1.0)),
        ("rotation", _) => (euler(typed(property)?)?, Conv::Vector(1f64.to_degrees())),
        ("rotation_degrees", _) => (euler(typed(property)?)?, Conv::Vector(1.0)),
        ("quaternion", _) if sub.is_none() => (IxAnimProperty::Rotation, Conv::Quaternion),
        ("visible", _) => (IxAnimProperty::Visible, Conv::Bool),
        ("light_energy", Some(light)) => (
            IxAnimProperty::LightIntensity {
                light,
                unit: IxLightUnit::Unitless {
                    source_pipeline: GODOT_ENERGY.to_owned(),
                },
            },
            Conv::Vector(1.0),
        ),
        ("light_color", Some(light)) => (IxAnimProperty::LightColor { light }, Conv::Color),
        ("emitting", _) if type_name.ends_with("Particles3D") => {
            (IxAnimProperty::Emitting, Conv::Bool)
        }
        _ => {
            let part = sub.map(|s| format!(":{s}")).unwrap_or_default();
            return Err(format!(
                "property {property}{part} of a {} has no engine field a property track can key",
                typed(property)?.type_name
            ));
        }
    };
    let element = match sub {
        None => None,
        Some(s) => Some(element(s, conv).ok_or_else(|| {
            format!("part {s:?} of property {property} has no engine field a track can key")
        })?),
    };
    Ok(Target {
        property: mapped,
        element,
        conv,
        param: None,
        note: None,
        info: None,
    })
}

/// A vector's (`x`, `y`, `z`) or a colour's (`r`, `g`, `b`) part index.
fn element(sub: &str, conv: Conv) -> Option<u8> {
    match (sub, conv) {
        ("x", Conv::Vector(_)) | ("r", Conv::Color) => Some(0),
        ("y", Conv::Vector(_)) | ("g", Conv::Color) => Some(1),
        ("z", Conv::Vector(_)) | ("b", Conv::Color) => Some(2),
        _ => None,
    }
}

fn light_type(type_name: &str) -> Option<IxLightType> {
    match type_name {
        "DirectionalLight3D" => Some(IxLightType::Directional),
        "OmniLight3D" => Some(IxLightType::Point),
        "SpotLight3D" => Some(IxLightType::Spot),
        _ => None,
    }
}

/// The node's rotation as Euler angles in its `rotation_order` (Godot's `ABC` is the matrix
/// `A·B·C`: C applies first, so it is the engine's order read backwards).
fn euler(node: &NodeView<'_>) -> Result<IxAnimProperty, String> {
    let order = match node
        .get("rotation_order")
        .and_then(GodotVariant::as_int)
        .unwrap_or(DEFAULT_ROTATION_ORDER)
    {
        0 => EulerOrder::Zyx,
        1 => EulerOrder::Yzx,
        2 => EulerOrder::Zxy,
        3 => EulerOrder::Xzy,
        4 => EulerOrder::Yxz,
        5 => EulerOrder::Xyz,
        other => return Err(format!("rotation_order {other} is not a Godot Euler order")),
    };
    Ok(IxAnimProperty::EulerRotation(order))
}

/// Times, values and whether the values are held (bools), from a transform track's packed
/// `[time, transition, values…]` keys.
type ParsedKeys = (Vec<f64>, Vec<Vec<f64>>, bool);

fn transform_keys(keys: Option<&GodotVariant>, conv: &Conv) -> Result<ParsedKeys, String> {
    let width = match conv {
        Conv::Quaternion => 4,
        _ => 3,
    };
    let (times, values) = super::track::packed_keys(keys, width)
        .ok_or("its keys aren't a packed float array the import can read")?;
    if times.windows(2).any(|w| w[1] <= w[0]) {
        return Err("two of its keys share a time".to_owned());
    }
    Ok((times, values, false))
}

/// A value track's `{times, transitions, update, values}` keys, converted by `conv`.
fn value_keys(
    keys: Option<&GodotVariant>,
    conv: &Conv,
    notes: &mut Vec<String>,
) -> Result<ParsedKeys, String> {
    let keys = keys.ok_or("it has no keys")?;
    let times = floats(keys.get("times")).ok_or("its key times aren't a float array")?;
    let values = keys
        .get("values")
        .and_then(GodotVariant::as_array)
        .ok_or("its key values aren't an array")?;
    if times.is_empty() || times.len() != values.len() {
        return Err(format!(
            "{} key times for {} values",
            times.len(),
            values.len()
        ));
    }
    if times.windows(2).any(|w| w[1] <= w[0]) || times.iter().any(|t| !t.is_finite()) {
        return Err("its key times aren't finite and increasing".to_owned());
    }
    let transitions = floats(keys.get("transitions")).unwrap_or_default();
    if transitions.iter().any(|t| *t != 1.0) {
        notes.push("its keys' easing transitions are played linearly between keys".to_owned());
    }
    let update = keys
        .get("update")
        .and_then(GodotVariant::as_int)
        .unwrap_or(0);
    if update == UPDATE_CAPTURE {
        notes.push("capture mode (blending from the current value) plays its keys".to_owned());
    }
    let numbers = values
        .iter()
        .map(|v| value(v, *conv))
        .collect::<Option<Vec<_>>>()
        .ok_or("a key value isn't the property's type")?;
    Ok((
        times,
        numbers,
        update == UPDATE_DISCRETE || *conv == Conv::Bool,
    ))
}

/// A float array (packed or not).
fn floats(value: Option<&GodotVariant>) -> Option<Vec<f64>> {
    match value? {
        GodotVariant::PackedFloat32Array(v) => Some(v.iter().map(|f| f64::from(*f)).collect()),
        GodotVariant::PackedFloat64Array(v) => Some(v.clone()),
        other => other.as_array()?.iter().map(number).collect(),
    }
}

/// One key value as numbers (a bool is 0 or 1 until it becomes one again).
fn value(v: &GodotVariant, conv: Conv) -> Option<Vec<f64>> {
    let finite = |n: Vec<f64>| n.iter().all(|x| x.is_finite()).then_some(n);
    match (conv, v) {
        (Conv::Vector(k), GodotVariant::Vector3(v)) => finite(v.iter().map(|x| x * k).collect()),
        (Conv::Vector(k), other) => finite(vec![number(other)? * k]),
        (Conv::Quaternion, GodotVariant::Quaternion(q)) => finite(q.to_vec()),
        (Conv::Bool, GodotVariant::Bool(b)) => Some(vec![f64::from(u8::from(*b))]),
        (Conv::Color, GodotVariant::Color([r, g, b, _])) => {
            finite([r, g, b].iter().map(|c| srgb_to_linear(**c)).collect())
        }
        (Conv::Color, other) => finite(vec![srgb_to_linear(number(other)?)]),
        (Conv::Param { width, srgb }, other) => finite(param_numbers(other, width, srgb)?),
        _ => None,
    }
}

/// The interchange interpolation and angle flag for Godot's `interp` (held values: nearest).
fn interpolation(
    interp: i64,
    discrete: bool,
    target: &Target,
    notes: &mut Vec<String>,
) -> (IxTrackInterpolation, bool) {
    if discrete {
        return (IxTrackInterpolation::Nearest, false);
    }
    let euler = matches!(target.property, IxAnimProperty::EulerRotation(_));
    let (found, angle) = match interp {
        NEAREST => (IxTrackInterpolation::Nearest, false),
        LINEAR => (IxTrackInterpolation::Linear, false),
        CUBIC => (IxTrackInterpolation::Cubic, false),
        LINEAR_ANGLE => (IxTrackInterpolation::Linear, euler),
        CUBIC_ANGLE => (IxTrackInterpolation::Cubic, euler),
        other => {
            notes.push(format!(
                "interpolation {other} is unknown; it plays linearly"
            ));
            (IxTrackInterpolation::Linear, false)
        }
    };
    if found == IxTrackInterpolation::Cubic && target.property == IxAnimProperty::Rotation {
        notes.push(
            "spherical cubic interpolation is a normalized Hermite blend of the quaternions"
                .to_owned(),
        );
    }
    (found, angle)
}

/// A track's keys while they are prepared.
struct Keys {
    times: Vec<f64>,
    values: Vec<Vec<f64>>,
}

impl Keys {
    /// Godot's loop wrap: after the last key the clip plays toward the first, and before the
    /// first from the last, so each gets a copy one `length` away.
    fn wrap(&mut self, length: f64) {
        let (Some(&first), Some(&last)) = (self.times.first(), self.times.last()) else {
            return;
        };
        let (head, tail) = (
            self.values[0].clone(),
            self.values[self.values.len() - 1].clone(),
        );
        if length > 0.0 && last < length && first + length > last {
            self.times.push(first + length);
            self.values.push(head);
        }
        if length > 0.0 && first > 0.0 && last - length < first {
            self.times.insert(0, last - length);
            self.values.insert(0, tail);
        }
    }

    /// Angles (degrees) moved by whole turns so each is within half a turn of the one before.
    fn unwrap_angles(&mut self) {
        let width = self.values.first().map_or(0, Vec::len);
        for c in 0..width {
            for i in 1..self.values.len() {
                let previous = self.values[i - 1][c];
                let delta = (self.values[i][c] - previous).rem_euclid(360.0);
                self.values[i][c] = previous + if delta > 180.0 { delta - 360.0 } else { delta };
            }
        }
    }

    /// Quaternions each flipped into the hemisphere of the one before.
    fn align_quaternions(&mut self) {
        for i in 1..self.values.len() {
            let q = |v: &[f64]| DQuat::from_xyzw(v[0], v[1], v[2], v[3]);
            if q(&self.values[i]).dot(q(&self.values[i - 1])) < 0.0 {
                self.values[i].iter_mut().for_each(|x| *x = -*x);
            }
        }
    }

    /// Godot's cubic slopes per key and number: non-uniform Catmull-Rom between neighbours,
    /// flat at the first and last key.
    fn slopes(&self) -> Vec<Vec<f64>> {
        let n = self.times.len();
        (0..n)
            .map(|i| {
                let width = self.values[i].len();
                if i == 0 || i + 1 == n {
                    return vec![0.0; width];
                }
                let (t0, t1, t2) = (self.times[i - 1], self.times[i], self.times[i + 1]);
                (0..width)
                    .map(|c| {
                        let (p0, p1, p2) = (
                            self.values[i - 1][c],
                            self.values[i][c],
                            self.values[i + 1][c],
                        );
                        (p1 - p0) / (t1 - t0) - (p2 - p0) / (t2 - t0) + (p2 - p1) / (t2 - t1)
                    })
                    .collect()
            })
            .collect()
    }

    /// The interchange keys (`bools`: each value is a bool, 0 or 1).
    fn into_ix(self, tangents: Vec<Vec<f64>>, bools: bool) -> Vec<IxPropertyKey> {
        let mut tangents = tangents.into_iter();
        self.times
            .into_iter()
            .zip(self.values)
            .map(|(time, value)| IxPropertyKey {
                time,
                value: match bools {
                    true => IxPropertyValue::Bool(value.first().is_some_and(|v| *v != 0.0)),
                    false => IxPropertyValue::Numbers(value),
                },
                tangents: tangents.next().unwrap_or_default(),
            })
            .collect()
    }
}
