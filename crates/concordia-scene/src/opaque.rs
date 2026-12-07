//! Opaque components (ADR-0142): construction, conversion from syntax, the generic canonical
//! printer and id remapping.

use std::collections::HashMap;

use concordia_command::EditOp;
use concordia_core::id::EntityId;
use concordia_evolve_api::PluginId;
use concordia_reflect::{DynReflect, TypeRegistry};
use serde_json::Value;

use crate::error::SceneError;
use crate::model::{OpaqueBody, OpaqueComponent, OpaqueValue, RawOpaque};
use crate::syntax::{Body, Kind, Node, parse};
use crate::write::quote;

const INDENT: &str = "    ";

impl OpaqueComponent {
    /// An opaque component `name` of `plugin`: `name` must be `<plugin>.<Type>`, and `value`
    /// must read back as itself (so it writes valid scene text).
    pub fn new(name: &str, plugin: PluginId, value: OpaqueValue) -> Result<Self, SceneError> {
        if !owns(&plugin, name) {
            return Err(invalid(
                name,
                format!("a component of plugin {plugin} must be named \"{plugin}.<Type>\""),
            ));
        }
        value.check().map_err(|message| invalid(name, message))?;
        Ok(Self::read(name, plugin, value))
    }

    /// A component the reader built from parsed syntax (valid by construction).
    pub(crate) fn read(name: &str, plugin: PluginId, value: OpaqueValue) -> Self {
        debug_assert!(owns(&plugin, name), "{name} is not a component of {plugin}");
        Self {
            name: name.to_owned(),
            plugin,
            value,
        }
    }

    /// Its stable name, `<plugin>.<Type>`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The plugin it belongs to.
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    /// Its value.
    pub fn value(&self) -> &OpaqueValue {
        &self.value
    }

    /// A copy whose id references follow `mapping` (see [`OpaqueValue::remap`]).
    pub fn remapped(&self, mapping: &HashMap<String, EntityId>) -> Self {
        Self {
            value: self.value.remap(mapping),
            ..self.clone()
        }
    }

    /// The component as JSON, the form the open scene's `OpaqueTable` keeps.
    pub fn to_json(&self) -> Result<Value, SceneError> {
        serde_json::to_value(self).map_err(|e| invalid(&self.name, e.to_string()))
    }

    /// Reads the JSON form of component `name` back, checking it.
    pub fn from_json(name: &str, json: Value) -> Result<Self, SceneError> {
        let raw: RawOpaque =
            serde_json::from_value(json).map_err(|e| invalid(name, e.to_string()))?;
        if raw.name != name {
            return Err(invalid(
                name,
                format!("the stored value is named {:?}", raw.name),
            ));
        }
        Self::new(&raw.name, raw.plugin, raw.value)
    }

    /// The value as its registered component type, read and validated as the scene reader does.
    pub fn to_typed(&self, registry: &TypeRegistry) -> Result<Box<dyn DynReflect>, SceneError> {
        let node = parse(&self.value.to_ron()).map_err(crate::read::syntax)?;
        let registration = crate::read::component(registry, &self.name, node.pos)?;
        crate::read::component_value(registration, &self.name, &node)
    }

    /// The op that stores this component on entity `id`.
    pub fn store_op(&self, id: EntityId) -> Result<EditOp, SceneError> {
        Ok(EditOp::Opaque {
            id,
            component: self.name.clone(),
            value: Some(self.to_json()?),
        })
    }
}

/// True when `name` is `<plugin>.<Type>`.
pub(crate) fn owns(plugin: &PluginId, name: &str) -> bool {
    name.strip_prefix(plugin.as_str())
        .and_then(|rest| rest.strip_prefix('.'))
        .is_some_and(|ty| !ty.is_empty())
}

fn invalid(component: &str, message: String) -> SceneError {
    SceneError::InvalidOpaque {
        component: component.to_owned(),
        message,
    }
}

impl OpaqueValue {
    /// The value of a parsed syntax node, field order and number tokens kept.
    pub(crate) fn from_node(node: &Node) -> Self {
        match &node.kind {
            Kind::Str(s) => Self::Str(s.clone()),
            Kind::Num(n) => Self::Num(n.clone()),
            Kind::Ident(i) => Self::Ident(i.clone()),
            Kind::Call { name, body } => Self::Call {
                name: name.clone(),
                body: match body {
                    Body::Fields(fields) => OpaqueBody::Fields(
                        fields
                            .iter()
                            .map(|f| (f.name.clone(), Self::from_node(&f.value)))
                            .collect(),
                    ),
                    Body::Items(items) => {
                        OpaqueBody::Items(items.iter().map(Self::from_node).collect())
                    }
                },
            },
            Kind::List(items) => Self::List(items.iter().map(Self::from_node).collect()),
            Kind::Map(entries) => Self::Map(
                entries
                    .iter()
                    .map(|(k, v)| (Self::from_node(k), Self::from_node(v)))
                    .collect(),
            ),
        }
    }

