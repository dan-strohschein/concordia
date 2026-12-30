//! A predicted character on a course of ground, a slope, a wall, a lift, a sliding platform and a
//! crate (M22 22.3b), in the engine's real physics module.
#![allow(dead_code)]

use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Quat, Vec3};
use concordia_net::link::PeerLink;
use concordia_net::session::PlayerId;
use concordia_net_engine::{NetOwner, NetPredicted, PredictionSection};
use concordia_physics::{
    BodyKind, CharacterController, CharacterMover, CharacterState, Collider, ColliderShape,
    MoveInput, PhysicsModule, RigidBody,
};
use concordia_reflect::TypeRegistry;
use concordia_scene::builtin::{FOLLOW, Follow, Transform, follow_targets};
use concordia_terra::{Phase, Schedule, SimClock, SystemCtx, World, register_component, system};

use super::support::{self, Game, Outside, Session};

/// Moves along `by` metres a second, turning round every `every` ticks (server only).
#[derive(Clone, Copy)]
pub struct Ride {
    pub body: EntityId,
    pub by: Vec3,
    pub every: u64,
}

/// The rides of a course (a resource).
#[derive(Clone, Default)]
pub struct Rides(pub Vec<Ride>);

fn run_rides(world: &mut World, ctx: &SystemCtx<'_>) {
    let rides = world.resource::<Rides>().cloned().unwrap_or_default();
    for ride in rides.0 {
        let back = ctx.tick.0 / ride.every % 2 == 1;
        let by = if back { -ride.by } else { ride.by };
        if let Some(t) = world.get_mut::<Transform>(ride.body) {
            t.translation += by * ctx.dt;
        }
    }
}

pub fn registry() -> TypeRegistry {
    let mut registry = support::registry();
    PhysicsModule::default()
        .register_types(&mut registry)
        .unwrap();
    register_component::<Follow>(&mut registry).unwrap();
    registry
}

/// The physics module's systems and the rides.
pub fn physics_game(world: &mut World, _: &Outside) -> Schedule {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::new(EngineConfig::new(dir.path())).unwrap();
    let setup = PhysicsModule::default()
        .start_play_in(&mut engine, world)
        .unwrap();
    let mut schedule = Schedule::new();
    schedule.add_in(
        Phase::PrePhysics,
        system("game.rides", run_rides).server_only(),
    );
    schedule.append(setup.schedule);
    schedule.add_in(Phase::FrameEnd, system(FOLLOW, follow_targets));
    schedule
}

/// The entities of a course.
#[derive(Clone, Copy)]
pub struct Course {
    pub hero: EntityId,
    pub crate_: EntityId,
    pub camera: EntityId,
}

fn block(
    world: &mut World,
    ids: &mut DeterministicIdGen,
    at: Vec3,
    half: Vec3,
    body: RigidBody,
) -> EntityId {
    let e = world.spawn(ids).unwrap();
    let transform = Transform {
        translation: at,
        ..Transform::default()
    };
    world.insert(e, transform).unwrap();
    world.insert(e, body).unwrap();
    let shape = ColliderShape::Box { half_extents: half };
    world.insert(e, Collider::new(shape)).unwrap();
    e
}

