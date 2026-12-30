//! One character's move, on its own and inside the step (M22 22.3-pre-b, ADR-0462).

mod common;

use common::{DT, Sim, body};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Ray, Vec3};
use concordia_physics::{
    BodyKind, CharacterController, CharacterLaunch, CharacterMotion, CharacterState, Collider,
    ColliderShape, CollisionExceptions, LayerMask, PhysicsError, RigidBody, SavedCharacter,
    Teleport,
};
use concordia_scene::builtin::{Parent, Transform, Velocity};

fn cuboid(half_extents: Vec3) -> Collider {
    Collider::new(ColliderShape::Box { half_extents })
}

fn character(sim: &mut Sim, at: Vec3, offset: Vec3) -> EntityId {
    let id = sim.ball(at, 0.1);
    sim.world.remove::<RigidBody>(id).unwrap();
    sim.world.remove::<Collider>(id).unwrap();
    let controller = CharacterController {
        offset,
        ..CharacterController::default()
    };
    sim.world.insert(id, controller).unwrap();
    sim.world.insert(id, CharacterMotion::default()).unwrap();
    id
}

/// Ground, a walkable slope at x 3..7 and a flight of three 0.2 m steps at x -3..-6.
fn terrain(sim: &mut Sim) {
    sim.ground();
    let slope = sim.spawn(
        Vec3::new(6.0, 0.0, 0.0),
        RigidBody::fixed(),
        cuboid(Vec3::new(3.0, 0.5, 4.0)),
    );
    // About 21 degrees around Z, spelled out so no platform's sine takes part.
    sim.world.get_mut::<Transform>(slope).unwrap().rotation =
        Quat::from_xyzw(0.0, 0.0, 0.18, 0.983_666_6).normalize();
    for i in 0..3u8 {
        let step = f32::from(i);
        sim.spawn(
            Vec3::new(-5.0 - step, 0.1 + 0.2 * step, 0.0),
            RigidBody::fixed(),
            cuboid(Vec3::new(2.0, 0.1, 4.0)),
        );
    }
}

/// Every kind of thing the step does around characters: two walkers (one with an offset and an
/// attached child), pushed crates, a moving platform, a launch, an exception and a teleport.
struct Script {
    sim: Sim,
    walkers: [EntityId; 2],
    platform: EntityId,
}

impl Script {
    fn new() -> Self {
        let mut sim = Sim::new();
        terrain(&mut sim);
        let a = character(&mut sim, Vec3::new(0.0, 0.05, 0.0), Vec3::ZERO);
        let b = character(
            &mut sim,
            Vec3::new(0.0, 0.95, 2.0),
            Vec3::new(0.0, -0.9, 0.0),
        );
        let crates: Vec<EntityId> = [1.5, 2.6]
            .map(|x| sim.cube(Vec3::new(x, 0.5, 0.0)))
            .to_vec();
        let platform = sim.spawn(
            Vec3::new(0.0, 0.1, 8.0),
            body(BodyKind::Kinematic),
            cuboid(Vec3::new(1.0, 0.1, 1.0)),
        );
        let shield = sim.spawn(
            Vec3::new(0.0, 0.5, 1.5),
            body(BodyKind::Kinematic),
            cuboid(Vec3::splat(0.2)),
        );
        sim.world.insert(shield, Parent(b)).unwrap();
        let ignore = CollisionExceptions {
            ignore: vec![crates[1]],
        };
        sim.world.insert(a, ignore).unwrap();
        Self {
            sim,
            walkers: [a, b],
            platform,
        }
    }

    fn step(&mut self, tick: u16) {
        let [a, b] = self.walkers;
        let world = &mut self.sim.world;
        let along = if tick < 150 { 3.0 } else { -4.0 };
        world.get_mut::<CharacterMotion>(a).unwrap().velocity = Vec3::new(along, 0.0, 0.0);
        world.get_mut::<CharacterMotion>(b).unwrap().velocity = Vec3::new(-along, 0.0, 0.3);
        world
            .get_mut::<Transform>(self.platform)
            .unwrap()
            .translation
            .x = f32::from(tick) * 0.01;
        if tick % 70 == 30 {
            world.insert(a, CharacterLaunch { speed: 4.0 }).unwrap();
        }
        if tick == 200 {
            world.get_mut::<Transform>(b).unwrap().translation = Vec3::new(1.0, 1.5, 8.0);
            let teleport = Teleport {
                reset_velocity: true,
            };
            world.insert(b, teleport).unwrap();
        }
        self.sim.step(1);
    }

