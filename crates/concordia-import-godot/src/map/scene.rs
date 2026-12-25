//! One flattened Godot scene → an interchange scene: each node through the table's mappers,
//! with what no mapper read kept for provenance.

use std::collections::{BTreeMap, BTreeSet};

use concordia_interchange::{
    IxAnimGraph, IxAnimation, IxAsset, IxCollisionBits, IxComponent, IxId, IxMesh, IxNode, IxRig,
    IxScene, IxScriptLanguage, IxScriptRef, IxSkeleton, IxTrs, ReportCategory, ReportEntry,
    Severity, SourceRef,
};

use super::registry::MapperRegistry;
use super::table::{MapStatus, names_property};
use super::value::{file_id, raw_json};
use super::view::{CollisionBits, MapContext, MappedNode, NodeView, Resolved};
use crate::instance::{FlatNode, FlatScene};
use crate::res_path::ResPath;
use crate::text::GodotVariant;

/// What mapping a scene adds to the document besides the scene.
#[derive(Debug, Default)]
pub(crate) struct SceneExtras {
    /// Model files used.
    pub assets: Vec<IxAsset>,
    /// Meshes held as data (M21 21.4).
    pub meshes: Vec<IxMesh>,
    /// Scripts used (one per file).
    pub scripts: Vec<IxScriptRef>,
    /// Report entries.
    pub entries: Vec<ReportEntry>,
    /// Clips players and trees use (5.5).
    pub animations: Vec<IxAnimation>,
    /// Animation graphs (5.5).
    pub anim_graphs: Vec<IxAnimGraph>,
    /// Rigs (5.5).
    pub rigs: Vec<IxRig>,
    /// Skeletons (M21 21.5).
    pub skeletons: Vec<IxSkeleton>,
    /// Per-instance material parameters clips key, by scene.
    pub animated_params: Vec<super::animated_params::SceneParam>,
    /// Decals' textures (M21 21.18).
    pub decals: Vec<super::mappers::DecalTextures>,
    /// Particle textures drawn without a material (M21 21.47).
    pub sprite_textures: Vec<super::view::SpriteTexture>,
    /// Particle systems saved as resources (M21 21.47).
    pub effects: Vec<concordia_interchange::IxEffect>,
}

/// Maps `flat` (the scene at `path`).
pub(crate) fn map_scene(
    path: &ResPath,
    flat: &FlatScene,
    ctx: &MapContext<'_>,
    mappers: &MapperRegistry,
    extras: &mut SceneExtras,
) -> IxScene {
    let id = file_id(path);
    let types: BTreeMap<&str, &str> = flat
        .nodes
        .iter()
        .map(|n| (n.path.as_str(), type_of(n)))
        .collect();
    let mut nodes: Vec<IxNode> = Vec::new();
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    for n in &flat.nodes {
        let parent = parent_path(&n.path);
        let view = NodeView {
            path: &n.path,
            type_name: type_of(n),
            parent_type: parent.and_then(|p| types.get(p).copied()),
            properties: &n.properties,
            ctx,
            scene: &flat.nodes,
        };
        let at = |property: &str| SourceRef {
            file: id.to_string(),
            object: n.path.clone(),
            property_path: property.to_owned(),
        };
        let (node, parent_components) = map_node(n, &view, mappers, extras, &at);
        match parent.and_then(|p| index.get(p).copied()) {
            Some(p) => nodes[p].components.extend(parent_components),
            // Only shapes under a body or area give their parent components, and a parent
            // always precedes its children.
            None => debug_assert!(parent_components.is_empty(), "{}: no parent", n.path),
        }
        index.insert(n.path.as_str(), nodes.len());
        nodes.push(node);
    }
    add_instance_origins(flat, &mut nodes);
    default_camera_post(&mut nodes);
    drop_unfogged_volumes(&id, flat, &mut nodes, &mut extras.entries);
    super::connections::link_signals(
        &id,
        &flat.connections,
        &mut nodes,
        &index,
        &mut extras.entries,
    );
    report_leftovers(&id, flat, extras);
    IxScene {
        id: id.clone(),
        name: stem(path),
        nodes,
    }
}

/// Cameras of a scene with no `WorldEnvironment` view it as Godot does with none (M21 21.101);
/// an environment's post goes onto them at lowering instead.
fn default_camera_post(nodes: &mut [IxNode]) {
    let has_environment = nodes
        .iter()
        .flat_map(|n| &n.components)
        .any(|c| matches!(c, IxComponent::Environment(e) if e.post.is_some()));
    if has_environment {
        return;
    }
    for c in nodes.iter_mut().flat_map(|n| &mut n.components) {
        if let IxComponent::Camera(cam) = c
            && cam.post.is_none()
        {
            cam.post = Some(super::world::no_environment());
        }
    }
}

