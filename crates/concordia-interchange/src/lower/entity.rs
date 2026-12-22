//! Flattened nodes to engine entities: built-in components for what maps, report entries and
//! provenance for what doesn't (never unknown components in scenes).

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{AssetRef, MeshRenderer};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_physics::{
    AxisLocks, BodyKind, CharacterController, Collider, ColliderShape, CollisionGroups,
    NotPickable, OverlapEvents, PhysicsLayer, RigidBody,
};
use concordia_reflect::{DynReflect, Reflect};
use concordia_scene::EntityDoc;
use concordia_scene::builtin::{Hidden, Inactive, Name, OwnedBy, Parent, Tags, Transform};

use super::CoverageOutcome;
use super::anim::AnimRefs;
use super::assets::Assets;
use super::ctx::{Ctx, entry, source};
use super::flatten::FlatNode;
use super::light::{EngineLight, camera, light};
use super::script::{self, ScriptScope};
use super::skins::{Drivers, SkinOf, skin_components};
use super::world::ui::{ThemeRef, UiScope};
use super::world::{audio, environment, nav, ui, vfx};
use crate::model::{
    IxBody, IxBodyKind, IxCollider, IxCombine, IxComponent, IxMaterial, IxMeshRef,
    IxPhysicsMaterial, IxShape, IxShapeAxis, IxTrs,
};
use crate::provenance::{ProvenanceRecord, UnmappedItem};
use crate::report::{ReportCategory, ReportEntry, Severity, SourceRef};

/// What entity lowering reads besides the nodes.
pub(crate) struct Refs<'a, 'd> {
    pub assets: &'a Assets<'d>,
    /// Lowered clips and graphs, for players (M21 21.5).
    pub anim: &'a AnimRefs,
    pub materials: &'a BTreeMap<String, AssetRef>,
    /// The per-instance parameters each material declares, by interchange id (M21 21.10).
    pub material_params: &'a super::instance_params::Declared,
    pub physics_materials: BTreeMap<&'d str, &'d IxPhysicsMaterial>,
    /// The document's materials by id, for what lowering reads of their source (M21 21.22).
    pub source_materials: BTreeMap<&'d str, &'d IxMaterial>,
    pub themes: &'a BTreeMap<String, ThemeRef>,
    /// The root every UI tree starts from (the document's `ui` scaling).
    pub ui_root: concordia_ui::UiRoot,
    /// Bound autoloads as (name, unit id), each an entity in every scene (M5 5.8).
    pub autoloads: Vec<(&'d str, &'d str)>,
    /// Particle systems saved as their own resources, which a node playing one plays (M21
    /// 21.76).
    pub effects: &'d [crate::model::IxEffect],
}

/// Where the entities go: the container's id, the output file and the id kind.
pub(crate) struct Target<'a> {
    pub container: &'a str,
    pub output: &'a str,
    pub id_kind: &'a str,
    /// Whether bound autoloads join it (scenes do; prefabs don't).
    pub autoloads: bool,
}

/// An engine component by type name.
pub(crate) type Named = (String, Box<dyn DynReflect>);

/// `value` under its type name.
/// A node's culling bounds (since 1.68): the margin and the custom box, as `CullBounds` holds them.
fn cull_bounds(c: &crate::model::IxCullBounds) -> concordia_render_types::CullBounds {
    let v = |p: [f64; 3]| concordia_core::math::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
    let [lo, hi] = c.custom.unwrap_or_default();
    concordia_render_types::CullBounds {
        margin: (c.margin as f32).max(0.0),
        custom_min: v(lo),
        custom_max: v(hi),
    }
}

pub(crate) fn named<T: Reflect + DynReflect>(value: T) -> Named {
    (T::type_info().name.to_owned(), Box::new(value))
}

