//! Debris (M8 8.5a): parts that split off are debris. A budget caps how many there are (oldest
//! go first), a lifetime removes them, and parts below a size lose their collision, or (M11
//! 11.8b) become a particle burst.

mod common;

use std::num::NonZeroU32;

use common::*;
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_destruction::{DebrisBurst, DestructionSettings, Fragment, SmallDebrisBurst};
use concordia_physics::{Collider, RigidBody};
use concordia_scene::builtin::Transform;
use concordia_sparx::engine::{VfxBurst, VfxEffect};
use concordia_terra::World;

/// A blow on the first cut (x = 0.5), strong enough to break that bond only.
fn first(tick: u64) -> Blow {
    Blow {
        tick,
        local: Vec3::new(0.5, 0.5, 0.5),
        strength: 150.0,
        normal: Vec3::ZERO,
    }
}

/// A blow on the last cut (x = 1.5), strong enough to break that bond only.
fn last(tick: u64) -> Blow {
    Blow {
        local: Vec3::new(1.5, 0.5, 0.5),
        ..first(tick)
    }
}

fn settings(max_debris: u32, lifetime: f32, min_volume: f32) -> DestructionSettings {
    DestructionSettings {
        max_debris,
        debris_lifetime: lifetime,
        min_debris_volume: min_volume,
        ..DestructionSettings::default()
    }
}

/// Small debris as bursts of `per_piece` particles a piece, at most `max` alive in all.
fn burst(per_piece: u32, max: u32, lifetime: f32) -> DebrisBurst {
    DebrisBurst {
        effect: "asset:0193a1c2-7e40-7000-8000-0000000000f1"
            .parse()
            .unwrap(),
        emitter: "chips".into(),
        particles_per_piece: NonZeroU32::new(per_piece).unwrap(),
        max_particles: NonZeroU32::new(max).unwrap(),
        lifetime,
    }
}

/// [`settings`] with small debris (below `min_volume`) turned into bursts.
fn bursting(max_debris: u32, min_volume: f32, b: DebrisBurst) -> DestructionSettings {
    DestructionSettings {
        debris_burst: Some(b),
        ..settings(max_debris, 0.0, min_volume)
    }
}

/// Every burst small debris became, by entity.
fn bursts(world: &mut World) -> Vec<(EntityId, SmallDebrisBurst)> {
    let mut out = Vec::new();
    if let Ok(mut q) = world.query::<&SmallDebrisBurst>() {
        q.for_each(world, |id, b| out.push((id, *b)));
    }
    out.sort_by_key(|(id, _)| *id);
    out
}

/// The first run of `r` that has raised a burst, and its tick count.
fn first_burst(r: &Run) -> (u32, World) {
    (1..40)
        .find_map(|n| {
            let mut w = run(r, n);
            (!bursts(&mut w).is_empty()).then_some((n, w))
        })
        .expect("the blow raises a burst")
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

#[test]
fn debris_over_budget_removes_the_oldest_first() {
    // Tick 5 splits the slab in halves (two debris); tick 10 splits the left half again, making
    // three. With room for two, the oldest, the right half, goes.
    let r = Run {
        blows: vec![middle(5), first(10)],
        debris: settings(2, 0.0, 0.0),
        ..Run::default()
    };
    let mut world = run(&r, 20);
    assert_eq!(
        fragments(&mut world).keys().cloned().collect::<Vec<_>>(),
        [vec![0], vec![1]]
    );
    // With room for three, all stay.
    let r = Run {
        debris: settings(3, 0.0, 0.0),
        ..r
    };
    assert_eq!(fragments(&mut run(&r, 20)).len(), 3);

    // M11 11.8b: the budget covers small debris' bursts too. Their particles are bounded by
    // `max_particles` (the oldest burst goes first), and they never count as debris. Halves stay
    // (1 m³); each half then splits into two 0.5 m³ quarters, which become one burst of 16.
    let r = Run {
        blows: vec![middle(5), first(10), last(15)],
        debris: bursting(2, 0.75, burst(8, 24, 10.0)),
        ..Run::default()
    };
    let mut world = run(&r, 30);
    assert!(fragments(&mut world).is_empty(), "every quarter burst");
    let left = bursts(&mut world);
    assert_eq!(left.len(), 1, "32 particles > 24: the older burst went");
    assert_eq!(left[0].1.particles, 16);
    let at = world.get::<Transform>(left[0].0).unwrap().translation;
    assert!(
        near(at, START + Vec3::new(1.5, 0.5, 0.5)),
        "the right half's: {at}"
    );
    // One burst is never more than the budget: four quarters at 8 each, capped at 10.
    let crumble = Blow {
        tick: 5,
        local: Vec3::new(1.0, 0.5, 0.5),
        strength: 1.0e6,
        normal: Vec3::ZERO,
    };
    let r = Run {
        radius: 5.0,
        blows: vec![crumble],
        debris: bursting(64, 0.75, burst(8, 10, 10.0)),
        ..Run::default()
    };
    let (_, mut world) = first_burst(&r);
    let all = bursts(&mut world);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].1.particles, 10);
    let raised = world.pending_signals::<VfxBurst>();
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].1.count, 10);
}

