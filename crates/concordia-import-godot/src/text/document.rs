//! The generic layer every Godot text file shares: sections of `key = value` lines.

use super::{GodotVariant, Span};

/// A parsed Godot text file: keys before the first section, then the sections.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextDocument {
    /// Keys before the first section (e.g. `config_version` in `project.godot`).
    pub preamble: Vec<Property>,
    /// The sections, in source order.
    pub sections: Vec<Section>,
}

/// A `[tag attr=value ...]` section and the `key = value` lines under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// The section's tag.
    pub tag: Tag,
    /// The lines under the tag, in source order.
    pub properties: Vec<Property>,
    /// From the `[` to the end of the last line.
    pub span: Span,
}

/// A section header: its name and attributes.
#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    /// The name, e.g. `node`, `ext_resource`, `input`.
    pub name: String,
    /// The `attr=value` pairs, in source order.
    pub attributes: Vec<Property>,
    /// From `[` to `]`.
    pub span: Span,
}

/// One `key = value` line or tag attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    /// The key.
    pub key: String,
    /// The value.
    pub value: GodotVariant,
    /// From the key to the end of the value.
    pub span: Span,
}

/// Lookup by key over a list of properties; the last of duplicate keys wins, as in Godot.
pub trait PropertyList {
    /// The property named `key`.
    fn entry(&self, key: &str) -> Option<&Property>;

    /// The value of the property named `key`.
    fn value(&self, key: &str) -> Option<&GodotVariant> {
        self.entry(key).map(|p| &p.value)
    }
}

impl PropertyList for [Property] {
    fn entry(&self, key: &str) -> Option<&Property> {
        self.iter().rev().find(|p| p.key == key)
    }
}

impl PropertyList for Vec<Property> {
    fn entry(&self, key: &str) -> Option<&Property> {
        self.as_slice().entry(key)
    }
}

impl TextDocument {
    /// The first section named `name`.
    #[must_use]
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.tag.name == name)
    }
}
