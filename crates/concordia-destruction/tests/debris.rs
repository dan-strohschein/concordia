//! Debris (M8 8.5a): parts that split off are debris. A budget caps how many there are (oldest
//! go first), a lifetime removes them, and parts below a size lose their collision, or (M11
//! 11.8b) become a particle burst.

mod common;

use std::num::NonZeroU32;

use common::*;
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_destruction::{
    BreakBurst, BrokenBondBurst, DebrisBurst, DestructionSettings, Fragment, SmallDebrisBurst,
};
use concordia_physics::{Collider, RigidBody};
use concordia_scene::builtin::{Transform, Velocity};
use concordia_sparx::engine::{VfxBurst, VfxEffect};
use concordia_sparx::format::{ParamValue, Value};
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
        inherit_motion: false,
    }
}

/// [`settings`] with small debris (below `min_volume`) turned into bursts.
fn bursting(max_debris: u32, min_volume: f32, b: DebrisBurst) -> DestructionSettings {
    DestructionSettings {
        debris_burst: Some(b),
        ..settings(max_debris, 0.0, min_volume)
    }
}

/// Break bursts of `per_square_metre` particles a m² of broken bond, at most `max` alive in all.
fn break_burst(per_square_metre: f32, max: u32) -> BreakBurst {
    BreakBurst {
        effect: "asset:0193a1c2-7e40-7000-8000-0000000000f1"
            .parse()
            .unwrap(),
        emitter: "chips".into(),
        particles_per_square_metre: per_square_metre,
        max_particles: NonZeroU32::new(max).unwrap(),
        lifetime: 1.0,
        inherit_motion: true,
    }
}

/// Every break burst, by entity.
fn break_bursts(world: &mut World) -> Vec<(EntityId, BrokenBondBurst)> {
    let mut out = Vec::new();
    if let Ok(mut q) = world.query::<&BrokenBondBurst>() {
        q.for_each(world, |id, b| out.push((id, b.clone())));
    }
    out.sort_by_key(|(id, _)| *id);
    out
}

/// Every fragment: its pieces, where it is and how it moves.
fn poses(world: &mut World) -> Vec<(Vec<u32>, Transform, Velocity)> {
    let parts = fragments(world);
    parts
        .into_iter()
        .map(|(pieces, id)| {
            let t = *world.get::<Transform>(id).unwrap();
            let v = world.get::<Velocity>(id).copied().unwrap_or_default();
            (pieces, t, v)
        })
        .collect()
}

/// Every burst small debris became, by entity.
fn bursts(world: &mut World) -> Vec<(EntityId, SmallDebrisBurst)> {
    let mut out = Vec::new();
    if let Ok(mut q) = world.query::<&SmallDebrisBurst>() {
        q.for_each(world, |id, b| out.push((id, b.clone())));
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
    assert_eq!(
        (all[0].1.pieces.as_slice(), all[0].1.parts),
        ([0, 1, 2, 3].as_slice(), 4)
    );
    let raised = world.pending_signals::<VfxBurst>();
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].1.count, 10);
    // Break bursts keep the same budget rule: three cuts of 1 m² at 8 particles a m², 20 at most.
    // The third burst takes them to 24, so the oldest goes; one burst never exceeds the budget.
    let r = Run {
        blows: vec![middle(5), first(10), last(15)],
        debris: DestructionSettings {
            break_burst: Some(break_burst(8.0, 20)),
            ..settings(64, 0.0, 0.0)
        },
        ..Run::default()
    };
    let mut world = run(&r, 30);
    assert_eq!(fragments(&mut world).len(), 4, "the bursts take no part");
    let left = break_bursts(&mut world);
    assert_eq!(left.len(), 2, "24 particles > 20: the oldest went");
    assert!(left.iter().all(|(_, b)| b.particles == 8));
    let at: Vec<f32> = left
        .iter()
        .map(|(id, _)| world.get::<Transform>(*id).unwrap().translation.x)
        .collect();
    assert!(
        !at.iter().any(|x| (x - 1.0).abs() < 1e-4),
        "the middle cut's went: {at:?}"
    );
    let r = Run {
        radius: 5.0,
        blows: vec![Blow {
            tick: 5,
            local: Vec3::new(1.0, 0.5, 0.5),
            strength: 1.0e6,
            normal: Vec3::ZERO,
        }],
        debris: DestructionSettings {
            break_burst: Some(break_burst(8.0, 20)),
            ..settings(64, 0.0, 0.0)
        },
        ..Run::default()
    };
    let (_, b) = (1..40)
        .find_map(|n| break_bursts(&mut run(&r, n)).into_iter().next())
        .expect("the crumble raises a burst");
    assert!((b.area - 3.0).abs() < 1e-4, "{}", b.area);
    assert_eq!(b.particles, 20, "3 m² at 8 a m², capped at 20");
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
    let (id, b) = found[0].clone();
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

