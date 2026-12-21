//! A level's actors → interchange nodes. Each actor keeps its node (id, name, parent, tags,
//! transform); its root component's data goes on that node and every other component becomes
//! a child node `<actor>/<component>` under its attach parent. Components are mapped by class
//! (`component.rs`); what a mapper doesn't read stays as an `Unknown` `<Class>:properties`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_import_model::{ModelOutline, OutlineReader};
use concordia_interchange::{
    IxComponent, IxCoordSys, IxDocument, IxId, IxMaterial, IxMeshRef, IxNode, IxPhysicsMaterial,
    IxScene, IxScriptLanguage, IxScriptRef, IxTrs, ReportCategory, Severity,
};
use glam::DVec3;
use serde_json::{Map, Value};

use crate::bundle::Bundle;
use crate::component;
use crate::glb::GlbAxes;
use crate::material::{self, MaterialCx, Textures};
use crate::report::{At, Report};

/// A component's properties, remembering which were read.
pub(crate) struct Props<'a> {
    map: &'a Map<String, Value>,
    read: RefCell<BTreeSet<String>>,
}

impl<'a> Props<'a> {
    pub fn new(map: &'a Map<String, Value>) -> Self {
        Self {
            map,
            read: RefCell::new(BTreeSet::new()),
        }
    }

    /// The raw value of `key` (marking it read).
    pub fn get(&self, key: &str) -> Option<&'a Value> {
        self.read.borrow_mut().insert(key.to_owned());
        self.map.get(key).filter(|v| !v.is_null())
    }

    pub fn f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    pub fn str(&self, key: &str) -> Option<&'a str> {
        self.get(key).and_then(Value::as_str)
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }

    /// Marks keys read without using them.
    pub fn consume(&self, keys: &[&str]) {
        let mut read = self.read.borrow_mut();
        read.extend(keys.iter().map(|k| (*k).to_owned()));
    }

    /// The properties nobody read.
    pub fn leftovers(&self) -> Map<String, Value> {
        let read = self.read.borrow();
        self.map
            .iter()
            .filter(|(k, _)| !read.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

/// One Unreal component of an actor.
pub(crate) struct Component<'a> {
    /// Its name.
    pub name: &'a str,
    /// Its class without the package (`StaticMeshComponent`).
    pub class: &'a str,
    /// The node it maps onto.
    pub node_id: String,
    /// Its properties.
    pub props: Props<'a>,
    /// Report location.
    pub at: At,
    /// The actor's height along the document's up axis (document units).
    pub height: f64,
    /// Product of the scales from the level down to this component (colliders don't scale with
    /// their entity, so shapes bake it in).
    pub world_scale: DVec3,
}

/// What mapping a component produced.
#[derive(Default)]
pub(crate) struct Out {
    /// Components for the component's node.
    pub components: Vec<IxComponent>,
    /// Child nodes (e.g. the node that draws a GLB).
    pub children: Vec<IxNode>,
    /// The node's physics layer.
    pub layer: Option<u32>,
    /// The component is hidden in game: its node is not drawn.
    pub hidden: bool,
}

/// How a material ended up mapped: once for every mesh, or per mesh when it uses the GLB's
/// baked material.
enum MaterialUse {
    Shared(IxId),
    PerMesh,
}

/// Everything mapping reads and collects across a bundle.
pub(crate) struct Cx<'b> {
    pub bundle: &'b Bundle,
    outlines: &'b [Arc<dyn OutlineReader>],
    pub glb: GlbAxes,
    pub glb_node: IxTrs,
    /// Metres per document unit.
    pub metres_per_unit: f64,
    /// The document's up axis.
    up: DVec3,
    pub level_file: String,
    pub assets: BTreeMap<String, (String, concordia_interchange::IxAssetKind)>,
    pub report: Report,
    pub textures: Textures,
    pub materials: BTreeMap<String, IxMaterial>,
    material_uses: BTreeMap<String, MaterialUse>,
    pub physics_materials: BTreeMap<String, IxPhysicsMaterial>,
    pub scripts: BTreeMap<String, IxScriptRef>,
    outline_cache: BTreeMap<String, Option<ModelOutline>>,
}

impl<'b> Cx<'b> {
    pub fn new(
        bundle: &'b Bundle,
        outlines: &'b [Arc<dyn OutlineReader>],
        sys: &IxCoordSys,
    ) -> Result<Self, String> {
        let glb = GlbAxes::from_rows(&bundle.manifest.glb_from_unreal, sys)?;
        let glb_node = glb.correction(sys)?;
        Ok(Self {
            bundle,
            outlines,
            glb,
            glb_node,
            metres_per_unit: sys.meters_per_unit,
            up: DVec3::from_array(sys.up.vector()),
            level_file: String::new(),
            assets: BTreeMap::new(),
            report: Report::default(),
            textures: Textures::default(),
            materials: BTreeMap::new(),
            material_uses: BTreeMap::new(),
            physics_materials: BTreeMap::new(),
            scripts: BTreeMap::new(),
            outline_cache: BTreeMap::new(),
        })
    }

