//! Particles (M11 V11): `GPUParticles3D` (parameters on its `ParticleProcessMaterial`) and
//! `CPUParticles3D` (parameters on the node) → interchange emitters, lowered to Sparx effects.

use std::collections::BTreeSet;

use concordia_interchange::{
    IxComponent, IxEmission, IxGradientStop, IxId, IxParticles, ReportCategory, Severity,
};

use super::res::Res;
use super::style::linear;
use crate::map::mappers::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::value::number;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Effects;

/// Godot's default `visibility_aabb` (position then size).
const DEFAULT_AABB: [f64; 6] = [-4.0, -4.0, -4.0, 8.0, 8.0, 8.0];

/// Process parameters the emitter reads, shared by both node types (CPU names its scale range
/// `scale_amount_*`).
const PROCESS_KEYS: [&str; 18] = [
    "emission_shape",
    "emission_shape_offset",
    "emission_sphere_radius",
    "emission_box_extents",
    "direction",
    "spread",
    "initial_velocity_min",
    "initial_velocity_max",
    "gravity",
    "damping_min",
    "damping_max",
    "scale_min",
    "scale_max",
    "scale_amount_min",
    "scale_amount_max",
    "color",
    "color_ramp",
    "lifetime_randomness",
];

/// Where an emitter's process parameters live.
enum Params<'n, 'a> {
    /// On the node (`CPUParticles3D`).
    Node(&'n NodeView<'a>),
    /// On its process material (`GPUParticles3D`).
    Material(Res<'a>),
}

impl<'a> Params<'_, 'a> {
    fn get(&self, key: &str) -> Option<&'a GodotVariant> {
        match self {
            Self::Node(n) => n.get(key),
            Self::Material(r) => r.get(key),
        }
    }

    fn sub(&self, key: &str) -> Option<Res<'a>> {
        match self {
            Self::Node(n) => Res::of_node(n, key),
            Self::Material(r) => r.sub(key),
        }
    }

    fn float(&self, key: &str, default: f64) -> f64 {
        self.get(key).and_then(number).unwrap_or(default)
    }

    fn vec3(&self, key: &str, default: [f64; 3]) -> [f64; 3] {
        match self.get(key) {
            Some(GodotVariant::Vector3(v)) => *v,
            _ => default,
        }
    }

    /// Report-entry prefix for a parameter.
    fn at(&self, key: &str) -> String {
        match self {
            Self::Node(_) => key.to_owned(),
            Self::Material(_) => format!("process_material/{key}"),
        }
    }
}

/// Maps `GPUParticles3D` and `CPUParticles3D`.
pub(crate) struct Particles;

impl NodeMapper for Particles {
    fn name(&self) -> &'static str {
        "particles"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let gpu = node.ctx.is_a(node.type_name, "GPUParticles3D");
        let params = match gpu {
            true => match Res::of_node(node, "process_material") {
                Some(m) if m.type_name == "ParticleProcessMaterial" => Params::Material(m),
                _ => {
                    out.reject(
                        C,
                        "process_material",
                        "only a ParticleProcessMaterial maps (shader-driven particles do not); \
                         no effect is made",
                    );
                    return;
                }
            },
            false => Params::Node(node),
        };
        if let Params::Material(m) = &params {
            let read: BTreeSet<&str> = PROCESS_KEYS.into_iter().collect();
            m.keep_unread(
                &read,
                "process_material",
                C,
                &|_| {
                    (
                        Severity::Dropped,
                        "no Sparx built-in module expresses this parameter".to_owned(),
                    )
                },
                out,
            );
        }
        let emitter = emitter(node, &params, gpu, out);
        out.components.push(IxComponent::Particles(emitter));
    }
}

fn emitter(
    node: &NodeView<'_>,
    p: &Params<'_, '_>,
    gpu: bool,
    out: &mut MappedNode,
) -> IxParticles {
    if node.get("fixed_fps").is_some() {
        out.note(
            Severity::Approximated,
            C,
            "fixed_fps",
            "fixed_fps",
            "Sparx steps particles with the engine's frame, not at a fixed rate",
        );
    }
    let lifetime = float(node, out, C, "lifetime", 1.0).max(1e-3);
    let (size, material) = draw_pass(node, gpu, out);
    IxParticles {
        amount: int(node, out, C, "amount", 8).clamp(1, 1 << 20) as u32,
        lifetime,
        lifetime_randomness: p.float("lifetime_randomness", 0.0).clamp(0.0, 1.0),
        one_shot: boolean(node, out, C, "one_shot", false),
        explosiveness: float(node, out, C, "explosiveness", 0.0).clamp(0.0, 1.0),
        emitting: boolean(node, out, C, "emitting", true),
        local_coords: boolean(node, out, C, "local_coords", false),
        bounds: gpu.then(|| bounds(node)),
        emission: emission(p, out),
        direction: p.vec3("direction", [1.0, 0.0, 0.0]),
        spread_deg: p.float("spread", 45.0).clamp(0.0, 180.0),
        speed: range(p, "initial_velocity"),
        gravity: p.vec3("gravity", [0.0, -9.8, 0.0]),
        damping: range(p, "damping"),
        size,
        scale: match gpu {
            true => range_or(p, "scale", 1.0),
            false => range_or(p, "scale_amount", 1.0),
        },
        scale_curve: Vec::new(),
        color: linear(match p.get("color") {
            Some(GodotVariant::Color(c)) => *c,
            _ => [1.0; 4],
        }),
        color_ramp: ramp(p, out),
        material,
    }
}