/// The entities of `nodes`, with their provenance records.
pub(crate) fn entities(
    nodes: &[FlatNode],
    target: &Target<'_>,
    refs: &Refs<'_, '_>,
    ctx: &mut Ctx<'_>,
) -> Vec<EntityDoc> {
    let ids: BTreeMap<&str, EntityId> = nodes
        .iter()
        .filter_map(|n| Some((n.id.as_str(), entity_id(target, &n.id, ctx)?)))
        .collect();
    let cyclic = cyclic_parents(nodes);
    let scopes = ui_scopes(nodes);
    let autoloads: &[(&str, &str)] = match target.autoloads {
        true => &refs.autoloads,
        false => &[],
    };
    let scripts = ScriptScope {
        ids: &ids,
        nodes,
        autoloads: script::autoload_ids(autoloads, target, ctx),
        materials: refs.materials,
        assets: refs.assets,
    };
    let drivers = Drivers::of(nodes);
    let mut out = Vec::new();
    for n in nodes {
        let Some(&id) = ids.get(n.id.as_str()) else {
            continue;
        };
        let mut components = BTreeMap::new();
        let mut unmapped = n.unmapped.clone();
        node_components(n, target, &ids, &cyclic, &mut components, ctx);
        let scope = scopes.get(n.id.as_str()).copied().unwrap_or_default();
        let scope = Scopes {
            ui: scope,
            scripts: &scripts,
            drivers: &drivers,
        };
        component_list(n, target, refs, scope, &mut components, &mut unmapped, ctx);
        ctx.records.push(ProvenanceRecord {
            source: format!("{}/{}", target.container, n.id),
            output: target.output.to_owned(),
            entity: Some(id),
            instance_of: n.instance_of.clone(),
            unmapped,
            hoisted_from: n.hoisted_from.clone(),
        });
        out.push(EntityDoc::new(id, components.into_iter().collect()));
    }
    out.extend(script::autoload_entities(autoloads, &scripts, target, ctx));
    out
}

/// What a node's components resolve against.
#[derive(Clone, Copy)]
struct Scopes<'s, 'a> {
    ui: UiScope<'s>,
    scripts: &'s ScriptScope<'a>,
    drivers: &'s Drivers<'a>,
}

/// The entity id of node `id` in the target (ADR-0121).
pub(crate) fn entity_id(target: &Target<'_>, id: &str, ctx: &Ctx<'_>) -> Option<EntityId> {
    ctx.id(target.id_kind, &format!("{}/{id}", target.container))
        .ok()
}

/// The UI element of a node, if it has one.
fn ui_element(n: &FlatNode) -> Option<&crate::model::IxUiElement> {
    n.node.components.iter().find_map(|c| match c {
        IxComponent::Ui(u) => Some(u),
        _ => None,
    })
}

/// What each UI element inherits: the nearest theme up its chain and its parent's layout.
fn ui_scopes(nodes: &[FlatNode]) -> BTreeMap<&str, UiScope<'_>> {
    let by_id: BTreeMap<&str, &FlatNode> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut out = BTreeMap::new();
    for n in nodes.iter().filter(|n| ui_element(n).is_some()) {
        let parent = n.parent.as_deref().and_then(|p| by_id.get(p)).copied();
        let mut theme = None;
        let mut at = Some(n);
        let mut seen = BTreeSet::new();
        while let Some(m) = at.filter(|m| seen.insert(m.id.as_str())) {
            theme = ui_element(m).and_then(|u| u.theme.as_ref());
            if theme.is_some() {
                break;
            }
            at = m.parent.as_deref().and_then(|p| by_id.get(p)).copied();
        }
        let scope = UiScope {
            theme,
            parent_layout: parent.and_then(ui_element).map(|u| &u.layout),
        };
        out.insert(n.id.as_str(), scope);
    }
    out
}

/// Nodes whose parent chain loops back to themselves.
fn cyclic_parents(nodes: &[FlatNode]) -> BTreeSet<String> {
    let parent: BTreeMap<&str, &str> = nodes
        .iter()
        .filter_map(|n| Some((n.id.as_str(), n.parent.as_deref()?)))
        .collect();
    let mut out = BTreeSet::new();
    for n in nodes {
        let mut seen = BTreeSet::from([n.id.as_str()]);
        let mut at = n.id.as_str();
        while let Some(&p) = parent.get(at) {
            if !seen.insert(p) {
                out.insert(n.id.clone());
                break;
            }
            at = p;
        }
    }
    out
}

