//! Orientation solvers: aim, look-at and swing-twist limits (12.4a).

use concordia_anim::blend_transform;
use concordia_core::math::{Affine3A, Quat, Vec3, Vec4};
use concordia_scene::builtin::Transform;

/// Lengths at or below this are zero.
const EPS: f32 = 1e-6;
/// Two unit directions closer than this sine of their angle are parallel.
const PARALLEL_SIN: f32 = 1e-4;

/// Invalid input to an orientation solver.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OrientError {
    /// A value was NaN or infinite.
    #[error("{what} is not finite")]
    NonFinite {
        /// The parameter.
        what: &'static str,
    },
    /// An axis or quaternion had (near) zero length.
    #[error("{what} has zero length")]
    ZeroLength {
        /// The parameter.
        what: &'static str,
    },
    /// The up axis is parallel to the aim axis, so it can't set the roll.
    #[error("up_axis is parallel to aim_axis, so it cannot set the roll")]
    ParallelAxes,
    /// A weight was negative or not finite.
    #[error("weight {index} is {value}; weights must be finite and non-negative")]
    BadWeight {
        /// The weight's index.
        index: usize,
        /// Its value.
        value: f32,
    },
    /// The weights summed to zero or overflowed.
    #[error("the weights sum to {sum}; they must sum to a finite value above zero")]
    WeightSum {
        /// Their sum.
        sum: f32,
    },
    /// The weights and bones differ in count.
    #[error("{weights} weights for {bones} bones; give one weight per bone")]
    WeightCount {
        /// Weights given.
        weights: usize,
        /// Bones in the chain.
        bones: usize,
    },
    /// A value was outside its range.
    #[error("{what} is {value}; it must be in [{min}, {max}]")]
    OutOfRange {
        /// The parameter.
        what: &'static str,
        /// Its value.
        value: f32,
        /// The smallest allowed value.
        min: f32,
        /// The largest allowed value.
        max: f32,
    },
}

/// A degenerate case a solver handled with its defined fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Degenerate {
    /// The target is at the bone, so there is no direction to aim along: the rotation is kept.
    TargetAtBone,
    /// The up target is on the aim line (or at the bone): the shortest arc from the current rotation.
    UpAlongAim,
}

/// An aim's result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aimed {
    /// The bone's new rotation, in the space of its inputs.
    pub rotation: Quat,
    /// The fallback taken, if any.
    pub degenerate: Option<Degenerate>,
}

/// A look-at's report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookAtReport {
    /// The aim was clamped to the cone limit.
    pub clamped: bool,
    /// The fallback taken, if any.
    pub degenerate: Option<Degenerate>,
}

/// A limited rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limited {
    /// The rotation inside the limits.
    pub rotation: Quat,
    /// The swing or the twist was clamped.
    pub clamped: bool,
}

/// Which channels a constraint drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintKind {
    /// Translation, rotation and scale, as if parented to the driver.
    Parent,
    /// Translation only.
    Position,
    /// Rotation only.
    Rotation,
    /// Scale only.
    Scale,
}

/// Rotates a bone so `aim_axis` points at `target` and `up_axis` toward `up_target`.
///
/// Rotations, positions and targets share one space; the axes are the bone's local axes.
pub fn aim(
    bone_rotation: Quat,
    bone_position: Vec3,
    target: Vec3,
    aim_axis: Vec3,
    up_axis: Vec3,
    up_target: Vec3,
) -> Result<Aimed, OrientError> {
    let rotation = unit_rotation(bone_rotation, "bone_rotation")?;
    let (aim_local, up_local) = local_frame(aim_axis, up_axis)?;
    let to_target = offset_from(target, bone_position, "target")?;
    let to_up = offset_from(up_target, bone_position, "up_target")?;
    let Some(dir) = direction(to_target) else {
        return Ok(Aimed {
            rotation,
            degenerate: Some(Degenerate::TargetAtBone),
        });
    };
    Ok(orient(rotation, aim_local, up_local, dir, to_up))
}

