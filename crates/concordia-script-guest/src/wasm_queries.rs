//! World queries through the gameplay world's `queries` imports (M21 21.27).

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_script_protocol::asset::values::{MaterialInfo, MaterialValues};
use concordia_script_protocol::asset::{MeshArrays, TextureImage};
use concordia_script_protocol::body::BodyOp;
use concordia_script_protocol::data::DataDoc;
use concordia_script_protocol::date::DateTime;
use concordia_script_protocol::mesh::{MeshInfo, MeshNode, MeshSurface, SkinBind, SkinInfo};
use concordia_script_protocol::prefab::PrefabSpawn;
use concordia_script_protocol::query::NavRoute;
use concordia_script_protocol::query::{
    BonePose, BoneSpace, OverlapQuery, QueryFilter, QueryShape, TraceHit, TraceQuery,
};
use concordia_script_protocol::registry::{AssetEntry, AssetQuery};
use concordia_script_protocol::{AssetRef, GameClock, LevelInfo, Target, WorldQuery};

use crate::wasm::bindings::concordia::game::edits as e;
use crate::wasm::bindings::concordia::game::queries as w;
use crate::wasm::bindings::concordia::game::types::{
    EntityId as WitId, Target as WitTarget, Value as WitValue,
};

/// The host's world, asked through imports.
pub(crate) struct WasmWorld;

impl WorldQuery for WasmWorld {
    fn trace(&self, q: &TraceQuery) -> Result<Vec<TraceHit>, String> {
        let query = w::TraceQuery {
            shape: shape(q.shape),
            start: vec3(q.start),
            end: vec3(q.end),
            rotation: quat(q.rotation),
            filter: filter(&q.filter),
            multi: q.multi,
        };
        w::trace(&query)?.into_iter().map(hit).collect()
    }

    fn overlap(&self, q: &OverlapQuery) -> Result<Vec<EntityId>, String> {
        let query = w::OverlapQuery {
            shape: shape(q.shape),
            at: vec3(q.at),
            rotation: quat(q.rotation),
            filter: filter(&q.filter),
        };
        w::overlap(&query)?.into_iter().map(entity).collect()
    }

    fn bone(&self, e: EntityId, bone: &str, space: BoneSpace) -> Result<BonePose, String> {
        let space = match space {
            BoneSpace::Component => w::BoneSpace::Component,
            BoneSpace::World => w::BoneSpace::World,
        };
        Ok(from_pose(w::bone_transform(wit_id(e), bone, space)?))
    }

    fn paused(&self) -> bool {
        w::paused()
    }

    fn entity_exists(&self, id: EntityId) -> Option<bool> {
        w::entity_exists(wit_id(id)).ok()
    }

    fn texture(&self, reference: &str) -> Result<TextureImage, String> {
        Ok(crate::wasm_assets::texture(w::texture(reference)?))
    }

    fn clock(&self) -> Option<GameClock> {
        let c = w::clock();
        Some(GameClock {
            game_time: c.game_time,
            unpaused_time: c.unpaused_time,
            real_time: c.real_time,
            real_dt: c.real_dt,
            time_dilation: c.time_dilation,
        })
    }

    fn data(&self, reference: &str) -> Result<DataDoc, String> {
        serde_json::from_str(&w::data(reference)?).map_err(|e| format!("{reference}: {e}"))
    }

    fn assets(&self, query: &AssetQuery) -> Result<Vec<AssetEntry>, String> {
        let entries = w::list_assets(&query.path, query.recursive, query.class.as_deref())?;
        Ok(entries
            .into_iter()
            .map(|e| AssetEntry {
                source: e.source,
                path: e.path,
                class: e.class,
            })
            .collect())
    }

    fn text(&self, reference: &str) -> Result<String, String> {
        w::text(reference)
    }

    fn level(&self) -> Option<LevelInfo> {
        let l = w::level();
        Some(LevelInfo {
            scene: l.scene,
            options: l.options,
            travels: l.travels,
            entered_tick: l.entered_tick,
            loading: l.loading,
            streamed: l.streamed,
        })
    }

    fn nav_project(&self, point: Vec3, extent: Option<Vec3>) -> Result<Option<Vec3>, String> {
        Ok(w::nav_project(vec3(point), extent.map(vec3))?.map(from_vec3))
    }

