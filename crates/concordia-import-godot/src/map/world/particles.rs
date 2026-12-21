//! Particles (M11 V11): `GPUParticles3D` (parameters on its `ParticleProcessMaterial`) and
//! `CPUParticles3D` (parameters on the node) → interchange emitters, lowered to Sparx effects.

use std::collections::BTreeSet;

use concordia_interchange::{
    IxComponent, IxEmission, IxGradientStop, IxMeshRef, IxParticleForce, IxParticleSystem,
    IxParticles, IxTurbulence, ReportCategory, Severity,
};

use concordia_sparx::interface::Curve as SparxCurve;

use super::curve;
use super::res::Res;
use super::style::linear;
use super::sub_emitter;
use crate::map::mappers::{self, boolean, first_surface_material, float, int};
use crate::map::registry::NodeMapper;
use crate::map::value::number;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Effects;

/// Godot's default `visibility_aabb` (position then size).
const DEFAULT_AABB: [f64; 6] = [-4.0, -4.0, -4.0, 8.0, 8.0, 8.0];

/// Process parameters the emitter reads, shared by both node types (CPU names its scale range
/// `scale_amount_*` and its scale curve `scale_amount_curve`).
const PROCESS_KEYS: [&str; 45] = [
    "emission_shape",
    "emission_shape_offset",
    "emission_sphere_radius",
    "emission_box_extents",
    "emission_ring_axis",
    "emission_ring_height",
    "emission_ring_radius",
    "emission_ring_inner_radius",
    "scale_curve",
    "scale_amount_curve",
    "alpha_curve",
    "particle_flag_align_y",
    "angle_min",
    "angle_max",
    "turbulence_enabled",
    "turbulence_noise_strength",
    "turbulence_noise_scale",
    "turbulence_noise_speed",
    "turbulence_influence_min",
    "turbulence_influence_max",
    "turbulence_influence_over_life",
    "emission_shape_scale",
    "lifetime_randomness",
    "color_ramp",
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
    "radial_velocity_min",
    "radial_velocity_max",
    "radial_velocity_curve",
    "velocity_pivot",
    "velocity_limit_curve",
    "collision_mode",
    "collision_friction",
    "collision_bounce",
    "collision_use_scale",
];

/// Why a process parameter no Sparx built-in expresses is dropped.
fn unmapped_reason(key: &str) -> String {
    let why = if key.starts_with("orbit_velocity") || key.starts_with("angular_velocity") {
        "no Sparx built-in orbits or spins particles by a curve"
    } else if key.starts_with("hue_variation") || key == "color_initial_ramp" {
        "Sparx colours particles by one ramp over life, without per-particle variation"
    } else if key.starts_with("collision") || key.starts_with("sub_emitter") {
        "collision and sub-emitters map only as their modes and sub_emitter node allow"
    } else if key.starts_with("attractor") {
        "Godot's attractor nodes have no Sparx equivalent; point_attractor is per effect"
    } else {
        "no Sparx built-in module expresses this parameter"
    };
    why.to_owned()
}

/// Godot's `ParticleProcessMaterial.COLLISION_RIGID` and `COLLISION_HIDE_ON_CONTACT`.
const COLLISION_RIGID: i64 = 1;
const COLLISION_HIDE_ON_CONTACT: i64 = 2;