/// The effect parameter `name` the burst passes, as a `Float3`.
fn passed(world: &World, id: EntityId, name: &str) -> Option<Vec3> {
    match world.get::<VfxEffect>(id)?.params.get(name)? {
        ParamValue::Lit(Value::Float3(v)) => Some(Vec3::from_array(*v)),
        other => panic!("{name}: {other:?}"),
    }
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() <= 1e-5 * (1.0 + b.length())
}

/// M11 11.8b follow-up: a burst inherits the motion of what it broke from, as Chaos passes a
/// break's data to Niagara. From a moving, spinning slab: its velocity at the small part's centre
/// of mass (`v + ω × r`, the same rule the parts get) and its spin; the blow's push is the cone's
/// axis; from an anchor, its share of the absorbed blow (`thrown`). They reach the effect as
/// `linear` (`velocity + thrown`), `angular` and `blow` with `inherit_motion` on.
#[test]
fn a_burst_inherits_the_motion_of_what_it_broke_from() {
    let moving = Velocity {
        linear: Vec3::new(1.0, 0.0, -2.0),
        angular: Vec3::new(0.0, 0.0, 1.5),
    };
    let r = Run {
        velocity: moving,
        blows: vec![Blow {
            normal: Vec3::new(0.0, 0.0, -1.0),
            ..first(5)
        }],
        debris: bursting(
            64,
            0.75,
            DebrisBurst {
                inherit_motion: true,
                ..burst(8, 1000, 1.0)
            },
        ),
        ..Run::default()
    };
    let (_, mut world) = first_burst(&r);
    let rest = fragments(&mut world)[&vec![1, 2, 3]];
    let (t, v) = (
        *world.get::<Transform>(rest).unwrap(),
        *world.get::<Velocity>(rest).unwrap(),
    );
    let (id, b) = bursts(&mut world)[0].clone();
    assert_eq!((b.pieces.as_slice(), b.parts), ([0].as_slice(), 1));
    assert!(
        (b.mass - 500.0).abs() < 1e-2,
        "0.5 m³ at 1000 kg/m³: {}",
        b.mass
    );
    // Slice 0's centre of mass is 1 m from the rest's (x 0.25 against 1.25), along the slab.
    let offset = t.rotation * Vec3::new(-1.0, 0.0, 0.0);
    let want = v.linear + v.angular.cross(offset);
    assert!(close(b.velocity, want), "{} against {want}", b.velocity);
    assert_eq!(b.thrown, Vec3::ZERO, "a moving body absorbs no blow");
    assert!(v.angular.length() > 1.0, "it still spins: {}", v.angular);
    assert_eq!(b.angular, v.angular);
    assert_eq!(b.blow, Vec3::new(0.0, 0.0, -1.0));
    assert_eq!(passed(&world, id, "linear"), Some(b.velocity + b.thrown));
    assert_eq!(passed(&world, id, "angular"), Some(b.angular));
    assert_eq!(passed(&world, id, "blow"), Some(b.blow));
    // The burst's entity isn't turned, so its emitter space is the world's.
    assert_eq!(
        world.get::<Transform>(id).unwrap().rotation,
        Transform::default().rotation
    );

    // From an anchored slab, still: the blow it absorbed, its share as velocity (8.11c2's rule,
    // `strength` over the freed mass: 150 N·s on 500 kg), along the push.
    let r = Run {
        anchors: vec![3],
        velocity: Velocity::default(),
        ..r
    };
    let (_, mut world) = first_burst(&r);
    let (id, b) = bursts(&mut world)[0].clone();
    assert_eq!(b.velocity, Vec3::ZERO);
    assert!(
        close(b.thrown, Vec3::new(0.0, 0.0, -0.3)),
        "150 N·s on 500 kg: {}",
        b.thrown
    );
    assert_eq!(b.angular, Vec3::ZERO);
    assert_eq!(b.blow, Vec3::new(0.0, 0.0, -1.0));
    assert_eq!(passed(&world, id, "linear"), Some(b.thrown));

    // Off (the default), the burst records its motion but passes no parameters: an effect without
    // them still plays.
    let r = Run {
        debris: bursting(64, 0.75, burst(8, 1000, 1.0)),
        ..r
    };
    let (_, mut world) = first_burst(&r);
    let (id, b) = bursts(&mut world)[0].clone();
    assert!(close(b.thrown, Vec3::new(0.0, 0.0, -0.3)));
    assert!(world.get::<VfxEffect>(id).unwrap().params.is_empty());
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

/// M11 11.8b follow-up, break bursts (Chaos plus Niagara's pattern): a bond breaking raises chips
/// at the break, on top of the pieces. One burst at the broken bonds' centre (area-weighted, in the
/// world), `particles_per_square_metre` × their area, moving as the parts the break frees do; and no
/// fragment is added, removed or moved by it.
#[test]
fn breaking_a_bond_raises_a_break_burst_at_the_break() {
    let moving = Velocity {
        linear: Vec3::new(1.0, 0.0, -2.0),
        angular: Vec3::ZERO,
    };
    let blow = Blow {
        normal: Vec3::new(0.0, 0.0, -1.0),
        ..first(5)
    };
    let with = Run {
        velocity: moving,
        blows: vec![blow],
        debris: DestructionSettings {
            break_burst: Some(break_burst(20.0, 1000)),
            ..DestructionSettings::default()
        },
        ..Run::default()
    };
    let without = Run {
        debris: DestructionSettings::default(),
        ..with.clone()
    };
    let ticks = (1..40)
        .find(|&n| !break_bursts(&mut run(&with, n)).is_empty())
        .expect("the blow raises a break burst");
    let mut world = run(&with, ticks);
    let found = break_bursts(&mut world);
    assert_eq!(found.len(), 1, "one break, one burst");
    let (id, b) = found[0].clone();
    // The first cut (x = 0.5) is a 1 × 1 m face: 20 particles.
    assert!((b.area - 1.0).abs() < 1e-4, "{}", b.area);
    assert_eq!(b.particles, 20);
    let rest = fragments(&mut world)[&vec![1, 2, 3]];
    let t = *world.get::<Transform>(rest).unwrap();
    let at = world.get::<Transform>(id).unwrap();
    assert!(
        near(
            at.translation,
            t.translation + t.rotation * Vec3::new(0.5, 0.5, 0.5)
        ),
        "at the cut: {}",
        at.translation
    );
    assert_eq!(
        at.rotation,
        Transform::default().rotation,
        "unturned: world emitter space"
    );
    // Both halves fly on: the burst moves as they do, and leans along the blow.
    assert!(near(b.velocity, moving.linear), "{}", b.velocity);
    assert_eq!(b.thrown, Vec3::ZERO);
    assert_eq!(b.blow, Vec3::new(0.0, 0.0, -1.0));
    assert_eq!(passed(&world, id, "linear"), Some(b.velocity));
    assert_eq!(passed(&world, id, "blow"), Some(b.blow));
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
                count: 20
            }
        )]
    );
    assert!(world.get::<Fragment>(id).is_none());
    assert!(world.get::<RigidBody>(id).is_none());
    assert!(world.get::<Collider>(id).is_none());
    // Presentation only: the same fragments, in the same places, moving the same, with it or not.
    assert_eq!(poses(&mut world), poses(&mut run(&without, ticks)));
    assert_eq!(
        poses(&mut run(&with, ticks + 30)),
        poses(&mut run(&without, ticks + 30))
    );

    // From an anchored slab: the freed slice's share of the absorbed blow, 150 N·s on 500 kg.
    let anchored = Run {
        anchors: vec![3],
        velocity: Velocity::default(),
        ..with
    };
    let ticks = (1..40)
        .find(|&n| !break_bursts(&mut run(&anchored, n)).is_empty())
        .expect("the blow raises a break burst");
    let (_, b) = break_bursts(&mut run(&anchored, ticks))[0].clone();
    assert_eq!(b.velocity, Vec3::ZERO);
    assert!(close(b.thrown, Vec3::new(0.0, 0.0, -0.3)), "{}", b.thrown);
    assert_eq!(b.blow, Vec3::new(0.0, 0.0, -1.0));
}
