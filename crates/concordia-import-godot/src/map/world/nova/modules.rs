//! Spawn and update modules onto the emitter being built, each by its script's file name.

use concordia_interchange::{
    IxEmission, IxFollow, IxFrames, IxOrbit, IxParticleForce, IxPointVelocity, IxSpawnEvent,
    IxTurbulence, IxVelocityScale, Severity,
};
use glam::{DQuat, DVec3, EulerRot};

use super::super::particles::gradient;
use super::draft::{Draft, SubEvent};
use super::keys::{self, Keys};
use super::part::Part;
use crate::map::view::MappedNode;

const UP: [f64; 3] = [0.0, 1.0, 0.0];
const RGB: [bool; 4] = [true, true, true, false];
const ALPHA: [bool; 4] = [false, false, false, true];

/// Reads a spawn module into `d`.
pub(super) fn spawn(mut m: Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    match m.kind().as_str() {
        "initialize_particle" => initialize(&mut m, d),
        "shape_location" => shape(&mut m, d, out),
        "add_velocity" => velocity(&mut m, d, out),
        "add_velocity_from_point" => velocity_from_point(&mut m, d, out),
        other => {
            let why = format!("spawn module {other} has no Sparx mapping");
            m.note(out, Severity::Dropped, "script", why.clone());
            return m.finish(out, &why);
        }
    }
    m.finish(out, "the module has no such property to map");
}