/// Fog volumes only add to Godot's volumetric fog (`FogVolume`'s class reference; M21 21.119):
/// in a scene whose environment leaves it off they draw nothing, so they are dropped, reported.
/// A scene with no environment keeps its volumes for the level that instances it.
fn drop_unfogged_volumes(
    id: &IxId,
    flat: &FlatScene,
    nodes: &mut [IxNode],
    entries: &mut Vec<ReportEntry>,
) {
    debug_assert_eq!(nodes.len(), flat.nodes.len(), "one node per flat node");
    let mut environments = nodes
        .iter()
        .flat_map(|n| &n.components)
        .filter_map(|c| match c {
            IxComponent::Environment(e) => Some(e),
            _ => None,
        })
        .peekable();
    let has_environment = environments.peek().is_some();
    if !has_environment || environments.any(|e| e.fog.is_some()) {
        return;
    }
    for (node, source) in nodes.iter_mut().zip(&flat.nodes) {
        let before = node.components.len();
        node.components
            .retain(|c| !matches!(c, IxComponent::FogVolume(_)));
        if node.components.len() == before {
            continue;
        }
        entries.push(entry(
            Severity::Dropped,
            ReportCategory::Component,
            SourceRef {
                file: id.to_string(),
                object: source.path.clone(),
                property_path: String::new(),
            },
            "fog_volume",
            "the fog volume draws nothing: the scene's Environment leaves volumetric_fog_enabled \
             off, and Godot's fog volumes only add to the volumetric fog",
        ));
    }
}

/// The node's Godot class (`Node` when the scene doesn't say).
fn type_of(n: &FlatNode) -> &str {
    n.type_name.as_deref().unwrap_or("Node")
}

fn parent_path(path: &str) -> Option<&str> {
    match path {
        "." => None,
        p => Some(p.rsplit_once('/').map_or(".", |(parent, _)| parent)),
    }
}

/// The prefix of a node metadata property (`metadata/<name>`, M21 21.50).
const METADATA: &str = "metadata/";

/// An exported value: a node path relative to the scripted node becomes a reference to the
/// node it names, a resource (or an array of them) a resource reference; anything else is the
/// raw value ([`raw_json`]: a `Color` its four components as Godot holds them, unclamped, M21
/// 21.66; vectors, rects and arrays of them plain arrays, M21 21.72).
fn script_value(
    view: &NodeView<'_>,
    key: &str,
    value: &GodotVariant,
    extras: &mut SceneExtras,
) -> serde_json::Value {
    match value {
        GodotVariant::NodePath(path) => resolve_node_path(view.path, path).map_or_else(
            || raw_json(value),
            |id| IxScriptRef::node_value(&IxId::new(id)),
        ),
        GodotVariant::Resource(r) => {
            resource_value(view, key, r, extras).unwrap_or_else(|| raw_json(value))
        }
        GodotVariant::Array(items) | GodotVariant::TypedArray { items, .. }
            if !items.is_empty()
                && items.iter().all(|i| matches!(i, GodotVariant::Resource(_))) =>
        {
            let refs: Option<Vec<serde_json::Value>> = items
                .iter()
                .map(|i| match i {
                    GodotVariant::Resource(r) => resource_value(view, key, r, extras),
                    _ => None,
                })
                .collect();
            refs.map_or_else(|| raw_json(value), serde_json::Value::Array)
        }
        _ => raw_json(value),
    }
}

/// A metadata value: a `Dictionary` with string keys becomes a dictionary value and an array of
/// plain values an array (M21 21.68), each item a metadata value; anything else as
/// [`script_value`].
fn meta_value(
    view: &NodeView<'_>,
    key: &str,
    value: &GodotVariant,
    extras: &mut SceneExtras,
) -> serde_json::Value {
    match value {
        GodotVariant::Dictionary(entries) | GodotVariant::TypedDictionary { entries, .. } => {
            let map: Option<serde_json::Map<_, _>> = entries
                .iter()
                .map(|(k, v)| match k {
                    GodotVariant::String(k) | GodotVariant::StringName(k) => {
                        Some((k.clone(), meta_value(view, key, v, extras)))
                    }
                    _ => None,
                })
                .collect();
            map.map_or_else(|| raw_json(value), IxScriptRef::map_value)
        }
        GodotVariant::Array(items) | GodotVariant::TypedArray { items, .. }
            if !items.iter().any(|i| matches!(i, GodotVariant::Resource(_))) =>
        {
            serde_json::Value::Array(
                items
                    .iter()
                    .map(|i| meta_value(view, key, i, extras))
                    .collect(),
            )
        }
        _ => script_value(view, key, value, extras),
    }
}