/// Godot's `EMISSION_SHAPE_RING` (both node types).
const SHAPE_RING: i64 = 6;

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
        // M21 21.56: a sub-emitter is drawn by its parent's system, not on its own.
        let parent = gpu.then(|| sub_emitter::parent_of(node)).flatten();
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
        let link = sub_emitter::link(node);
        if let Params::Material(m) = &params {
            let mut read: BTreeSet<&str> = PROCESS_KEYS.into_iter().collect();
            match link.is_some() {
                true => read.extend(sub_emitter::SUB_EMITTER_KEYS),
                false => {
                    sub_emitter::report_unmapped(node, out);
                    read.insert("sub_emitter_mode");
                }
            }
            m.keep_unread(
                &read,
                "process_material",
                C,
                &|key| (Severity::Dropped, unmapped_reason(key)),
                out,
            );
        }
        let emitter = emitter(node, &params, gpu, out);
        if let Some(parent) = parent {
            out.note(
                Severity::Info,
                C,
                "sub_emitter",
                "sub_emitter",
                format!("the sub-emitter of {parent}: its particles are spawned by that effect"),
            );
            return;
        }
        let child = link.as_ref().and_then(|l| {
            let target = node.at(&l.child)?;
            let Some(Params::Material(m)) = gpu_params(&target) else {
                return None;
            };
            // The child node reports its own parameters when it maps.
            let mut quiet = MappedNode::default();
            Some(self::emitter(
                &target,
                &Params::Material(m),
                true,
                &mut quiet,
            ))
        });
        match (link, child) {
            (Some(link), Some(child)) => {
                let playing = emitter.emitting;
                let emitters = sub_emitter::merge(node, &link, emitter, child, out);
                out.components
                    .push(IxComponent::ParticleSystem(IxParticleSystem {
                        emitters,
                        playing,
                    }));
            }
            _ => out.components.push(IxComponent::Particles(emitter)),
        }
    }
}

/// A `GPUParticles3D`'s process parameters, when its process material is a
/// `ParticleProcessMaterial`.
fn gpu_params<'n, 'a>(node: &'n NodeView<'a>) -> Option<Params<'n, 'a>> {
    Res::of_node(node, "process_material")
        .filter(|m| m.type_name == "ParticleProcessMaterial")
        .map(Params::Material)
}

/// Maps Godot's particle collider nodes (M21 21.53): no component; emitters with a collision
/// mode collide with the scene's depth instead, which follows the camera as a heightfield
/// following the camera does.
pub(crate) struct ParticleCollider;

impl NodeMapper for ParticleCollider {
    fn name(&self) -> &'static str {
        "particle_collider"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        out.note(
            Severity::Approximated,
            C,
            "particle_collider",
            "particle_collider",
            format!(
                "{} is not placed: emitters with a collision mode collide with the scene's depth \
                 as drawn (on screen, following the camera)",
                node.type_name
            ),
        );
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
    let randomness = match gpu {
        true => randomness(node, out),
        false => 0.0,
    };
    let lifetime = float(node, out, C, "lifetime", 1.0).max(1e-3);
    let pass = draw_pass(node, gpu, out);
    let (material, shown) = match node.get("material_override") {
        Some(_) => (
            mappers::material(node, out, "material_override")
                .or(pass.material.as_ref().map(Res::id)),
            Res::of_node(node, "material_override"),
        ),
        None => (pass.material.as_ref().map(Res::id), pass.material),
    };
    let (scale_curve, scale_curve_axes) = scale_curves(p, gpu, out);
    let emission = emission(p, out);
    // A box takes the shape scale into its extents.
    let emission_scale = emission_scale(p).filter(|_| !matches!(emission, IxEmission::Box { .. }));
    IxParticles {
        amount: int(node, out, C, "amount", 8).clamp(1, 1 << 20) as u32,
        lifetime,
        lifetime_randomness: p.float("lifetime_randomness", 0.0).clamp(0.0, 1.0),
        one_shot: boolean(node, out, C, "one_shot", false),
        explosiveness: float(node, out, C, "explosiveness", 0.0).clamp(0.0, 1.0),
        emitting: boolean(node, out, C, "emitting", true),
        local_coords: boolean(node, out, C, "local_coords", false),
        bounds: gpu.then(|| bounds(node)),
        emission,
        direction: p.vec3("direction", [1.0, 0.0, 0.0]),
        spread_deg: p.float("spread", 45.0).clamp(0.0, 180.0),
        speed: range(p, "initial_velocity"),
        gravity: p.vec3("gravity", [0.0, -9.8, 0.0]),
        damping: range(p, "damping"),
        size: pass.size,
        mesh: pass.mesh,
        scale: match gpu {
            true => range_or(p, "scale", 1.0),
            false => range_or(p, "scale_amount", 1.0),
        },
        scale_curve,
        scale_curve_axes,
        color: linear(match p.get("color") {
            Some(GodotVariant::Color(c)) => *c,
            _ => [1.0; 4],
        }),
        color_ramp: with_alpha(ramp(p, out), alpha_curve(p, out)),
        material,
        cast_shadows: mappers::cast_shadows(node, out) && !alpha_blended(shown.as_ref()),
        align_velocity: p
            .get("particle_flag_align_y")
            .and_then(GodotVariant::as_bool)
            == Some(true),
        angle_deg: [p.float("angle_min", 0.0), p.float("angle_max", 0.0)],
        turbulence: turbulence(p, out),
        radial_speed: range(p, "radial_velocity"),
        radial_curve: curve_param(p, "radial_velocity_curve", out),
        velocity_pivot: p.vec3("velocity_pivot", [0.0; 3]),
        speed_limit: curve_param(p, "velocity_limit_curve", out),
        warmup: float(node, out, C, "preprocess", 0.0).clamp(0.0, 60.0),
        time_scale: Some(float(node, out, C, "speed_scale", 1.0))
            .filter(|s| s.is_finite() && *s > 0.0 && (s - 1.0).abs() > 1e-9),
        forces: collision(p, out).into_iter().collect(),
        soft_fade: shown.as_ref().map_or(0.0, proximity_fade),
        randomness,
        emission_scale,
        ..IxParticles::default()
    }
}