fn range(p: &Params<'_, '_>, prefix: &str) -> [f64; 2] {
    range_or(p, prefix, 0.0)
}

fn range_or(p: &Params<'_, '_>, prefix: &str, default: f64) -> [f64; 2] {
    let lo = p.float(&format!("{prefix}_min"), default);
    let hi = p.float(&format!("{prefix}_max"), default);
    [lo.min(hi), lo.max(hi)]
}

/// The visibility box as min then max.
fn bounds(node: &NodeView<'_>) -> [f64; 6] {
    let b = match node.get("visibility_aabb") {
        Some(GodotVariant::Aabb(b)) => *b,
        _ => DEFAULT_AABB,
    };
    let (lo, hi) = (
        |i: usize| b[i].min(b[i] + b[i + 3]),
        |i: usize| b[i].max(b[i] + b[i + 3]),
    );
    [lo(0), lo(1), lo(2), hi(0), hi(1), hi(2)]
}

/// Where particles start.
fn emission(p: &Params<'_, '_>, out: &mut MappedNode) -> IxEmission {
    let offset = p.vec3("emission_shape_offset", [0.0; 3]);
    let shape = p
        .get("emission_shape")
        .and_then(GodotVariant::as_int)
        .unwrap_or(0);
    let approx = |out: &mut MappedNode, why: &str| {
        let at = p.at("emission_shape");
        out.note(
            Severity::Approximated,
            C,
            "emission_shape",
            &at,
            why.to_owned(),
        );
    };
    match shape {
        0 => IxEmission::Point { offset },
        1 | 2 => {
            if shape == 2 {
                approx(
                    out,
                    "a sphere's surface emits from the whole sphere in Sparx",
                );
            }
            IxEmission::Sphere {
                offset,
                radius: p.float("emission_sphere_radius", 1.0).max(0.0),
            }
        }
        3 => IxEmission::Box {
            offset,
            half_extents: p.vec3("emission_box_extents", [1.0; 3]).map(f64::abs),
        },
        _ => {
            approx(
                out,
                "point-list and ring emission have no Sparx built-in module; particles start at \
                 the emitter",
            );
            IxEmission::Point { offset }
        }
    }
}

/// The colour gradient over each particle's life.
fn ramp(p: &Params<'_, '_>, out: &mut MappedNode) -> Vec<IxGradientStop> {
    p.get("color_ramp")
        .is_some()
        .then(|| p.sub("color_ramp"))
        .flatten()
        .and_then(|r| match r.type_name {
            "GradientTexture1D" => r.sub("gradient"),
            "Gradient" => Some(r),
            _ => None,
        })
        .map(|g| gradient(&g))
        .unwrap_or_else(|| {
            if p.get("color_ramp").is_some() {
                let at = p.at("color_ramp");
                out.note(
                    Severity::Dropped,
                    C,
                    "color_ramp",
                    &at,
                    "the colour ramp is not a gradient",
                );
            }
            Vec::new()
        })
}

fn gradient(g: &Res<'_>) -> Vec<IxGradientStop> {
    let offsets: Vec<f64> = match g.get("offsets") {
        Some(GodotVariant::PackedFloat32Array(o)) => o.iter().map(|v| f64::from(*v)).collect(),
        Some(GodotVariant::PackedFloat64Array(o)) => o.clone(),
        _ => vec![0.0, 1.0],
    };
    let colors: Vec<[f64; 4]> = match g.get("colors") {
        Some(GodotVariant::PackedColorArray(c)) => c.clone(),
        _ => vec![[0.0, 0.0, 0.0, 1.0], [1.0; 4]],
    };
    offsets
        .into_iter()
        .zip(colors)
        .map(|(offset, color)| IxGradientStop {
            offset: offset.clamp(0.0, 1.0),
            color: linear(color),
        })
        .collect()
}

/// The quad size particles draw at, and the draw mesh's material.
fn draw_pass(node: &NodeView<'_>, gpu: bool, out: &mut MappedNode) -> ([f64; 2], Option<IxId>) {
    let key = if gpu { "draw_pass_1" } else { "mesh" };
    let Some(mesh) = Res::of_node(node, key) else {
        return ([1.0; 2], None);
    };
    let size = match mesh.get("size") {
        Some(GodotVariant::Vector2(s)) => *s,
        _ => [1.0; 2],
    };
    if mesh.type_name != "QuadMesh" {
        out.note(
            Severity::Approximated,
            C,
            key,
            key,
            format!(
                "{} particles draw as camera-facing sprites in Sparx",
                mesh.type_name
            ),
        );
    }
    let material = match mesh.get("material") {
        None => None,
        Some(_) => {
            let m = mesh.sub("material");
            if m.is_none() {
                out.note(
                    Severity::Approximated,
                    C,
                    key,
                    "draw_material",
                    "the draw pass's material does not resolve; sprites use the default material",
                );
            }
            m.map(|m| m.id())
        }
    };
    (size, material)
}