/// Ground, a walkable slope from x = 4, a wall along z = -3, a crate at (0, 4), a lift at (-6, 0),
/// a sliding platform at (-6, 6), and player 0's character at the origin.
pub fn course() -> (World, Course) {
    let mut world = World::new();
    let ids = &mut DeterministicIdGen::new(3);
    let w = &mut world;
    block(
        w,
        ids,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(60.0, 0.5, 60.0),
        RigidBody::fixed(),
    );
    let slope = block(
        w,
        ids,
        Vec3::new(8.0, 0.0, 0.0),
        Vec3::new(5.0, 0.5, 2.5),
        RigidBody::fixed(),
    );
    // About 21 degrees around Z.
    w.get_mut::<Transform>(slope).unwrap().rotation =
        Quat::from_xyzw(0.0, 0.0, 0.18, 0.983_666_6).normalize();
    block(
        w,
        ids,
        Vec3::new(0.0, 1.0, -3.5),
        Vec3::new(20.0, 1.0, 0.5),
        RigidBody::fixed(),
    );
    let light = RigidBody {
        mass: Some(5.0),
        ..RigidBody::dynamic()
    };
    let crate_ = block(w, ids, Vec3::new(0.0, 0.5, 4.0), Vec3::splat(0.5), light);
    let kinematic = RigidBody {
        kind: BodyKind::Kinematic,
        ..RigidBody::default()
    };
    let half = Vec3::new(1.5, 0.1, 1.5);
    let lift = block(w, ids, Vec3::new(-6.0, 0.1, 0.0), half, kinematic.clone());
    let slider = block(w, ids, Vec3::new(-6.0, 0.1, 6.0), half, kinematic);
    for shared in [crate_, lift, slider] {
        w.insert(shared, concordia_net_engine::NetReplicated {})
            .unwrap();
    }
    w.insert_resource(Rides(vec![
        Ride {
            body: lift,
            by: Vec3::new(0.0, 1.0, 0.0),
            every: 120,
        },
        Ride {
            body: slider,
            by: Vec3::new(1.0, 0.0, 0.0),
            every: 120,
        },
    ]));
    let hero = w.spawn(ids).unwrap();
    w.insert(hero, Transform::default()).unwrap();
    w.insert(hero, CharacterController::default()).unwrap();
    w.insert(hero, CharacterMover::default()).unwrap();
    w.insert(hero, NetOwner { player: 0 }).unwrap();
    w.insert(hero, NetPredicted::default()).unwrap();
    let camera = w.spawn(ids).unwrap();
    w.insert(camera, Transform::default()).unwrap();
    let follow = Follow {
        target: Some(hero),
        offset: Vec3::new(0.0, 9.0, 11.0),
    };
    w.insert(camera, follow).unwrap();
    (
        world,
        Course {
            hero,
            crate_,
            camera,
        },
    )
}

/// A session on the course with the hero at `at`, predicting and settled.
pub fn session(at: Vec3, link: PeerLink, prediction: PredictionSection) -> (Session, Course) {
    let (mut world, course) = course();
    world.get_mut::<Transform>(course.hero).unwrap().translation = at;
    let mut s = Session::with(
        world.clone(),
        world,
        registry(),
        Arc::new(physics_game) as Game,
    );
    s.connect(link, prediction);
    s.until_predicting(0);
    (s, course)
}

pub fn toward(x: f32, z: f32) -> MoveInput {
    MoveInput {
        direction: Vec3::new(x, 0.0, z),
        jump: false,
    }
}

/// Client 0's hero: where it is and its state.
pub fn here(s: &Session, course: Course) -> (Vec3, CharacterState) {
    of(&s.clients[0].world, s.local(0, course.hero))
}

/// The server's.
pub fn there(s: &Session, course: Course) -> (Vec3, CharacterState) {
    of(&s.server.world, course.hero)
}

fn of(world: &World, hero: EntityId) -> (Vec3, CharacterState) {
    let at = world.get::<Transform>(hero).unwrap().translation;
    (
        at,
        world
            .get::<CharacterState>(hero)
            .copied()
            .unwrap_or_default(),
    )
}

/// The tick client 0 predicted last.
pub fn client_tick(s: &Session) -> u64 {
    s.clients[0].world.resource::<SimClock>().unwrap().tick.0 - 1
}

/// The newest of client 0's ticks the server's state includes.
pub fn processed(s: &Session) -> u64 {
    let player = PlayerId(0);
    s.server
        .server(|s| s.inputs(player).unwrap().processed().unwrap())
}

/// `n` ticks with `input` raised on each.
pub fn walk(s: &mut Session, course: Course, n: u32, input: MoveInput) {
    for _ in 0..n {
        s.raise(0, course.hero, input);
        s.tick();
    }
}
