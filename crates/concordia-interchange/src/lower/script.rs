//! Scripts (M5 5.8): a script whose translation unit is bound attaches as the component it
//! became, filled from the node's exported values; node references and the binding's node paths
//! become entity ids, and a bound autoload is one named root entity in every scene. Resource
//! references (M21 21.42: exported scenes, materials, textures) fill a text field with their
//! source path and an `AssetRef` field with the asset they became (`TSoftClassPtr` and
//! `TObjectPtr` in Unreal terms). Anything that doesn't fit is reported; an unbound script stays
//! translation work.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_reflect::{DynReflect, JsonBuilder, Primitive, Reflect, Shape, TypeInfo};
use concordia_scene::EntityDoc;
use concordia_scene::builtin::{Name, Tags, Transform};
use serde_json::{Map, Value};

use super::ScriptAttachment;
use super::assets::Assets;
use super::ctx::{Ctx, entry, source};
use super::entity::{Lowered, Target, named, not_mapped};
use super::flatten::FlatNode;
use crate::model::{IxAssetValue, IxScriptRef};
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
    /// Lowered materials by document id, for resource references (M21 21.42).
    pub materials: &'a BTreeMap<String, AssetRef>,
    /// The document's copied assets, for resource references (M21 21.42).
    pub assets: &'a Assets<'a>,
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
        return not_mapped(to_translate(s, at, ctx));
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
        None => not_mapped(to_translate(s, at, ctx)),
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

