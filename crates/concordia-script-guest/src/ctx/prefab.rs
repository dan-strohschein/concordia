//! Spawning prefabs and scenes by path (M21 21.41, ADR-0456): Unreal's `SpawnActor` of a soft
//! class path with a transform, deferred so values set before it finishes win
//! (`SpawnActorDeferred` … `FinishSpawning`); Godot's `load("res://x.tscn").instantiate()`, its
//! properties set, then `add_child`. The whole hierarchy spawns at the end of the phase; the root
//! is this run's spawn, so its target is usable at once (parent, insert, signal).

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::Serialize;

use concordia_script_protocol::prefab::{PrefabOverride, PrefabSpawn, SpawnTransform};
use concordia_script_protocol::{Command, Target};

use super::{RunCtx, value};

/// How a prefab spawns: where, under what, and with which values.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpawnOptions {
    /// The root's transform (default: the prefab's own).
    pub transform: Option<SpawnTransform>,
    /// The root's parent (Godot's `add_child`; default: none).
    pub parent: Option<Target>,
    /// Values for the prefab's nodes, applied after its own.
    pub overrides: Vec<PrefabOverride>,
}

impl SpawnOptions {
    /// Places the root at `transform`.
    pub fn at(mut self, transform: SpawnTransform) -> Self {
        self.transform = Some(transform);
        self
    }

    /// Parents the root under `parent` (an entity or a spawn of this run).
    pub fn under(mut self, parent: impl Into<Target>) -> Self {
        self.parent = Some(parent.into());
        self
    }

    /// Sets component `T` on the node at `node` (names below the root joined by `/`; empty is the
    /// root).
    pub fn set<T: Reflect + Serialize>(
        mut self,
        node: &str,
        component: &T,
    ) -> Result<Self, String> {
        self.overrides.push(PrefabOverride {
            node: node.to_owned(),
            value: value(component)?,
        });
        Ok(self)
    }
}

impl RunCtx<'_> {
    /// Spawns the prefab, scene or imported model `prefab` names (its `res://` path or project
    /// path) where it was authored; returns the root's pending target.
    pub fn spawn_prefab(&mut self, prefab: &str) -> Result<Target, String> {
        self.spawn_prefab_with(prefab, SpawnOptions::default())
    }

    /// [`RunCtx::spawn_prefab`] with a transform, a parent and overrides. Components inserted on
    /// the root in this run before the spawn applies are kept over the prefab's.
    pub fn spawn_prefab_with(
        &mut self,
        prefab: &str,
        options: SpawnOptions,
    ) -> Result<Target, String> {
        let spawn = PrefabSpawn {
            root: Target::Pending(self.spawns),
            prefab: prefab.to_owned(),
            transform: options.transform,
            parent: options.parent,
            overrides: options.overrides,
        };
        spawn.check()?;
        let root = self.spawn(Vec::new());
        debug_assert_eq!(root, spawn.root);
        self.out
            .commands
            .push(Command::SpawnPrefab(Box::new(spawn)));
        Ok(root)
    }

    /// [`RunCtx::spawn_prefab_with`] returning the root's id now (Unreal's `SpawnActor`; M21
    /// 21.38's id reservation): the module can store it this run (a weapon controller's weapon).
    pub fn spawn_prefab_actor(
        &mut self,
        prefab: &str,
        options: SpawnOptions,
    ) -> Result<EntityId, String> {
        let root = self.spawn_prefab_with(prefab, options)?;
        Ok(self.reserve(root))
    }
}
