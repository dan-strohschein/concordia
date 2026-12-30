//! The `concordia:game/queries` imports (M21 21.27): world queries answered by the run's
//! `WorldQuery` (texture reads too, M21 21.29; data documents, as JSON, M21 21.34; the asset
//! registry and text assets, M21 21.36; navigation and the date, M21 21.37), and pauses kept
//! with the run's output like asset commands.

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_script::protocol::AssetRef;
use concordia_script::protocol::Command;
use concordia_script::protocol::query::{
    BoneSpace, OverlapQuery, QueryFilter, QueryShape, TraceHit, TraceQuery,
};
use concordia_script::protocol::registry::AssetQuery;

use crate::assets::entity_id;
use crate::bindings::concordia::game::queries as w;
use crate::bindings::concordia::game::types::EntityId as WitId;

impl w::Host for crate::backend::RunState {
    fn trace(&mut self, q: w::TraceQuery) -> Result<Vec<w::Hit>, String> {
        self.count_out();
        let query = TraceQuery {
            shape: shape(q.shape),
            start: vec3(q.start),
            end: vec3(q.end),
            rotation: quat(q.rotation),
            filter: filter(q.filter)?,
            multi: q.multi,
        };
        Ok(self.world.trace(&query)?.into_iter().map(hit).collect())
    }

    fn overlap(&mut self, q: w::OverlapQuery) -> Result<Vec<WitId>, String> {
        self.count_out();
        let query = OverlapQuery {
            shape: shape(q.shape),
            at: vec3(q.at),
            rotation: quat(q.rotation),
            filter: filter(q.filter)?,
        };
        Ok(self
            .world
            .overlap(&query)?
            .into_iter()
            .map(wit_id)
            .collect())
    }

    fn bone_transform(
        &mut self,
        entity: WitId,
        bone: String,
        space: w::BoneSpace,
    ) -> Result<w::BonePose, String> {
        self.count_out();
        let space = match space {
            w::BoneSpace::Component => BoneSpace::Component,
            w::BoneSpace::World => BoneSpace::World,
        };
        let pose = self.world.bone(entity_id(entity)?, &bone, space)?;
        Ok(wit_pose(pose))
    }

    fn paused(&mut self) -> bool {
        self.count_out();
        self.world.paused()
    }

    fn set_paused(&mut self, paused: bool) {
        self.count_out();
        self.assets.commands.push(Command::SetPaused(paused));
    }

    fn set_cursor_mode(&mut self, mode: w::CursorMode) {
        use concordia_script::protocol::input::CursorMode as M;
        self.count_out();
        let mode = match mode {
            w::CursorMode::Visible => M::Visible,
            w::CursorMode::Hidden => M::Hidden,
            w::CursorMode::Captured => M::Captured,
            w::CursorMode::Confined => M::Confined,
            w::CursorMode::ConfinedHidden => M::ConfinedHidden,
        };
        self.assets.commands.push(Command::SetCursorMode(mode));
    }

    fn entity_exists(&mut self, entity: WitId) -> Result<bool, String> {
        self.count_out();
        let id = entity_id(entity)?;
        self.world
            .entity_exists(id)
            .ok_or_else(|| "entity queries aren't available here".to_owned())
    }

    fn texture(&mut self, reference: String) -> Result<w::TextureImage, String> {
        self.count_out();
        Ok(crate::assets::wit_texture(self.world.texture(&reference)?))
    }

    fn clock(&mut self) -> w::GameClock {
        self.count_out();
        let c = self.world.clock().unwrap_or_default();
        w::GameClock {
            game_time: c.game_time,
            unpaused_time: c.unpaused_time,
            real_time: c.real_time,
            real_dt: c.real_dt,
            time_dilation: c.time_dilation,
        }
    }

    fn set_time_dilation(&mut self, dilation: f32) {
        self.count_out();
        self.assets
            .commands
            .push(Command::SetTimeDilation(dilation));
    }

    fn data(&mut self, reference: String) -> Result<String, String> {
        self.count_out();
        let doc = self.world.data(&reference)?;
        serde_json::to_string(&doc).map_err(|e| format!("{reference}: {e}"))
    }

    fn list_assets(
        &mut self,
        folder: String,
        recursive: bool,
        class: Option<String>,
    ) -> Result<Vec<w::AssetEntry>, String> {
        self.count_out();
        let query = AssetQuery {
            path: folder,
            recursive,
            class,
        };
        Ok(self
            .world
            .assets(&query)?
            .into_iter()
            .map(|e| w::AssetEntry {
                source: e.source,
                path: e.path,
                class: e.class,
            })
            .collect())
    }

    fn text(&mut self, reference: String) -> Result<String, String> {
        self.count_out();
        self.world.text(&reference)
    }

    fn level(&mut self) -> w::LevelInfo {
        self.count_out();
        let l = self.world.level().unwrap_or_default();
        w::LevelInfo {
            scene: l.scene,
            options: l.options,
            travels: l.travels,
            entered_tick: l.entered_tick,
            loading: l.loading,
            streamed: l.streamed,
        }
    }

    fn open_level(&mut self, scene: String, options: String) {
        self.count_out();
        self.assets
            .commands
            .push(Command::OpenLevel { scene, options });
    }

    fn stream_level(&mut self, scene: String, load: bool) {
        self.count_out();
        self.assets
            .commands
            .push(Command::StreamLevel { scene, load });
    }