/// Name, Transform, Parent (or, for a hoisted body, `OwnedBy` its source parent) and Tags.
fn node_components(
    n: &FlatNode,
    target: &Target<'_>,
    ids: &BTreeMap<&str, EntityId>,
    cyclic: &BTreeSet<String>,
    out: &mut BTreeMap<String, Box<dyn DynReflect>>,
    ctx: &mut Ctx<'_>,
) {
    let at = |path: &str| source(target.container, &n.id, path);
    let (k, v) = named(Name(n.node.name.clone()));
    out.insert(k, v);
    let (k, v) = named(transform(&n.node.transform).unwrap_or_else(|| {
        ctx.report(entry(
            Severity::Blocked,
            ReportCategory::Node,
            at("transform"),
            "transform",
            format!(
                "transform {:?} is not finite; identity is used",
                n.node.transform
            ),
        ));
        Transform::default()
    }));
    out.insert(k, v);
    if let Some(parent) = &n.parent {
        match (ids.get(parent.as_str()), cyclic.contains(&n.id)) {
            (Some(&p), false) => {
                let (k, v) = named(Parent(p));
                out.insert(k, v);
            }
            (_, cyclic) => {
                let why = match cyclic {
                    true => "the parent chain loops",
                    false => "the parent is not in this scene or prefab",
                };
                ctx.report(entry(
                    Severity::Approximated,
                    ReportCategory::Scene,
                    at("parent"),
                    "parent",
                    format!("{why} ({parent}); the node imports as a root"),
                ));
            }
        }
    }
    let mut tags = n.node.tags.clone();
    if let Some(from) = &n.hoisted_from {
        tags.push(concordia_scene::builtin::HOISTED_TAG.to_owned());
        // Despawned with the parent it was lifted out of (Unreal: components go with their actor).
        if let Some(&owner) = ids.get(from.as_str()) {
            let (k, v) = named(OwnedBy(owner));
            out.insert(k, v);
        }
    }
    if !tags.is_empty() {
        let (k, v) = named(Tags(tags));
        out.insert(k, v);
    }
    if !n.node.active {
        let (k, v) = named(Inactive {});
        out.insert(k, v);
    }
    if !n.node.visible {
        let (k, v) = named(Hidden {});
        out.insert(k, v);
    }
    if !n.node.pickable {
        let (k, v) = named(NotPickable {});
        out.insert(k, v);
    }
    let has_collider = n
        .node
        .components
        .iter()
        .any(|c| matches!(c, IxComponent::Collider(_)));
    if let (Some(layer), false) = (n.node.layer, has_collider) {
        ctx.report(entry(
            Severity::Info,
            ReportCategory::Physics,
            at("layer"),
            "layer",
            format!("layer {layer} applies to colliders only; this node has none"),
        ));
    }
}

pub(crate) fn transform(t: &IxTrs) -> Option<Transform> {
    let f = |v: f64| v as f32;
    let out = Transform {
        translation: Vec3::from_array(t.translation.map(f)),
        rotation: Quat::from_array(t.rotation.map(f)).normalize(),
        scale: Vec3::from_array(t.scale.map(f)),
    };
    (out.translation.is_finite() && out.rotation.is_finite() && out.scale.is_finite())
        .then_some(out)
}

/// What happened to one source component.
pub(crate) enum Lowered {
    Mapped(Vec<Named>),
    Unmapped(Box<ReportEntry>),
}

/// A component reported instead of mapped.
pub(crate) fn not_mapped(entry: ReportEntry) -> Lowered {
    Lowered::Unmapped(Box::new(entry))
}

fn component_list(
    n: &FlatNode,
    target: &Target<'_>,
    refs: &Refs<'_, '_>,
    scope: Scopes<'_, '_>,
    out: &mut BTreeMap<String, Box<dyn DynReflect>>,
    unmapped: &mut Vec<UnmappedItem>,
    ctx: &mut Ctx<'_>,
) {
    let mut first_collider = true;
    let capsule = character_capsule(&n.node);
    let slot = Slot {
        layer: n.node.layer,
        groups: n.node.collision.map(|b| CollisionGroups {
            member: b.layers,
            mask: b.mask,
        }),
    };
    for (i, c) in n.node.components.iter().enumerate() {
        let at = source(target.container, &n.id, &format!("components[{i}]"));
        let lowered = match c {
            IxComponent::Collider(col) if !first_collider => not_mapped(extra_collider(&at, col)),
            IxComponent::Collider(_) if capsule.is_some() => {
                first_collider = false;
                Lowered::Mapped(Vec::new())
            }
            IxComponent::Collider(col) => {
                first_collider = false;
                collider(col, slot, moves(&n.node), &at, ctx)
            }
            IxComponent::RigidBody(body) if body.kind == IxBodyKind::Character => {
                character(capsule, slot, &at, ctx)
            }
            IxComponent::Script(s) => script::lower(s, n, scope.scripts, &at, ctx),
            IxComponent::Meta(values) => script::meta(values, scope.scripts, &at, ctx),
            other => component(other, n, refs, scope, &at, ctx),
        };
        match lowered {
            Lowered::Mapped(named) => {
                for (k, v) in named {
                    if out.contains_key(&k) {
                        let item = ctx.drop_item(
                            entry(
                                Severity::Dropped,
                                ReportCategory::Component,
                                at.clone(),
                                &format!("duplicate:{k}"),
                                format!(
                                    "a second {k} on one entity can't be kept; the first is used"
                                ),
                            ),
                            serde_json::to_value(c).unwrap_or_default(),
                        );
                        unmapped.push(item);
                        continue;
                    }
                    out.insert(k, v);
                }
                ctx.cover(at, CoverageOutcome::Mapped);
            }
            Lowered::Unmapped(e) => {
                unmapped.push(ctx.drop_item(*e, serde_json::to_value(c).unwrap_or_default()));
                ctx.cover(at, CoverageOutcome::Reported);
            }
        }
    }
}

