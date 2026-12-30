//! M22 22.3c: queries that find moving bodies where a player saw them (ADR-0462).

use std::num::NonZeroUsize;
use std::time::Instant;

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::time::TickRate;
use concordia_physics::{
    BodyKind, CharacterController, CharacterMotion, Collider, ColliderShape, PhysicsDisabled,
    PhysicsError, PhysicsModule, PhysicsQueries, PhysicsSettings, QueryFilter, QueryShape,
    RigidBody, Trace,
};
use concordia_scene::builtin::Transform;
use concordia_terra::{Moment, PlayerViews, RewindRefused, Seen, SimLoop, World, WorldHash};

const PLAYER: u16 = 1;

struct Rig {
    world: World,
    sim: SimLoop,
    jobs: JobSystem,
    ids: DeterministicIdGen,
    views: PlayerViews,
    queries: PhysicsQueries,
    tick: u64,
}

impl Rig {
    /// A play world without gravity that rewinds up to 200 ms.
    fn new() -> Self {
        let mut world = World::new();
        let views = PlayerViews::new(200, TickRate::HZ_60);
        world.insert_resource(views.clone());
        let mut settings = PhysicsSettings::default();
        settings.gravity = Vec3::ZERO;
        let setup = PhysicsModule::new(settings)
            .play_on(&mut world, NonZeroUsize::MIN)
            .unwrap();
        let sim = SimLoop::new(TickRate::HZ_60, setup.schedule, &mut world).unwrap();
        let queries = world.resource::<PhysicsQueries>().unwrap().clone();
        Self {
            world,
            sim,
            jobs: JobSystem::new(NonZeroUsize::MIN).unwrap(),
            ids: DeterministicIdGen::new(5),
            views,
            queries,
            tick: 0,
        }
    }

    fn body(&mut self, kind: BodyKind, at: Vec3) -> EntityId {
        let e = self.world.spawn(&mut self.ids).unwrap();
        let body = RigidBody {
            kind,
            ..RigidBody::default()
        };
        self.world.insert(e, place(at)).unwrap();
        self.world.insert(e, body).unwrap();
        self.world.insert(e, ball()).unwrap();
        e
    }

    fn character(&mut self, at: Vec3) -> EntityId {
        let e = self.world.spawn(&mut self.ids).unwrap();
        self.world.insert(e, place(at)).unwrap();
        self.world
            .insert(e, CharacterController::default())
            .unwrap();
        e
    }

    fn put(&mut self, e: EntityId, x: f32) {
        self.world.get_mut::<Transform>(e).unwrap().translation.x = x;
    }

    fn step(&mut self) -> WorldHash {
        self.views.begin_tick(self.tick);
        self.sim.step(&mut self.world, &self.jobs, 1);
        self.tick += 1;
        self.views.begin_tick(self.tick);
        self.world.state_hash().unwrap()
    }

    /// The player saw tick `at`, having heard of `newest`.
    fn sees(&self, at: f64, newest: u64) {
        let at = Moment::from_ticks(at);
        self.views.set(PLAYER, Seen { at, newest });
    }

    /// What a thin line down z at `x` hits, nearest first.
    fn hits(&self, x: f32, seen_by: Option<u16>) -> Vec<EntityId> {
        let trace = Trace {
            filter: QueryFilter {
                seen_by,
                ..QueryFilter::default()
            },
            multi: true,
            ..line(x)
        };
        let hits = self.queries.trace(&trace).unwrap();
        hits.into_iter().map(|h| h.entity).collect()
    }

    fn seen(&self, x: f32) -> Vec<EntityId> {
        self.hits(x, Some(PLAYER))
    }
}

fn place(at: Vec3) -> Transform {
    Transform {
        translation: at,
        ..Transform::default()
    }
}

fn ball() -> Collider {
    Collider {
        shape: ColliderShape::Sphere { radius: 0.25 },
        ..Collider::default()
    }
}