/// Godot's `TRANSPARENCY_ALPHA` (`BaseMaterial3D`), which "disables shadow casting".
const TRANSPARENCY_ALPHA: i64 = 1;

/// Whether the drawn material is alpha-blended (`transparency` Alpha), so Godot casts no shadow
/// from it; an additive material with transparency off still casts (M21 21.94).
fn alpha_blended(material: Option<&Res<'_>>) -> bool {
    material.is_some_and(|m| {
        matches!(m.type_name, "StandardMaterial3D" | "ORMMaterial3D")
            && m.get("transparency").and_then(GodotVariant::as_int) == Some(TRANSPARENCY_ALPHA)
    })
}

/// The node's emission-time `randomness` (0..1): each particle's emission slips within its slot
/// (Godot: "a value of 1 makes the interval completely random"); it has no effect on a fully
/// explosive emitter (M21 21.94).
fn randomness(node: &NodeView<'_>, out: &mut MappedNode) -> f64 {
    let Some(r) = node.get("randomness").and_then(number) else {
        return 0.0;
    };
    let explosive = node.get("explosiveness").and_then(number).unwrap_or(0.0) >= 1.0;
    if explosive {
        out.note(
            Severity::Info,
            C,
            "randomness",
            "randomness",
            "emission randomness has no effect when every particle is emitted at once \
             (explosiveness 1)",
        );
        return 0.0;
    }
    r.clamp(0.0, 1.0)
}

/// `emission_shape_scale` per axis for a sphere or ring, scaled about its centre (a box takes
/// it into its extents; none: 1).
fn emission_scale(p: &Params<'_, '_>) -> Option<[f64; 3]> {
    let scale = p.vec3("emission_shape_scale", [1.0; 3]).map(f64::abs);
    (scale != [1.0; 3]).then_some(scale)
}

/// A `StandardMaterial3D`'s proximity fade distance (0: off; M21 21.73), which Sparx's soft fade
/// matches: particles fade out as they near the scene's depth.
fn proximity_fade(material: &Res<'_>) -> f64 {
    let standard = matches!(material.type_name, "StandardMaterial3D" | "ORMMaterial3D");
    match standard && material.boolean("proximity_fade_enabled", false) {
        true => material.float("proximity_fade_distance", 1.0).max(0.0),
        false => 0.0,
    }
}