/// The interchange ids of the materials `n` draws with.
fn node_materials(n: &FlatNode) -> Vec<&str> {
    n.node
        .components
        .iter()
        .flat_map(|c| match c {
            IxComponent::MeshRenderer { materials, .. }
            | IxComponent::SkinnedMesh { materials, .. }
            | IxComponent::InstancedMesh { materials, .. } => materials.as_slice(),
            _ => &[],
        })
        .map(|m| m.as_str())
        .collect()
}

fn extra_collider(at: &SourceRef, col: &IxCollider) -> ReportEntry {
    entry(
        Severity::Dropped,
        ReportCategory::Physics,
        at.clone(),
        "extra_collider",
        format!(
            "an entity has one collider; this extra {} shape is kept in provenance",
            shape_name(&col.shape)
        ),
    )
}

fn shape_name(s: &IxShape) -> &'static str {
    match s {
        IxShape::Box { .. } => "box",
        IxShape::Sphere { .. } => "sphere",
        IxShape::Capsule { .. } => "capsule",
        IxShape::Cylinder { .. } => "cylinder",
        IxShape::ConvexPoints { .. } => "convex hull",
        IxShape::Triangles { .. } => "triangles",
        IxShape::ConvexMesh { .. } => "convex mesh",
        IxShape::TriMesh { .. } => "triangle mesh",
        IxShape::Heightfield { .. } => "heightfield",
    }
}

/// Lowers every kind but colliders.
fn component(
    c: &IxComponent,
    n: &FlatNode,
    refs: &Refs<'_, '_>,
    scope: Scopes<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let later = |kind: &str, step: &str| {
        not_mapped(entry(
            Severity::NeedsAgent,
            category_of(c),
            at.clone(),
            kind,
            format!("{kind} is not lowered by interchange v1 yet ({step}); kept in provenance"),
        ))
    };
    match c {
        IxComponent::MeshRenderer {
            mesh,
            materials,
            cast_shadows,
        } => mesh_renderer(mesh, materials, *cast_shadows, refs, at, ctx),
        IxComponent::Light(l) => Lowered::Mapped(vec![match light(l, at, ctx) {
            EngineLight::Directional(d) => named(d),
            EngineLight::Point(p) => named(p),
            EngineLight::Spot(s) => named(s),
        }]),
        IxComponent::Camera(cam) => {
            let mut lowered = camera(cam, at, ctx);
            if let Some(post) = &cam.post {
                super::world::post::apply(post, &mut lowered, refs.assets, at, ctx);
            }
            Lowered::Mapped(vec![named(lowered)])
        }
        IxComponent::RigidBody(body) => rigid_body(body, n, refs, at, ctx),
        IxComponent::SkinnedMesh {
            mesh,
            materials,
            skeleton,
            skin,
            ..
        } => {
            let of = SkinOf {
                skin: skin.as_ref(),
                skeleton: skeleton.as_ref().map(|s| s.as_str()),
            };
            skinned_mesh(mesh, materials, &of, refs, scope.drivers, at, ctx)
        }
        IxComponent::InstancedMesh { .. } => super::instances::lower(c, refs, at, ctx),
        IxComponent::AudioSource {
            clip,
            volume,
            looping,
            spatial,
            autoplay,
            bus,
            pitch,
            min_distance,
            max_distance,
            max_instances,
        } => {
            let source = audio::Source {
                clip: clip.as_ref(),
                volume: *volume,
                looping: *looping,
                spatial: *spatial,
                autoplay: *autoplay,
                bus: bus.as_deref(),
                pitch: *pitch,
                min_distance: *min_distance,
                max_distance: *max_distance,
                max_instances: *max_instances,
            };
            audio::emitter(&source, refs.assets, at, ctx)
        }
        IxComponent::Animator(a) => scope.drivers.animator(&n.id, a, refs.anim, at),
        IxComponent::Terrain(_) => later(
            "Terrain",
            "terrains with PNG heightmaps; raw grids are lowered",
        ),
        IxComponent::NavVolume(v) => nav::volume(v, at, ctx),
        IxComponent::NavArea(a) => nav::area(a, at, ctx),
        IxComponent::NavAgent(a) => nav::agent(a, at, ctx),
        IxComponent::CullBounds(c) => Lowered::Mapped(vec![named(cull_bounds(c))]),
        IxComponent::Ui(u) => ui::element(u, scope.ui, refs, at, ctx),
        IxComponent::Particles(p) => vfx::particles(p, &n.node.name, refs, at, ctx),
        IxComponent::ParticleSystem(s) => {
            vfx::system(&s.emitters, s.playing, &n.node.name, refs, at, ctx)
        }
        IxComponent::Environment(e) => {
            environment::environment(e, (refs.assets, refs.materials), at, ctx)
        }
        IxComponent::FogVolume(v) => super::domains::fog_volume(v, refs.materials, at, ctx),
        IxComponent::Decal(d) => super::decal::decal(d, refs.materials, at, ctx),
        IxComponent::MaterialParams(p) => super::instance_params::material_params(
            p,
            &node_materials(n),
            refs.material_params,
            at,
            ctx,
        ),
        IxComponent::Billboard(b) => super::billboard::billboard(b, refs.assets, at, ctx),
        IxComponent::Text3d(t) => super::billboard::text(t, at, ctx),
        IxComponent::Timer(t) => super::wiring::timer(t, at, ctx),
        IxComponent::PauseMode(m) => super::wiring::pause_mode(*m),
        IxComponent::OverlapEvents(o) => Lowered::Mapped(vec![named(OverlapEvents {
            monitoring: o.monitoring,
            monitorable: o.monitorable,
            overlapping: Vec::new(),
        })]),
        IxComponent::MaterialOverlay { material } => {
            super::attach::overlay(material, refs.materials, at)
        }
        IxComponent::BoneAttachment(b) => {
            super::attach::bone(b, n, scope.drivers, scope.scripts.ids, at)
        }
        IxComponent::SignalLinks(links) => {
            super::wiring::signal_links(links, n, scope.scripts, at, ctx)
        }
        IxComponent::Script(_) => unreachable!("scripts are lowered by script::lower"),
        IxComponent::Meta(_) => unreachable!("metadata is lowered by script::meta"),
        IxComponent::Unknown { source_type, raw } => {
            not_mapped(unknown_entry(source_type, raw, at, ctx))
        }
        IxComponent::Collider(_) => unreachable!("colliders are lowered by component_list"),
    }
}