/// The report entry of a script that isn't attached yet: translation work, unless its unit
/// records it translated or excluded (M21 21.63).
fn to_translate(s: &IxScriptRef, at: &SourceRef, ctx: &Ctx<'_>) -> ReportEntry {
    let script = format!("script {} ({:?})", s.source_path, s.language);
    let (severity, message) = match ctx.opts.progress.get(&s.unit_id).and_then(|p| p.outcome()) {
        Some((severity, why)) => (severity, format!("{script}: {why}")),
        None => (
            Severity::NeedsAgent,
            format!("{script} is a translation unit; translate it"),
        ),
    };
    entry(
        severity,
        ReportCategory::Script,
        at.clone(),
        "Script",
        message,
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
    let fields = field_infos(info);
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
        let Some(&ty) = fields.get(field.as_str()) else {
            miss(field, format!("not a field of {component}"), ctx);
            continue;
        };
        match field_value(value, ref_form(ty), scope, ctx) {
            Ok(v) => {
                json.insert(field.clone(), v);
            }
            Err(why) => miss(field, why, ctx),
        }
    }
    for (field, path) in &attachment.binding.nodes {
        if !fields.contains_key(field.as_str()) {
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
    let built = builder.from_json(Value::Object(json.clone())).or_else(|e| {
        let misfit = misfits(builder, &json, values.keys());
        if misfit.is_empty() {
            return Err(e);
        }
        let base = defaults(info);
        for (field, why) in misfit {
            match base.get(&field) {
                Some(d) => json.insert(field.clone(), d.clone()),
                None => json.remove(&field),
            };
            miss(&field, why, ctx);
        }
        builder.from_json(Value::Object(json))
    });
    match built {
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

/// Each exported field in `json` whose value doesn't fit its type, tried alone over the type's
/// defaults (a vector of the wrong length, say), with why; none if the type has no defaults.
fn misfits<'k>(
    builder: JsonBuilder,
    json: &Map<String, Value>,
    exported: impl Iterator<Item = &'k String>,
) -> Vec<(String, String)> {
    let base = defaults(builder.info());
    if base.is_empty() {
        return Vec::new();
    }
    exported
        .filter_map(|field| {
            let value = json.get(field)?;
            let mut one = base.clone();
            one.insert(field.clone(), value.clone());
            let e = builder.from_json(Value::Object(one)).err()?;
            Some((field.clone(), format!("{value} doesn't fit the field: {e}")))
        })
        .collect()
}

/// A struct's serialized fields and their types, by name (none for other shapes).
fn field_infos(info: &TypeInfo) -> BTreeMap<&'static str, &'static TypeInfo> {
    match &info.shape {
        Shape::Struct { fields, .. } => fields.iter().map(|f| (f.name, f.ty.info())).collect(),
        _ => BTreeMap::new(),
    }
}

/// What a field holds a resource reference as.
#[derive(Debug, Clone, PartialEq)]
enum RefForm {
    /// Its source path (a `String`): what `spawn_prefab` and `asset_ref` take.
    Path,
    /// The asset it became (an `AssetRef`).
    Asset,
    /// A list of either.
    List(Box<RefForm>),
}

/// How a field of type `ty` takes a resource reference, if it can (through `Option`).
fn ref_form(ty: &TypeInfo) -> Option<RefForm> {
    if ty.name == AssetRef::type_info().name {
        return Some(RefForm::Asset);
    }
    match &ty.shape {
        Shape::Primitive(Primitive::String) => Some(RefForm::Path),
        Shape::Option(inner) => ref_form(inner.info()),
        Shape::List(inner) => ref_form(inner.info()).map(|f| RefForm::List(Box::new(f))),
        _ => None,
    }
}

/// An exported value as the component's: node references become entity ids, resource
/// references their path or asset (by the field's `form`); values only the source can read
/// (`{"godot": ..}`) have no engine form.
fn field_value(
    value: &Value,
    form: Option<RefForm>,
    scope: &ScriptScope<'_>,
    ctx: &Ctx<'_>,
) -> Result<Value, String> {
    if let Some(node) = IxScriptRef::node_ref(value) {
        return scope
            .ids
            .get(node.as_str())
            .map(|id| Value::String(id.to_string()))
            .ok_or_else(|| format!("node {} is not in this scene", node.as_str()));
    }
    if let Some(r) = IxScriptRef::asset_ref(value) {
        return resource_value(&r, form.as_ref(), scope, ctx);
    }
    match (value, form) {
        (Value::Array(items), Some(RefForm::List(inner)))
            if items.iter().any(|i| IxScriptRef::asset_ref(i).is_some()) =>
        {
            items
                .iter()
                .map(|i| field_value(i, Some((*inner).clone()), scope, ctx))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array)
        }
        (Value::Object(_), _) => Err(format!("{value} has no engine value")),
        (v, _) => Ok(v.clone()),
    }
}

/// A resource reference as a field of `form`: its path, or the material or copied asset its id
/// became.
fn resource_value(
    r: &IxAssetValue,
    form: Option<&RefForm>,
    scope: &ScriptScope<'_>,
    ctx: &Ctx<'_>,
) -> Result<Value, String> {
    match form {
        // A sub-resource (`res://x.tscn::id`) has no path a script resolves: the text names the
        // asset it became (M21 21.111; Unreal's `FSoftObjectPath` to a subobject).
        Some(RefForm::Path) => match lowered_asset(r, scope, ctx).filter(|_| r.path.contains("::"))
        {
            Some(asset) => Ok(Value::String(asset.to_string())),
            None => Ok(Value::String(r.path.clone())),
        },
        Some(RefForm::Asset) => {
            let asset = lowered_asset(r, scope, ctx).ok_or_else(|| {
                format!(
                    "{} is not an imported asset or material (scenes and data documents are \
                     named by path: make the field a String)",
                    r.path
                )
            })?;
            serde_json::to_value(&asset).map_err(|e| e.to_string())
        }
        Some(RefForm::List(_)) | None => Err(format!(
            "{} is a resource reference; only a String (its path) or an AssetRef field holds one",
            r.path
        )),
    }
}

/// The material or copied asset resource `r` became, if any.
fn lowered_asset(r: &IxAssetValue, scope: &ScriptScope<'_>, ctx: &Ctx<'_>) -> Option<AssetRef> {
    scope.materials.get(r.id.as_str()).cloned().or_else(|| {
        let id = scope.assets.plain(ctx, r.id.as_str())?;
        Some(AssetRef::Asset { id, sub: None })
    })
}

/// A node's metadata (M21 21.50) as its `NodeMeta`: node references become entity ids,
/// resource references `{asset, path}` (`asset` left out for what became no asset), arrays item
/// by item, dictionaries (M21 21.68) as objects entry by entry; a value no engine form holds is
/// reported and left out.
pub(crate) fn meta(
    values: &BTreeMap<String, Value>,
    scope: &ScriptScope<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let mut out = concordia_scene::builtin::NodeMeta::default();
    for (name, value) in values {
        let lowered = meta_value(value, scope, ctx).and_then(|v| out.set(name, v));
        if let Err(why) = lowered {
            ctx.report(entry(
                Severity::Dropped,
                ReportCategory::Component,
                at.clone(),
                "meta_value",
                format!("metadata {name:?}: {why}"),
            ));
        }
    }
    match out.0.is_empty() {
        true => Lowered::Mapped(Vec::new()),
        false => Lowered::Mapped(vec![named(out)]),
    }
}

/// One metadata value in its engine form.
fn meta_value(value: &Value, scope: &ScriptScope<'_>, ctx: &Ctx<'_>) -> Result<Value, String> {
    if let Some(node) = IxScriptRef::node_ref(value) {
        return scope
            .ids
            .get(node.as_str())
            .map(|id| Value::String(id.to_string()))
            .ok_or_else(|| format!("node {} is not in this scene", node.as_str()));
    }
    if let Some(r) = IxScriptRef::asset_ref(value) {
        let asset = lowered_asset(&r, scope, ctx);
        return Ok(concordia_scene::builtin::meta::resource_value(
            asset.as_ref(),
            &r.path,
        ));
    }
    if let Some(entries) = IxScriptRef::map_entries(value) {
        return entries
            .iter()
            .map(|(k, v)| Ok((k.clone(), meta_value(v, scope, ctx)?)))
            .collect::<Result<serde_json::Map<_, _>, String>>()
            .map(Value::Object);
    }
    match value {
        Value::Array(items) => items
            .iter()
            .map(|i| meta_value(i, scope, ctx))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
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