/// Turns a chain toward `target`, shared by weight and clamped to a cone of `limit_deg`.
///
/// `chain` holds the bones' rotations root first, in one space, and is updated in place:
/// bone `i` turns by the shares of bones `0..=i`, so the end bone takes the whole (clamped) aim.
/// Weights are relative shares, normalized by their sum. The aim is taken from `end_position`,
/// the end bone's position; the up axis keeps its current direction as closely as it can.
pub fn look_at(
    chain: &mut [Quat],
    end_position: Vec3,
    weights: &[f32],
    target: Vec3,
    aim_axis: Vec3,
    up_axis: Vec3,
    limit_deg: f32,
) -> Result<LookAtReport, OrientError> {
    let total = weight_sum(weights, chain.len())?;
    let limit = degrees(limit_deg, "limit_deg")?;
    let (aim_local, up_local) = local_frame(aim_axis, up_axis)?;
    let to_target = offset_from(target, end_position, "target")?;
    for bone in chain.iter() {
        unit_rotation(*bone, "chain rotation")?;
    }
    for bone in chain.iter_mut() {
        *bone = rescaled(*bone);
    }
    let end = chain[chain.len() - 1];
    let Some(want) = direction(to_target) else {
        return Ok(LookAtReport {
            clamped: false,
            degenerate: Some(Degenerate::TargetAtBone),
        });
    };
    let up = end * up_local;
    let (dir, clamped) = clamp_to_cone(end * aim_local, want, up, limit);
    let aimed = orient(end, aim_local, up_local, dir, up);
    let delta = aimed.rotation * end.conjugate();
    let mut cumulative = Quat::IDENTITY;
    for (bone, weight) in chain.iter_mut().zip(weights) {
        cumulative = (cumulative * share(delta, weight / total)).normalize();
        *bone = (cumulative * *bone).normalize();
    }
    Ok(LookAtReport {
        clamped,
        degenerate: aimed.degenerate,
    })
}

/// Splits `q` into `swing * twist`, the twist about `twist_axis` (Dobrowolski 2015).
///
/// Both parts are canonical (w ≥ 0). At a 180° swing the twist is undefined: it is the identity and the swing is `q`.
pub fn swing_twist(q: Quat, twist_axis: Vec3) -> Result<(Quat, Quat), OrientError> {
    let q = canonical(unit_rotation(q, "q")?);
    let axis = unit_axis(twist_axis, "twist_axis")?;
    Ok(decompose(q, axis))
}

/// Clamps `q`'s swing to `swing_deg` and its twist about `twist_axis` to ±`twist_deg`.
pub fn limit_rotation(
    q: Quat,
    twist_axis: Vec3,
    swing_deg: f32,
    twist_deg: f32,
) -> Result<Limited, OrientError> {
    let swing_max = degrees(swing_deg, "swing_deg")?;
    let twist_max = degrees(twist_deg, "twist_deg")?;
    let q = canonical(unit_rotation(q, "q")?);
    let axis = unit_axis(twist_axis, "twist_axis")?;
    let (swing, twist) = decompose(q, axis);
    let (swing, swing_clamped) = clamp_swing(canonical(swing), swing_max);
    let (twist, twist_clamped) = clamp_twist(canonical(twist), axis, twist_max);
    Ok(Limited {
        rotation: canonical((swing * twist).normalize()),
        clamped: swing_clamped || twist_clamped,
    })
}

/// Writes each bone's weighted share of `rotation` into `out`; the shares compose to `rotation`.
///
/// Weights are relative shares, normalized by their sum; one per bone.
pub fn distribute_rotation(
    rotation: Quat,
    weights: &[f32],
    out: &mut [Quat],
) -> Result<(), OrientError> {
    let total = weight_sum(weights, out.len())?;
    let rotation = unit_rotation(rotation, "rotation")?;
    for (bone, weight) in out.iter_mut().zip(weights) {
        *bone = share(rotation, weight / total);
    }
    Ok(())
}