    fn hashes(&self) -> String {
        let [a, b] = self.walkers.map(|w| self.sim.pos(w));
        format!(
            "{a:.2} {b:.2} {} {}",
            self.sim.physics.state_hash(),
            self.sim.world.state_hash().unwrap()
        )
    }
}

/// Pinned from the code before one character's move was split out of the step.
#[test]
fn characters_step_exactly_as_before() {
    let mut script = Script::new();
    let mut seen = Vec::new();
    for tick in 0..300 {
        script.step(tick);
        if [0, 60, 149, 220, 299].contains(&tick) {
            seen.push(format!("{tick} {}", script.hashes()));
        }
    }
    insta::assert_snapshot!(seen.join("\n"), @r"
    0 [0.05, 0.05, 0.00] [-0.05, 0.95, 2.01] 44fc0e7fa16dff79feb11434e779fc1e3f9df19d52c4a56ad42350067386707d fe4265b460fac292cf09b6189fe53deb1eef58b58cc2d55c19ee54ea3d0f67f6
    60 [1.57, 1.01, 0.00] [-3.00, 1.10, 2.31] 81512b737cc548dd664f3d23578fd1cee073c2b07edfccf1ba5ed2bc9cc2db41 84684062ac5b05cab1ea443ffe1e969bee0d2bfca6fd2f6cdc3fc855dfe06195
    149 [5.97, 0.55, -0.00] [-7.33, 1.50, 2.75] 54591127214d52524a39152a1df83cb02492487fe71d07bdee61219df7f5cd6b 3ee376e77fcba80f8202dc6ddc190b5bfadc72096d8bcaba7a93a51ea037c670
    220 [1.25, 1.00, -0.00] [2.40, 1.10, 8.11] f9bf7574ba969bab83c288e8c8d5740d1671d155a41abc1b9c3340da41265c24 162051c720462cdf1cb6479d71c8439ea98a5fe16a8aa61d2b5211a6dd0496d2
    299 [-3.98, 0.40, -0.00] [7.67, 0.90, 8.50] e7340655ea7b05b75af32864931a92acb30c57bdc1e162bf4b3cbd130fa39ade 2e976a9069b0b558b7e6f14e89a4f4627304960f7d0ab7dedc540e30695f9c19
    ");
}

/// Two walkers (one with an offset) on the terrain, with nothing they can push.
fn walkers() -> (Sim, [EntityId; 2]) {
    let mut sim = Sim::new();
    terrain(&mut sim);
    let a = character(&mut sim, Vec3::new(0.0, 0.05, 0.0), Vec3::ZERO);
    let offset = Vec3::new(0.0, -0.9, 0.0);
    let b = character(&mut sim, Vec3::new(0.0, 0.95, 2.0), offset);
    (sim, [a, b])
}

/// One tick's input: up the slope, back down and up the steps, with jumps on the way.
fn steer(sim: &mut Sim, id: EntityId, tick: u16) {
    let x = if tick < 100 { 3.0 } else { -4.0 };
    sim.world.get_mut::<CharacterMotion>(id).unwrap().velocity = Vec3::new(x, 0.0, 0.2);
    if tick % 80 == 30 {
        let launch = CharacterLaunch { speed: 4.0 };
        sim.world.insert(id, launch).unwrap();
    }
}

type Moved = ([u32; 3], CharacterState, SavedCharacter);

/// Everything a move leaves behind, bit for bit.
fn moved(sim: &Sim, id: EntityId) -> Moved {
    (
        sim.pos(id).to_array().map(f32::to_bits),
        *sim.world.get::<CharacterState>(id).unwrap(),
        sim.physics.save_character(id).unwrap(),
    )
}

#[test]
fn moving_one_character_matches_the_full_step_bit_for_bit() {
    let (mut server, ids) = walkers();
    let (mut client, client_ids) = walkers();
    assert_eq!(ids, client_ids);
    let (mut climbed, mut airborne) = (false, false);
    for tick in 0..260 {
        for id in ids {
            steer(&mut server, id, tick);
            steer(&mut client, id, tick);
        }
        server.step(1);
        let report = client.physics.follow_world(&client.world, DT);
        assert!(report.rejected.is_empty(), "{report:?}");
        for id in ids {
            client
                .physics
                .move_character(&mut client.world, id, DT)
                .unwrap();
            assert_eq!(moved(&client, id), moved(&server, id), "tick {tick}");
            assert!(client.world.get::<CharacterLaunch>(id).is_none());
        }
        climbed |= server.pos(ids[0]).x < -4.0 && server.pos(ids[0]).y > 0.35;
        airborne |= !moved(&server, ids[0]).1.on_floor;
    }
    assert!(climbed && airborne, "the walk covers steps and jumps");
    assert_eq!(
        client.world.state_hash().unwrap(),
        server.world.state_hash().unwrap()
    );
}

#[test]
fn a_restored_character_repeats_its_move() {
    let (mut sim, [id, _]) = walkers();
    sim.physics.follow_world(&sim.world, DT);
    let run = |sim: &mut Sim, ticks: std::ops::Range<u16>| -> Vec<Moved> {
        ticks
            .map(|tick| {
                steer(sim, id, tick);
                sim.physics.move_character(&mut sim.world, id, DT).unwrap();
                moved(sim, id)
            })
            .collect()
    };
    run(&mut sim, 0..1);
    // On the ground, rising from a launch, on the slope, and on the steps.
    let mut from = 1;
    for next in [34, 70, 150, 200] {
        run(&mut sim, from..next);
        let saved = sim.physics.save_character(id).unwrap();
        let transform = *sim.world.get::<Transform>(id).unwrap();
        let first = run(&mut sim, next..next + 60);
        sim.physics.restore_character(&saved).unwrap();
        *sim.world.get_mut::<Transform>(id).unwrap() = transform;
        assert_eq!(sim.physics.save_character(id).unwrap(), saved);
        assert_eq!(run(&mut sim, next..next + 60), first, "from tick {next}");
        from = next + 60;
        if next == 34 {
            assert!(!first[0].1.on_floor, "saved in the air");
        }
    }
}

#[test]
fn one_characters_calls_refuse_bad_input() {
    let (mut sim, [id, _]) = walkers();
    let refused = |r: Result<(), PhysicsError>| matches!(r, Err(PhysicsError::Invalid(_)));
    let ground = sim.world.entity_ids_sorted()[0];
    for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(refused(sim.physics.move_character(&mut sim.world, id, dt)));
    }
    assert!(refused(sim.physics.move_character(
        &mut sim.world,
        ground,
        DT
    )));
    assert!(sim.physics.save_character(id).is_err(), "not made yet");
    sim.physics.move_character(&mut sim.world, id, DT).unwrap();
    let saved = sim.physics.save_character(id).unwrap();
    assert_eq!(saved.entity(), id);
    sim.world.remove::<CharacterController>(id).unwrap();
    sim.physics.follow_world(&sim.world, DT);
    assert!(refused(sim.physics.restore_character(&saved)));
}