/// The process material's collision (M21 21.53): rigid bounces and hide-on-contact kills against
/// the scene's depth, Niagara's scene-depth collision, standing in for Godot's collider nodes.
fn collision(p: &Params<'_, '_>, out: &mut MappedNode) -> Option<IxParticleForce> {
    let mode = p.get("collision_mode").and_then(number).unwrap_or(0.0) as i64;
    let kill = match mode {
        COLLISION_RIGID => false,
        COLLISION_HIDE_ON_CONTACT => true,
        _ => return None,
    };
    out.note(
        Severity::Approximated,
        C,
        "collision_mode",
        &p.at("collision_mode"),
        "particles collide with the scene's depth as drawn (on screen, following the camera), \
         not with Godot's particle collider nodes",
    );
    if p.get("collision_use_scale").and_then(GodotVariant::as_bool) == Some(true) {
        out.note(
            Severity::Approximated,
            C,
            "collision_use_scale",
            &p.at("collision_use_scale"),
            "scene-depth collision tests each particle's centre",
        );
    }
    Some(IxParticleForce::SceneDepth {
        restitution: p.float("collision_bounce", 0.0).clamp(0.0, 1.0),
        friction: p.float("collision_friction", 0.0).clamp(0.0, 1.0),
        thickness: 0.0,
        kill,
    })
}

/// Godot's turbulence as a curl-noise flow steering each particle by its own speed: its noise
/// scale, strength and scroll, each particle's influence drawn from its range and the influence
/// over life (M21 21.94).
fn turbulence(p: &Params<'_, '_>, out: &mut MappedNode) -> Option<IxTurbulence> {
    let on = p.get("turbulence_enabled").and_then(GodotVariant::as_bool) == Some(true);
    if !on {
        return None;
    }
    let at = p.at("turbulence_enabled");
    out.note(
        Severity::Info,
        C,
        "turbulence",
        &at,
        "turbulence steers each particle by its own speed through Sparx's curl-noise flow, with \
         Godot's noise scale, strength, scroll, per-particle influence range and influence over \
         life; Godot documents no noise function or octave count, so the swirl pattern is Sparx's",
    );
    let lo = p.float("turbulence_influence_min", 0.1).max(0.0);
    let hi = p.float("turbulence_influence_max", 0.1).max(0.0);
    Some(IxTurbulence {
        strength: p.float("turbulence_noise_strength", 1.0).max(0.0),
        scale: p.float("turbulence_noise_scale", 9.0).max(1e-3),
        speed: p.vec3("turbulence_noise_speed", [0.0; 3]),
        influence: [lo.min(hi), lo.max(hi)],
        influence_curve: curve_param(p, "turbulence_influence_over_life", out),
        steer: true,
    })
}

/// A curve parameter sampled to `(age, value)` keys (empty when unset), or reported Dropped.
fn curve_param(p: &Params<'_, '_>, key: &str, out: &mut MappedNode) -> Vec<[f64; 2]> {
    if p.get(key).is_none() {
        return Vec::new();
    }
    let sampled = match p.sub(key) {
        Some(r) if r.type_name == "CurveXYZTexture" => {
            let at = p.at(key);
            out.note(
                Severity::Approximated,
                C,
                key,
                &at,
                "a per-axis curve scales both sprite axes by its X curve",
            );
            r.sub("curve_x")
                .ok_or_else(|| "the X curve does not resolve".to_owned())
                .and_then(|x| curve::sampled(&x))
        }
        Some(r) => curve::sampled(&r),
        None => Err("the curve does not resolve".to_owned()),
    };
    sampled.unwrap_or_else(|why| {
        let at = p.at(key);
        out.note(Severity::Dropped, C, key, &at, why);
        Vec::new()
    })
}

/// The scale multiplier over each particle's life: one curve, else `(age, x, y, z)` keys from a
/// `CurveXYZTexture` (Niagara's Scale Sprite Size by a vector curve; M21 21.75).
fn scale_curves(
    p: &Params<'_, '_>,
    gpu: bool,
    out: &mut MappedNode,
) -> (Vec<[f64; 2]>, Vec<[f64; 4]>) {
    let key = if gpu {
        "scale_curve"
    } else {
        "scale_amount_curve"
    };
    match p.sub(key).filter(|r| r.type_name == "CurveXYZTexture") {
        Some(r) => {
            let axes = axis_curves(&r).unwrap_or_else(|why| {
                let at = p.at(key);
                out.note(Severity::Dropped, C, key, &at, why);
                Vec::new()
            });
            (Vec::new(), axes)
        }
        None => (curve_param(p, key, out), Vec::new()),
    }
}