/// The entry for a component nothing maps. A type's leftover properties (`<Type>:properties`)
/// name their keys, leaving out those another entry on the node already reports; when that is
/// all of them the entry is Info.
fn unknown_entry(
    source_type: &str,
    raw: &serde_json::Value,
    at: &SourceRef,
    ctx: &Ctx<'_>,
) -> ReportEntry {
    let feature = format!("Unknown:{source_type}");
    let whole = |severity, message| {
        entry(
            severity,
            ReportCategory::Component,
            at.clone(),
            &feature,
            message,
        )
    };
    // Unreal's importer nests the leftovers under `properties`, beside the component's name.
    let raw = raw
        .get("properties")
        .filter(|p| p.is_object())
        .unwrap_or(raw);
    let (Some(type_name), Some(raw)) = (source_type.strip_suffix(":properties"), raw.as_object())
    else {
        return whole(
            Severity::Dropped,
            format!("{source_type} has no engine equivalent in interchange v1; kept in provenance"),
        );
    };
    let (covered, left): (Vec<&str>, Vec<&str>) = raw
        .keys()
        .map(String::as_str)
        .partition(|key| reported_elsewhere(key, at, ctx));
    match left.is_empty() {
        true => whole(
            Severity::Info,
            format!(
                "{type_name}'s leftover properties ({}) each have their own report entry; kept \
                 in provenance",
                covered.join(", ")
            ),
        ),
        false => whole(
            Severity::Dropped,
            format!(
                "{type_name}'s properties ({}) have no engine equivalent in interchange v1; \
                 kept in provenance",
                left.join(", ")
            ),
        ),
    }
}

/// Report features that cover a source property of another name, wherever they are filed (M21
/// 21.76): a box's `ui_material` entry, on its component, is about the node's `material`.
const COVERS: [(&str, &str); 1] = [("ui_material", "material")];

/// Whether an entry already in the report is about property `key` of the node at `at`: filed
/// under that property, or a feature covering it.
fn reported_elsewhere(key: &str, at: &SourceRef, ctx: &Ctx<'_>) -> bool {
    ctx.report.entries.iter().any(|e| {
        let p = e.source_ref.property_path.as_str();
        e.source_ref.file == at.file
            && e.source_ref.object == at.object
            && (p == key
                || p.strip_prefix(key)
                    .is_some_and(|rest| rest.starts_with('/'))
                || p.strip_suffix(key).is_some_and(|rest| rest.ends_with('/'))
                || COVERS.contains(&(e.feature.as_str(), key)))
    })
}