    /// The bundle path of a document asset, if the level lists it.
    pub fn asset_path(&self, id: &str) -> Option<&str> {
        self.assets.get(id).map(|(p, _)| p.as_str())
    }

    /// The outline of the model asset `id` (cached; `None` if unreadable, reported once).
    pub fn outline(&mut self, id: &str, at: &At) -> Option<&ModelOutline> {
        if !self.outline_cache.contains_key(id) {
            let outline = self.read_outline(id);
            let outline = outline
                .map_err(|why| {
                    self.report.add(
                        Severity::Dropped,
                        ReportCategory::Asset,
                        at,
                        "glb",
                        format!("model {id} can't be outlined: {why}"),
                    )
                })
                .ok();
            self.outline_cache.insert(id.to_owned(), outline);
        }
        self.outline_cache.get(id).and_then(Option::as_ref)
    }

    fn read_outline(&self, id: &str) -> Result<ModelOutline, String> {
        let path = self.asset_path(id).ok_or("the level lists no such asset")?;
        let ext = path
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let reader = self
            .outlines
            .iter()
            .find(|r| r.outline_extensions().contains(&ext.as_str()))
            .ok_or_else(|| format!("no outline reader for .{ext}"))?;
        let bytes = std::fs::read(self.bundle.path(path)).map_err(|e| e.to_string())?;
        reader.outline(&bytes)
    }

    /// The material id a mesh uses for material `path`, mapping it on first use.
    pub fn material(&mut self, path: &str, baked: Option<IxMeshRef>) -> IxId {
        let per_mesh_key = baked.as_ref().map(|b| format!("{path}#{}", b.asset));
        match self.material_uses.get(path) {
            Some(MaterialUse::Shared(id)) => return id.clone(),
            Some(MaterialUse::PerMesh) => {
                let key = per_mesh_key.clone().unwrap_or_else(|| path.to_owned());
                if let Some(MaterialUse::Shared(id)) = self.material_uses.get(&key) {
                    return id.clone();
                }
            }
            None => {}
        }
        let file = self
            .bundle
            .manifest
            .files
            .iter()
            .find(|f| f.source == path && f.kind.starts_with("material"))
            .map(|f| f.path.clone())
            .unwrap_or_default();
        let mut mcx = MaterialCx {
            bundle: self.bundle,
            report: &mut self.report,
            textures: &mut self.textures,
            at: At::new(&file, &format!("unreal:{path}")),
        };
        let m = material::map_material(path, baked, &mut mcx);
        let id = m.id.clone();
        let complex = m.model.is_none();
        match (complex, per_mesh_key) {
            (false, _) => {
                self.material_uses
                    .insert(path.to_owned(), MaterialUse::Shared(id.clone()));
            }
            (true, key) => {
                self.material_uses
                    .insert(path.to_owned(), MaterialUse::PerMesh);
                let key = match m.from_model {
                    Some(_) => key.unwrap_or_else(|| path.to_owned()),
                    None => path.to_owned(),
                };
                self.material_uses
                    .insert(key, MaterialUse::Shared(id.clone()));
            }
        }
        self.materials.entry(id.as_str().to_owned()).or_insert(m);
        id
    }
}

/// The actor record (`Actor` component) the exporter writes first.
struct ActorRecord<'a> {
    class: &'a str,
    blueprint: Option<&'a str>,
    folder: &'a str,
    raw: &'a Value,
}

fn actor_record(n: &IxNode) -> Option<ActorRecord<'_>> {
    n.components.iter().find_map(|c| match c {
        IxComponent::Unknown { source_type, raw } if source_type == "Actor" => Some(ActorRecord {
            class: raw.get("class").and_then(Value::as_str).unwrap_or(""),
            blueprint: raw.get("blueprint").and_then(Value::as_str),
            folder: raw.get("folder").and_then(Value::as_str).unwrap_or(""),
            raw,
        }),
        _ => None,
    })
}

/// A raw component record.
struct Raw<'a> {
    name: &'a str,
    class: &'a str,
    attach_parent: Option<&'a str>,
    transform: IxTrs,
    properties: &'a Map<String, Value>,
}