/// A `CurveXYZTexture`'s three curves keyed together at every age any of them keys (an unset
/// curve reads 1).
fn axis_curves(r: &Res<'_>) -> Result<Vec<[f64; 4]>, String> {
    let axis = |name: &str| match r.sub(name) {
        Some(c) => curve::sampled(&c).map(Some),
        None => Ok(None),
    };
    let curves = [axis("curve_x")?, axis("curve_y")?, axis("curve_z")?];
    let mut ages: Vec<f64> = curves
        .iter()
        .flatten()
        .flatten()
        .map(|k| k[0].clamp(0.0, 1.0))
        .collect();
    ages.sort_by(f64::total_cmp);
    ages.dedup();
    let fitted = curves.map(|c| {
        c.and_then(|keys| {
            piecewise(
                keys.iter()
                    .map(|[t, v]| (*t, [*v, 0.0, 0.0, 0.0]))
                    .collect(),
                1,
            )
        })
    });
    let at = |i: usize, t: f64| fitted[i].as_ref().map_or(1.0, |c| eval(c, t)[0]);
    Ok(ages
        .into_iter()
        .map(|t| [t, at(0, t), at(1, t), at(2, t)])
        .collect())
}

/// The alpha multiplier over each particle's life (GPU particles only).
fn alpha_curve(p: &Params<'_, '_>, out: &mut MappedNode) -> Vec<[f64; 2]> {
    curve_param(p, "alpha_curve", out)
}

/// The colour ramp with its alpha multiplied by `alpha`, keyed at both's ages.
fn with_alpha(ramp: Vec<IxGradientStop>, alpha: Vec<[f64; 2]>) -> Vec<IxGradientStop> {
    if alpha.is_empty() {
        return ramp;
    }
    let colors = piecewise(ramp.iter().map(|s| (s.offset, s.color)).collect(), 4);
    let alphas = piecewise(
        alpha
            .iter()
            .map(|[t, a]| (*t, [*a, 0.0, 0.0, 0.0]))
            .collect(),
        1,
    );
    let mut ages: Vec<f64> = ramp
        .iter()
        .map(|s| s.offset)
        .chain(alpha.iter().map(|k| k[0]))
        .map(|t| t.clamp(0.0, 1.0))
        .collect();
    ages.sort_by(f64::total_cmp);
    ages.dedup();
    ages.into_iter()
        .map(|t| {
            let mut color = colors.as_ref().map_or([1.0; 4], |c| eval(c, t));
            color[3] *= alphas.as_ref().map_or(1.0, |a| eval(a, t)[0]);
            IxGradientStop { offset: t, color }
        })
        .collect()
}

/// A piecewise-linear curve through `keys` sorted by age (none when there are no keys).
fn piecewise(mut keys: Vec<(f64, [f64; 4])>, width: u8) -> Option<SparxCurve> {
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    (!keys.is_empty()).then(|| SparxCurve {
        keys: keys
            .into_iter()
            .map(|(t, v)| (t as f32, v.map(|c| c as f32)))
            .collect(),
        width,
    })
}