    fn nav_path(&self, from: Vec3, to: Vec3) -> Result<NavRoute, String> {
        let r = w::nav_path(vec3(from), vec3(to))?;
        Ok(NavRoute {
            points: r.points.into_iter().map(from_vec3).collect(),
            partial: r.partial,
            length: r.length,
        })
    }

    fn date_time(&self) -> Option<DateTime> {
        w::date_time().map(|unix_ms| DateTime { unix_ms })
    }

    fn machine(&self) -> Option<concordia_script_protocol::report::MachineFacts> {
        w::machine().map(|m| concordia_script_protocol::report::MachineFacts {
            os: m.os,
            os_version: m.os_version,
            cpu: m.cpu,
            gpu: m.gpu,
        })
    }

    fn asset_ref(&self, reference: &str) -> Result<AssetRef, String> {
        parse_ref(&w::asset_ref(reference)?)
    }

    fn mesh(&self, reference: &AssetRef) -> Result<MeshInfo, String> {
        let info = w::mesh(&reference.to_string())?;
        let surfaces = info
            .surfaces
            .into_iter()
            .map(|s| {
                Ok(MeshSurface {
                    mesh: parse_ref(&s.mesh)?,
                    material: s.material.as_deref().map(parse_ref).transpose()?,
                    vertices: s.vertices,
                    indices: s.indices,
                    min: from_vec3(s.min),
                    max: from_vec3(s.max),
                    name: s.name,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let nodes = info
            .nodes
            .into_iter()
            .map(|n| {
                Ok(MeshNode {
                    name: n.name,
                    parent: n.parent,
                    local: from_pose(n.local),
                    model: from_pose(n.model),
                    surfaces: n
                        .surfaces
                        .iter()
                        .map(|s| parse_ref(s))
                        .collect::<Result<_, _>>()?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(MeshInfo {
            min: from_vec3(info.min),
            max: from_vec3(info.max),
            surfaces,
            nodes,
        })
    }

    fn mesh_arrays(&self, reference: &AssetRef) -> Result<MeshArrays, String> {
        crate::wasm_assets::mesh_arrays(w::mesh_streams(&reference.to_string())?)
    }

    fn material_values(&self, reference: &AssetRef) -> Result<MaterialValues, String> {
        let params = w::material_values(&reference.to_string())?;
        Ok(MaterialValues::new(crate::wasm_assets::from_list(params)))
    }

    fn material_info(&self, reference: &AssetRef) -> Result<MaterialInfo, String> {
        let info = w::material_info(&reference.to_string())?;
        Ok(MaterialInfo {
            parent: info.parent,
            base: info.base,
        })
    }

    fn skin(&self, reference: &AssetRef) -> Result<SkinInfo, String> {
        let binds = w::mesh_skin(&reference.to_string())?
            .into_iter()
            .map(|b| {
                let inverse_bind = <[f32; 16]>::try_from(b.inverse_bind.as_slice())
                    .map_err(|_| format!("bind {}: not 16 floats", b.name))?;
                Ok(SkinBind {
                    name: b.name,
                    inverse_bind,
                    parent: b.parent,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(SkinInfo { binds })
    }
}

/// A transform the host sent as a bone pose.
fn from_pose(p: w::BonePose) -> BonePose {
    BonePose {
        translation: from_vec3(p.translation),
        rotation: Quat::from_xyzw(p.rotation.x, p.rotation.y, p.rotation.z, p.rotation.w),
        scale: from_vec3(p.scale),
    }
}

/// An asset reference the host sent as text.
fn parse_ref(text: &str) -> Result<AssetRef, String> {
    text.parse().map_err(|e| format!("{e}"))
}

/// Sends a parent change.
pub(crate) fn set_parent(child: Target, parent: Option<Target>) -> Result<(), String> {
    e::set_parent(target(child), parent.map(target))
}

/// Sends a subtree despawn.
pub(crate) fn despawn_tree(entity: Target) -> Result<(), String> {
    e::despawn_tree(target(entity))
}

/// Sends a sibling move (M21 21.109).
pub(crate) fn move_child(child: Target, index: i32) -> Result<(), String> {
    e::move_child(target(child), index)
}

/// Sends a cursor-mode change (M21 21.109).
pub(crate) fn set_cursor_mode(mode: concordia_script_protocol::input::CursorMode) {
    use concordia_script_protocol::input::CursorMode as M;
    w::set_cursor_mode(match mode {
        M::Visible => w::CursorMode::Visible,
        M::Hidden => w::CursorMode::Hidden,
        M::Captured => w::CursorMode::Captured,
        M::Confined => w::CursorMode::Confined,
        M::ConfinedHidden => w::CursorMode::ConfinedHidden,
    });
}

/// Sends a component patch.
pub(crate) fn patch(entity: Target, component: &str, patch: &str) -> Result<(), String> {
    e::patch(target(entity), component, patch)
}

/// Sends a spawn's reserved id (M21 21.38).
pub(crate) fn reserve_id(spawn: u32, id: EntityId) -> Result<(), String> {
    e::reserve_id(spawn, wit_id(id))
}

/// Sends a prefab spawn (M21 21.41).
pub(crate) fn spawn_prefab(spawn: &PrefabSpawn) -> Result<(), String> {
    let transform = spawn.transform.map(|t| e::SpawnTransform {
        translation: vec3(t.translation),
        rotation: quat(t.rotation),
        scale: vec3(t.scale),
    });
    let overrides: Vec<e::PrefabOverride> = spawn
        .overrides
        .iter()
        .map(|o| e::PrefabOverride {
            node: o.node.clone(),
            value: WitValue {
                name: o.value.name.clone(),
                data: o.value.data.clone(),
            },
        })
        .collect();
    e::spawn_prefab(
        target(spawn.root),
        &spawn.prefab,
        transform,
        spawn.parent.map(target),
        &overrides,
    )
}

/// Sends a body change.
pub(crate) fn body(op: BodyOp) -> Result<(), String> {
    match op {
        BodyOp::Impulse {
            entity,
            linear,
            angular,
        } => e::add_impulse(wit_id(entity), vec3(linear), vec3(angular)),
        BodyOp::Force {
            entity,
            force,
            torque,
        } => e::add_force(wit_id(entity), vec3(force), vec3(torque)),
        BodyOp::Ignore {
            entity,
            other,
            ignore,
        } => e::ignore_when_moving(wit_id(entity), wit_id(other), ignore),
    }
}

fn target(t: Target) -> WitTarget {
    match t {
        Target::Entity(id) => WitTarget::Entity(wit_id(id)),
        Target::Pending(n) => WitTarget::Pending(n),
    }
}

/// Sends a travel.
pub(crate) fn open_level(scene: &str, options: &str) {
    w::open_level(scene, options);
}

/// Sends a streaming change.
pub(crate) fn stream_level(scene: &str, load: bool) {
    w::stream_level(scene, load);
}

/// Sends a pause change.
pub(crate) fn set_paused(paused: bool) {
    w::set_paused(paused);
}

/// Sends a time-dilation change.
pub(crate) fn set_time_dilation(dilation: f32) {
    w::set_time_dilation(dilation);
}

fn shape(s: QueryShape) -> w::QueryShape {
    match s {
        QueryShape::Line => w::QueryShape::Line,
        QueryShape::Sphere(r) => w::QueryShape::Sphere(r),
        QueryShape::Capsule(h, r) => w::QueryShape::Capsule((h, r)),
        QueryShape::Box(e) => w::QueryShape::Box(vec3(e)),
    }
}

fn filter(f: &QueryFilter) -> w::QueryFilter {
    w::QueryFilter {
        layers: f.layers,
        groups: f.groups,
        ignore: f.ignore.iter().copied().map(wit_id).collect(),
        solids: f.solids,
        sensors: f.sensors,
        characters: f.characters,
        seen_by: f.seen_by,
    }
}

fn hit(h: w::Hit) -> Result<TraceHit, String> {
    Ok(TraceHit {
        entity: entity(h.entity)?,
        position: from_vec3(h.position),
        normal: from_vec3(h.normal),
        distance: h.distance,
    })
}

fn vec3(v: Vec3) -> w::Vec3 {
    w::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

fn from_vec3(v: w::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn quat(q: Quat) -> w::Quat {
    w::Quat {
        x: q.x,
        y: q.y,
        z: q.z,
        w: q.w,
    }
}

fn wit_id(id: EntityId) -> WitId {
    let n = id.as_uuid().as_u128();
    WitId {
        hi: (n >> 64) as u64,
        lo: n as u64,
    }
}

fn entity(id: WitId) -> Result<EntityId, String> {
    let bytes = ((u128::from(id.hi) << 64) | u128::from(id.lo)).to_be_bytes();
    concordia_script_protocol::ids_from_bytes(&bytes)
        .map_err(|e| e.to_string())?
        .into_iter()
        .next()
        .ok_or_else(|| "no entity id".to_owned())
}