/// The entity under `x`, and its height there.
fn below(sim: &Sim, x: f32) -> Option<(EntityId, f32)> {
    let ray = Ray::new(Vec3::new(x, 20.0, 0.0), Vec3::NEG_Y).unwrap();
    let hit = sim.physics.raycast(&ray, 100.0, LayerMask::ALL)?;
    Some((hit.entity, (hit.point.y * 100.0).round() / 100.0))
}

#[test]
fn a_clients_physics_world_follows_replicated_bodies() {
    let mut sim = Sim::new();
    let half = Vec3::splat(0.5);
    let fixed = sim.spawn(Vec3::ZERO, RigidBody::fixed(), cuboid(half));
    let moving = Vec3::new(4.0, 0.0, 0.0);
    let kinematic = sim.spawn(moving, body(BodyKind::Kinematic), cuboid(half));
    let dynamic = sim.cube(Vec3::new(8.0, 3.0, 0.0));
    let velocity = Velocity {
        linear: Vec3::new(0.0, -5.0, 0.0),
        ..Velocity::default()
    };
    sim.world.insert(dynamic, velocity).unwrap();
    let walker = character(&mut sim, Vec3::new(12.0, 1.0, 0.0), Vec3::ZERO);

    let before = sim.world.state_hash().unwrap();
    for _ in 0..30 {
        let report = sim.physics.follow_world(&sim.world, DT);
        assert!(report.rejected.is_empty(), "{report:?}");
    }
    assert_eq!(sim.world.state_hash().unwrap(), before, "it only reads");
    assert_eq!(below(&sim, 0.0), Some((fixed, 0.5)));
    assert_eq!(below(&sim, 4.0), Some((kinematic, 0.5)));
    assert_eq!(below(&sim, 8.0), Some((dynamic, 3.5)), "it doesn't fall");

    // A snapshot moves everything: bodies are there at once, and nothing is left behind.
    for (id, y) in [(fixed, 1.0), (kinematic, 2.0), (dynamic, 1.5)] {
        sim.world.get_mut::<Transform>(id).unwrap().translation.y = y;
    }
    sim.world
        .get_mut::<Transform>(walker)
        .unwrap()
        .translation
        .x = 0.0;
    sim.world
        .get_mut::<Transform>(walker)
        .unwrap()
        .translation
        .y = 1.6;
    sim.physics.follow_world(&sim.world, DT);
    assert_eq!(below(&sim, 0.0), Some((fixed, 1.5)));
    assert_eq!(below(&sim, 4.0), Some((kinematic, 2.5)));
    assert_eq!(below(&sim, 8.0), Some((dynamic, 2.0)));

    // A predicted character stands on what was replicated.
    for _ in 0..60 {
        sim.physics.follow_world(&sim.world, DT);
        sim.physics
            .move_character(&mut sim.world, walker, DT)
            .unwrap();
    }
    let state = *sim.world.get::<CharacterState>(walker).unwrap();
    assert_eq!((state.on_floor, state.floor), (true, Some(fixed)));

    sim.world.despawn(dynamic).unwrap();
    sim.physics.follow_world(&sim.world, DT);
    assert_eq!(below(&sim, 8.0), None);
}