fn line(x: f32) -> Trace {
    Trace::line(Vec3::new(x, 0.5, 20.0), Vec3::new(x, 0.5, -20.0))
}

fn at(x: f32) -> Vec3 {
    Vec3::new(x, 0.5, 0.0)
}

/// A rig with a kinematic body that was at x = n at the end of tick n, up to tick 10.
fn marching() -> (Rig, EntityId) {
    let mut rig = Rig::new();
    let e = rig.body(BodyKind::Kinematic, at(0.0));
    for n in 1..=10u8 {
        rig.put(e, f32::from(n));
        rig.step();
    }
    (rig, e)
}

#[test]
fn a_query_finds_bodies_where_the_player_saw_them() {
    let (rig, e) = marching();
    rig.sees(4.0, 6);
    assert_eq!(rig.seen(4.0), [e]);
    assert!(rig.seen(10.0).is_empty() && rig.seen(5.0).is_empty());
    assert_eq!(rig.hits(10.0, None), [e], "the present is untouched");
    rig.sees(6.5, 8);
    assert_eq!(rig.seen(6.5), [e], "between two ticks");
    assert!(rig.seen(6.0).is_empty());

    let filter = |seen_by| QueryFilter {
        seen_by,
        ..QueryFilter::default()
    };
    let shape = QueryShape::Sphere { radius: 0.1 };
    let touching = |x, f: &QueryFilter| rig.queries.overlap(shape, at(x), Quat::IDENTITY, f);
    assert_eq!(touching(6.5, &filter(Some(PLAYER))), Ok(vec![e]));
    assert_eq!(touching(10.0, &filter(Some(PLAYER))), Ok(vec![]));
    assert_eq!(touching(10.0, &filter(None)), Ok(vec![e]));
    let ignoring = QueryFilter {
        ignore: vec![e],
        ..filter(Some(PLAYER))
    };
    assert_eq!(touching(6.5, &ignoring), Ok(vec![]));
    let sweep = Trace { shape, ..line(6.5) };
    let sweep = Trace {
        filter: filter(Some(PLAYER)),
        ..sweep
    };
    let hit = rig.queries.trace(&sweep).unwrap()[0];
    assert_eq!(hit.entity, e);
    assert!((hit.distance - 19.65).abs() < 1e-3, "{hit:?}");
}

#[test]
fn the_view_moves_on_with_the_servers_clock() {
    let (mut rig, e) = marching();
    rig.sees(4.0, 6);
    rig.step();
    assert_eq!(rig.seen(5.0), [e]);
}

#[test]
fn a_view_past_the_cap_or_unknown_is_refused() {
    let (mut rig, e) = marching();
    for n in 11..=30u8 {
        rig.put(e, f32::from(n));
        rig.step();
    }
    let ask = |rig: &Rig| {
        let filter = QueryFilter {
            seen_by: Some(PLAYER),
            ..QueryFilter::default()
        };
        rig.queries.trace(&Trace {
            filter,
            ..line(18.0)
        })
    };
    assert_eq!(
        ask(&rig),
        Err(PhysicsError::Rewind(RewindRefused::NoView { player: 1 }))
    );
    rig.sees(18.0, 20);
    assert_eq!(ask(&rig).unwrap()[0].entity, e, "12 ticks are 200 ms");
    rig.sees(17.9, 20);
    let refused = ask(&rig).unwrap_err();
    assert_eq!(
        refused,
        PhysicsError::Rewind(RewindRefused::PastCap {
            player: 1,
            behind_ms: 201,
            cap_ms: 200
        })
    );
    assert!(refused.to_string().contains("rewind_cap_ms"), "{refused}");
    let stats = rig.views.stats();
    assert_eq!((stats.used, stats.refused), (1, 2));
}

