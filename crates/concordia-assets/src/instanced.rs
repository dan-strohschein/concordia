//! `InstancedMesh` (M21 21.11): many copies of one mesh drawn with one material, Unreal's
//! Instanced Static Mesh (and its hierarchical, clustered form) and Godot's `MultiMesh`. Each
//! instance has a transform relative to the entity, a colour (multiplying the vertex colour)
//! and four numbers of custom data (the material reads them as `input.instance_custom`, as an
//! entity's `MaterialParams.custom`). Edits keep a journal so the renderer receives only the
//! changed range.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use serde::{Deserialize, Serialize};

use crate::{AssetRef, MeshRenderer, Mobility};

/// The most instances one component holds.
pub const MAX_INSTANCES: usize = 1 << 20;

/// Edits the journal remembers; an older stamp gets the whole buffer again.
const JOURNAL_LEN: usize = 64;

/// One copy of the mesh.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "MeshInstance")]
#[serde(deny_unknown_fields)]
pub struct MeshInstance {
    /// Placement relative to the entity.
    pub transform: Transform,
    /// Linear colour multiplying the vertex colour (Godot's instance colour).
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub color: [f32; 4],
    /// Custom data the material reads with `input.instance_custom`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub custom: [f32; 4],
}

fn white() -> [f32; 4] {
    [1.0; 4]
}

fn is_white(c: &[f32; 4]) -> bool {
    *c == [1.0; 4]
}

fn is_zero(c: &[f32; 4]) -> bool {
    *c == [0.0; 4]
}

fn yes() -> bool {
    true
}

impl Default for MeshInstance {
    fn default() -> Self {
        Self::at(Transform::default())
    }
}

impl MeshInstance {
    /// An instance at `transform`, white, without custom data.
    pub fn at(transform: Transform) -> Self {
        Self {
            transform,
            color: white(),
            custom: [0.0; 4],
        }
    }

    /// Its matrix relative to the entity.
    pub fn matrix(&self) -> Mat4 {
        let t = &self.transform;
        Mat4::from_scale_rotation_translation(t.scale, t.rotation.normalize(), t.translation)
    }

    /// Whether every number is finite (and the rotation not zero).
    pub fn is_finite(&self) -> bool {
        let t = &self.transform;
        t.translation.is_finite()
            && t.scale.is_finite()
            && t.rotation.is_finite()
            && t.rotation.length_squared() > 0.0
            && self.color.iter().chain(&self.custom).all(|x| x.is_finite())
    }
}

/// Why an instance edit was refused (nothing changed).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum InstanceError {
    /// A number is NaN or infinite (or a rotation is zero).
    #[error("instance {index}: a NaN, infinite or zero-rotation value")]
    NotFinite {
        /// The instance's index in the edit.
        index: usize,
    },
    /// The range is past the end.
    #[error("instances {first}..{end} are past the last ({len} instances)")]
    OutOfRange {
        /// The first.
        first: usize,
        /// One past the last.
        end: usize,
        /// How many there are.
        len: usize,
    },
    /// The edit would hold more than [`MAX_INSTANCES`].
    #[error("{len} instances is more than the {MAX_INSTANCES} a component holds")]
    TooMany {
        /// The count it would reach.
        len: usize,
    },
}

/// Which edits a receiver has seen: the journal's identity and its revision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct InstanceStamp {
    epoch: u64,
    revision: u64,
}

/// The edit journal of one component value (not saved). Each value has its own: a new, cloned
/// or loaded value starts a journal of its own, so a receiver of another value's edits gets
/// everything again. It never makes two components differ.
#[derive(Debug)]
pub struct InstanceEdits {
    stamp: InstanceStamp,
    /// (revision, changed range), oldest first.
    log: VecDeque<(u64, Range<u32>)>,
}

impl Default for InstanceEdits {
    fn default() -> Self {
        static EPOCHS: AtomicU64 = AtomicU64::new(1);
        Self {
            stamp: InstanceStamp {
                epoch: EPOCHS.fetch_add(1, Ordering::Relaxed),
                revision: 0,
            },
            log: VecDeque::new(),
        }
    }
}

