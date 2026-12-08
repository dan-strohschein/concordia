//! Reading `.scene.ron` and `.prefab.ron` documents.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use concordia_core::id::EntityId;
use concordia_core::suggest::did_you_mean;
use concordia_evolve_api::PluginId;
use concordia_reflect::{DynReflect, ReflectError, TypeRegistration, TypeRegistry};
use concordia_terra::ReflectComponent;

use crate::convert::{ConvertError, Converter, found};
use crate::error::SceneError;
use crate::model::{EntityDoc, FORMAT_VERSION, OpaqueComponent, OpaqueValue, PrefabDoc, SceneDoc};
use crate::opaque::owns;
use crate::syntax::{Body, Field, Kind, Node, Pos, SyntaxError, parse};

/// How scenes and prefabs are read: the plugin ids the project knows (default: none).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadOptions {
    known_plugins: BTreeSet<PluginId>,
    inactive_plugins: BTreeSet<PluginId>,
}

impl ReadOptions {
    /// Options knowing `plugins`: an unregistered component `<id>.<Type>` of one is kept opaque.
    pub fn new(plugins: impl IntoIterator<Item = PluginId>) -> Self {
        Self {
            known_plugins: plugins.into_iter().collect(),
            inactive_plugins: BTreeSet::new(),
        }
    }

    /// Marks known plugins that are not loaded (disabled live): their components stay opaque
    /// even when a type of that name is still registered (types cannot be unregistered).
    #[must_use]
    pub fn with_inactive(mut self, plugins: impl IntoIterator<Item = PluginId>) -> Self {
        self.inactive_plugins = plugins.into_iter().collect();
        self
    }

    /// True when `plugin` is known but not loaded.
    pub fn is_inactive(&self, plugin: &PluginId) -> bool {
        self.inactive_plugins.contains(plugin)
    }

    /// The known plugin ids, sorted.
    pub fn known_plugins(&self) -> impl Iterator<Item = &PluginId> {
        self.known_plugins.iter()
    }

    /// The known plugin whose component `name` is (`<id>.<Type>`, the longest id wins).
    pub fn plugin_of(&self, name: &str) -> Option<&PluginId> {
        self.known_plugins
            .iter()
            .filter(|id| owns(id, name))
            .max_by_key(|id| id.as_str().len())
    }
}

/// Reads a scene, validating every component against the registry.
pub fn read_scene(text: &str, registry: &TypeRegistry) -> Result<SceneDoc, SceneError> {
    read_scene_with(text, registry, &ReadOptions::default())
}

/// [`read_scene`], keeping the components of `options`' known plugins opaque when unregistered.
pub fn read_scene_with(
    text: &str,
    registry: &TypeRegistry,
    options: &ReadOptions,
) -> Result<SceneDoc, SceneError> {
    let root = parse(text).map_err(syntax)?;
    let fields = Fields::of(&root, "Scene", &["format", "id", "name", "entities"])?;
    let format = fields.format()?;
    Ok(SceneDoc {
        format,
        id: fields.parsed("id")?,
        name: fields.string("name")?,
        entities: entities(fields.get("entities")?, registry, options)?,
    })
}

/// Every entity's value of component `name`, as `T`, skipping the scene's other components (no
/// registry: tools that need one component type, like the main camera's exposure).
pub fn read_components<T: concordia_reflect::Reflect>(
    text: &str,
    name: &str,
) -> Result<Vec<(EntityId, T)>, SceneError> {
    let root = parse(text).map_err(syntax)?;
    let fields = Fields::of(&root, "Scene", &["format", "id", "name", "entities"])?;
    fields.format()?;
    let node = fields.get("entities")?;
    let Kind::List(items) = &node.kind else {
        return Err(parse_error(
            node.pos,
            "`entities` must be a list [Entity(...), ...]",
        ));
    };
    let mut out = Vec::new();
    for item in items {
        let entity = Fields::of(item, "Entity", &["id", "components"])?;
        let id: EntityId = entity.parsed("id")?;
        let Kind::Map(entries) = &entity.get("components")?.kind else {
            continue;
        };
        for (key, value) in entries {
            if matches!(&key.kind, Kind::Str(n) if n == name) {
                out.push((id, typed_component::<T>(name, value)?));
            }
        }
    }
    Ok(out)
}

/// One component node as `T`, validated against `T`'s reflected schema.
fn typed_component<T: concordia_reflect::Reflect>(
    name: &str,
    node: &Node,
) -> Result<T, SceneError> {
    let info = T::type_info();
    let mut converter = Converter::default();
    let json = converter
        .value(node, info, "")
        .map_err(|e| convert_error(name, e))?;
    concordia_reflect::validate_json(&json, info)
        .map_err(|e| reflect_error(name, &e, &converter))?;
    serde_json::from_value(json).map_err(|e| SceneError::Parse {
        line: node.pos.line,
        col: node.pos.col,
        message: format!("{name}: {e}"),
    })
}

