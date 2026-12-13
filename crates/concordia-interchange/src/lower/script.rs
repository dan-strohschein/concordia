//! Scripts (M5 5.8): a script whose translation unit is bound attaches as the component it
//! became, filled from the node's exported values; node references and the binding's node paths
//! become entity ids, and a bound autoload is one named root entity in every scene. Anything that
//! doesn't fit is reported; an unbound script stays translation work.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_reflect::{DynReflect, JsonBuilder, Shape, TypeInfo};
use concordia_scene::EntityDoc;
use concordia_scene::builtin::{Name, Tags, Transform};
use serde_json::{Map, Value};

use super::ScriptAttachment;
use super::ctx::{Ctx, entry, source};
use super::entity::{Lowered, Target, named, not_mapped};
use super::flatten::FlatNode;
use crate::model::IxScriptRef;
use crate::provenance::ProvenanceRecord;
use crate::report::{ReportCategory, ReportEntry, Severity, SourceRef};

/// The prefix of an autoload's node path.
const AUTOLOAD: &str = "/root/";

/// What scripts in one scene or prefab resolve against.
pub(crate) struct ScriptScope<'a> {
    /// Entity ids by node id.
    pub ids: &'a BTreeMap<&'a str, EntityId>,
    /// The nodes.
    pub nodes: &'a [FlatNode],
    /// Bound autoloads' entities by name.
    pub autoloads: BTreeMap<String, EntityId>,
}

/// The bound autoloads (singleton units with a binding), as (name, unit id).
pub(crate) fn bound_autoloads<'d>(
    scripts: &'d [IxScriptRef],
    ctx: &Ctx<'_>,
) -> Vec<(&'d str, &'d str)> {
    scripts
        .iter()
        .filter(|s| ctx.opts.scripts.contains_key(&s.unit_id))
        .filter_map(|s| Some((s.singleton.as_deref()?, s.unit_id.as_str())))
        .collect()
}

/// The entity ids of `autoloads` in `target`.
pub(crate) fn autoload_ids(
    autoloads: &[(&str, &str)],
    target: &Target<'_>,
    ctx: &Ctx<'_>,
) -> BTreeMap<String, EntityId> {
    autoloads
        .iter()
        .filter_map(|(name, _)| {
            let id = ctx.id(target.id_kind, &autoload_key(target, name)).ok()?;
            Some(((*name).to_owned(), id))
        })
        .collect()
}

fn autoload_key(target: &Target<'_>, name: &str) -> String {
    format!("{}/{AUTOLOAD}{name}", target.container)
}

/// One root entity per bound autoload: its name, an identity transform and its component (an
/// unregistered component is reported; the entity stays, so references to it still resolve).
pub(crate) fn autoload_entities(
    autoloads: &[(&str, &str)],
    scope: &ScriptScope<'_>,
    target: &Target<'_>,
    ctx: &mut Ctx<'_>,
) -> Vec<EntityDoc> {
    let mut out = Vec::new();
    for (name, unit) in autoloads {
        let Some(&id) = scope.autoloads.get(*name) else {
            continue;
        };
        let at = source(target.container, &format!("{AUTOLOAD}{name}"), "");
        let mut components: BTreeMap<String, Box<dyn DynReflect>> = BTreeMap::new();
        let tags = Tags(vec![concordia_scene::builtin::AUTOLOAD_TAG.to_owned()]);
        for (k, v) in [
            named(Name((*name).to_owned())),
            named(Transform::default()),
            named(tags),
        ] {
            components.insert(k, v);
        }
        let attachment = ctx.opts.scripts[*unit].clone();
        if attachment.builder.is_none() {
            ctx.report(unregistered(&format!("autoload {name}"), &attachment, &at));
        } else if let Some(c) = bound(&attachment, &BTreeMap::new(), None, scope, &at, ctx) {
            components.insert(c.0, c.1);
            components.extend(beside(&attachment, &at, ctx));
        }
        ctx.records.push(ProvenanceRecord {
            source: autoload_key(target, name),
            output: target.output.to_owned(),
            entity: Some(id),
            instance_of: Vec::new(),
            unmapped: Vec::new(),
            hoisted_from: None,
        });
        out.push(EntityDoc::new(id, components));
    }
    out
}

/// A node's script: its bound component, or a report entry to translate it.
pub(crate) fn lower(
    s: &IxScriptRef,
    n: &FlatNode,
    scope: &ScriptScope<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let Some(attachment) = ctx.opts.scripts.get(&s.unit_id).cloned() else {
        return not_mapped(to_translate(s, at));
    };
    if attachment.builder.is_none() {
        let what = format!("script {}", s.source_path);
        return not_mapped(unregistered(&what, &attachment, at).with_hint(
            "translate_inspect",
            serde_json::json!({ "script": s.source_path }),
        ));
    }
    match bound(&attachment, &s.field_values, Some(n), scope, at, ctx) {
        Some(c) => {
            let mut out = vec![c];
            out.extend(beside(&attachment, at, ctx));
            Lowered::Mapped(out)
        }
        None => not_mapped(to_translate(s, at)),
    }
}

/// The report entry of a script (`what`) bound to a component the registry lacks.
fn unregistered(what: &str, attachment: &ScriptAttachment, at: &SourceRef) -> ReportEntry {
    entry(
        Severity::NeedsAgent,
        ReportCategory::Script,
        at.clone(),
        "Script",
        format!(
            "{what} is bound to {}, which is not registered; load the module that defines it \
             (concordia.toml [scripts]) and import again",
            attachment.binding.component
        ),
    )
}