fn raw_component(c: &IxComponent) -> Option<Raw<'_>> {
    let IxComponent::Unknown { source_type, raw } = c else {
        return None;
    };
    if source_type == "Actor" {
        return None;
    }
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    Some(Raw {
        name: raw.get("name")?.as_str()?,
        class: raw.get("class")?.as_str()?,
        attach_parent: raw.get("attach_parent").and_then(Value::as_str),
        transform: serde_json::from_value(raw.get("relative_transform")?.clone()).ok()?,
        properties: raw
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or_else(|| EMPTY.get_or_init(Map::new)),
    })
}

/// `/Script/Engine.StaticMeshComponent` → `StaticMeshComponent`.
pub(crate) fn short_class(class: &str) -> &str {
    class.rsplit('.').next().unwrap_or(class)
}

/// Every actor's scale times its parents', by actor id.
fn actor_scales(nodes: &[IxNode]) -> BTreeMap<&str, DVec3> {
    let by_id: BTreeMap<&str, &IxNode> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut out = BTreeMap::new();
    for n in nodes {
        let mut s = DVec3::ONE;
        let mut at = Some(n);
        let mut guard = 0;
        while let Some(node) = at {
            s *= DVec3::from(node.transform.scale).abs();
            at = node
                .parent
                .as_ref()
                .and_then(|p| by_id.get(p.as_str()).copied());
            guard += 1;
            if guard > nodes.len() {
                break;
            }
        }
        out.insert(n.id.as_str(), s);
    }
    out
}

/// Maps one level document (Unreal space) to a scene.
pub(crate) fn map_level(level: &IxDocument, cx: &mut Cx<'_>) -> Vec<IxScene> {
    for a in &level.assets {
        cx.assets
            .insert(a.id.as_str().to_owned(), (a.path.clone(), a.kind));
    }
    level
        .scenes
        .iter()
        .map(|s| {
            let scales = actor_scales(&s.nodes);
            let parents: BTreeSet<&str> = s
                .nodes
                .iter()
                .filter_map(|n| n.parent.as_ref())
                .map(IxId::as_str)
                .collect();
            let mut nodes = Vec::new();
            for n in &s.nodes {
                let attached = parents.contains(n.id.as_str());
                nodes.extend(map_actor(n, scales[n.id.as_str()], attached, cx));
            }
            IxScene {
                id: s.id.clone(),
                name: s.name.clone(),
                nodes,
            }
        })
        .collect()
}