#[test]
fn rewinding_changes_no_body_and_no_hash() {
    let run = |rewinding: bool| {
        let mut rig = Rig::new();
        let floor = rig.body(BodyKind::Static, at(-30.0));
        let pusher = rig.body(BodyKind::Kinematic, at(-1.0));
        let pushed = rig.body(BodyKind::Dynamic, at(0.0));
        let walker = rig.character(Vec3::new(3.0, 0.0, 0.0));
        let motion = CharacterMotion {
            velocity: Vec3::new(2.0, 0.0, 0.0),
        };
        rig.world.insert(walker, motion).unwrap();
        let mut hashes = Vec::new();
        for n in 0..90u16 {
            rig.put(pusher, f32::from(n) * 0.05 - 1.0);
            hashes.push(rig.step());
            if rewinding && rig.tick > 8 {
                rig.sees(rig.tick as f64 - 7.3, rig.tick - 2);
                (0..12).for_each(|x| drop(rig.seen(f32::from(x as u8) * 0.3)));
            }
        }
        let _ = floor;
        let moved = rig.world.get::<Transform>(pushed).unwrap().translation.x;
        assert!(moved > 1.0, "it was pushed: {moved}");
        hashes
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn the_players_own_things_are_not_rewound() {
    let (rig, e) = marching();
    rig.sees(4.0, 6);
    rig.views.set_own(PLAYER, [e].into());
    assert_eq!(rig.seen(10.0), [e], "where it is");
    assert!(rig.seen(4.0).is_empty(), "not where it was");
    assert_eq!(rig.seen(10.0), [e]);
}

#[test]
fn what_spawned_since_is_there_only_if_the_player_had_heard_of_it() {
    let (mut rig, _) = marching();
    let late = rig.body(BodyKind::Kinematic, at(50.0));
    rig.step();
    for n in 1..=3u8 {
        rig.put(late, 50.0 + f32::from(n));
        rig.step();
    }
    // Tick 14 now; it was first there at the end of tick 11.
    rig.sees(9.0, 10);
    assert!(rig.seen(50.0).is_empty() && rig.seen(53.0).is_empty());
    rig.sees(9.0, 12);
    assert_eq!(rig.seen(50.0), [late], "shown where it spawned");
    rig.sees(12.0, 13);
    assert_eq!(rig.seen(51.0), [late]);
}

#[test]
fn what_is_gone_is_not_hit() {
    let (mut rig, e) = marching();
    let behind = rig.body(BodyKind::Static, Vec3::new(8.0, 0.5, -5.0));
    rig.step();
    rig.sees(8.0, 10);
    assert_eq!(rig.seen(8.0), [e, behind]);
    let keep = rig.world.get::<Transform>(e).copied().unwrap();
    rig.world.insert(e, PhysicsDisabled {}).unwrap();
    rig.step();
    rig.sees(8.0, 10);
    assert_eq!(rig.seen(8.0), [behind], "it goes on to what is behind");
    rig.world.remove::<PhysicsDisabled>(e).unwrap();
    rig.step();
    assert_eq!(rig.world.get::<Transform>(e), Some(&keep));
    rig.world.despawn(e).unwrap();
    rig.step();
    rig.sees(8.0, 10);
    assert_eq!(rig.seen(8.0), [behind]);
}

#[test]
fn characters_and_dynamic_bodies_are_rewound() {
    let mut rig = Rig::new();
    let walker = rig.character(Vec3::ZERO);
    let motion = CharacterMotion {
        velocity: Vec3::new(30.0, 0.0, 0.0),
    };
    rig.world.insert(walker, motion).unwrap();
    let thrown = rig.body(BodyKind::Dynamic, Vec3::new(0.0, 0.5, 8.0));
    let fast = concordia_scene::builtin::Velocity {
        linear: Vec3::new(-60.0, 0.0, 0.0),
        ..Default::default()
    };
    rig.world.insert(thrown, fast).unwrap();
    let mut was = Vec::new();
    for _ in 0..10 {
        rig.step();
        let x = |e| rig.world.get::<Transform>(e).unwrap().translation.x;
        was.push((x(walker), x(thrown)));
    }
    let (walked, flew) = was[4];
    assert!(walked > 1.0 && flew < -3.0, "{was:?}");
    rig.sees(5.0, 7);
    assert_eq!(rig.seen(walked), [walker]);
    assert_eq!(rig.seen(flew), [thrown]);
    assert!(rig.seen(was[9].0).is_empty() && rig.seen(was[9].1).is_empty());
}

#[test]
fn a_teleport_is_not_passed_through() {
    let (mut rig, e) = marching();
    rig.put(e, 40.0);
    rig.world
        .insert(e, concordia_physics::Teleport::default())
        .unwrap();
    rig.step();
    rig.sees(10.5, 11);
    assert_eq!(rig.seen(10.0), [e], "still where it was");
    assert!(rig.seen(25.0).is_empty());
    rig.sees(11.0, 11);
    assert_eq!(rig.seen(40.0), [e]);
}

#[test]
fn without_a_server_a_view_changes_nothing() {
    let (mut rig, e) = marching();
    rig.world.remove_resource::<PlayerViews>();
    rig.step();
    assert_eq!(rig.seen(10.0), [e]);
}

#[test]
fn scripts_ask_through_the_same_filter() {
    use concordia_script_protocol::query::{self, QueryServices, TraceQuery};
    let (rig, e) = marching();
    let services = rig.world.resource::<QueryServices>().unwrap();
    let traces = services.traces.clone().unwrap();
    let ask = |x: f32| {
        traces.trace(&TraceQuery {
            shape: query::QueryShape::Line,
            start: line(x).from,
            end: line(x).to,
            rotation: Quat::IDENTITY,
            filter: query::QueryFilter {
                seen_by: Some(PLAYER),
                ..Default::default()
            },
            multi: false,
        })
    };
    let unknown = ask(4.0).unwrap_err();
    assert!(unknown.contains("sent no RPC yet"), "{unknown}");
    rig.sees(4.0, 6);
    assert_eq!(ask(4.0).unwrap()[0].entity, e);
    assert!(ask(10.0).unwrap().is_empty());
}

/// What the history costs with 200 moving bodies. Prints it; the bounds only catch disasters.
#[test]
fn the_history_of_200_bodies_is_cheap() {
    let mut rig = Rig::new();
    let bodies: Vec<EntityId> = (0..200u16)
        .map(|i| rig.body(BodyKind::Kinematic, at(f32::from(i) * 2.0)))
        .collect();
    for _ in 0..20 {
        rig.step();
    }
    let median = |mut times: Vec<f64>| {
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };
    let mut time = |rewinds: bool| {
        let mut steps = Vec::new();
        let mut first = Vec::new();
        let mut later = Vec::new();
        for _ in 0..120 {
            for e in &bodies {
                rig.world.get_mut::<Transform>(*e).unwrap().translation.x += 0.05;
            }
            let start = Instant::now();
            rig.sim.step(&mut rig.world, &rig.jobs, 1);
            steps.push(start.elapsed().as_secs_f64() * 1e6);
            rig.tick += 1;
            rig.views.begin_tick(rig.tick);
            if rewinds {
                rig.sees(rig.tick as f64 - 7.5, rig.tick - 2);
                for times in [&mut first, &mut later] {
                    let start = Instant::now();
                    rig.seen(100.0);
                    times.push(start.elapsed().as_secs_f64() * 1e6);
                }
            }
        }
        if !rewinds {
            rig.world.remove_resource::<PlayerViews>();
        }
        (median(steps), first, later)
    };
    let (_, first, later) = time(true);
    let (with, ..) = time(false);
    let (without, ..) = time(false);
    let (first, later) = (median(first), median(later));
    println!(
        "200 bodies: step {without:.0} us, with history {with:.0} us; \
         first rewound trace of a moment {first:.0} us, the next {later:.0} us"
    );
    assert!(with < without + 5_000.0 && first < 20_000.0);
}