impl Clone for InstanceEdits {
    /// A journal of its own (the copy's edits are not the original's).
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for InstanceEdits {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl InstanceEdits {
    /// The stamp after the last edit.
    pub fn stamp(&self) -> InstanceStamp {
        self.stamp
    }

    /// The range changed since `seen` (empty: nothing), or `None` when the journal can't tell
    /// (another value, or edits it has forgotten): send everything.
    pub fn since(&self, seen: InstanceStamp) -> Option<Range<u32>> {
        if seen.epoch != self.stamp.epoch || seen.revision > self.stamp.revision {
            return None;
        }
        if seen.revision == self.stamp.revision {
            return Some(0..0);
        }
        let first_kept = self.log.front().map_or(u64::MAX, |(r, _)| *r);
        if first_kept > seen.revision + 1 {
            return None;
        }
        self.log
            .iter()
            .filter(|(r, _)| *r > seen.revision)
            .map(|(_, range)| range.clone())
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
    }

    /// Notes an edit of `range`.
    fn record(&mut self, range: Range<u32>) {
        self.stamp.revision += 1;
        self.log.push_back((self.stamp.revision, range));
        if self.log.len() > JOURNAL_LEN {
            self.log.pop_front();
        }
    }
}

/// Draws its mesh once per instance with one material (read by the renderer and the path
/// tracers; culled per instance and per cluster of instances).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default)]
#[serde(deny_unknown_fields)]
pub struct InstancedMesh {
    /// The mesh.
    pub mesh: AssetRef,
    /// The material.
    pub material: AssetRef,
    /// Casts shadows.
    #[serde(default = "yes")]
    pub cast_shadows: bool,
    /// The shadow cache's hint.
    #[serde(default)]
    pub mobility: Mobility,
    /// The instances.
    #[serde(default)]
    pub instances: Vec<MeshInstance>,
    /// How many of the first instances are drawn (Godot's `visible_instance_count`; none: all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<u32>,
    /// What changed lately (not saved).
    #[serde(skip)]
    pub edits: InstanceEdits,
}

impl Default for InstancedMesh {
    /// The built-in cube with the default material and no instances.
    fn default() -> Self {
        let r = MeshRenderer::default();
        Self::new(r.mesh, r.material, Vec::new())
    }
}

impl InstancedMesh {
    /// `instances` of `mesh` drawn with `material`, casting shadows.
    pub fn new(mesh: AssetRef, material: AssetRef, instances: Vec<MeshInstance>) -> Self {
        Self {
            mesh,
            material,
            cast_shadows: true,
            mobility: Mobility::Auto,
            instances,
            visible: None,
            edits: InstanceEdits::default(),
        }
    }

    /// The instances drawn: the first `visible` (all without a limit).
    pub fn drawn(&self) -> &[MeshInstance] {
        let n = self.visible.map_or(self.instances.len(), |v| {
            (v as usize).min(self.instances.len())
        });
        &self.instances[..n]
    }

    /// Checks the count and that every number is finite.
    pub fn validate(&self) -> Result<(), InstanceError> {
        check_count(self.instances.len())?;
        check_finite(&self.instances, 0)
    }

    /// Appends `added`; returns their range.
    pub fn add(&mut self, added: &[MeshInstance]) -> Result<Range<u32>, InstanceError> {
        let start = self.instances.len();
        check_count(start + added.len())?;
        check_finite(added, 0)?;
        self.instances.extend_from_slice(added);
        let range = start as u32..self.instances.len() as u32;
        self.edits.record(range.clone());
        Ok(range)
    }

    /// Replaces the instances from `first` with `values`.
    pub fn set(&mut self, first: u32, values: &[MeshInstance]) -> Result<(), InstanceError> {
        let range = self.range(first, values.len())?;
        check_finite(values, 0)?;
        self.instances[range.clone()].copy_from_slice(values);
        self.edits.record(range.start as u32..range.end as u32);
        Ok(())
    }

    /// Removes `count` instances from `first` (later ones move down).
    pub fn remove(&mut self, first: u32, count: u32) -> Result<(), InstanceError> {
        let range = self.range(first, count as usize)?;
        let len = self.instances.len() as u32;
        self.instances.drain(range);
        self.edits.record(first..len);
        Ok(())
    }

    /// Removes every instance.
    pub fn clear(&mut self) {
        let len = self.instances.len() as u32;
        self.instances.clear();
        self.edits.record(0..len);
    }

    /// Sets how many of the first instances are drawn (none: all).
    pub fn set_visible(&mut self, visible: Option<u32>) {
        self.visible = visible;
        let len = self.instances.len() as u32;
        self.edits.record(len..len);
    }

    fn range(&self, first: u32, count: usize) -> Result<Range<usize>, InstanceError> {
        let (first, len) = (first as usize, self.instances.len());
        match first.checked_add(count).filter(|end| *end <= len) {
            Some(end) => Ok(first..end),
            None => Err(InstanceError::OutOfRange {
                first,
                end: first.saturating_add(count),
                len,
            }),
        }
    }
}

fn check_count(len: usize) -> Result<(), InstanceError> {
    match len <= MAX_INSTANCES {
        true => Ok(()),
        false => Err(InstanceError::TooMany { len }),
    }
}

fn check_finite(items: &[MeshInstance], offset: usize) -> Result<(), InstanceError> {
    match items.iter().position(|i| !i.is_finite()) {
        None => Ok(()),
        Some(i) => Err(InstanceError::NotFinite { index: offset + i }),
    }
}

/// The seed of instance `index` of the entity whose UUID is `entity` (its `object_random`; the
/// renderer and the path tracers agree on it).
pub fn instance_seed(entity: u128, index: u32) -> u128 {
    entity ^ (u128::from(index) + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835)
}

/// An instance from a translation, rotation and scale.
pub fn instance_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> MeshInstance {
    MeshInstance::at(Transform {
        translation,
        rotation,
        scale,
    })
}
