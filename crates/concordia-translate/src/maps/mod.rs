//! The map tables (`maps/godot-api.map.ron`, `maps/idioms.ron`): how Godot APIs and GDScript
//! idioms translate, each entry checked against the reflection registry and the WIT world
//! ([`validate`]); and the Unreal K2 map (`maps/unreal-k2.map.ron`, [`K2Map`]), checked against
//! the graph node library ([`validate_k2`]).

mod examples;
mod k2;
mod validate;
mod wit;

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;

pub use examples::examples_markdown;
pub use k2::{Confidence, K2Entry, K2Kind, K2Map, K2Pin, MEMBER, validate_k2};
pub use validate::{MapProblem, validate};
pub use wit::WitWorld;

/// The Godot API map's text.
const API_MAP: &str = include_str!("../../maps/godot-api.map.ron");
/// The idiom map's text.
const IDIOMS: &str = include_str!("../../maps/idioms.ron");

/// How well a Godot API maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ApiStatus {
    /// The engine has it; translate by the rule.
    Mapped,
    /// The engine covers part of it; the notes say what's missing.
    Partial,
    /// No engine equivalent yet; the notes say what to do.
    Unmapped,
    /// Not a known API (structure output only; never valid in a map).
    Unresolved,
    /// A call into the project's own scripts (structure output only; never valid in a map).
    Project,
}

/// What kind of member an entry is (`ByName` resolution matches methods only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum MemberKind {
    /// A method or constructor.
    #[default]
    Method,
    /// A property, read or written.
    Property,
    /// A signal.
    Signal,
}

impl MemberKind {
    fn is_method(&self) -> bool {
        *self == Self::Method
    }
}

/// What an entry translates to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum EngineTarget {
    /// A registered component, resource or signal type (`Name` or `Name.field`).
    Component(String),
    /// A name in the gameplay WIT world (`command.despawn`, `tick-context.dt`).
    Wit(String),
    /// A Rust item outside the registry (`concordia_translate_harness::GodotRng`); not checked.
    Rust(String),
}

/// One Godot API and its translation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ApiEntry {
    /// `Class.member` (`@GlobalScope.clampi`, `Signal.connect`).
    pub godot: String,
    /// How well it maps.
    pub status: ApiStatus,
    /// Method (the default), property or signal.
    #[serde(default, skip_serializing_if = "MemberKind::is_method")]
    pub member: MemberKind,
    /// What it maps to.
    #[serde(default)]
    pub engine: Vec<EngineTarget>,
    /// The idiom it follows (`maps/idioms.ron`), if any.
    #[serde(default)]
    pub idiom: Option<String>,
    /// How to translate it.
    pub rule: String,
    /// Caveats and differences.
    #[serde(default)]
    pub notes: String,
    /// A Rust example (compiled as a doc test).
    #[serde(default)]
    pub example: Option<String>,
}

/// The Godot API map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ApiMap {
    /// Format version (1).
    pub version: u32,
    /// Godot classes the map knows, with their parent ("" for a root).
    pub classes: BTreeMap<String, String>,
    /// Godot's built-in Variant types among `classes` (they translate to Rust std and glam).
    #[serde(default)]
    pub variants: Vec<String>,
    /// The entries.
    pub entries: Vec<ApiEntry>,
}

impl ApiMap {
    /// The entry for `Class.member`.
    pub fn entry(&self, key: &str) -> Option<&ApiEntry> {
        self.entries.iter().find(|e| e.godot == key)
    }

    /// Whether `name` is a Godot class the map knows.
    pub fn is_class(&self, name: &str) -> bool {
        self.classes.contains_key(name)
    }