/// Reads a prefab, validating every component against the registry.
pub fn read_prefab(text: &str, registry: &TypeRegistry) -> Result<PrefabDoc, SceneError> {
    read_prefab_with(text, registry, &ReadOptions::default())
}

/// [`read_prefab`], keeping the components of `options`' known plugins opaque when unregistered.
pub fn read_prefab_with(
    text: &str,
    registry: &TypeRegistry,
    options: &ReadOptions,
) -> Result<PrefabDoc, SceneError> {
    let root = parse(text).map_err(syntax)?;
    let fields = Fields::of(
        &root,
        "Prefab",
        &["format", "id", "name", "root", "entities"],
    )?;
    let format = fields.format()?;
    let prefab = PrefabDoc {
        format,
        id: fields.parsed("id")?,
        name: fields.string("name")?,
        root: fields.parsed("root")?,
        entities: entities(fields.get("entities")?, registry, options)?,
    };
    if !prefab.entities.iter().any(|e| e.id == prefab.root) {
        let pos = fields.get("root")?.pos;
        return Err(parse_error(
            pos,
            "root must be the id of one of the prefab's entities",
        ));
    }
    Ok(prefab)
}

/// The named fields of a `Name(...)` document node.
pub(crate) struct Fields<'a> {
    node: &'a Node,
    fields: &'a [Field],
}

impl<'a> Fields<'a> {
    pub(crate) fn of(node: &'a Node, kind: &str, allowed: &[&str]) -> Result<Self, SceneError> {
        let fields = match &node.kind {
            Kind::Call {
                name: Some(name),
                body: Body::Fields(fields),
            } if name == kind => fields.as_slice(),
            _ => {
                return Err(parse_error(
                    node.pos,
                    &format!("expected {kind}(...) with named fields"),
                ));
            }
        };
        let mut seen = HashSet::new();
        for field in fields {
            if !allowed.contains(&field.name.as_str()) {
                return Err(parse_error(
                    field.pos,
                    &format!(
                        "unknown field `{}`; expected {}",
                        field.name,
                        allowed.join(", ")
                    ),
                ));
            }
            if !seen.insert(field.name.as_str()) {
                return Err(parse_error(
                    field.pos,
                    &format!("field `{}` appears twice", field.name),
                ));
            }
        }
        Ok(Self { node, fields })
    }

    pub(crate) fn get(&self, name: &str) -> Result<&'a Node, SceneError> {
        self.fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| &f.value)
            .ok_or_else(|| parse_error(self.node.pos, &format!("missing field `{name}`")))
    }

    pub(crate) fn string(&self, name: &str) -> Result<String, SceneError> {
        let node = self.get(name)?;
        match &node.kind {
            Kind::Str(s) => Ok(s.clone()),
            _ => Err(parse_error(
                node.pos,
                &format!("`{name}` must be a string, found {}", found(node)),
            )),
        }
    }

    fn parsed<T: std::str::FromStr<Err: std::fmt::Display>>(
        &self,
        name: &str,
    ) -> Result<T, SceneError> {
        let node = self.get(name)?;
        let text = self.string(name)?;
        text.parse()
            .map_err(|e| parse_error(node.pos, &format!("invalid `{name}`: {e}")))
    }

    pub(crate) fn format(&self) -> Result<u32, SceneError> {
        let node = self.get("format")?;
        let version = match &node.kind {
            Kind::Num(n) => n.parse::<u64>().ok(),
            _ => None,
        };
        match version {
            Some(v) if v == u64::from(FORMAT_VERSION) => Ok(FORMAT_VERSION),
            Some(v) if v > u64::from(FORMAT_VERSION) => Err(SceneError::UnsupportedFormat {
                found: v,
                supported: FORMAT_VERSION,
            }),
            _ => Err(parse_error(
                node.pos,
                &format!("`format` must be {FORMAT_VERSION}"),
            )),
        }
    }
}

fn entities(
    node: &Node,
    registry: &TypeRegistry,
    options: &ReadOptions,
) -> Result<Vec<EntityDoc>, SceneError> {
    let Kind::List(items) = &node.kind else {
        return Err(parse_error(
            node.pos,
            "`entities` must be a list [Entity(...), ...]",
        ));
    };
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let fields = Fields::of(item, "Entity", &["id", "components"])?;
        let id: EntityId = fields.parsed("id")?;
        if !seen.insert(id) {
            let pos = fields.get("id")?.pos;
            return Err(SceneError::DuplicateEntity {
                id,
                line: pos.line,
                col: pos.col,
            });
        }
        let (components, opaque) = components(fields.get("components")?, registry, options)?;
        out.push(EntityDoc {
            id,
            components,
            opaque,
        });
    }
    Ok(out)
}

/// Components by name: typed ones, and opaque ones of `options`' known plugins.
pub(crate) type Components = (
    BTreeMap<String, Box<dyn DynReflect>>,
    BTreeMap<String, OpaqueComponent>,
);