#[test]
fn small_debris_becomes_a_particle_burst() {
    // The first cut splits off slice 0 (0.5 m³, below 0.75) from the other three (1.5 m³).
    let r = Run {
        blows: vec![first(5)],
        debris: bursting(64, 0.75, burst(8, 1000, 1.0)),
        ..Run::default()
    };
    let (ticks, mut world) = first_burst(&r);
    let parts = fragments(&mut world);
    assert_eq!(
        parts.keys().cloned().collect::<Vec<_>>(),
        [vec![1, 2, 3]],
        "slice 0 made no fragment"
    );
    assert!(world.get::<Collider>(parts[&vec![1, 2, 3]]).is_some());
    let found = bursts(&mut world);
    assert_eq!(found.len(), 1, "one burst");
    let (id, b) = found[0];
    assert_eq!(b.particles, 8, "one piece × 8");
    // At slice 0's centre of mass, in world space.
    let at = world.get::<Transform>(id).unwrap().translation;
    assert!(near(at, START + Vec3::new(0.25, 0.5, 0.5)), "{at}");
    assert_eq!(
        world.get::<VfxEffect>(id).map(|e| (&e.effect, e.playing)),
        Some((&burst(8, 1000, 1.0).effect, true))
    );
    // Presentation only: no fragment, body or collision.
    assert!(world.get::<Fragment>(id).is_none());
    assert!(world.get::<RigidBody>(id).is_none());
    assert!(world.get::<Collider>(id).is_none());
    let raised: Vec<(EntityId, VfxBurst)> = world
        .pending_signals::<VfxBurst>()
        .into_iter()
        .map(|(e, s)| (e, s.clone()))
        .collect();
    assert_eq!(
        raised,
        [(
            id,
            VfxBurst {
                emitter: "chips".into(),
                count: 8
            }
        )]
    );
    // Its effect entity goes once its lifetime (1 s) is over.
    let mut later = run(&r, ticks + 61);
    assert!(bursts(&mut later).is_empty());
    assert_eq!(fragments(&mut later).len(), 1);
    // Without a burst, the same slice stays a fragment without collision (8.5a).
    let r = Run {
        debris: settings(64, 0.0, 0.75),
        ..r
    };
    let mut world = run(&r, ticks);
    let parts = fragments(&mut world);
    assert_eq!(parts.len(), 2);
    assert!(world.get::<Collider>(parts[&vec![0]]).is_none());
    assert!(bursts(&mut world).is_empty());
}

#[test]
fn debris_past_its_lifetime_is_removed() {
    let r = Run {
        blows: vec![middle(5)],
        debris: settings(64, 0.2, 0.0),
        ..Run::default()
    };
    assert_eq!(fragments(&mut run(&r, 10)).len(), 2, "young debris stays");
    assert!(
        fragments(&mut run(&r, 30)).is_empty(),
        "0.2 s later it is gone"
    );
}

#[test]
fn small_debris_drops_collision() {
    // A crumbling blow makes four 0.5 m³ quarters.
    let crumble = Blow {
        tick: 5,
        local: Vec3::new(1.0, 0.5, 0.5),
        strength: 1.0e6,
        normal: Vec3::ZERO,
    };
    let quarters = |min_volume| {
        let r = Run {
            radius: 5.0,
            blows: vec![crumble],
            debris: settings(64, 0.0, min_volume),
            ..Run::default()
        };
        let mut world = run(&r, 10);
        let parts = fragments(&mut world);
        assert_eq!(parts.len(), 4);
        parts
            .values()
            .filter(|id| world.get::<Collider>(**id).is_some())
            .count()
    };
    assert_eq!(quarters(0.75), 0, "0.5 m³ < 0.75: no collision");
    assert_eq!(quarters(0.25), 4, "0.5 m³ ≥ 0.25: they keep it");
}