/// The offset that keeps `driven` where it is relative to `driver` (maintain offset).
///
/// Parent: `driver⁻¹ ∘ driven`; position: a difference; rotation: `driver⁻¹ · driven`; scale: a ratio.
pub fn constraint_offset(
    kind: ConstraintKind,
    driven: &Transform,
    driver: &Transform,
) -> Result<Transform, OrientError> {
    let driven = checked_transform(driven, "driven")?;
    let driver = checked_transform(driver, "driver")?;
    let offset = match kind {
        ConstraintKind::Parent => {
            invertible_scale(&driver)?;
            decompose_affine(affine(&driver).inverse() * affine(&driven))
        }
        ConstraintKind::Position => Transform {
            translation: driven.translation - driver.translation,
            ..Transform::default()
        },
        ConstraintKind::Rotation => Transform {
            rotation: driver.rotation.conjugate() * driven.rotation,
            ..Transform::default()
        },
        ConstraintKind::Scale => {
            invertible_scale(&driver)?;
            Transform {
                scale: driven.scale / driver.scale,
                ..Transform::default()
            }
        }
    };
    checked_transform(&offset, "the offset")
}

/// Moves `driven`'s channels `weight` (0 to 1) of the way to the driver's, with `offset` if maintained.
///
/// Translation and scale blend linearly, rotation by shortest-path slerp (`blend_transform`).
pub fn constrain(
    kind: ConstraintKind,
    driven: &Transform,
    driver: &Transform,
    offset: Option<&Transform>,
    weight: f32,
) -> Result<Transform, OrientError> {
    let weight = unit_interval(weight, "weight")?;
    let driven = checked_transform(driven, "driven")?;
    let driver = checked_transform(driver, "driver")?;
    let offset = offset.map(|o| checked_transform(o, "offset")).transpose()?;
    let goal = goal(kind, &driver, offset.as_ref());
    let blended = blend_transform(&driven, &goal, weight);
    checked_transform(
        &select(kind, &driven, &blended),
        "the constrained transform",
    )
}

/// The aim rotation for a unit `dir`, rolled by `up`, or the shortest arc when `up` can't roll it.
fn orient(rotation: Quat, aim_local: Vec3, up_local: Vec3, dir: Vec3, up: Vec3) -> Aimed {
    match perpendicular(up, dir) {
        Some(up) => Aimed {
            rotation: frame_rotation(aim_local, up_local, dir, up),
            degenerate: None,
        },
        None => Aimed {
            rotation: shortest_arc(rotation, aim_local, dir),
            degenerate: Some(Degenerate::UpAlongAim),
        },
    }
}

/// The rotation taking the local frame (`aim_local`, `up_local`) to (`dir`, `up`); all unit, each pair perpendicular.
fn frame_rotation(aim_local: Vec3, up_local: Vec3, dir: Vec3, up: Vec3) -> Quat {
    let swing = Quat::from_rotation_arc(aim_local, dir);
    let rolled = swing * up_local;
    let roll = dir.dot(rolled.cross(up)).atan2(rolled.dot(up));
    (Quat::from_axis_angle(dir, roll) * swing).normalize()
}

/// `rotation` turned by the shortest arc that takes its aim axis to `dir`.
fn shortest_arc(rotation: Quat, aim_local: Vec3, dir: Vec3) -> Quat {
    let current = (rotation * aim_local).normalize();
    (Quat::from_rotation_arc(current, dir) * rotation).normalize()
}

/// `want`, or `now` turned toward it by `limit` radians when it lies outside the cone; and whether it was clamped.
fn clamp_to_cone(now: Vec3, want: Vec3, up: Vec3, limit: f32) -> (Vec3, bool) {
    let now = now.normalize();
    let cross = now.cross(want);
    if cross.length().atan2(now.dot(want)) <= limit {
        return (want, false);
    }
    let axis = direction(cross)
        .or_else(|| perpendicular(up, now))
        .unwrap_or_else(|| now.any_orthonormal_vector());
    ((Quat::from_axis_angle(axis, limit) * now).normalize(), true)
}

