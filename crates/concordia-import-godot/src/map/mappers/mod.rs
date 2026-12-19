//! The mappers 5.4 ships, and the typed property readers they share.

mod camera;
mod decal;
mod fog_volume;
mod light;
mod mesh;
mod mesh_data;
mod multimesh;
mod node;
mod node3d;
mod physics;
mod shape;
mod skin;
mod sprite;
mod timer;

pub(crate) use decal::DecalTextures;
pub(crate) use light::GODOT_ENERGY;
pub(crate) use mesh::{
    SURFACE_MATERIALS, SURFACES, cast_shadows, material, material_ref, node_instance_uniforms,
};
pub(crate) use mesh_data::{PRIMITIVES, data_mesh, first_surface_material};
pub(crate) use sprite::{frame as sprite_frame, texture as sprite_texture};

use std::sync::Arc;

use concordia_interchange::ReportCategory;

use super::registry::NodeMapper;
use super::value::number;
use super::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

/// Every mapper 5.4 registers, then 5.5's animation mappers and 5.6's.
pub(crate) fn standard() -> Vec<Arc<dyn NodeMapper>> {
    let own: Vec<Arc<dyn NodeMapper>> = vec![
        Arc::new(node::Node),
        Arc::new(node3d::Node3d),
        Arc::new(mesh::MeshInstance),
        Arc::new(multimesh::MultiMeshInstance),
        Arc::new(light::Light),
        Arc::new(camera::Camera),
        Arc::new(decal::Decal),
        Arc::new(fog_volume::FogVolume),
        Arc::new(physics::CollisionObject),
        Arc::new(physics::Body),
        Arc::new(physics::Area),
        Arc::new(shape::CollisionShape),
        Arc::new(sprite::Sprite),
        Arc::new(sprite::Label),
        Arc::new(timer::Timer),
    ];
    own.into_iter()
        .chain(crate::map::anim::mappers())
        .chain(super::world::node_mappers())
        .collect()
}

/// A number property, `default` when absent; a value of another type is rejected.
pub(crate) fn float(
    node: &NodeView<'_>,
    out: &mut MappedNode,
    category: ReportCategory,
    key: &str,
    default: f64,
) -> f64 {
    match node.get(key) {
        None => default,
        Some(v) => number(v).unwrap_or_else(|| {
            out.reject(
                category,
                key,
                format!("{key} should be a finite number; {default} is used"),
            );
            default
        }),
    }
}

/// An integer property (enums, bit masks), `default` when absent.
pub(crate) fn int(
    node: &NodeView<'_>,
    out: &mut MappedNode,
    category: ReportCategory,
    key: &str,
    default: i64,
) -> i64 {
    match node.get(key) {
        None => default,
        Some(GodotVariant::Int(i)) => *i,
        Some(_) => {
            out.reject(
                category,
                key,
                format!("{key} should be an integer; {default} is used"),
            );
            default
        }
    }
}

/// A `Vector3` property, `default` when absent; a value of another type is rejected.
pub(crate) fn vector3(
    node: &NodeView<'_>,
    out: &mut MappedNode,
    category: ReportCategory,
    key: &str,
    default: [f64; 3],
) -> [f64; 3] {
    match node.get(key) {
        None => default,
        Some(GodotVariant::Vector3(v)) if v.iter().all(|c| c.is_finite()) => *v,
        Some(_) => {
            out.reject(
                category,
                key,
                format!("{key} should be a finite Vector3; {default:?} is used"),
            );
            default
        }
    }
}

/// A bool property, `default` when absent.
pub(crate) fn boolean(
    node: &NodeView<'_>,
    out: &mut MappedNode,
    category: ReportCategory,
    key: &str,
    default: bool,
) -> bool {
    match node.get(key) {
        None => default,
        Some(GodotVariant::Bool(b)) => *b,
        Some(_) => {
            out.reject(
                category,
                key,
                format!("{key} should be a bool; {default} is used"),
            );
            default
        }
    }
}