/// An exported resource (M21 21.42: a `PackedScene`, a material, a texture, a sub-resource) as
/// a resource reference; a file the engine imports is imported.
fn resource_value(
    view: &NodeView<'_>,
    key: &str,
    r: &crate::text::ResourceRef,
    extras: &mut SceneExtras,
) -> Option<serde_json::Value> {
    let (id, path) = match view.resolve_ref(key, r)? {
        Resolved::External { path, .. } => {
            if let Some(kind) = super::world::referenced::importable_kind(&path, view.ctx.models) {
                extras.assets.push(super::value::file_asset(&path, kind));
            }
            (file_id(&path), path.to_string())
        }
        Resolved::Internal { file, resource } => (
            IxId::new(format!("{}::{}", file_id(file), resource.id)),
            format!("{file}::{}", resource.id),
        ),
    };
    Some(IxScriptRef::asset_value(&id, &path))
}

/// The flattened path `path` names from `node` (`.` is the root); `None` for absolute,
/// property and empty paths and for paths above the root.
fn resolve_node_path(node: &str, path: &str) -> Option<String> {
    if path.is_empty() || path.starts_with('/') || path.contains(':') {
        return None;
    }
    let mut at: Vec<&str> = match node {
        "." => Vec::new(),
        n => n.split('/').collect(),
    };
    for segment in path.split('/') {
        match segment {
            "." | "" => {}
            ".." => {
                at.pop()?;
            }
            name => at.push(name),
        }
    }
    Some(match at.is_empty() {
        true => ".".to_owned(),
        false => at.join("/"),
    })
}

/// One node: its mappers' output plus the hierarchy, tags, script and leftovers.
fn map_node(
    n: &FlatNode,
    view: &NodeView<'_>,
    mappers: &MapperRegistry,
    extras: &mut SceneExtras,
    at: &dyn Fn(&str) -> SourceRef,
) -> (IxNode, Vec<IxComponent>) {
    let plan = Plan::for_node(view, mappers, extras, at);
    let mut out = MappedNode::default();
    for mapper in &plan.mappers {
        mapper.map(view, &mut out);
    }
    for note in &out.notes {
        extras.entries.push(entry(
            note.severity,
            note.category,
            at(&note.property),
            &note.feature,
            note.message.clone(),
        ));
    }
    extras.assets.extend(out.assets.iter().cloned());
    extras.meshes.append(&mut out.meshes);
    extras.animations.append(&mut out.animations);
    extras.anim_graphs.append(&mut out.anim_graphs);
    extras.rigs.append(&mut out.rigs);
    extras.skeletons.append(&mut out.skeletons);
    extras.decals.append(&mut out.decals);
    extras.sprite_textures.append(&mut out.sprite_textures);
    let scene = IxId::new(at("").file);
    extras
        .animated_params
        .extend(
            out.animated_params
                .drain(..)
                .map(|param| super::animated_params::SceneParam {
                    scene: scene.clone(),
                    param,
                }),
        );
    let rejected: BTreeSet<&str> = out.rejected.iter().map(String::as_str).collect();
    let leftovers: Vec<(&str, &GodotVariant)> = n
        .properties
        .iter()
        .filter(|p| p.key != "script")
        .filter(|p| rejected.contains(p.key.as_str()) || !plan.reads(&p.key))
        .map(|p| (p.key.as_str(), &p.value))
        .collect();
    let (meta, leftovers): (Vec<_>, Vec<_>) = leftovers
        .into_iter()
        .partition(|(k, _)| k.starts_with(METADATA));
    // The editor's own state (`_edit_lock_`, `_edit_group_`) is not the game's.
    let meta: Vec<_> = meta
        .into_iter()
        .filter(|(k, _)| !k[METADATA.len()..].starts_with("_edit_"))
        .collect();
    let mut components = out.components;
    if !meta.is_empty() {
        components.push(IxComponent::Meta(
            meta.iter()
                .map(|(k, v)| {
                    (
                        k[METADATA.len()..].to_owned(),
                        meta_value(view, k, v, extras),
                    )
                })
                .collect(),
        ));
    }
    let script = match plan.scripted {
        true => None,
        false => script(view, extras, at),
    };
    let (fields, raw): (Vec<_>, Vec<_>) = leftovers
        .into_iter()
        .partition(|(k, _)| script.is_some() && !rejected.contains(k) && plan.mapped);
    if let Some(mut s) = script {
        s.field_values = fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), script_value(view, k, v, extras)))
            .collect();
        components.push(IxComponent::Script(s));
    }
    if !plan.mapped || !raw.is_empty() {
        components.push(IxComponent::Unknown {
            source_type: match plan.mapped {
                true => format!("{}:properties", view.type_name),
                false => view.type_name.to_owned(),
            },
            raw: raw
                .iter()
                .map(|(k, v)| ((*k).to_owned(), raw_json(v)))
                .collect(),
        });
    }
    let parent_components = out.parent_components;
    let node = IxNode {
        id: IxId::new(n.path.clone()),
        name: n.name.clone(),
        parent: parent_path(&n.path).map(IxId::new),
        transform: out.transform.unwrap_or(IxTrs::IDENTITY),
        active: out.active.unwrap_or(true),
        visible: out.visible.unwrap_or(true),
        tags: n.groups.clone(),
        layer: out.collision.and_then(layer),
        collision: out.collision.map(|b| IxCollisionBits {
            layers: b.layer,
            mask: b.mask,
        }),
        pickable: out.pickable.unwrap_or(true),
        components,
        prefab_instance: None,
        instance_of: Vec::new(),
    };
    (node, parent_components)
}

