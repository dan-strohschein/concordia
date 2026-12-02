//! A skin for [`super::write_glb_model`]: joints as named nodes with rest TRS, parents before
//! children, and their inverse bind matrices.

use std::collections::BTreeSet;

use glam::{DMat4, DQuat, DVec3};

use crate::error::GenError;

/// The mesh node's name, which no joint may take (node names must stay unique).
pub(crate) const MESH_NODE: &str = "mesh";

/// The 4 × 4 identity, column-major.
const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// One joint: a named node with its rest transform relative to its parent joint.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbJoint {
    /// Unique bone name (clips bind by it).
    pub name: String,
    /// Parent joint index; it must come before this joint.
    pub parent: Option<usize>,
    /// Rest translation.
    pub translation: [f32; 3],
    /// Rest rotation (unit quaternion, xyzw).
    pub rotation: [f32; 4],
    /// Rest scale.
    pub scale: [f32; 3],
    /// Model space → joint space at bind time, column-major.
    pub inverse_bind: [f32; 16],
}

impl GlbJoint {
    /// A joint at `translation` with no rotation, unit scale and an identity inverse bind.
    pub fn new(name: &str, parent: Option<usize>, translation: [f32; 3]) -> Self {
        Self {
            name: name.to_owned(),
            parent,
            translation,
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            inverse_bind: IDENTITY,
        }
    }

    /// The rest transform relative to the parent, in `f64` (scalar, so every platform agrees).
    fn local(&self) -> DMat4 {
        let [x, y, z, w] = self.rotation.map(f64::from);
        DMat4::from_scale_rotation_translation(
            DVec3::from_array(self.scale.map(f64::from)),
            DQuat::from_xyzw(x, y, z, w),
            DVec3::from_array(self.translation.map(f64::from)),
        )
    }
}

/// A validated skin: at least one joint, unique names, parents before children.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbSkin {
    /// The joints, parents first; vertex joint indices refer to them.
    pub joints: Vec<GlbJoint>,
}

impl GlbSkin {
    /// Checks `joints` (names, parents, finite unit transforms) and keeps their inverse binds.
    pub fn new(joints: Vec<GlbJoint>) -> Result<Self, GenError> {
        let skin = Self { joints };
        skin.validate()?;
        Ok(skin)
    }

    /// [`GlbSkin::new`] with each inverse bind set to the inverse of its joint's rest model matrix.
    pub fn with_rest_inverse_binds(joints: Vec<GlbJoint>) -> Result<Self, GenError> {
        let mut skin = Self::new(joints)?;
        let models = skin.rest_models();
        for (joint, model) in skin.joints.iter_mut().zip(models) {
            joint.inverse_bind = model.inverse().to_cols_array().map(|v| v as f32);
        }
        Ok(skin)
    }

    /// Each joint's rest matrix in model space (the parent's times its own local).
    pub fn rest_models(&self) -> Vec<DMat4> {
        let mut models: Vec<DMat4> = Vec::with_capacity(self.joints.len());
        for joint in &self.joints {
            let parent = joint.parent.map_or(DMat4::IDENTITY, |p| models[p]);
            models.push(parent * joint.local());
        }
        models
    }

    /// Checks every invariant [`GlbSkin::new`] promises.
    pub(crate) fn validate(&self) -> Result<(), GenError> {
        if self.joints.is_empty() || self.joints.len() > usize::from(u16::MAX) {
            return Err(GenError::invalid(
                "joints",
                format!("{} joints; a skin needs 1 to 65535", self.joints.len()),
            ));
        }
        let mut names = BTreeSet::new();
        for (i, joint) in self.joints.iter().enumerate() {
            check_joint(i, joint)?;
            if !names.insert(joint.name.as_str()) {
                return Err(GenError::invalid(
                    "joints",
                    format!("two joints are named {:?}", joint.name),
                ));
            }
        }
        Ok(())
    }
}

/// Joint `i`'s name, parent and transform.
fn check_joint(i: usize, joint: &GlbJoint) -> Result<(), GenError> {
    let bad = |reason: String| Err(GenError::invalid("joints", reason));
    if joint.name.is_empty() || joint.name == MESH_NODE {
        return bad(format!(
            "joint {i}: the name {:?} is empty or the mesh node's",
            joint.name
        ));
    }
    if joint.parent.is_some_and(|p| p >= i) {
        return bad(format!(
            "joint {i} ({}): its parent must come before it",
            joint.name
        ));
    }
    let finite = joint
        .translation
        .iter()
        .chain(&joint.rotation)
        .chain(&joint.scale)
        .chain(&joint.inverse_bind)
        .all(|v| v.is_finite());
    let length: f32 = joint.rotation.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !finite || (length - 1.0).abs() > 1e-4 || joint.scale.contains(&0.0) {
        return bad(format!(
            "joint {i} ({}): its transform must be finite, with a unit rotation and no zero scale",
            joint.name
        ));
    }
    Ok(())
}