fn category_of(c: &IxComponent) -> ReportCategory {
    match c {
        IxComponent::Animator(_) | IxComponent::SkinnedMesh { .. } => ReportCategory::Animation,
        IxComponent::Terrain(_) => ReportCategory::Terrain,
        IxComponent::Script(_) => ReportCategory::Script,
        IxComponent::Light(_) => ReportCategory::Light,
        IxComponent::Camera(_) => ReportCategory::Camera,
        IxComponent::Collider(_) | IxComponent::RigidBody(_) | IxComponent::OverlapEvents(_) => {
            ReportCategory::Physics
        }
        _ => ReportCategory::Component,
    }
}

/// A skinned mesh: its mesh renderer, `Skinned` and the driving animator's player.
fn skinned_mesh(
    mesh: &IxMeshRef,
    materials: &[crate::IxId],
    of: &SkinOf<'_>,
    refs: &Refs<'_, '_>,
    drivers: &Drivers<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let extra = match skin_components(of, drivers, refs.anim, refs.assets, ctx) {
        Ok(extra) => extra,
        Err(why) => {
            ctx.report(entry(
                Severity::Approximated,
                ReportCategory::Animation,
                at.clone(),
                "SkinnedMesh",
                format!("{why}; the mesh is drawn in its bind pose"),
            ));
            Vec::new()
        }
    };
    match mesh_renderer(mesh, materials, true, refs, at, ctx) {
        Lowered::Mapped(mut named) => {
            named.extend(extra);
            Lowered::Mapped(named)
        }
        unmapped => unmapped,
    }
}

fn mesh_renderer(
    mesh: &IxMeshRef,
    materials: &[crate::IxId],
    cast_shadows: bool,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    match drawn_refs(mesh, materials, refs, at, ctx) {
        Ok((mesh, material)) => Lowered::Mapped(vec![named(MeshRenderer {
            mesh,
            material,
            cast_shadows,
            mobility: Default::default(),
        })]),
        Err(unmapped) => unmapped,
    }
}

/// The engine references of a drawn mesh and its (first) material; a missing material falls
/// back to the default (reported), a missing mesh drops the component.
pub(crate) fn drawn_refs(
    mesh: &IxMeshRef,
    materials: &[crate::IxId],
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Result<(AssetRef, AssetRef), Lowered> {
    let mesh_ref = match builtin(mesh.asset.as_str()) {
        Some(b) => Some(b),
        None => refs
            .assets
            .plain(ctx, mesh.asset.as_str())
            .map(|id| AssetRef::Asset {
                id,
                sub: (!mesh.sub_path.is_empty()).then(|| mesh.sub_path.clone()),
            }),
    };
    let Some(mesh_ref) = mesh_ref else {
        return Err(not_mapped(entry(
            Severity::Dropped,
            ReportCategory::Asset,
            at.clone(),
            "mesh",
            format!("mesh asset {} is not in the document", mesh.asset),
        )));
    };
    let material = match materials.first().map(|m| {
        let found = refs.materials.get(m.as_str()).cloned();
        (m, found.or_else(|| builtin(m.as_str())))
    }) {
        Some((_, Some(r))) => r,
        missing => {
            let why = match missing {
                Some((m, None)) => format!("material {m} is not in the document"),
                _ => "the mesh names no material".to_owned(),
            };
            ctx.report(
                entry(
                    Severity::Approximated,
                    ReportCategory::Material,
                    at.clone(),
                    "material",
                    why,
                )
                .with_fallback("builtin:material/default"),
            );
            AssetRef::Builtin {
                kind: "material".into(),
                name: "default".into(),
            }
        }
    };
    if materials.len() > 1 {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Material,
            at.clone(),
            "materials",
            format!(
                "the engine draws one material per mesh renderer; the first of {} is used",
                materials.len()
            ),
        ));
    }
    Ok((mesh_ref, material))
}

/// An engine built-in named `builtin:<kind>/<name>` (since 1.5: format importers map engine
/// content to built-ins).
pub(crate) fn builtin(asset: &str) -> Option<AssetRef> {
    let (kind, name) = asset.strip_prefix("builtin:")?.split_once('/')?;
    (!kind.is_empty() && !name.is_empty()).then(|| AssetRef::Builtin {
        kind: kind.to_owned(),
        name: name.to_owned(),
    })
}

/// Whether the node's body is moved by forces (only those need volume).
fn moves(node: &crate::model::IxNode) -> bool {
    node.components
        .iter()
        .any(|c| matches!(c, IxComponent::RigidBody(b) if b.kind == IxBodyKind::Dynamic))
}