/// Which mappers run on a node and which properties they read.
struct Plan<'r> {
    mappers: Vec<&'r std::sync::Arc<dyn super::registry::NodeMapper>>,
    property_maps: Vec<&'r BTreeMap<String, String>>,
    /// Whether the type maps at all (else every property is reported).
    mapped: bool,
    /// Whether a table entry maps the node's script, so it is not a translation unit.
    scripted: bool,
}

impl<'r> Plan<'r> {
    fn for_node(
        view: &NodeView<'r>,
        mappers: &'r MapperRegistry,
        extras: &mut SceneExtras,
        at: &dyn Fn(&str) -> SourceRef,
    ) -> Self {
        let table = view.ctx.table;
        let script_entry = script_entry(view);
        let scripted = script_entry
            .as_deref()
            .is_some_and(|e| table.get(e).is_some());
        let entry_type = match (scripted, &script_entry) {
            (true, Some(e)) => e.as_str(),
            _ => view.type_name,
        };
        let mut chain = table.chain(entry_type).unwrap_or_default();
        let leaf_mapped = chain
            .last()
            .is_some_and(|e| e.status != MapStatus::Unmapped);
        if chain.is_empty() {
            let spatial = matches!(view.get("transform"), Some(GodotVariant::Transform3D(_)));
            extras.entries.push(entry(
                Severity::Info,
                ReportCategory::Node,
                at(""),
                &format!("type:{}", view.type_name),
                format!(
                    "{} is not in the node table{}",
                    view.type_name,
                    if spatial {
                        "; its transform is kept as a Node3D's"
                    } else {
                        ""
                    }
                ),
            ));
            if spatial {
                chain = table.chain("Node3D").unwrap_or_default();
            }
        }
        let used: Vec<_> = chain
            .iter()
            .filter(|e| e.status != MapStatus::Unmapped)
            .copied()
            .collect();
        let mut plan = Self {
            mappers: Vec::new(),
            property_maps: used.iter().map(|e| &e.property_map).collect(),
            mapped: leaf_mapped,
            scripted,
        };
        for e in used {
            let Some(name) = &e.mapper else { continue };
            match mappers.get(name) {
                Some(m) => plan.mappers.push(m),
                None => extras.entries.push(entry(
                    Severity::NeedsAgent,
                    ReportCategory::Node,
                    at(""),
                    &format!("mapper:{name}"),
                    format!(
                        "the table maps {} with mapper {name}, which is not registered",
                        e.godot_type
                    ),
                )),
            }
        }
        plan
    }

    fn reads(&self, key: &str) -> bool {
        self.property_maps.iter().any(|m| names_property(m, key))
    }
}

/// The table entry naming the node's script file (`script:<file name>`), if it has one.
fn script_entry(view: &NodeView<'_>) -> Option<String> {
    let Some(Resolved::External { path, .. }) = view.resource("script") else {
        return None;
    };
    let file = path.relative().rsplit('/').next()?;
    Some(format!("script:{file}"))
}