/// An actor → its node and its components' nodes; `attached`: other actors are attached to it.
fn map_actor(n: &IxNode, scale: DVec3, attached: bool, cx: &mut Cx<'_>) -> Vec<IxNode> {
    let at = At::new(&cx.level_file, n.id.as_str());
    let mut actor = IxNode {
        components: Vec::new(),
        ..n.clone()
    };
    let record = actor_record(n);
    if let Some(r) = &record {
        actor_meta(r, &mut actor, &at, cx);
    }
    let raws: Vec<(usize, Option<Raw<'_>>)> = n
        .components
        .iter()
        .enumerate()
        .filter(|(_, c)| !matches!(c, IxComponent::Unknown { source_type, .. } if source_type == "Actor"))
        .map(|(i, c)| (i, raw_component(c)))
        .collect();
    let root = raws.iter().find_map(|(_, r)| {
        r.as_ref()
            .filter(|r| r.attach_parent.is_none())
            .map(|r| r.name)
    });
    let mut out = vec![];
    let mut children = Vec::new();
    let mut scales: BTreeMap<&str, DVec3> = BTreeMap::new();
    if let Some(root) = root {
        scales.insert(root, scale);
    }
    for (i, raw) in &raws {
        let Some(raw) = raw else {
            // Not a raw record: already an interchange component; kept as is.
            actor.components.push(n.components[*i].clone());
            continue;
        };
        let is_root = Some(raw.name) == root;
        let node_id = match is_root {
            true => n.id.as_str().to_owned(),
            false => format!("{}/{}", n.id, raw.name),
        };
        let parent_scale = raw
            .attach_parent
            .and_then(|p| scales.get(p).copied())
            .unwrap_or(scale);
        let world_scale = match is_root {
            true => scale,
            false => parent_scale * DVec3::from(raw.transform.scale).abs(),
        };
        scales.insert(raw.name, world_scale);
        let comp = Component {
            name: raw.name,
            class: short_class(raw.class),
            node_id: node_id.clone(),
            props: Props::new(raw.properties),
            at: at.with(&format!("components[{}]", raw.name)),
            height: DVec3::from(n.transform.translation).dot(cx.up),
            world_scale,
        };
        let mapped = component::map(&comp, record.as_ref().map(|r| r.raw), cx);
        if mapped.hidden {
            let actors = is_root && attached;
            report_hidden_attachments(raw.name, &raws, actors, &comp.at, cx);
        }
        let mut extra = leftovers(&comp, raw.class);
        match is_root {
            true => {
                actor.components.extend(mapped.components);
                actor.components.append(&mut extra);
                actor.layer = actor.layer.or(mapped.layer);
                actor.visible &= !mapped.hidden;
            }
            false => {
                let parent = match raw.attach_parent {
                    Some(p) if Some(p) == root => n.id.clone(),
                    Some(p)
                        if raws
                            .iter()
                            .any(|(_, r)| r.as_ref().is_some_and(|r| r.name == p)) =>
                    {
                        IxId::new(format!("{}/{p}", n.id))
                    }
                    other => {
                        cx.report.add(
                            Severity::Approximated,
                            ReportCategory::Scene,
                            &comp.at.with("attach_parent"),
                            "attach_parent",
                            format!("attach parent {other:?} is not a component of the actor; the actor is used"),
                        );
                        n.id.clone()
                    }
                };
                let mut components = mapped.components;
                components.append(&mut extra);
                children.push(IxNode {
                    id: IxId::new(node_id.clone()),
                    name: raw.name.to_owned(),
                    parent: Some(parent),
                    transform: raw.transform,
                    active: true,
                    visible: !mapped.hidden,
                    tags: Vec::new(),
                    layer: mapped.layer,
                    collision: None,
                    pickable: true,
                    components,
                    prefab_instance: None,
                    instance_of: Vec::new(),
                });
            }
        }
        children.extend(mapped.children);
    }
    if let Some(r) = &record {
        crate::landscape::map_landscape(r.raw, &mut actor, scale, &at, cx);
        if short_class(r.class) == "PostProcessVolume" {
            crate::post::map_volume(r.raw, &mut actor, &at, cx);
        }
    }
    out.push(actor);
    out.extend(children);
    out
}

/// A hidden component hides what is attached to it (entities inherit `Hidden`), which Unreal's
/// per-component visibility doesn't: reported when a shown component or other `actors` would be.
fn report_hidden_attachments(
    name: &str,
    raws: &[(usize, Option<Raw<'_>>)],
    actors: bool,
    at: &At,
    cx: &mut Cx<'_>,
) {
    let shown: Vec<&str> = raws
        .iter()
        .filter_map(|(_, r)| r.as_ref())
        .filter(|r| r.attach_parent == Some(name) && !component::hidden(&Props::new(r.properties)))
        .map(|r| r.name)
        .collect();
    if shown.is_empty() && !actors {
        return;
    }
    let what = match (shown.is_empty(), actors) {
        (false, true) => format!("components {shown:?} and the actors attached to it"),
        (false, false) => format!("components {shown:?}"),
        _ => "the actors attached to it".to_owned(),
    };
    cx.report.add(
        Severity::Approximated,
        ReportCategory::Component,
        &at.with("visible"),
        "hidden",
        format!(
            "the component is hidden in game; hiding is inherited here, so {what} are hidden too, \
             though Unreal shows them"
        ),
    );
}

/// What the actor record says: Blueprint → translation unit, folder → report.
fn actor_meta(r: &ActorRecord<'_>, actor: &mut IxNode, at: &At, cx: &mut Cx<'_>) {
    if !r.folder.is_empty() {
        cx.report.add(
            Severity::Info,
            ReportCategory::Node,
            &at.with("folder"),
            "folder",
            format!("editor folder {:?} ({}) is not kept", r.folder, r.class),
        );
    }
    let Some(bp) = r.blueprint else {
        return;
    };
    let file = cx
        .bundle
        .manifest
        .files
        .iter()
        .find(|f| f.kind == "blueprint" && f.source == bp)
        .map(|f| f.path.clone());
    let Some(file) = file else {
        cx.report.add(
            Severity::NeedsAgent,
            ReportCategory::Script,
            &at.with("blueprint"),
            "blueprint",
            format!(
                "Blueprint {bp} is not in the bundle ({}); its logic is lost",
                cx.bundle.skipped(bp).unwrap_or("not exported")
            ),
        );
        return;
    };
    let script = IxScriptRef {
        unit_id: file.clone(),
        language: IxScriptLanguage::Blueprint,
        source_path: file.clone(),
        field_values: BTreeMap::new(),
        singleton: None,
    };
    cx.scripts.entry(file).or_insert_with(|| script.clone());
    actor.components.push(IxComponent::Script(script));
}

/// The properties no mapper read, as an `Unknown` (kept in provenance by lowering).
fn leftovers(c: &Component<'_>, full_class: &str) -> Vec<IxComponent> {
    let rest = c.props.leftovers();
    if rest.is_empty() {
        return Vec::new();
    }
    vec![IxComponent::Unknown {
        source_type: format!("{}:properties", c.class),
        raw: serde_json::json!({ "name": c.name, "class": full_class, "properties": rest }),
    }]
}
