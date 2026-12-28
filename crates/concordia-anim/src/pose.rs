//! `Pose`: every bone's local transform for one character, and its animated property values
//! (hashed simulation state, ADR-0074, ADR-0443).

use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_reflect::Reflect;

use crate::error::AnimError;
use crate::property::{PropertyBlend, PropertySample, blend_toward};
use concordia_scene::builtin::Transform;
use serde::{Deserialize, Serialize};

/// Each joint's local transform (relative to its parent bone), in the skin's joint order.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation", default)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    /// Local transforms, one per joint.
    pub bones: Vec<Transform>,
    /// Animated property values, by track key (ADR-0443); written to their fields after sampling.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertySample>,
}

impl Pose {
    /// The pose `alpha` of the way from `self` to `to`, bone by bone (lerp, slerp, lerp), and its
    /// property values blended.
    pub fn lerp(&self, to: &Pose, alpha: f32) -> Result<Pose, AnimError> {
        if self.bones.len() != to.bones.len() {
            return Err(AnimError::PoseSize {
                expected: self.bones.len(),
                got: to.bones.len(),
            });
        }
        let bones = self
            .bones
            .iter()
            .zip(&to.bones)
            .map(|(a, b)| blend_transform(a, b, alpha))
            .collect();
        let mut properties = self.properties.clone();
        blend_toward(&mut properties, &to.properties, alpha);
        Ok(Pose { bones, properties })
    }

    /// Adds `weight` of `shot`'s offset from `reference` to each bone (only bones `mask` marks, if given).
    ///
    /// `reference` is the skeleton's rest pose (M13 Q7); a bone past the mask's end is left out.
    /// Property values don't add: with no mask they blend toward `shot`'s by `weight`.
    pub fn add_offset(
        &mut self,
        shot: &Pose,
        reference: &Pose,
        weight: f32,
        mask: Option<&[bool]>,
    ) -> Result<(), AnimError> {
        if !weight.is_finite() {
            return Err(AnimError::Weight { weight });
        }
        for other in [shot, reference] {
            if other.bones.len() != self.bones.len() {
                return Err(AnimError::PoseSize {
                    expected: self.bones.len(),
                    got: other.bones.len(),
                });
            }
        }
        let bones = self.bones.iter_mut().zip(&shot.bones).zip(&reference.bones);
        for (j, ((base, shot), reference)) in bones.enumerate() {
            if mask.is_none_or(|m| m.get(j).copied().unwrap_or(false)) {
                *base = add_transform(base, shot, reference, weight);
            }
        }
        if mask.is_none() {
            blend_toward(&mut self.properties, &shot.properties, weight);
        }
        Ok(())
    }

    /// Graph blending: each bone becomes `(1 − weight)·self + weight·to`, nlerped (ADR-0282
    /// point 1); bones `mask` leaves out (or that lie past its end) keep `self`'s. Property values
    /// blend by weight when there is no mask (a filter names bones, so it keeps `self`'s).
    pub fn nlerp_toward(
        &mut self,
        to: &Pose,
        weight: f32,
        mask: Option<&[bool]>,
    ) -> Result<(), AnimError> {
        if !weight.is_finite() {
            return Err(AnimError::Weight { weight });
        }
        if to.bones.len() != self.bones.len() {
            return Err(AnimError::PoseSize {
                expected: self.bones.len(),
                got: to.bones.len(),
            });
        }
        for (j, (a, b)) in self.bones.iter_mut().zip(&to.bones).enumerate() {
            if mask.is_none_or(|m| m.get(j).copied().unwrap_or(false)) {
                let mut sum = BoneSum::default();
                sum.add(a, 1.0 - weight);
                sum.add(b, weight);
                *a = sum.finish();
            }
        }
        if mask.is_none() {
            blend_toward(&mut self.properties, &to.properties, weight);
        }
        Ok(())
    }
}

/// An N-way graph blend (Unreal's, ADR-0282 point 1): a weighted sum of local transforms, each
/// quaternion sign-aligned to the running sum, normalized once; weights are not renormalized.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseBlend {
    bones: Vec<BoneSum>,
    properties: PropertyBlend,
}

impl PoseBlend {
    /// An empty blend of poses with `bones` bones.
    pub fn new(bones: usize) -> Self {
        Self {
            bones: vec![BoneSum::default(); bones],
            properties: PropertyBlend::default(),
        }
    }