/// Dobrowolski's projection: the twist is `q` with its vector part projected onto `axis`.
fn decompose(q: Quat, axis: Vec3) -> (Quat, Quat) {
    let p = axis * q.xyz().dot(axis);
    let raw = Quat::from_xyzw(p.x, p.y, p.z, q.w);
    let n = raw.length();
    if n <= EPS {
        return (q, Quat::IDENTITY);
    }
    let twist = Quat::from_vec4(Vec4::from(raw) / n);
    ((q * twist.conjugate()).normalize(), twist)
}

/// A canonical swing clamped to `max` radians about its own axis.
fn clamp_swing(swing: Quat, max: f32) -> (Quat, bool) {
    let s = swing.xyz().length();
    if s == 0.0 || 2.0 * s.atan2(swing.w) <= max {
        return (swing, false);
    }
    (
        Quat::from_axis_angle((swing.xyz() / s).normalize(), max),
        true,
    )
}

/// A canonical twist about `axis` clamped to ±`max` radians.
fn clamp_twist(twist: Quat, axis: Vec3, max: f32) -> (Quat, bool) {
    let angle = 2.0 * twist.xyz().dot(axis).atan2(twist.w);
    if angle.abs() <= max {
        return (twist, false);
    }
    (Quat::from_axis_angle(axis, angle.clamp(-max, max)), true)
}

/// `t` of rotation `q`: the same axis, `t` times the (shortest-path) angle.
fn share(q: Quat, t: f32) -> Quat {
    let q = canonical(q);
    let s = q.xyz().length();
    if s == 0.0 {
        return Quat::IDENTITY;
    }
    let angle = 2.0 * s.atan2(q.w);
    Quat::from_axis_angle((q.xyz() / s).normalize(), angle * t)
}

/// The goal transform for `kind`: the driver, through the offset when one is maintained.
fn goal(kind: ConstraintKind, driver: &Transform, offset: Option<&Transform>) -> Transform {
    let Some(o) = offset else {
        return *driver;
    };
    match kind {
        ConstraintKind::Parent => decompose_affine(affine(driver) * affine(o)),
        ConstraintKind::Position => Transform {
            translation: driver.translation + o.translation,
            ..*driver
        },
        ConstraintKind::Rotation => Transform {
            rotation: driver.rotation * o.rotation,
            ..*driver
        },
        ConstraintKind::Scale => Transform {
            scale: driver.scale * o.scale,
            ..*driver
        },
    }
}

/// `driven` with the channels `kind` drives taken from `blended`.
fn select(kind: ConstraintKind, driven: &Transform, blended: &Transform) -> Transform {
    match kind {
        ConstraintKind::Parent => *blended,
        ConstraintKind::Position => Transform {
            translation: blended.translation,
            ..*driven
        },
        ConstraintKind::Rotation => Transform {
            rotation: blended.rotation,
            ..*driven
        },
        ConstraintKind::Scale => Transform {
            scale: blended.scale,
            ..*driven
        },
    }
}

fn affine(t: &Transform) -> Affine3A {
    Affine3A::from_scale_rotation_translation(t.scale, t.rotation, t.translation)
}

fn decompose_affine(m: Affine3A) -> Transform {
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    Transform {
        translation,
        rotation,
        scale,
    }
}

/// The unit aim axis and the up axis made perpendicular to it.
fn local_frame(aim_axis: Vec3, up_axis: Vec3) -> Result<(Vec3, Vec3), OrientError> {
    let aim = unit_axis(aim_axis, "aim_axis")?;
    unit_axis(up_axis, "up_axis")?;
    let up = perpendicular(up_axis, aim).ok_or(OrientError::ParallelAxes)?;
    Ok((aim, up))
}

/// The unit part of `v` perpendicular to unit `axis`; `None` when `v` is zero or parallel to it.
fn perpendicular(v: Vec3, axis: Vec3) -> Option<Vec3> {
    let v = direction(v)?;
    let p = v - axis * v.dot(axis);
    (p.length() > PARALLEL_SIN).then(|| p.normalize())
}

