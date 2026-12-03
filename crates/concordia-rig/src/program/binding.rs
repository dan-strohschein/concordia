//! What a program binds once and every frame shares: the skeleton, its hierarchy, and the
//! controls' and parameters' slots (12.2).

use concordia_anim::Skeleton;
use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

use crate::format::{ControlValue, Rig, Shape, Space, Value};
use crate::program::RigError;

/// Where a control's value lives, resolved to slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpaceRef {
    /// World space.
    World,
    /// The skeleton's root (component space).
    Root,
    /// Relative to a bone.
    Bone(usize),
    /// Relative to another control.
    Control(usize),
}

/// A control, bound.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ControlSpec {
    pub(crate) name: String,
    pub(crate) kind: ControlValue,
    pub(crate) space: SpaceRef,
    pub(crate) limits: Option<(Value, Value)>,
    pub(crate) initial: Value,
    pub(crate) shape: Option<Shape>,
}

/// A parameter, bound.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParamSpec {
    pub(crate) name: String,
    pub(crate) default: Value,
}

/// The skeleton's topology: children, and each bone's subtree as a span of a preorder walk.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hierarchy {
    pub(crate) children: Vec<Vec<usize>>,
    preorder: Vec<usize>,
    span: Vec<(usize, usize)>,
}

impl Hierarchy {
    fn of(skeleton: &Skeleton) -> Self {
        let n = skeleton.len();
        let mut children = vec![Vec::new(); n];
        let mut roots = Vec::new();
        for (j, joint) in skeleton.joints().iter().enumerate() {
            match joint.parent {
                Some(p) => children[p].push(j),
                None => roots.push(j),
            }
        }
        let mut walk = Walk {
            children: &children,
            preorder: Vec::with_capacity(n),
            span: vec![(0, 0); n],
        };
        for r in roots {
            walk.visit(r);
        }
        let (preorder, span) = (walk.preorder, walk.span);
        Self {
            children,
            preorder,
            span,
        }
    }

    /// Bone `j` and every bone below it.
    pub(crate) fn subtree(&self, j: usize) -> &[usize] {
        let (start, end) = self.span[j];
        &self.preorder[start..end]
    }
}

struct Walk<'a> {
    children: &'a [Vec<usize>],
    preorder: Vec<usize>,
    span: Vec<(usize, usize)>,
}

impl Walk<'_> {
    fn visit(&mut self, j: usize) {
        let start = self.preorder.len();
        self.preorder.push(j);
        for &c in &self.children[j] {
            self.visit(c);
        }
        self.span[j] = (start, self.preorder.len());
    }
}

/// Everything a program binds once; frames share it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Binding {
    pub(crate) skeleton: Skeleton,
    pub(crate) hierarchy: Hierarchy,
    pub(crate) controls: Vec<ControlSpec>,
    pub(crate) params: Vec<ParamSpec>,
}

impl Binding {
    /// Binds `rig`'s controls and parameters (validated) to `skeleton`.
    pub(crate) fn new(rig: &Rig, skeleton: &Skeleton) -> Result<Self, RigError> {
        let names: Vec<&str> = rig.controls.keys().map(String::as_str).collect();
        let controls = rig
            .controls
            .iter()
            .map(|(name, c)| {
                Ok(ControlSpec {
                    name: name.clone(),
                    kind: c.value,
                    space: space_ref(&c.space, skeleton, &names)?,
                    limits: c.limits.map(|l| (l.min, l.max)),
                    initial: c.initial.unwrap_or_else(|| zero(c.value)),
                    shape: c.shape,
                })
            })
            .collect::<Result<_, RigError>>()?;
        let params = rig
            .params
            .iter()
            .map(|(name, v)| ParamSpec {
                name: name.clone(),
                default: *v,
            })
            .collect();
        Ok(Self {
            skeleton: skeleton.clone(),
            hierarchy: Hierarchy::of(skeleton),
            controls,
            params,
        })
    }

    /// The slot of control `name`.
    pub(crate) fn control(&self, name: &str) -> Option<usize> {
        self.controls
            .binary_search_by(|c| c.name.as_str().cmp(name))
            .ok()
    }

    /// The slot of parameter `name`.
    pub(crate) fn param(&self, name: &str) -> Option<usize> {
        self.params
            .binary_search_by(|p| p.name.as_str().cmp(name))
            .ok()
    }

    /// The index of bone `name`.
    pub(crate) fn bone(&self, name: &str) -> Result<usize, RigError> {
        self.skeleton
            .index_of(name)
            .ok_or_else(|| unresolved("bone", name))
    }
}

fn space_ref(space: &Space, skeleton: &Skeleton, controls: &[&str]) -> Result<SpaceRef, RigError> {
    Ok(match space {
        Space::World => SpaceRef::World,
        Space::Root => SpaceRef::Root,
        Space::Bone(b) => {
            SpaceRef::Bone(skeleton.index_of(b).ok_or_else(|| unresolved("bone", b))?)
        }
        Space::Control(c) => SpaceRef::Control(
            controls
                .binary_search(&c.as_str())
                .map_err(|_| unresolved("control", c))?,
        ),
    })
}

pub(crate) fn unresolved(what: &'static str, name: &str) -> RigError {
    RigError::Unresolved {
        what,
        name: name.to_owned(),
    }
}

/// The value of `kind` that changes nothing: identity or zero.
pub(crate) fn zero(kind: ControlValue) -> Value {
    match kind {
        ControlValue::Transform => Value::Transform(Transform::default()),
        ControlValue::Vec3 => Value::Vec3(Vec3::ZERO),
        ControlValue::Rotation => Value::Rotation(Quat::IDENTITY),
        ControlValue::F32 => Value::F32(0.0),
        ControlValue::Bool => Value::Bool(false),
    }
}