    /// Adds `weight` of `pose` to the sum.
    pub fn add(&mut self, pose: &Pose, weight: f32) -> Result<(), AnimError> {
        if !weight.is_finite() {
            return Err(AnimError::Weight { weight });
        }
        if pose.bones.len() != self.bones.len() {
            return Err(AnimError::PoseSize {
                expected: self.bones.len(),
                got: pose.bones.len(),
            });
        }
        for (sum, bone) in self.bones.iter_mut().zip(&pose.bones) {
            sum.add(bone, weight);
        }
        self.properties.add(&pose.properties, weight);
        Ok(())
    }

    /// The blended pose: summed translations and scales, normalized rotations (a bone with no
    /// rotation weight keeps its first input's).
    pub fn finish(&self) -> Pose {
        Pose {
            bones: self.bones.iter().map(BoneSum::finish).collect(),
            properties: self.properties.finish(),
        }
    }
}

/// One bone's running weighted sum.
#[derive(Debug, Clone, Copy, PartialEq)]
struct BoneSum {
    translation: Vec3,
    scale: Vec3,
    rotation: Quat,
    /// The first input's rotation, for a sum with no direction.
    first: Option<Quat>,
}

impl Default for BoneSum {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            scale: Vec3::ZERO,
            rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            first: None,
        }
    }
}

impl BoneSum {
    /// Adds `w` of `t`, its rotation flipped into the running sum's hemisphere.
    fn add(&mut self, t: &Transform, w: f32) {
        self.first.get_or_insert(t.rotation);
        self.translation += t.translation * w;
        self.scale += t.scale * w;
        let q = if t.rotation.dot(self.rotation) < 0.0 {
            -t.rotation
        } else {
            t.rotation
        };
        self.rotation += q * w;
    }

    fn finish(&self) -> Transform {
        let rotation = if self.rotation.length_squared() > f32::EPSILON * f32::EPSILON {
            self.rotation.normalize()
        } else {
            self.first.unwrap_or(Quat::IDENTITY)
        };
        Transform {
            translation: self.translation,
            rotation,
            scale: self.scale,
        }
    }
}

/// `base` plus `w` of `shot`'s offset from `reference` (Unreal's additive, ADR-0282 point 7).
///
/// Translation adds `w · (shot − reference)`; rotation is `base · slerp(1, reference⁻¹ · shot, w)`;
/// scale is `base · (1 + w · (shot / reference − 1))` per component (ratio 1 where `reference` is 0).
pub fn add_transform(
    base: &Transform,
    shot: &Transform,
    reference: &Transform,
    w: f32,
) -> Transform {
    let offset = blend_transform(&NO_OFFSET, &offset_from(reference, shot), w);
    Transform {
        translation: base.translation + offset.translation,
        rotation: (base.rotation * offset.rotation).normalize(),
        scale: base.scale * offset.scale,
    }
}

/// An offset that changes nothing: no translation, the identity rotation, a scale ratio of 1.
const NO_OFFSET: Transform = Transform {
    translation: Vec3::ZERO,
    rotation: Quat::IDENTITY,
    scale: Vec3::ONE,
};

/// `to`'s offset from `from`: the translation difference, rotation `from⁻¹ · to`, the scale ratio.
fn offset_from(from: &Transform, to: &Transform) -> Transform {
    Transform {
        translation: to.translation - from.translation,
        rotation: from.rotation.conjugate() * to.rotation,
        scale: scale_ratio(to.scale, from.scale),
    }
}

/// `to / from` per component; 1 where `from` is 0 (no ratio exists, so that axis is left alone).
fn scale_ratio(to: Vec3, from: Vec3) -> Vec3 {
    Vec3::select(from.cmpeq(Vec3::ZERO), Vec3::ONE, to / from)
}

/// `w` of the way from transform `a` to `b`: lerp, shortest-path slerp, lerp (shared with `concordia-rig`, R17).
/// At 0 it is exactly `a` and at 1 exactly `b`, which `slerp` only comes within rounding of.
pub fn blend_transform(a: &Transform, b: &Transform, w: f32) -> Transform {
    if w == 0.0 {
        return *a;
    }
    if w == 1.0 {
        return *b;
    }
    Transform {
        translation: a.translation.lerp(b.translation, w),
        rotation: a.rotation.slerp(b.rotation, w),
        scale: a.scale.lerp(b.scale, w),
    }
}

/// A transform as a matrix: scale, then rotation, then translation.
pub fn transform_matrix(t: &Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(t.scale, t.rotation, t.translation)
}

/// A matrix as a transform (rotation normalized; shear is lost).
pub fn matrix_transform(m: Mat4) -> Transform {
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    Transform {
        translation,
        rotation: rotation.normalize(),
        scale,
    }
}