/// A `components` map: registered components are validated; an unregistered `<id>.<Type>` of a
/// known plugin is kept opaque; any other name is `UnknownComponent`.
pub(crate) fn components(
    node: &Node,
    registry: &TypeRegistry,
    options: &ReadOptions,
) -> Result<Components, SceneError> {
    let Kind::Map(entries) = &node.kind else {
        return Err(parse_error(
            node.pos,
            "`components` must be a map {\"Name\": value, ...}",
        ));
    };
    let mut out = BTreeMap::new();
    let mut opaque = BTreeMap::new();
    for (key, value) in entries {
        let Kind::Str(name) = &key.kind else {
            return Err(parse_error(key.pos, "component names must be strings"));
        };
        if out.contains_key(name) || opaque.contains_key(name) {
            return Err(parse_error(
                key.pos,
                &format!("component {name:?} appears twice"),
            ));
        }
        if let Some(plugin) = options
            .plugin_of(name)
            .filter(|p| options.is_inactive(p) || !is_component(registry, name))
        {
            let kept = OpaqueComponent::read(name, plugin.clone(), OpaqueValue::from_node(value));
            opaque.insert(name.clone(), kept);
            continue;
        }
        let registration = component(registry, name, key.pos)?;
        out.insert(name.clone(), component_value(registration, name, value)?);
    }
    Ok((out, opaque))
}

/// True when `name` is a registered component.
pub(crate) fn is_component(registry: &TypeRegistry, name: &str) -> bool {
    registry
        .get_by_name(name)
        .is_some_and(|r| r.data::<ReflectComponent>().is_some())
}

pub(crate) fn component<'r>(
    registry: &'r TypeRegistry,
    name: &str,
    pos: Pos,
) -> Result<&'r TypeRegistration, SceneError> {
    let is_component = |r: &&TypeRegistration| r.data::<ReflectComponent>().is_some();
    registry
        .get_by_name(name)
        .filter(is_component)
        .ok_or_else(|| {
            let names = registry
                .names()
                .filter(|n| registry.get_by_name(n).is_some_and(|r| is_component(&r)));
            SceneError::UnknownComponent {
                name: name.to_owned(),
                line: pos.line,
                col: pos.col,
                did_you_mean: did_you_mean(name, names).first().map(|s| (*s).to_owned()),
            }
        })
}

pub(crate) fn component_value(
    registration: &TypeRegistration,
    name: &str,
    node: &Node,
) -> Result<Box<dyn DynReflect>, SceneError> {
    let mut converter = Converter::default();
    let json = converter
        .value(node, registration.info(), "")
        .map_err(|e| convert_error(name, e))?;
    registration
        .from_json(json)
        .map_err(|e| reflect_error(name, &e, &converter))
}

pub(crate) fn convert_error(component: &str, e: ConvertError) -> SceneError {
    SceneError::InvalidValue {
        component: component.to_owned(),
        pointer: e.pointer,
        expected: e.expected,
        found: e.found,
        line: e.pos.line,
        col: e.pos.col,
    }
}

pub(crate) fn reflect_error(
    component: &str,
    e: &ReflectError,
    converter: &Converter,
) -> SceneError {
    let (pointer, at, expected, found) = match e {
        ReflectError::Invalid {
            pointer,
            expected,
            found,
        } => (
            pointer.clone(),
            pointer.clone(),
            expected.clone(),
            found.clone(),
        ),
        ReflectError::MissingField { pointer, field } => (
            pointer.clone(),
            pointer.clone(),
            format!("field `{field}`"),
            "nothing".into(),
        ),
        ReflectError::UnknownField {
            pointer,
            field,
            expected,
        } => (
            pointer.clone(),
            format!("{pointer}/{field}"),
            format!("one of the fields {}", sorted(expected).join(", ")),
            format!("field `{field}`"),
        ),
        ReflectError::OutOfRange {
            pointer,
            value,
            min,
            max,
        } => (
            pointer.clone(),
            pointer.clone(),
            format!("a value in [{min}, {max}]"),
            value.to_string(),
        ),
        other => (
            String::new(),
            String::new(),
            "a valid value".into(),
            other.to_string(),
        ),
    };
    let pos = converter.pos_of(&at);
    SceneError::InvalidValue {
        component: component.to_owned(),
        pointer,
        expected,
        found,
        line: pos.line,
        col: pos.col,
    }
}

/// Field names in canonical (sorted) order.
fn sorted(names: &[&'static str]) -> Vec<&'static str> {
    let mut names = names.to_vec();
    names.sort_unstable();
    names
}

pub(crate) fn syntax(e: SyntaxError) -> SceneError {
    parse_error(e.pos, &e.message)
}

pub(crate) fn parse_error(pos: Pos, message: &str) -> SceneError {
    SceneError::Parse {
        line: pos.line,
        col: pos.col,
        message: message.to_owned(),
    }
}