/// Reads an update module into `d`.
pub(super) fn update(mut m: Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    let kind = m.kind();
    match kind.as_str() {
        // Location events need no module: the emitters spawning at them read the particles.
        "generate_location_event" => {}
        "gravity_force" => {
            let g = m.v3("gravity", [0.0, -9.8, 0.0]);
            d.p.gravity = std::array::from_fn(|i| d.p.gravity[i] + g[i]);
        }
        "drag" => {
            let drag = m.f("drag", 1.0).max(0.0);
            d.p.damping = d.p.damping.map(|v| v + drag);
        }
        "curl_noise_force" => curl(&mut m, d, out),
        "vortex_force" => d.p.forces.push(IxParticleForce::Vortex {
            center: m.v3("center", [0.0; 3]),
            axis: nonzero(m.v3("axis", UP)),
            strength: m.f("strength", 2.0),
            pull: m.f("pull", 0.0),
        }),
        "point_attraction_force" => attraction(&mut m, d, out),
        "collision_plane" => plane(&mut m, d),
        "color_over_life" => color_over_life(&mut m, d, out),
        "scale_color" => scale_color(&mut m, d, out),
        "dynamic_material_parameters" => material_parameters(&mut m, d, out),
        "scale_over_life" => scale_over_life(&mut m, d, out),
        "sprite_rotation_rate" => {
            d.p.spin_deg = [
                m.f("rate_min_degrees", -90.0),
                m.f("rate_max_degrees", 90.0),
            ];
        }
        "sub_uv_animation" => cells(&mut m, d, out),
        "scale_velocity" => {
            d.p.velocity_scale = Some(IxVelocityScale {
                scale: m.v3("scale", [1.0; 3]),
                curve: m.curve("curve", out),
            });
        }
        "rotate_around_point" => {
            let unit = |v: [f64; 3], or: [f64; 3]| match DVec3::from_array(v).try_normalize() {
                Some(n) => n.to_array(),
                None => or,
            };
            d.p.orbit = Some(IxOrbit {
                center: m.v3("center", [0.0; 3]),
                radius: m.f("radius", 0.5).max(0.0),
                rate: m.f("rate", 1.0),
                phase: m.f("phase", 0.0),
                x_axis: unit(m.v3("x_axis", [1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]),
                y_axis: unit(m.v3("y_axis", UP), UP),
            });
        }
        "follow_emitter" => {
            d.p.follow = Some(IxFollow {
                strength: m.f("strength", 1.0).clamp(0.0, 1.0),
                offset: m.v3("offset", [0.0; 3]),
            });
        }
        "sub_emitter_event" => sub_emitter_event(&mut m, d, out),
        other => {
            let why = unmapped_update(other);
            m.note(out, Severity::Dropped, "script", why.clone());
            return m.finish(out, &why);
        }
    }
    m.finish(out, "the module has no such property to map");
}

/// Why an update module with no Sparx counterpart is dropped.
fn unmapped_update(kind: &str) -> String {
    format!("update module {kind} has no Sparx mapping")
}

/// The addon's `Event` values.
const ON_DEATH: i64 = 0;
const CONTINUOUS: i64 = 2;

/// An event spawning into another emitter (M21 21.56): recorded on the draft, applied to its
/// target once the system's emitters are read (`events::apply`).
fn sub_emitter_event(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    let target = m.string("target_emitter");
    let (on, count, rate) = match m.i("event", ON_DEATH) {
        ON_DEATH => (
            IxSpawnEvent::Death,
            m.i("count", 10).clamp(1, 1000) as u32,
            None,
        ),
        CONTINUOUS => (IxSpawnEvent::Location, 1, Some(m.f("rate", 20.0).max(0.01))),
        _ => {
            m.note(
                out,
                Severity::Dropped,
                "event",
                "Sparx has no spawn events: an emitter spawns at another's live particles, deaths \
                 or collisions",
            );
            m.consider(&[
                "target_emitter",
                "count",
                "rate",
                "inherit_velocity",
                "inherit_color",
                "max_particles",
            ]);
            return;
        }
    };
    m.consider(&["count", "rate"]);
    if m.f("inherit_velocity", 0.0) != 0.0 {
        m.note(
            out,
            Severity::Approximated,
            "inherit_velocity",
            "spawned particles start with their own spawn velocity, not their source's",
        );
    }
    if m.b("inherit_color", false) {
        m.note(
            out,
            Severity::Approximated,
            "inherit_color",
            "spawned particles keep their own colour, not their source's",
        );
    }
    if let Some(hz) = rate {
        m.note(
            out,
            Severity::Approximated,
            "rate",
            format!(
                "Sparx spawns one particle per source particle each step (location events), not \
                 {hz} per second"
            ),
        );
    }
    let pool = u32::try_from(m.i("max_particles", 0))
        .ok()
        .filter(|n| *n > 0);
    d.events.push(SubEvent {
        target,
        on,
        count,
        rate,
        pool,
        at: m.at.clone(),
    });
}

/// Lifetime, spawn colour, size and rotation.
fn initialize(m: &mut Part<'_>, d: &mut Draft) {
    let shortest = m.f("lifetime_min", 1.0).max(1e-3);
    let longest = m.f("lifetime_max", 1.0).max(shortest);
    d.p.lifetime = longest;
    d.p.lifetime_randomness = 1.0 - shortest / longest;
    m.consider(&[
        "color",
        "color_b",
        "size_min",
        "size_max",
        "size_axes_min",
        "size_axes_max",
    ]);
    if m.b("set_color", true) {
        d.p.color = m.color("color", [1.0; 4]);
        d.p.color_alt = m
            .b("randomize_color", false)
            .then(|| m.color("color_b", [1.0; 4]));
    }
    m.consider(&["randomize_color"]);
    if m.b("size_per_axis", false) {
        d.p.scale = [1.0; 2];
        d.p.scale_axes = Some([
            m.v3("size_axes_min", [0.1; 3]),
            m.v3("size_axes_max", [0.1; 3]),
        ]);
    } else {
        d.p.scale = [m.f("size_min", 0.1), m.f("size_max", 0.1)].map(|s| s.max(0.0));
    }
    d.p.angle_deg = [
        m.f("rotation_min_degrees", 0.0),
        m.f("rotation_max_degrees", 0.0),
    ];
}

/// The keys of every shape; only the chosen shape's matter.
const SHAPE_KEYS: [&str; 11] = [
    "sphere_coverage",
    "radius",
    "box_size",
    "height",
    "ring_thickness",
    "disc_coverage",
    "handle_radius",
    "arc_start",
    "arc_end",
    "surface_only",
    "rotation_degrees",
];

/// Where particles spawn: point, sphere, box, cylinder, ring or torus.
fn shape(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    if !matches!(d.p.emission, IxEmission::Point { offset } if offset == [0.0; 3]) {
        m.note(
            out,
            Severity::Approximated,
            "shape",
            "a second shape's offset is not added; the last shape places particles",
        );
    }
    let offset = m.v3("offset", [0.0; 3]);
    let turn = euler(m.v3("rotation_degrees", [0.0; 3]));
    let surface = m.b("surface_only", false);
    let radius = m.f("radius", 0.5).max(0.0);
    let axis = (turn * DVec3::Y).to_array();
    d.p.emission = match m.i("shape", 1) {
        0 => IxEmission::Point { offset },
        2 => {
            let size = m.v3("box_size", [1.0; 3]);
            if turn != DQuat::IDENTITY {
                m.note(
                    out,
                    Severity::Approximated,
                    "rotation_degrees",
                    "Sparx boxes are axis-aligned; the box is not turned",
                );
            }
            approximated_if(
                m,
                out,
                surface,
                "surface_only",
                "the box spawns through its volume, not on its faces",
            );
            IxEmission::Box {
                offset,
                half_extents: size.map(|s| s.abs() / 2.0),
            }
        }
        3 => IxEmission::Ring {
            offset,
            axis,
            radius,
            inner_radius: if surface { radius } else { 0.0 },
            height: m.f("height", 1.0).max(0.0),
        },
        4 => ring(m, out, offset, axis, radius),
        5 => {
            let tube = m.f("handle_radius", 0.05).max(0.0);
            arc(m, out);
            m.note(
                out,
                Severity::Approximated,
                "shape",
                "a torus spawns through the ring-shaped band around its tube",
            );
            IxEmission::Ring {
                offset,
                axis,
                radius: radius + tube,
                inner_radius: (radius - tube).max(0.0),
                height: 2.0 * tube,
            }
        }
        _ => {
            let coverage = m.v2("sphere_coverage", [1.0; 2]);
            IxEmission::Sphere {
                offset,
                radius,
                surface,
                coverage: (coverage != [1.0; 2]).then(|| coverage.map(|c| c.clamp(0.0, 1.0))),
            }
        }
    };
    m.consider(&SHAPE_KEYS);
}

/// A flat ring: a band `ring_thickness` wide, or the outer `disc_coverage` of a disc.
fn ring(
    m: &mut Part<'_>,
    out: &mut MappedNode,
    offset: [f64; 3],
    axis: [f64; 3],
    radius: f64,
) -> IxEmission {
    arc(m, out);
    let disc = m.f("disc_coverage", 0.0).clamp(0.0, 1.0);
    let (outer, inner) = match disc > 0.0 {
        true => (radius, radius * (1.0 - disc).sqrt()),
        false => {
            let half = m.f("ring_thickness", 0.0).max(0.0) / 2.0;
            (radius + half, (radius - half).max(0.0))
        }
    };
    IxEmission::Ring {
        offset,
        axis,
        radius: outer,
        inner_radius: inner,
        height: 0.0,
    }
}

/// Reports a partial arc: Sparx rings go all the way round.
fn arc(m: &mut Part<'_>, out: &mut MappedNode) {
    let (start, end) = (m.f("arc_start", 0.0), m.f("arc_end", 1.0));
    let full = start <= 0.0 && end >= 1.0;
    approximated_if(
        m,
        out,
        !full,
        "arc_start",
        "Sparx rings spawn all the way round, not along an arc",
    );
}

/// Reports `message` about `key` as Approximated when `when` holds.
fn approximated_if(m: &Part<'_>, out: &mut MappedNode, when: bool, key: &str, message: &str) {
    if when {
        m.note(out, Severity::Approximated, key, message);
    }
}

/// A cone of directions at a speed range, or a velocity drawn per axis between two corners.
fn velocity(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    m.consider(&[
        "direction",
        "cone_angle",
        "speed_min",
        "speed_max",
        "velocity_min",
        "velocity_max",
    ]);
    if m.i("mode", 0) == 1 {
        let corners = [m.v3("velocity_min", [0.0; 3]), m.v3("velocity_max", UP)];
        d.p.velocity_box = Some(match d.p.velocity_box {
            None => corners,
            Some([lo, hi]) => {
                m.note(
                    out,
                    Severity::Approximated,
                    "mode",
                    "two per-axis velocities add as one box over their summed corners",
                );
                [add(lo, corners[0]), add(hi, corners[1])]
            }
        });
        return;
    }
    if d.p.speed != [0.0; 2] {
        m.note(
            out,
            Severity::Approximated,
            "mode",
            "a second cone velocity replaces the first",
        );
    }
    d.p.direction = nonzero(m.v3("direction", UP));
    d.p.spread_deg = m.f("cone_angle", 0.0).clamp(0.0, 180.0);
    d.p.speed = [m.f("speed_min", 1.0), m.f("speed_max", 1.0)];
    if d.p.speed.iter().any(|s| *s < 0.0) {
        m.note(
            out,
            Severity::Approximated,
            "speed_min",
            "Sparx cone speeds are at least 0",
        );
    }
}

/// Speed straight away from a point.
fn velocity_from_point(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    if d.p.velocity_from.is_some() {
        m.note(
            out,
            Severity::Approximated,
            "origin",
            "a second point velocity replaces the first",
        );
    }
    d.p.velocity_from = Some(IxPointVelocity {
        origin: m.v3("origin", [0.0; 3]),
        speed: [m.f("speed_min", 1.0), m.f("speed_max", 1.0)],
    });
}

/// Curl noise: Sparx's analytic curl flow at the same strength, frequency and pan.
fn curl(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    if d.p.turbulence.is_some() {
        m.note(
            out,
            Severity::Approximated,
            "strength",
            "a second curl noise replaces the first",
        );
    }
    let frequency = m.f("frequency", 1.0).max(1e-3);
    let pan = m.v3("pan_velocity", [0.0; 3]);
    d.p.turbulence = Some(IxTurbulence {
        strength: m.f("strength", 1.0).abs(),
        scale: 1.0 / frequency,
        speed: pan.map(|v| v / frequency),
    });
}

fn attraction(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    let kill = m.f("kill_radius", 0.0);
    approximated_if(
        m,
        out,
        kill > 0.0,
        "kill_radius",
        "Sparx attractors don't kill particles that reach them",
    );
    d.p.forces.push(IxParticleForce::Attractor {
        target: m.v3("attractor_position", [0.0; 3]),
        strength: m.f("strength", 5.0),
        radius: m.f("falloff_radius", 0.0).max(0.0),
    });
}

fn plane(m: &mut Part<'_>, d: &mut Draft) {
    d.p.forces.push(IxParticleForce::Plane {
        origin: [0.0, m.f("height", 0.0), 0.0],
        normal: UP,
        restitution: m.f("restitution", 0.3).clamp(0.0, 1.0),
        friction: m.f("friction", 0.5).clamp(0.0, 1.0),
        size_reach: m.f("radius_scale", 0.5).max(0.0),
        kill: false,
    });
}

/// A gradient over life, multiplying the spawn colour or replacing it.
fn color_over_life(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    m.consider(&["mode"]);
    let Some(g) = m.sub("gradient") else {
        if m.has("gradient") {
            m.note(
                out,
                Severity::Dropped,
                "gradient",
                "the gradient does not resolve",
            );
        }
        return;
    };
    let stops: Keys = gradient(&g.res)
        .into_iter()
        .map(|s| (s.offset, s.color))
        .collect();
    if m.i("mode", 0) == 1 {
        d.replace_color = true;
    }
    d.colors.push(stops);
}

/// Curves times scales on the colour's RGB and alpha.
fn scale_color(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    let rgb = curve_or_one(m.curve("rgb_curve", out));
    let alpha = curve_or_one(m.curve("alpha_curve", out));
    let (s, a) = (m.f("rgb_scale", 1.0), m.f("alpha_scale", 1.0));
    d.colors
        .push(keys::scaled(keys::spread(&rgb, RGB), [s, s, s, 1.0]));
    d.colors.push(keys::scaled(
        keys::spread(&alpha, ALPHA),
        [1.0, 1.0, 1.0, a],
    ));
}

/// The colour multiplier scales RGB; parameters 1 and 2 reach the material as the particle's
/// custom data (`value`, times a curve over life when set).
fn material_parameters(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    for (i, n) in [1, 2].into_iter().enumerate() {
        let keys = [format!("param_{n}"), format!("param_{n}_curve")];
        m.consider(&[keys[0].as_str(), keys[1].as_str()]);
        if m.b(&format!("write_param_{n}"), false) {
            let value = m.f(&keys[0], 0.0);
            let curve = curve_or_one(m.curve(&keys[1], out));
            d.params[i] = Some(curve.into_iter().map(|[t, f]| [t, f * value]).collect());
        }
    }
    m.consider(&["color_multiplier", "color_multiplier_curve"]);
    if m.b("write_color_multiplier", false) {
        let scale = m.f("color_multiplier", 1.0);
        let curve = curve_or_one(m.curve("color_multiplier_curve", out));
        d.colors.push(keys::scaled(
            keys::spread(&curve, RGB),
            [scale, scale, scale, 1.0],
        ));
    }
}

/// A uniform curve, or one per axis, times a multiplier.
fn scale_over_life(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    m.consider(&["curve", "curve_x", "curve_y", "curve_z"]);
    let k = m.f("multiplier", 1.0);
    let factor = match m.i("mode", 0) {
        1 => {
            let axis = |m: &mut Part<'_>, key: &str, i: usize, out: &mut MappedNode| {
                let mut mask = [false; 4];
                mask[i] = true;
                keys::spread(&curve_or_one(m.curve(key, out)), mask)
            };
            let per = [
                axis(m, "curve_x", 0, out),
                axis(m, "curve_y", 1, out),
                axis(m, "curve_z", 2, out),
            ];
            keys::product(&per)
        }
        _ => {
            let curve = m.curve("curve", out);
            if curve.is_empty() {
                return;
            }
            keys::spread(&curve, RGB)
        }
    };
    d.sizes.push(keys::scaled(factor, [k, k, k, 1.0]));
}

/// How flipbook cells advance.
fn cells(m: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    m.consider(&["cycles", "fps"]);
    let mode = m.i("mode", 0);
    d.frames = Some(match mode {
        1 => IxFrames::PerSecond(m.f("fps", 24.0).max(0.0)),
        2 => IxFrames::Random,
        _ => IxFrames::OverLife(m.f("cycles", 1.0).max(0.0)),
    });
    let random_start = m.b("random_start_frame", false) && mode != 2;
    approximated_if(
        m,
        out,
        random_start,
        "random_start_frame",
        "Sparx flipbooks start every particle on the first cell",
    );
}

/// `keys`, or a constant 1 when empty.
fn curve_or_one(keys: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    match keys.is_empty() {
        true => vec![[0.0, 1.0]],
        false => keys,
    }
}

/// The rotation Godot's `Basis.from_euler` builds from degrees (YXZ order).
pub(super) fn euler(deg: [f64; 3]) -> DQuat {
    let [x, y, z] = deg.map(f64::to_radians);
    DQuat::from_euler(EulerRot::YXZ, y, x, z)
}

fn nonzero(v: [f64; 3]) -> [f64; 3] {
    match v == [0.0; 3] {
        true => UP,
        false => v,
    }
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}
