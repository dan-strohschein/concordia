//! Spawning a prefab or scene by path from a script (M21 21.41, ADR-0456): Unreal's `SpawnActor`
//! of a Blueprint class by its soft class path, deferred (`SpawnActorDeferred` …
//! `FinishSpawning`: values the script sets before the spawn finishes win over the class's), with
//! a transform and an owner; Godot's `load("res://x.tscn").instantiate()`, `add_child` and the
//! instance's properties set before it enters the tree.
//!
//! A run spawns the root as an ordinary spawn (so it is the run's `pending(n)`, usable at once
//! and reservable), then names it in a [`PrefabSpawn`]; at the end of the phase the host fills the
//! root from the prefab, spawns the rest of the hierarchy, places it and applies the overrides.

use concordia_core::math::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::{Target, Value};

/// Longest prefab reference, in bytes.
pub const PREFAB_REF_MAX: usize = 1024;

/// Most overrides one spawn carries.
pub const OVERRIDES_MAX: usize = 256;

/// Where a spawned prefab's root goes, relative to its parent (or the world).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpawnTransform {
    /// Position in metres.
    pub translation: Vec3,
    /// Orientation (normalized when applied).
    pub rotation: Quat,
    /// Per-axis scale.
    pub scale: Vec3,
}

impl SpawnTransform {
    /// At `translation`, unrotated and unscaled.
    pub fn at(translation: Vec3) -> Self {
        Self {
            translation,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    /// Finite parts, a rotation that normalizes and a scale with no zero axis.
    pub fn check(&self) -> Result<(), String> {
        let finite = self.translation.is_finite() && self.rotation.is_finite();
        let turns = self.rotation.length_squared() > 1e-12;
        let scales = self.scale.is_finite() && self.scale.abs().min_element() > 0.0;
        match finite && turns && scales {
            true => Ok(()),
            false => Err(format!(
                "a spawn transform needs finite parts, a non-zero rotation and a scale with no \
                 zero axis, got {self:?}"
            )),
        }
    }
}

/// A component value for one node of the prefab, applied after the prefab's own values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefabOverride {
    /// The node: names (`Name`) below the root joined by `/`; empty is the root.
    pub node: String,
    /// The value (a one-row wire column, as `Spawn` carries).
    pub value: Value,
}

/// Fills `root` from a prefab and spawns the rest of its hierarchy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrefabSpawn {
    /// The entity the prefab's root becomes: the run's spawn (`pending(n)`) or an existing one.
    /// Components it already has when the spawn applies are kept (the deferred-spawn rule).
    pub root: Target,
    /// The prefab or scene: the path it was imported from (`res://enemies/bat.tscn`) or its
    /// project path (`port/scenes/bat.scene.ron`, `….prefab.ron`).
    pub prefab: String,
    /// The root's transform (default: the prefab's own); other top-level entities follow it.
    pub transform: Option<SpawnTransform>,
    /// The root's parent (default: none, or the root's own `Parent` if the run gave it one).
    pub parent: Option<Target>,
    /// Values for the prefab's nodes, applied last.
    pub overrides: Vec<PrefabOverride>,
}

impl PrefabSpawn {
    /// A spawn of `prefab` into `root` with no transform, parent or overrides.
    pub fn new(root: Target, prefab: impl Into<String>) -> Self {
        Self {
            root,
            prefab: prefab.into(),
            transform: None,
            parent: None,
            overrides: Vec::new(),
        }
    }

    /// Checks the reference, the transform and the overrides' node paths and types.
    pub fn check(&self) -> Result<(), String> {
        let reference = self.prefab.trim();
        if reference.is_empty() || self.prefab.len() > PREFAB_REF_MAX {
            return Err(format!(
                "a prefab reference needs 1 to {PREFAB_REF_MAX} bytes, got {:?}",
                self.prefab
            ));
        }
        if let Some(t) = &self.transform {
            t.check()?;
        }
        if self.overrides.len() > OVERRIDES_MAX {
            return Err(format!(
                "a prefab spawn carries at most {OVERRIDES_MAX} overrides, got {}",
                self.overrides.len()
            ));
        }
        self.overrides.iter().try_for_each(check_override)
    }
}

/// A node path of non-empty names (no `..`) and a named value.
fn check_override(o: &PrefabOverride) -> Result<(), String> {
    let bad_part = o
        .node
        .split('/')
        .any(|part| part.is_empty() || part == "..");
    if !o.node.is_empty() && bad_part {
        return Err(format!(
            "override node {:?}: names below the root joined by `/` (empty is the root)",
            o.node
        ));
    }
    match o.value.name.trim().is_empty() {
        true => Err(format!("override on {:?} names no component", o.node)),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(name: &str) -> Value {
        Value {
            name: name.into(),
            data: Vec::new(),
        }
    }

    #[test]
    fn spawns_are_checked() {
        let ok = PrefabSpawn {
            transform: Some(SpawnTransform::at(Vec3::X)),
            overrides: vec![
                PrefabOverride {
                    node: String::new(),
                    value: value("Name"),
                },
                PrefabOverride {
                    node: "Body/Mesh".into(),
                    value: value("Name"),
                },
            ],
            ..PrefabSpawn::new(Target::Pending(0), "res://a.tscn")
        };
        assert!(ok.check().is_ok());
        let bad = [
            PrefabSpawn::new(Target::Pending(0), " "),
            PrefabSpawn {
                transform: Some(SpawnTransform {
                    scale: Vec3::new(1.0, 0.0, 1.0),
                    ..SpawnTransform::at(Vec3::ZERO)
                }),
                ..ok.clone()
            },
            PrefabSpawn {
                transform: Some(SpawnTransform::at(Vec3::NAN)),
                ..ok.clone()
            },
            PrefabSpawn {
                overrides: vec![PrefabOverride {
                    node: "a//b".into(),
                    value: value("Name"),
                }],
                ..ok.clone()
            },
            PrefabSpawn {
                overrides: vec![PrefabOverride {
                    node: "../x".into(),
                    value: value("Name"),
                }],
                ..ok.clone()
            },
            PrefabSpawn {
                overrides: vec![PrefabOverride {
                    node: String::new(),
                    value: value(""),
                }],
                ..ok.clone()
            },
        ];
        for spawn in bad {
            assert!(spawn.check().is_err(), "{spawn:?}");
        }
    }
}