/// A Y-axis shape's report when the source ran it along another axis.
/// The turn that lays an engine shape's Y axis along `axis` (M21 21.78: a capsule or cylinder
/// along X or Z is a turned Y one).
fn axis_turn(axis: IxShapeAxis) -> Quat {
    match axis {
        IxShapeAxis::X => Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2),
        IxShapeAxis::Y => Quat::IDENTITY,
        IxShapeAxis::Z => Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
    }
}

/// Triangles as a mesh, or as their hull on a moving body (a mesh has no volume).
fn triangle_shape(
    vertices: &[[f64; 3]],
    indices: &[[u32; 3]],
    moving: bool,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> ColliderShape {
    let points = vertices
        .iter()
        .map(|v| Vec3::from_array(v.map(|x| x as f32)))
        .collect();
    if !moving {
        return ColliderShape::TriMesh {
            vertices: points,
            triangles: indices.to_vec(),
        };
    }
    ctx.report(entry(
        Severity::Approximated,
        ReportCategory::Physics,
        at.clone(),
        "moving_mesh",
        "a triangle mesh has no volume, so a dynamic body can't use one; its convex hull is used",
    ));
    ColliderShape::ConvexHull { points }
}

/// A node's place in the collision filter: its layer and its per-object groups (M21 21.95).
#[derive(Clone, Copy)]
struct Slot {
    layer: Option<u32>,
    groups: Option<CollisionGroups>,
}

fn collider(
    col: &IxCollider,
    slot: Slot,
    moving: bool,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let f = |v: f64| v as f32;
    let mut turn = Quat::IDENTITY;
    let shape = match &col.shape {
        IxShape::Box { half_extents } => ColliderShape::Box {
            half_extents: Vec3::from_array(half_extents.map(f)),
        },
        IxShape::Sphere { radius } => ColliderShape::Sphere { radius: f(*radius) },
        IxShape::Capsule {
            radius,
            half_height,
            axis,
        } => {
            turn = axis_turn(*axis);
            ColliderShape::Capsule {
                half_height: f(*half_height),
                radius: f(*radius),
            }
        }
        IxShape::Cylinder {
            radius,
            half_height,
            axis,
        } => {
            turn = axis_turn(*axis);
            ColliderShape::Cylinder {
                half_height: f(*half_height),
                radius: f(*radius),
            }
        }
        IxShape::ConvexPoints { points } => ColliderShape::ConvexHull {
            points: points.iter().map(|p| Vec3::from_array(p.map(f))).collect(),
        },
        IxShape::Triangles { vertices, indices } => {
            triangle_shape(vertices, indices, moving, at, ctx)
        }
        other => {
            return not_mapped(entry(
                Severity::NeedsAgent,
                ReportCategory::Physics,
                at.clone(),
                "mesh_collider",
                format!(
                    "{} colliders are not lowered by interchange v1 yet (format importers bake them)",
                    shape_name(other)
                ),
            ));
        }
    };
    Lowered::Mapped(vec![named(Collider {
        shape,
        layer: engine_layer(slot.layer, at, ctx),
        is_sensor: col.is_sensor,
        offset: Vec3::from_array(col.offset.map(f)),
        rotation: shape_rotation(col, at, ctx) * turn,
        groups: slot.groups,
    })])
}

/// The collider's rotation (since 1.54); one that isn't a finite, non-zero quaternion is
/// reported and left out.
fn shape_rotation(col: &IxCollider, at: &SourceRef, ctx: &mut Ctx<'_>) -> Quat {
    let q = Quat::from_array(col.rotation.map(|v| v as f32));
    if q.is_finite() && q.length() > 1e-6 {
        return q.normalize();
    }
    ctx.report(entry(
        Severity::Approximated,
        ReportCategory::Physics,
        at.clone(),
        "shape_rotation",
        format!(
            "the shape's rotation {:?} isn't a rotation; it is left out",
            col.rotation
        ),
    ));
    Quat::IDENTITY
}

fn rigid_body(
    body: &IxBody,
    n: &FlatNode,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let kind = match body.kind {
        IxBodyKind::Static => BodyKind::Static,
        IxBodyKind::Dynamic => BodyKind::Dynamic,
        IxBodyKind::Kinematic => BodyKind::Kinematic,
        IxBodyKind::Character => unreachable!("characters are lowered by component_list"),
    };
    let mut rb = RigidBody {
        kind,
        mass: body.mass.map(|m| m as f32),
        linear_damping: body.linear_damping as f32,
        angular_damping: body.angular_damping as f32,
        gravity_scale: body.gravity_scale as f32,
        ccd: body.ccd,
        locks: AxisLocks {
            translation_x: body.lock_translation[0],
            translation_y: body.lock_translation[1],
            translation_z: body.lock_translation[2],
            rotation_x: body.lock_rotation[0],
            rotation_y: body.lock_rotation[1],
            rotation_z: body.lock_rotation[2],
        },
        inertia: inertia(body, at, ctx),
        ..RigidBody::default()
    };
    if kind == BodyKind::Dynamic && rb.locks.bits() == 0x3f {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Physics,
            at.clone(),
            "axis_locks",
            "every axis is locked: the body is kinematic (it holds still unless moved)",
        ));
        rb.kind = BodyKind::Kinematic;
        rb.locks = AxisLocks::default();
    }
    let material = n.node.components.iter().find_map(|c| match c {
        IxComponent::Collider(col) => col.material.as_ref(),
        _ => None,
    });
    if let Some(m) = material.and_then(|m| refs.physics_materials.get(m.as_str())) {
        rb.friction = m.friction as f32;
        rb.restitution = m.restitution as f32;
        if m.friction_combine != IxCombine::Default || m.restitution_combine != IxCombine::Default {
            ctx.report(entry(
                Severity::Approximated,
                ReportCategory::Physics,
                at.clone(),
                "combine",
                format!(
                    "combine modes {:?}/{:?} use the engine's own rule",
                    m.friction_combine, m.restitution_combine
                ),
            ));
        }
    }
    Lowered::Mapped(vec![named(rb)])
}

