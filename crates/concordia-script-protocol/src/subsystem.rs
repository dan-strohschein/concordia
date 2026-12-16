//! Subsystems and lookups (M21 21.32, ADR-0447): Unreal's `UWorldSubsystem` /
//! `UGameInstanceSubsystem` with `GetSubsystem<T>()`, and reading another actor's public state.
//!
//! A subsystem is a component a module declares as a singleton ([`SubsystemDesc`]); the engine
//! keeps exactly one entity with it in the play world. A processor reaches it, or every entity's
//! value of a component, through a *side column* it declares by access name
//! ([`subsystem_access`], [`lookup_access`]): the host fetches it when the processor runs and
//! puts it in the batch next to the query's columns, as entity ids plus one wire column
//! ([`pack_rows`]). Side columns are scheduled like the processor's own reads and writes, so a
//! read is deterministic at any thread count and never a mutable alias.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::save::SAVE_CACHE;
use crate::{ID_BYTES, ProtocolError, TraitDesc, ids_from_bytes, ids_to_bytes};

/// The access-name prefix of a subsystem read or write (`subsystem:GameState`).
pub const SUBSYSTEM_PREFIX: &str = "subsystem:";
/// The access-name prefix of a read of every entity's value (`lookup:Health`).
pub const LOOKUP_PREFIX: &str = "lookup:";
/// The trait name the WIT binding carries [`SubsystemDesc`]s under (its docs are the scope).
pub const SUBSYSTEM_TRAIT: &str = "concordia:subsystem";

/// How long a subsystem lives (Unreal's two scopes).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum SubsystemScope {
    /// One per play world (`UWorldSubsystem`); a scene may author its first value.
    #[default]
    World,
    /// One per play session (`UGameInstanceSubsystem`, Godot's autoloads).
    GameInstance,
}

impl SubsystemScope {
    /// The scope's name in the WIT binding.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::World => "world",
            Self::GameInstance => "game-instance",
        }
    }

    /// The scope named `name` (see [`Self::as_str`]).
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "world" => Some(Self::World),
            "game-instance" => Some(Self::GameInstance),
            _ => None,
        }
    }
}

/// A component a module declares as a subsystem.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SubsystemDesc {
    /// The component (one of the module's own).
    pub component: String,
    /// How long it lives.
    pub scope: SubsystemScope,
}

impl SubsystemDesc {
    /// `T` as a subsystem with `scope`.
    pub fn of<T: Reflect>(scope: SubsystemScope) -> Self {
        Self {
            component: T::type_info().name.to_owned(),
            scope,
        }
    }

    /// `T` as a world subsystem (`UWorldSubsystem`).
    pub fn world<T: Reflect>() -> Self {
        Self::of::<T>(SubsystemScope::World)
    }

    /// `T` as a game-instance subsystem (`UGameInstanceSubsystem`, a Godot autoload).
    pub fn game_instance<T: Reflect>() -> Self {
        Self::of::<T>(SubsystemScope::GameInstance)
    }
}

/// What one name in a processor's `reads` or `writes` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access<'a> {
    /// A component every batch row has.
    Component(&'a str),
    /// The play world's save cache (M21 21.26).
    SaveCache,
    /// A subsystem's one row.
    Subsystem(&'a str),
    /// Every entity's value of a component, by id (read only).
    Lookup(&'a str),
}

impl<'a> Access<'a> {
    /// Parses a declared access name.
    pub fn parse(name: &'a str) -> Self {
        if name == SAVE_CACHE {
            Self::SaveCache
        } else if let Some(component) = name.strip_prefix(SUBSYSTEM_PREFIX) {
            Self::Subsystem(component)
        } else if let Some(component) = name.strip_prefix(LOOKUP_PREFIX) {
            Self::Lookup(component)
        } else {
            Self::Component(name)
        }
    }

    /// Whether it is delivered beside the query's rows (not a query column).
    pub fn is_side(self) -> bool {
        !matches!(self, Self::Component(_))
    }
}

/// The access name of subsystem `component`.
pub fn subsystem_access(component: &str) -> String {
    format!("{SUBSYSTEM_PREFIX}{component}")
}

/// The access name of a lookup of `component`.
pub fn lookup_access(component: &str) -> String {
    format!("{LOOKUP_PREFIX}{component}")
}

/// Packs a side column: the row count, the rows' ids, then the wire column.
pub fn pack_rows(ids: &[EntityId], column: &[u8]) -> Vec<u8> {
    let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(4 + ids.len() * ID_BYTES + column.len());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&ids_to_bytes(ids));
    out.extend_from_slice(column);
    out
}

/// Unpacks a side column into its ids and wire column bytes.
pub fn unpack_rows(bytes: &[u8]) -> Result<(Vec<EntityId>, &[u8]), ProtocolError> {
    let bad = |m: String| ProtocolError::InvalidIds(format!("side column: {m}"));
    let (count, rest) = bytes
        .split_first_chunk::<4>()
        .ok_or_else(|| bad("shorter than its row count".into()))?;
    let count = u32::from_le_bytes(*count) as usize;
    let id_bytes = count
        .checked_mul(ID_BYTES)
        .filter(|n| *n <= rest.len())
        .ok_or_else(|| bad(format!("{count} rows but {} bytes", rest.len())))?;
    let (ids, column) = rest.split_at(id_bytes);
    Ok((ids_from_bytes(ids)?, column))
}

/// `subsystems` as the traits the WIT binding carries them in (one per scope).
pub fn subsystems_as_traits(subsystems: &[SubsystemDesc]) -> Vec<TraitDesc> {
    [SubsystemScope::World, SubsystemScope::GameInstance]
        .into_iter()
        .filter_map(|scope| {
            let components: Vec<String> = subsystems
                .iter()
                .filter(|s| s.scope == scope)
                .map(|s| s.component.clone())
                .collect();
            (!components.is_empty()).then(|| TraitDesc {
                name: SUBSYSTEM_TRAIT.to_owned(),
                docs: scope.as_str().to_owned(),
                components,
                requires: Vec::new(),
            })
        })
        .collect()
}

/// Splits the binding's subsystem traits out of `traits`: the real traits, then the subsystems.
pub fn split_subsystem_traits(
    traits: Vec<TraitDesc>,
) -> Result<(Vec<TraitDesc>, Vec<SubsystemDesc>), ProtocolError> {
    let mut kept = Vec::with_capacity(traits.len());
    let mut subsystems = Vec::new();
    for t in traits {
        if t.name != SUBSYSTEM_TRAIT {
            kept.push(t);
            continue;
        }
        let scope = SubsystemScope::parse(&t.docs).ok_or_else(|| {
            ProtocolError::InvalidDesc(format!("unknown subsystem scope {:?}", t.docs))
        })?;
        subsystems.extend(
            t.components
                .into_iter()
                .map(|component| SubsystemDesc { component, scope }),
        );
    }
    Ok((kept, subsystems))
}

#[cfg(test)]
mod tests;