/// The node's script as a translation unit reference (field values filled by the caller).
fn script(
    view: &NodeView<'_>,
    extras: &mut SceneExtras,
    at: &dyn Fn(&str) -> SourceRef,
) -> Option<IxScriptRef> {
    view.get("script")?;
    let path = match view.resource("script") {
        Some(Resolved::External { path, .. }) => path,
        _ => {
            extras.entries.push(entry(
                Severity::NeedsAgent,
                ReportCategory::Script,
                at("script"),
                "script",
                "built-in (sub-resource) scripts are not translation units yet; move the script to a file",
            ));
            return None;
        }
    };
    let language = match path.relative().rsplit_once('.').map(|(_, ext)| ext) {
        Some("gd") => IxScriptLanguage::GdScript,
        Some("cs") => IxScriptLanguage::CSharp,
        _ => {
            extras.entries.push(entry(
                Severity::NeedsAgent,
                ReportCategory::Script,
                at("script"),
                "script",
                format!("{path} is not a GDScript or C# file"),
            ));
            return None;
        }
    };
    let unit = IxScriptRef {
        unit_id: path.relative().to_owned(),
        language,
        source_path: path.relative().to_owned(),
        field_values: BTreeMap::new(),
        singleton: None,
    };
    if !extras.scripts.iter().any(|s| s.unit_id == unit.unit_id) {
        extras.scripts.push(unit.clone());
    }
    Some(unit)
}

/// The engine layer of a physics object: its lowest set bit (Godot layer n is engine n - 1; none
/// when it is on no layer). Its collider's groups carry every bit (M21 21.95).
fn layer(bits: CollisionBits) -> Option<u32> {
    (bits.layer != 0).then(|| bits.layer.trailing_zeros())
}

/// Each node's instance origins (instanced scenes it came from, outermost first).
fn add_instance_origins(flat: &FlatScene, nodes: &mut [IxNode]) {
    let by_path: BTreeMap<&str, &FlatNode> =
        flat.nodes.iter().map(|n| (n.path.as_str(), n)).collect();
    // The files each instance root's subtree was expanded from.
    let mut expanded: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for n in flat.nodes.iter().filter(|n| !n.instances.is_empty()) {
        let set: BTreeSet<usize> = flat
            .nodes
            .iter()
            .filter(|m| within(&m.path, &n.path))
            .flat_map(|m| m.instances.iter().map(|s| s.0))
            .collect();
        expanded.insert(n.path.as_str(), set);
    }
    for (node, flat_node) in nodes.iter_mut().zip(&flat.nodes) {
        let mut chain = Vec::new();
        let mut at = Some(flat_node.path.as_str());
        let mut ancestors = Vec::new();
        while let Some(p) = at {
            ancestors.push(p);
            at = parent_path(p);
        }
        for a in ancestors.into_iter().rev() {
            let Some(root) = by_path.get(a) else { continue };
            let Some(files) = expanded.get(a) else {
                continue;
            };
            if a == flat_node.path || files.contains(&flat_node.source.0) {
                chain.extend(
                    root.instances
                        .iter()
                        .filter_map(|s| flat.sources.get(s.0))
                        .map(|p| file_id(p).to_string()),
                );
            }
        }
        node.instance_of = chain;
    }
}

/// Whether `path` is `root` or below it.
fn within(path: &str, root: &str) -> bool {
    root == "." || path == root || path.starts_with(&format!("{root}/"))
}

/// Overrides that name no node, reported.
fn report_leftovers(id: &IxId, flat: &FlatScene, extras: &mut SceneExtras) {
    for u in &flat.unresolved {
        let file = flat
            .sources
            .get(u.source.0)
            .map_or_else(String::new, ToString::to_string);
        extras.entries.push(entry(
            Severity::Dropped,
            ReportCategory::Prefab,
            SourceRef {
                file: id.to_string(),
                object: u.path.clone(),
                property_path: String::new(),
            },
            "override",
            format!(
                "{file} overrides {}, which the instanced scene does not have",
                u.path
            ),
        ));
    }
}

/// A scene's display name: its file stem.
fn stem(path: &ResPath) -> String {
    let name = path
        .relative()
        .rsplit('/')
        .next()
        .unwrap_or(path.relative());
    name.split_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_owned()
}

pub(crate) fn entry(
    severity: Severity,
    category: ReportCategory,
    at: SourceRef,
    feature: &str,
    message: impl Into<String>,
) -> ReportEntry {
    ReportEntry::new(severity, category, at, feature, message)
}