fn eval(c: &SparxCurve, t: f64) -> [f64; 4] {
    c.eval(t as f32).map(f64::from)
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

/// Where particles start; a box takes `emission_shape_scale` into its extents, a sphere or ring
/// is scaled per axis by the emitter's `emission_scale` (M21 21.94).
fn emission(p: &Params<'_, '_>, out: &mut MappedNode) -> IxEmission {
    match unscaled(p, out) {
        IxEmission::Box {
            offset,
            half_extents,
        } => {
            let scale = emission_scale(p).unwrap_or([1.0; 3]);
            IxEmission::Box {
                offset,
                half_extents: std::array::from_fn(|i| half_extents[i] * scale[i]),
            }
        }
        other => other,
    }
}

/// The emission shape as the parameters give it.
fn unscaled(p: &Params<'_, '_>, out: &mut MappedNode) -> IxEmission {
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
        1 | 2 => IxEmission::Sphere {
            offset,
            radius: p.float("emission_sphere_radius", 1.0).max(0.0),
            surface: shape == 2,
            coverage: None,
        },
        3 => IxEmission::Box {
            offset,
            half_extents: p.vec3("emission_box_extents", [1.0; 3]).map(f64::abs),
        },
        SHAPE_RING => {
            let radius = p.float("emission_ring_radius", 1.0).max(0.0);
            IxEmission::Ring {
                offset,
                axis: p.vec3("emission_ring_axis", [0.0, 0.0, 1.0]),
                radius,
                inner_radius: p
                    .float("emission_ring_inner_radius", 0.0)
                    .clamp(0.0, radius),
                height: p.float("emission_ring_height", 1.0).max(0.0),
                arc: None,
            }
        }
        _ => {
            approx(
                out,
                "point-list emission has no Sparx built-in module; particles start at the \
                 emitter",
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

/// A `Gradient`'s stops, colours made linear.
pub(super) fn gradient(g: &Res<'_>) -> Vec<IxGradientStop> {
    stops(g)
        .into_iter()
        .map(|(offset, color)| IxGradientStop {
            offset: offset.clamp(0.0, 1.0),
            color: linear(color),
        })
        .collect()
}

/// A `Gradient`'s stops as written: offset and sRGB colour, in source order.
pub(super) fn stops(g: &Res<'_>) -> Vec<(f64, [f64; 4])> {
    let offsets: Vec<f64> = match g.get("offsets") {
        Some(GodotVariant::PackedFloat32Array(o)) => o.iter().map(|v| f64::from(*v)).collect(),
        Some(GodotVariant::PackedFloat64Array(o)) => o.clone(),
        _ => vec![0.0, 1.0],
    };
    let colors: Vec<[f64; 4]> = match g.get("colors") {
        Some(GodotVariant::PackedColorArray(c)) => c.clone(),
        _ => vec![[0.0, 0.0, 0.0, 1.0], [1.0; 4]],
    };
    offsets.into_iter().zip(colors).collect()
}

/// What the draw pass gives the emitter.
struct DrawPass<'a> {
    /// The quad size sprites draw at (1 × 1 for a mesh: it draws at its own size).
    size: [f64; 2],
    /// The mesh each particle draws, when it is not a quad (M21 21.75).
    mesh: Option<IxMeshRef>,
    /// The draw mesh's material (an `ArrayMesh`'s: its first surface's, M21 21.73).
    material: Option<Res<'a>>,
}

/// The draw pass: a `QuadMesh` draws sprites, any other mesh the importer reads draws as a
/// mesh (Niagara's Mesh Renderer; M21 21.75), anything else as sprites, reported.
fn draw_pass<'a>(node: &NodeView<'a>, gpu: bool, out: &mut MappedNode) -> DrawPass<'a> {
    let key = if gpu { "draw_pass_1" } else { "mesh" };
    let Some(mesh) = Res::of_node(node, key) else {
        return DrawPass {
            size: [1.0; 2],
            mesh: None,
            material: None,
        };
    };
    let size = match mesh.get("size") {
        Some(GodotVariant::Vector2(s)) => *s,
        _ => [1.0; 2],
    };
    let material = own_material(&mesh, key, out).or_else(|| first_surface_material(&mesh));
    if mesh.type_name == "QuadMesh" {
        return DrawPass {
            size,
            mesh: None,
            material,
        };
    }
    if let Some(drawn) = mappers::data_mesh(&mesh, out) {
        return DrawPass {
            size: [1.0; 2],
            mesh: Some(drawn.mesh),
            material,
        };
    }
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
    DrawPass {
        size,
        mesh: None,
        material,
    }
}

/// The draw mesh's own `material`, reported when it doesn't resolve.
fn own_material<'a>(mesh: &Res<'a>, key: &str, out: &mut MappedNode) -> Option<Res<'a>> {
    mesh.get("material")?;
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
    m
}