#[test]
fn a_corrected_character_continues_from_the_servers_velocity() {
    // In the air after a launch the client never saw, and walking on the slope.
    for (at, launched) in [(40, true), (80, false)] {
        let (mut server, [id, _]) = walkers();
        let (mut client, _) = walkers();
        let step = |sim: &mut Sim, tick: u16| {
            steer(sim, id, tick);
            sim.physics.move_character(&mut sim.world, id, DT).unwrap();
        };
        for sim in [&mut server, &mut client] {
            sim.physics.follow_world(&sim.world, DT);
        }
        for tick in 0..at {
            step(&mut server, tick);
        }
        let state = *server.world.get::<CharacterState>(id).unwrap();
        assert_eq!(state.on_floor, !launched);
        for tick in 0..10 {
            step(&mut client, tick);
        }
        // Only what the server replicates: the pose, the velocity and the ground.
        *client.world.get_mut::<Transform>(id).unwrap() =
            *server.world.get::<Transform>(id).unwrap();
        *client.world.get_mut::<CharacterState>(id).unwrap() = CharacterState {
            ground: state.ground,
            on_floor: state.on_floor,
            velocity: state.velocity,
            ..CharacterState::default()
        };
        client.physics.correct_character(&client.world, id).unwrap();
        let saved = client.physics.save_character(id).unwrap();
        client.physics.restore_character(&saved).unwrap();
        for tick in at..at + 60 {
            step(&mut server, tick);
            step(&mut client, tick);
            let (there, here) = (server.pos(id), client.pos(id));
            assert!(
                there.distance(here) < 1e-3,
                "tick {tick}: {there} on the server, {here} here"
            );
            let velocity = |sim: &Sim| sim.world.get::<CharacterState>(id).unwrap().velocity;
            assert!((velocity(&server) - velocity(&client)).length() < 1e-2);
        }
    }
}

#[test]
fn a_correction_that_makes_no_sense_changes_nothing() {
    let (mut sim, [id, _]) = walkers();
    sim.physics.move_character(&mut sim.world, id, DT).unwrap();
    let before = sim.physics.save_character(id).unwrap();
    sim.world.get_mut::<CharacterState>(id).unwrap().velocity.y = f32::NAN;
    let refused = sim.physics.correct_character(&sim.world, id);
    assert!(matches!(refused, Err(PhysicsError::Invalid(_))));
    assert_eq!(sim.physics.save_character(id).unwrap(), before);
    let ground = sim.world.entity_ids_sorted()[0];
    assert!(sim.physics.correct_character(&sim.world, ground).is_err());
}