/// The binding's `with` components: each value (an object of fields) over its type's defaults;
/// one the registry lacks, or whose value isn't an object or doesn't fit, is reported.
fn beside(
    attachment: &ScriptAttachment,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Vec<(String, Box<dyn DynReflect>)> {
    let mut out = Vec::new();
    for (name, value) in &attachment.binding.with {
        let built = match (attachment.with.get(name).copied().flatten(), value) {
            (None, _) => Err("not registered (load the module that defines it)".to_owned()),
            (Some(builder), Value::Object(fields)) => {
                let mut json = defaults(builder.info());
                json.extend(fields.clone());
                builder
                    .from_json(Value::Object(json))
                    .map_err(|e| format!("its value doesn't fit: {e}"))
            }
            (Some(_), other) => Err(format!(
                "given {other}, not an object of fields (use {{}} for its defaults)"
            )),
        };
        match built {
            Ok(v) => out.push((name.clone(), v)),
            Err(why) => {
                ctx.report(entry(
                    Severity::NeedsAgent,
                    ReportCategory::Script,
                    at.clone(),
                    &format!("Script.with.{name}"),
                    format!("{name}, which the translation needs beside it, is {why}"),
                ));
            }
        }
    }
    out
}

/// A type's default as a JSON object (empty if it has none).
fn defaults(info: &TypeInfo) -> Map<String, Value> {
    match info.default.map(|d| d.get()) {
        Some(Value::Object(o)) => o,
        _ => Map::new(),
    }
}

/// The report entry of a script that isn't attached yet.
fn to_translate(s: &IxScriptRef, at: &SourceRef) -> ReportEntry {
    entry(
        Severity::NeedsAgent,
        ReportCategory::Script,
        at.clone(),
        "Script",
        format!(
            "script {} ({:?}) is a translation unit; translate it",
            s.source_path, s.language
        ),
    )
    .with_hint(
        "translate_inspect",
        serde_json::json!({ "script": s.source_path }),
    )
}

/// The bound component built from `values` and the binding's node paths (from `node`), each
/// field that can't be set reported; `None` if the component can't be built.
fn bound(
    attachment: &ScriptAttachment,
    values: &BTreeMap<String, Value>,
    node: Option<&FlatNode>,
    scope: &ScriptScope<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<(String, Box<dyn DynReflect>)> {
    let builder: JsonBuilder = attachment.builder?;
    let info = builder.info();
    let component = info.name;
    let fields = field_names(info);
    let mut json = defaults(info);
    let miss = |field: &str, why: String, ctx: &mut Ctx<'_>| {
        ctx.report(entry(
            Severity::NeedsAgent,
            ReportCategory::Script,
            at.clone(),
            &format!("Script.{field}"),
            format!("{field}: {why}; {component} keeps its default (set it in the translation)"),
        ));
    };
    for (field, value) in values {
        if !fields.contains(field.as_str()) {
            miss(field, format!("not a field of {component}"), ctx);
            continue;
        }
        match field_value(value, scope) {
            Ok(v) => {
                json.insert(field.clone(), v);
            }
            Err(why) => miss(field, why, ctx),
        }
    }
    for (field, path) in &attachment.binding.nodes {
        if !fields.contains(field.as_str()) {
            miss(field, format!("not a field of {component}"), ctx);
            continue;
        }
        match resolve(path, node, scope) {
            Some(id) => {
                json.insert(field.clone(), Value::String(id.to_string()));
            }
            None => miss(
                field,
                format!("node path {path:?} names no entity here"),
                ctx,
            ),
        }
    }
    match builder.from_json(Value::Object(json)) {
        Ok(v) => Some((component.to_owned(), v)),
        Err(e) => {
            ctx.report(entry(
                Severity::NeedsAgent,
                ReportCategory::Script,
                at.clone(),
                "Script.value",
                format!("{component} can't be built from the exported values: {e}"),
            ));
            None
        }
    }
}

/// A struct's serialized field names (none for other shapes).
fn field_names(info: &TypeInfo) -> BTreeSet<&'static str> {
    match &info.shape {
        Shape::Struct { fields, .. } => fields.iter().map(|f| f.name).collect(),
        _ => BTreeSet::new(),
    }
}

/// An exported value as the component's: node references become entity ids; values only the
/// source can read (`{"godot": ..}`) have no engine form.
fn field_value(value: &Value, scope: &ScriptScope<'_>) -> Result<Value, String> {
    if let Some(node) = IxScriptRef::node_ref(value) {
        return scope
            .ids
            .get(node.as_str())
            .map(|id| Value::String(id.to_string()))
            .ok_or_else(|| format!("node {} is not in this scene", node.as_str()));
    }
    match value {
        Value::Object(_) => Err(format!("{value} has no engine value")),
        v => Ok(v.clone()),
    }
}

/// The entity `path` names: an autoload (`/root/<name>`), or a path of node names from `from`
/// (`.` itself, `..` its parent).
pub(crate) fn resolve(
    path: &str,
    from: Option<&FlatNode>,
    scope: &ScriptScope<'_>,
) -> Option<EntityId> {
    if let Some(name) = path.strip_prefix(AUTOLOAD) {
        return scope.autoloads.get(name).copied();
    }
    let mut at = from?;
    for segment in path.split('/').filter(|s| !s.is_empty() && *s != ".") {
        at = match segment {
            ".." => {
                let parent = at.hoisted_from.as_deref().or(at.parent.as_deref())?;
                scope.nodes.iter().find(|n| n.id == parent)?
            }
            name => scope.nodes.iter().find(|n| {
                n.node.name == name
                    && (n.parent.as_deref() == Some(at.id.as_str())
                        || n.hoisted_from.as_deref() == Some(at.id.as_str()))
            })?,
        };
    }
    scope.ids.get(at.id.as_str()).copied()
}