    /// `class` and its ancestors, nearest first (stops at an unknown class or a cycle).
    pub fn ancestors(&self, class: &str) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let mut at = self.classes.get_key_value(class).map(|(k, _)| k.as_str());
        while let Some(c) = at {
            if out.contains(&c) {
                break;
            }
            out.push(c);
            at = self
                .classes
                .get(c)
                .filter(|p| !p.is_empty())
                .and_then(|p| self.classes.get_key_value(p.as_str()))
                .map(|(k, _)| k.as_str());
        }
        out
    }

    /// The entry for `member` on `class` or its nearest ancestor.
    pub fn resolve_member(&self, class: &str, member: &str) -> Option<&ApiEntry> {
        self.ancestors(class)
            .into_iter()
            .find_map(|c| self.entry(&format!("{c}.{member}")))
    }

    /// Whether `class` is one of Godot's built-in Variant types (`Array`, `Vector3`).
    pub fn is_variant(&self, class: &str) -> bool {
        self.variants.iter().any(|v| v == class)
    }

    /// Entries for `member` on any class (global functions excluded).
    pub fn by_member(&self, member: &str) -> Vec<&ApiEntry> {
        self.entries
            .iter()
            .filter(|e| !e.godot.starts_with('@'))
            .filter(|e| e.godot.rsplit_once('.').is_some_and(|(_, m)| m == member))
            .collect()
    }

    /// The entry a call to `member` on an unknown receiver may take: the only entry by that
    /// name, if it is a method of an engine class (a Variant type's member, or a property, could
    /// be any receiver's).
    pub fn method_by_name(&self, member: &str) -> Option<&ApiEntry> {
        match self.by_member(member).as_slice() {
            [e] if e.member == MemberKind::Method && !self.is_variant(class_of(&e.godot)) => {
                Some(e)
            }
            _ => None,
        }
    }

    /// The global function `name` (`@GlobalScope`, then `@GDScript`).
    pub fn global(&self, name: &str) -> Option<&ApiEntry> {
        GLOBALS
            .iter()
            .find_map(|g| self.entry(&format!("{g}.{name}")))
    }
}

/// Global pseudo-classes searched for bare calls, in order.
pub const GLOBALS: [&str; 2] = ["@GlobalScope", "@GDScript"];

/// The class part of a `Class.member` key.
pub fn class_of(key: &str) -> &str {
    key.rsplit_once('.').map_or(key, |(c, _)| c)
}

/// One GDScript idiom and its translation rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Idiom {
    /// Key (`await_timer`).
    pub key: String,
    /// The GDScript pattern.
    pub godot: String,
    /// How to translate it.
    pub rule: String,
    /// What it maps to.
    #[serde(default)]
    pub engine: Vec<EngineTarget>,
    /// A Rust example (compiled as a doc test).
    #[serde(default)]
    pub example: Option<String>,
}

/// The idiom map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IdiomMap {
    /// Format version (1).
    pub version: u32,
    /// The idioms.
    pub idioms: Vec<Idiom>,
}

impl IdiomMap {
    /// The idiom with `key`.
    pub fn get(&self, key: &str) -> Option<&Idiom> {
        self.idioms.iter().find(|i| i.key == key)
    }
}

/// Both tables.
#[derive(Debug, Clone, PartialEq)]
pub struct Maps {
    /// The Godot API map.
    pub api: ApiMap,
    /// The idiom map.
    pub idioms: IdiomMap,
}

impl Maps {
    /// The tables shipped in `maps/`.
    pub fn builtin() -> Result<Self, TranslateError> {
        Self::parse(API_MAP, IDIOMS)
    }

    /// Tables from their texts.
    pub fn parse(api: &str, idioms: &str) -> Result<Self, TranslateError> {
        let map_error = |file: &str, e: concordia_scene::SceneError| TranslateError::Map {
            file: file.into(),
            message: e.to_string(),
        };
        Ok(Self {
            api: concordia_scene::read_document(api)
                .map_err(|e| map_error("godot-api.map.ron", e))?,
            idioms: concordia_scene::read_document(idioms)
                .map_err(|e| map_error("idioms.ron", e))?,
        })
    }
}