/// `v`'s unit direction, or `None` when it is (near) zero; scaled first so large values don't overflow.
fn direction(v: Vec3) -> Option<Vec3> {
    let m = v.abs().max_element();
    (m.is_finite() && m > EPS).then(|| (v / m).normalize())
}

/// `to - from`, which must be finite.
fn offset_from(to: Vec3, from: Vec3, what: &'static str) -> Result<Vec3, OrientError> {
    finite(from, "position")?;
    finite(to, what)?;
    finite(to - from, what)
}

fn finite(v: Vec3, what: &'static str) -> Result<Vec3, OrientError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(OrientError::NonFinite { what })
    }
}

/// A finite, non-zero axis, normalized.
fn unit_axis(v: Vec3, what: &'static str) -> Result<Vec3, OrientError> {
    direction(finite(v, what)?).ok_or(OrientError::ZeroLength { what })
}

/// A finite, non-zero quaternion, normalized.
fn unit_rotation(q: Quat, what: &'static str) -> Result<Quat, OrientError> {
    if !q.is_finite() {
        return Err(OrientError::NonFinite { what });
    }
    if Vec4::from(q).abs().max_element() <= EPS {
        return Err(OrientError::ZeroLength { what });
    }
    Ok(rescaled(q))
}

/// A finite, non-zero quaternion normalized without overflow.
fn rescaled(q: Quat) -> Quat {
    let v = Vec4::from(q);
    debug_assert!(
        v.is_finite() && v.abs().max_element() > EPS,
        "validated rotation"
    );
    Quat::from_vec4(v / v.abs().max_element()).normalize()
}

/// `q` with a non-negative w (the same rotation, angle in [0, π]).
fn canonical(q: Quat) -> Quat {
    if q.w < 0.0 { -q } else { q }
}

/// A transform with finite parts, its rotation normalized.
fn checked_transform(t: &Transform, what: &'static str) -> Result<Transform, OrientError> {
    Ok(Transform {
        translation: finite(t.translation, what)?,
        rotation: unit_rotation(t.rotation, what)?,
        scale: finite(t.scale, what)?,
    })
}

/// Rejects a scale with a (near) zero component, which has no inverse.
fn invertible_scale(t: &Transform) -> Result<(), OrientError> {
    if t.scale.abs().min_element() <= EPS {
        return Err(OrientError::ZeroLength {
            what: "driver scale",
        });
    }
    Ok(())
}

/// The sum of one finite, non-negative weight per bone, which must be finite and above zero.
fn weight_sum(weights: &[f32], bones: usize) -> Result<f32, OrientError> {
    if weights.len() != bones {
        return Err(OrientError::WeightCount {
            weights: weights.len(),
            bones,
        });
    }
    if let Some((index, &value)) = weights
        .iter()
        .enumerate()
        .find(|(_, w)| !(w.is_finite() && **w >= 0.0))
    {
        return Err(OrientError::BadWeight { index, value });
    }
    let sum: f32 = weights.iter().sum();
    if sum.is_finite() && sum > 0.0 {
        Ok(sum)
    } else {
        Err(OrientError::WeightSum { sum })
    }
}

/// A limit in degrees, in [0, 180], as radians.
fn degrees(value: f32, what: &'static str) -> Result<f32, OrientError> {
    in_range(value, what, 0.0, 180.0).map(f32::to_radians)
}

fn unit_interval(value: f32, what: &'static str) -> Result<f32, OrientError> {
    in_range(value, what, 0.0, 1.0)
}

fn in_range(value: f32, what: &'static str, min: f32, max: f32) -> Result<f32, OrientError> {
    if !value.is_finite() {
        return Err(OrientError::NonFinite { what });
    }
    if !(min..=max).contains(&value) {
        return Err(OrientError::OutOfRange {
            what,
            value,
            min,
            max,
        });
    }
    Ok(value)
}