    fn nav_project(
        &mut self,
        point: w::Vec3,
        extent: Option<w::Vec3>,
    ) -> Result<Option<w::Vec3>, String> {
        self.count_out();
        let found = self.world.nav_project(vec3(point), extent.map(vec3))?;
        Ok(found.map(wit_vec3))
    }

    fn nav_path(&mut self, start: w::Vec3, end: w::Vec3) -> Result<w::NavRoute, String> {
        self.count_out();
        let route = self.world.nav_path(vec3(start), vec3(end))?;
        Ok(w::NavRoute {
            points: route.points.into_iter().map(wit_vec3).collect(),
            partial: route.partial,
            length: route.length,
        })
    }

    fn date_time(&mut self) -> Option<i64> {
        self.count_out();
        self.world.date_time().map(|d| d.unix_ms)
    }

    fn machine(&mut self) -> Option<w::MachineFacts> {
        self.count_out();
        self.world.machine().map(|m| w::MachineFacts {
            os: m.os,
            os_version: m.os_version,
            cpu: m.cpu,
            gpu: m.gpu,
        })
    }

    fn asset_ref(&mut self, reference: String) -> Result<String, String> {
        self.count_out();
        Ok(self.world.asset_ref(&reference)?.to_string())
    }

    fn mesh(&mut self, reference: String) -> Result<w::MeshInfo, String> {
        self.count_out();
        let info = self.world.mesh(&parse_ref(&reference)?)?;
        Ok(w::MeshInfo {
            min: wit_vec3(info.min),
            max: wit_vec3(info.max),
            surfaces: info
                .surfaces
                .into_iter()
                .map(|s| w::MeshSurface {
                    mesh: s.mesh.to_string(),
                    material: s.material.map(|m| m.to_string()),
                    vertices: s.vertices,
                    indices: s.indices,
                    min: wit_vec3(s.min),
                    max: wit_vec3(s.max),
                    name: s.name,
                })
                .collect(),
            nodes: info
                .nodes
                .into_iter()
                .map(|n| w::MeshNode {
                    name: n.name,
                    parent: n.parent,
                    local: wit_pose(n.local),
                    model: wit_pose(n.model),
                    surfaces: n.surfaces.iter().map(ToString::to_string).collect(),
                })
                .collect(),
        })
    }

    fn mesh_streams(&mut self, reference: String) -> Result<w::MeshArrays, String> {
        self.count_out();
        let arrays = self.world.mesh_arrays(&parse_ref(&reference)?)?;
        Ok(crate::assets::wit_mesh_arrays(arrays))
    }

    fn material_values(&mut self, reference: String) -> Result<Vec<w::Param>, String> {
        self.count_out();
        let values = self.world.material_values(&parse_ref(&reference)?)?;
        Ok(crate::assets::wit_params(values.params))
    }

    fn material_info(&mut self, reference: String) -> Result<w::MaterialLineage, String> {
        self.count_out();
        let info = self.world.material_info(&parse_ref(&reference)?)?;
        Ok(w::MaterialLineage {
            parent: info.parent,
            base: info.base,
        })
    }

    fn mesh_skin(&mut self, reference: String) -> Result<Vec<w::SkinBind>, String> {
        self.count_out();
        let skin = self.world.skin(&parse_ref(&reference)?)?;
        Ok(skin
            .binds
            .into_iter()
            .map(|b| w::SkinBind {
                name: b.name,
                inverse_bind: b.inverse_bind.to_vec(),
                parent: b.parent,
            })
            .collect())
    }
}

/// An asset reference sent as text.
fn parse_ref(reference: &str) -> Result<AssetRef, String> {
    reference.parse().map_err(|e| format!("{e}"))
}

fn shape(s: w::QueryShape) -> QueryShape {
    match s {
        w::QueryShape::Line => QueryShape::Line,
        w::QueryShape::Sphere(r) => QueryShape::Sphere(r),
        w::QueryShape::Capsule((h, r)) => QueryShape::Capsule(h, r),
        w::QueryShape::Box(e) => QueryShape::Box(vec3(e)),
    }
}

fn filter(f: w::QueryFilter) -> Result<QueryFilter, String> {
    Ok(QueryFilter {
        layers: f.layers,
        groups: f.groups,
        ignore: f
            .ignore
            .into_iter()
            .map(entity_id)
            .collect::<Result<_, _>>()?,
        solids: f.solids,
        sensors: f.sensors,
        characters: f.characters,
        seen_by: f.seen_by,
    })
}

fn hit(h: TraceHit) -> w::Hit {
    w::Hit {
        entity: wit_id(h.entity),
        position: wit_vec3(h.position),
        normal: wit_vec3(h.normal),
        distance: h.distance,
    }
}

fn vec3(v: w::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn wit_vec3(v: Vec3) -> w::Vec3 {
    w::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

fn quat(q: w::Quat) -> Quat {
    Quat::from_xyzw(q.x, q.y, q.z, q.w)
}

fn wit_id(id: EntityId) -> WitId {
    let n = id.as_uuid().as_u128();
    WitId {
        hi: (n >> 64) as u64,
        lo: n as u64,
    }
}

/// A transform as the WIT's bone pose.
fn wit_pose(pose: concordia_script_protocol::query::BonePose) -> w::BonePose {
    w::BonePose {
        translation: wit_vec3(pose.translation),
        rotation: w::Quat {
            x: pose.rotation.x,
            y: pose.rotation.y,
            z: pose.rotation.z,
            w: pose.rotation.w,
        },
        scale: wit_vec3(pose.scale),
    }
}
