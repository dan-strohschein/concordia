//! One emitter resource: its settings, spawner, module stacks and renderer.

use concordia_interchange::{IxParticles, IxSpawn, IxSpawnEvent, Severity};

use super::draft::{Draft, SubEvent};
use super::part::Part;
use super::{draw, modules};
use crate::map::view::MappedNode;
use crate::text::GodotVariant;

/// The addon's default emitter bounds: position, then size.
const DEFAULT_BOUNDS: [f64; 6] = [-4.0, -4.0, -4.0, 8.0, 8.0, 8.0];

/// The emitter `e` describes, or none when it can't spawn in Sparx (reported).
/// With it, the events its particles send into other emitters.
pub(super) fn map(mut e: Part<'_>, out: &mut MappedNode) -> Option<(IxParticles, Vec<SubEvent>)> {
    let name = match e.string("emitter_name") {
        n if n.is_empty() => "Emitter".to_owned(),
        n => n,
    };
    e.at = format!("system/{name}");
    if !e.b("enabled", true) {
        e.note(
            out,
            Severity::Info,
            "enabled",
            "a disabled emitter is not imported",
        );
        return None;
    }
    let mut spawner = e.sub("spawner");
    if let Some(why) = spawner.as_ref().and_then(unsupported_spawner) {
        e.note(out, Severity::Dropped, "spawner", why);
        return None;
    }
    let mut d = Draft::new(name);
    settings(&mut e, &mut d, out);
    for m in e.list("spawn_modules") {
        modules::spawn(m, &mut d, out);
    }
    for m in e.list("update_modules") {
        modules::update(m, &mut d, out);
    }
    match e.sub("renderer") {
        Some(r) => draw::renderer(r, &mut d, out),
        None => e.note(
            out,
            Severity::Approximated,
            "renderer",
            "the emitter names no renderer; its particles draw as default sprites",
        ),
    }
    match spawner.as_mut() {
        Some(s) => spawn(s, &mut d),
        None => {
            e.note(
                out,
                Severity::Dropped,
                "spawner",
                "an emitter with no spawner spawns nothing",
            );
            return None;
        }
    }
    if let Some(s) = spawner {
        s.finish(out, "the spawner has no such property to map");
    }
    e.finish(out, "the emitter has no such property to map");
    let events = std::mem::take(&mut d.events);
    Some((d.finish(), events))
}

/// Why a spawner has no Sparx rule, if it hasn't.
fn unsupported_spawner(s: &Part<'_>) -> Option<String> {
    match s.kind().as_str() {
        "spawn_burst" | "spawn_rate" | "spawn_from_location_events" => None,
        other => Some(format!("spawner {other} has no Sparx spawn rule")),
    }
}

/// Space, start delay, bounds and timing.
fn settings(e: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    d.p.local_coords = e.b("local_space", false);
    d.p.delay = e.f("start_delay", 0.0).max(0.0);
    d.p.warmup = e.f("warmup", 0.0).clamp(0.0, 60.0);
    let speed = e.f("speed_scale", 1.0);
    if (speed - 1.0).abs() > 1e-6 {
        match speed > 0.0 && speed.is_finite() {
            true => d.p.time_scale = Some(speed),
            false => e.note(
                out,
                Severity::Approximated,
                "speed_scale",
                format!("speed_scale {speed} isn't above 0; the emitter plays at normal speed"),
            ),
        }
    }
    e.consider(&["fixed_fps"]);
    let b = match e.res.get("bounds") {
        Some(GodotVariant::Aabb(b)) => *b,
        _ => DEFAULT_BOUNDS,
    };
    e.consider(&["bounds"]);
    d.p.bounds = Some([b[0], b[1], b[2], b[0] + b[3], b[1] + b[4], b[2] + b[5]]);
}

/// The spawner's rule and the particles alive at once it implies.
fn spawn(s: &mut Part<'_>, d: &mut Draft) {
    let life = d.p.lifetime;
    match s.kind().as_str() {
        "spawn_burst" => {
            let top = s.i("count", 50).max(1).min(u32::MAX as i64);
            // A random count draws from `count_min..=count` per burst (Niagara's random Spawn
            // Count).
            let least = match s.b("randomize_count", false) {
                true => s.i("count_min", 25).clamp(0, top),
                false => top,
            };
            s.consider(&["count_min"]);
            let every = s.b("loop", false).then(|| life.max(s.f("interval", 2.0)));
            s.consider(&["interval"]);
            let (count, most) = (least as u32, top as u32);
            let cycles = every.map_or(1.0, |t| (life / t).ceil() + 1.0);
            d.capacity(f64::from(most) * cycles);
            d.p.spawn = Some(IxSpawn::Burst {
                count,
                every,
                most: (most > count).then_some(most),
            });
        }
        "spawn_from_location_events" => {
            // One location event per source particle per step (the addon's default), each
            // spawning one trail point; capacity is set from the source once the system is read.
            d.p.spawn = Some(IxSpawn::FromEmitter {
                emitter: s.string("source_emitter"),
                count: 1,
                on: IxSpawnEvent::Location,
            });
        }
        _ => {
            let rate = s.f("rate", 20.0).max(0.0);
            let duration = s.f("duration", 0.0);
            let window = if duration > 0.0 {
                duration.min(life)
            } else {
                life
            };
            d.capacity(rate * window + 1.0);
            d.p.spawn = Some(IxSpawn::Rate {
                per_second: rate,
                duration: (duration > 0.0).then_some(duration),
            });
        }
    }
}