    /// A copy with every string equal to an old id (a key of `mapping`) replaced by its new id;
    /// map keys are kept, as [`crate::remap`] does on JSON.
    pub fn remap(&self, mapping: &HashMap<String, EntityId>) -> Self {
        let each = |items: &[Self]| items.iter().map(|v| v.remap(mapping)).collect();
        match self {
            Self::Str(s) => Self::Str(
                mapping
                    .get(s)
                    .map_or_else(|| s.clone(), |id| id.to_string()),
            ),
            Self::Num(_) | Self::Ident(_) => self.clone(),
            Self::Call { name, body } => Self::Call {
                name: name.clone(),
                body: match body {
                    OpaqueBody::Fields(fields) => OpaqueBody::Fields(
                        fields
                            .iter()
                            .map(|(n, v)| (n.clone(), v.remap(mapping)))
                            .collect(),
                    ),
                    OpaqueBody::Items(items) => OpaqueBody::Items(each(items)),
                },
            },
            Self::List(items) => Self::List(each(items)),
            Self::Map(entries) => Self::Map(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.remap(mapping)))
                    .collect(),
            ),
        }
    }

    /// The value as canonical RON, its first line unindented.
    pub fn to_ron(&self) -> String {
        self.render(0)
    }

    /// Canonical RON with closing brackets at `indent` levels (the writer's component level is 4).
    pub(crate) fn render(&self, indent: usize) -> String {
        match self {
            Self::Str(s) => quote(s),
            Self::Num(n) | Self::Ident(n) => n.clone(),
            Self::Call { name, body } => call(name.as_deref().unwrap_or(""), body, indent),
            Self::List(items) => {
                block('[', ']', items.iter().map(|i| i.render(indent + 1)), indent)
            }
            Self::Map(entries) => block(
                '{',
                '}',
                entries
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.render(indent + 1), v.render(indent + 1))),
                indent,
            ),
        }
    }

    /// Ok when the value reads back as itself: no forged tokens, names or empty field lists.
    fn check(&self) -> Result<(), String> {
        let text = self.to_ron();
        let node = parse(&text).map_err(|e| format!("it is not a scene value: {}", e.message))?;
        match Self::from_node(&node) == *self {
            true => Ok(()),
            false => Err("it does not read back as the same value".into()),
        }
    }
}

fn pad(indent: usize) -> String {
    INDENT.repeat(indent)
}

/// `Name(...)` or `(...)`: fields one per line; `Some(x)` and newtype variants wrap their payload
/// at the same indent; other positional bodies inline when every item fits on one line.
fn call(prefix: &str, body: &OpaqueBody, indent: usize) -> String {
    match body {
        OpaqueBody::Fields(fields) if fields.is_empty() => format!("{prefix}()"),
        OpaqueBody::Fields(fields) => {
            let inner = pad(indent + 1);
            let lines: String = fields
                .iter()
                .map(|(name, value)| format!("{inner}{name}: {},\n", value.render(indent + 1)))
                .collect();
            format!("{prefix}(\n{lines}{})", pad(indent))
        }
        OpaqueBody::Items(items) if items.len() == 1 && !prefix.is_empty() => {
            format!("{prefix}({})", items[0].render(indent))
        }
        OpaqueBody::Items(items) => {
            let rendered: Vec<String> = items.iter().map(|i| i.render(indent + 1)).collect();
            if rendered.iter().all(|r| !r.contains('\n')) {
                return format!("{prefix}({})", rendered.join(", "));
            }
            let inner = pad(indent + 1);
            let body: String = rendered.iter().map(|r| format!("{inner}{r},\n")).collect();
            format!("{prefix}(\n{body}{})", pad(indent))
        }
    }
}

/// `[...]` or `{...}`: empty inline, otherwise one item per line with trailing commas.
fn block(open: char, close: char, items: impl Iterator<Item = String>, indent: usize) -> String {
    let inner = pad(indent + 1);
    let body: String = items.map(|r| format!("{inner}{r},\n")).collect();
    if body.is_empty() {
        return format!("{open}{close}");
    }
    format!("{open}\n{body}{}{close}", pad(indent))
}
