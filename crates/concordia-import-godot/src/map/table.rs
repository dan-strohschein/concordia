//! The node table (`mappings/nodes.ron`): which Godot types map, to what, through which
//! mapper, and which properties those mappers read.

use std::collections::{BTreeMap, BTreeSet};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The table shipped with the crate.
const STANDARD: &str = include_str!("../../mappings/nodes.ron");

/// How far a type maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum MapStatus {
    /// Everything the type carries maps.
    Mapped,
    /// Some properties map; the rest are reported.
    Partial,
    /// Nothing maps yet: nodes become entities and their data is reported.
    Unmapped,
}

/// Where a type's components go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum MapTarget {
    /// The node itself.
    #[default]
    Node,
    /// The node's parent (collision shapes add colliders to their body).
    Parent,
}

/// One Godot class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NodeEntry {
    /// The Godot class name.
    pub godot_type: String,
    /// The base class entry whose properties and mapper also apply.
    #[serde(default)]
    pub inherits: Option<String>,
    /// A base class no scene instantiates.
    #[serde(default)]
    pub abstract_class: bool,
    /// The registered mapper that reads this class's properties.
    #[serde(default)]
    pub mapper: Option<String>,
    /// Interchange component kinds a node of this type gets (`IxComponent::kind`).
    pub components: Vec<String>,
    /// Where the components go.
    #[serde(default)]
    pub target: MapTarget,
    /// Every property the mappers read (a trailing `*` matches any suffix), with what it maps to.
    pub property_map: BTreeMap<String, String>,
    /// How far it maps.
    pub status: MapStatus,
    /// Notes for people and agents.
    pub notes: String,
}

/// The parsed table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NodeTable {
    /// Format version.
    pub version: u32,
    /// The entries.
    pub nodes: Vec<NodeEntry>,
}

/// Why a table is unusable.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TableError {
    /// The text is not a table.
    #[error("node table: {0}")]
    Parse(String),
    /// A type is listed twice.
    #[error("node table: {0} is listed twice")]
    Duplicate(String),
    /// A base class is not in the table.
    #[error("node table: {child} inherits {base}, which is not listed")]
    UnknownBase {
        /// The entry.
        child: String,
        /// Its missing base.
        base: String,
    },
    /// The inheritance chain loops.
    #[error("node table: {0}'s inheritance loops")]
    Cycle(String),
}

impl NodeTable {
    /// The table shipped with the crate (`mappings/nodes.ron`).
    pub fn standard() -> Result<Self, TableError> {
        Self::parse(STANDARD)
    }

    /// Parses and checks a table.
    pub fn parse(text: &str) -> Result<Self, TableError> {
        let table: Self =
            concordia_scene::read_document(text).map_err(|e| TableError::Parse(e.to_string()))?;
        table.check()?;
        Ok(table)
    }

    /// Adds entries (5.5 and 5.6 extend the standard table); a later entry replaces one of the
    /// same type.
    pub fn extend(
        &mut self,
        entries: impl IntoIterator<Item = NodeEntry>,
    ) -> Result<(), TableError> {
        for e in entries {
            self.nodes.retain(|n| n.godot_type != e.godot_type);
            self.nodes.push(e);
        }
        self.check()
    }

    fn check(&self) -> Result<(), TableError> {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for e in &self.nodes {
            if !seen.insert(e.godot_type.as_str()) {
                return Err(TableError::Duplicate(e.godot_type.clone()));
            }
        }
        for e in &self.nodes {
            self.chain(&e.godot_type)?;
        }
        Ok(())
    }

    /// The entry for `godot_type`.
    pub fn get(&self, godot_type: &str) -> Option<&NodeEntry> {
        self.nodes.iter().find(|n| n.godot_type == godot_type)
    }

    /// `godot_type`'s entry and its bases, base first (empty if it is not listed).
    pub fn chain(&self, godot_type: &str) -> Result<Vec<&NodeEntry>, TableError> {
        let mut out = Vec::new();
        let mut at = self.get(godot_type);
        while let Some(e) = at {
            if out
                .iter()
                .any(|o: &&NodeEntry| o.godot_type == e.godot_type)
            {
                return Err(TableError::Cycle(godot_type.to_owned()));
            }
            out.push(e);
            at = match &e.inherits {
                Some(base) => Some(self.get(base).ok_or_else(|| TableError::UnknownBase {
                    child: e.godot_type.clone(),
                    base: base.clone(),
                })?),
                None => None,
            };
        }
        out.reverse();
        Ok(out)
    }
}

/// Whether `key` is named by `property_map` (a pattern ending in `*` matches any suffix).
pub fn names_property(property_map: &BTreeMap<String, String>, key: &str) -> bool {
    property_map.keys().any(|p| match p.strip_suffix('*') {
        Some(prefix) => key.starts_with(prefix),
        None => p == key,
    })
}
