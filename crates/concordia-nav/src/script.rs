//! Navigation as gameplay scripts' nav service (M21 21.37): the protocol's projections and
//! paths answered from the play world's [`NavMeshes`], built when play started, so every run and
//! thread count sees the same answers.

use std::sync::Arc;

use concordia_core::math::Vec3;
use concordia_script_protocol::QueryServices;
use concordia_script_protocol::query::{NavRoute, NavService};
use concordia_terra::World;

use crate::module::NavMeshes;

/// The play world's navmeshes, queried by scripts.
struct ScriptNav(NavMeshes);

impl NavService for ScriptNav {
    fn project(&self, point: Vec3, extent: Option<Vec3>) -> Result<Option<Vec3>, String> {
        let nearest = self
            .0
            .iter()
            .filter_map(|(_, mesh)| match extent {
                Some(reach) => mesh.nearest_point_within(point, reach),
                None => mesh.nearest_point(point),
            })
            .map(|p| p.position)
            .min_by(|a, b| {
                a.distance_squared(point)
                    .total_cmp(&b.distance_squared(point))
            });
        Ok(nearest)
    }

    fn path(&self, from: Vec3, to: Vec3) -> Result<NavRoute, String> {
        if self.0.is_empty() {
            return Err("no navmesh: add a NavMeshVolume to the scene".into());
        }
        let mesh = self
            .0
            .iter()
            .map(|(_, m)| m)
            .find(|m| m.nearest_point(from).is_some())
            .ok_or_else(|| crate::NavError::OffNavmesh(from).to_string())?;
        let path = mesh.path(from, to).map_err(|e| e.to_string())?;
        Ok(NavRoute {
            points: path.waypoints,
            partial: path.partial,
            length: path.length,
        })
    }
}

/// Makes `meshes` the play world's nav service.
pub(crate) fn serve(world: &mut World, meshes: NavMeshes) {
    let mut services = world
        .resource::<QueryServices>()
        .cloned()
        .unwrap_or_default();
    services.nav = Some(Arc::new(ScriptNav(meshes)));
    world.insert_resource(services);
}