/// The body's inertia override (since 1.54): finite moments, none when every axis is from the
/// shape; a non-finite one is reported and left to the shape.
fn inertia(body: &IxBody, at: &SourceRef, ctx: &mut Ctx<'_>) -> Option<Vec3> {
    let i = body.inertia?;
    if !i.iter().all(|v| v.is_finite()) {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Physics,
            at.clone(),
            "inertia",
            format!("inertia {i:?} isn't finite; the shape's is used"),
        ));
        return None;
    }
    i.iter()
        .any(|v| *v > 0.0)
        .then(|| Vec3::from_array(i.map(|v| v.max(0.0) as f32)))
}

/// The capsule a character body stands in: its node's first collider, if that is a Y capsule.
fn character_capsule(node: &crate::model::IxNode) -> Option<&IxCollider> {
    let is_character = node
        .components
        .iter()
        .any(|c| matches!(c, IxComponent::RigidBody(b) if b.kind == IxBodyKind::Character));
    let first = node.components.iter().find_map(|c| match c {
        IxComponent::Collider(col) => Some(col),
        _ => None,
    })?;
    let upright = matches!(
        first.shape,
        IxShape::Capsule {
            axis: IxShapeAxis::Y,
            ..
        }
    );
    (is_character && upright).then_some(first)
}

/// A character body: a `CharacterController` from its capsule, its feet where the capsule's are
/// from the body's origin, turning with it (M21 21.95, 21.97).
fn character(
    capsule: Option<&IxCollider>,
    slot: Slot,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let Some(col) = capsule else {
        return not_mapped(entry(
            Severity::NeedsAgent,
            ReportCategory::Physics,
            at.clone(),
            "character",
            "a character body needs an upright capsule as its first collider to become a \
             CharacterController; give it one",
        ));
    };
    let IxShape::Capsule {
        radius,
        half_height,
        ..
    } = col.shape
    else {
        unreachable!("character_capsule returns capsules only");
    };
    let feet = half_height + radius;
    // In the body's axes: the controller turns it with the body (M21 21.97).
    let offset = [col.offset[0], col.offset[1] - feet, col.offset[2]].map(|v| v as f32);
    let controller = CharacterController {
        height: ctx.clamp(
            ReportCategory::Physics,
            at,
            "height",
            2.0 * feet,
            (0.1, 100.0),
        ),
        radius: ctx.clamp(ReportCategory::Physics, at, "radius", radius, (0.01, 50.0)),
        layer: engine_layer(slot.layer, at, ctx),
        offset: Vec3::from_array(offset),
        groups: slot.groups,
        ..CharacterController::default()
    };
    Lowered::Mapped(vec![named(controller)])
}

/// The engine layer of a source layer index; one beyond the engine's 16 is reported.
fn engine_layer(layer: Option<u32>, at: &SourceRef, ctx: &mut Ctx<'_>) -> PhysicsLayer {
    match layer {
        None => PhysicsLayer(0),
        Some(l) if l < u32::from(PhysicsLayer::COUNT) => PhysicsLayer(l as u8),
        Some(l) => {
            ctx.report(entry(
                Severity::Approximated,
                ReportCategory::Physics,
                at.clone(),
                "layer",
                format!("layer {l} is beyond the engine's 16 layers; layer 0 is used"),
            ));
            PhysicsLayer(0)
        }
    }
}
