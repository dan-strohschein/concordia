//! 22.3b: predicted actions and their cosmetics (ADR-0462), over a simulated link.

#[path = "support/predict.rs"]
mod support;

use std::sync::{Arc, Mutex};

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::Vec3;
use concordia_net::link::PeerLink;
use concordia_net::session::PlayerId;
use concordia_net_engine::{
    ActionRejected, NetOwner, NetPredicted, PredictedActions, PredictionSection, StartAction,
};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_scene::builtin::Transform;
use concordia_script_protocol::audio::{PlayCue, StopCue};
use concordia_script_protocol::reference::AssetRef;
use concordia_script_protocol::vfx::VfxBurst;
use concordia_terra::{Phase, Schedule, SimClock, SystemCtx, World, register_component, system};
use serde::{Deserialize, Serialize};
use support::{Game, Outside, Session, link, on};

/// What a slash costs and does.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default)]
struct Fighter {
    /// Spent by slashing.
    #[reflect(replicated)]
    stamina: i32,
    /// Slashes so far; the server doesn't replicate it.
    combo: u32,
}

/// Only the server knows this one can't act.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
struct Stunned {}

/// The cosmetics a world's other systems got, in order.
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<String>>>);

fn cue() -> AssetRef {
    AssetRef::Builtin {
        kind: "cue".into(),
        name: "slash".into(),
    }
}

/// Starts the slashes asked for: a cue, a burst, 10 stamina and one more in the combo.
fn slash(world: &mut World, _: &SystemCtx<'_>) {
    for (entity, asked) in world.signals::<StartAction>().to_vec() {
        let able = world.get::<Stunned>(entity).is_none();
        let Some(fighter) = world.get::<Fighter>(entity).copied() else {
            continue;
        };
        if !able || asked.action != "slash" || fighter.stamina < 10 {
            continue;
        }
        let actions = world.get_mut::<PredictedActions>(entity);
        if !actions.is_some_and(|a| a.start(asked.key)) {
            continue;
        }
        let fighter = world.get_mut::<Fighter>(entity).unwrap();
        fighter.stamina -= 10;
        fighter.combo += 1;
        world.signal(entity, PlayCue::new(cue()));
        let sparks = VfxBurst {
            emitter: "sparks".into(),
            count: 8,
        };
        world.signal(entity, sparks);
    }
}

fn listen(world: &mut World, _: &SystemCtx<'_>) {
    let mut heard = Vec::new();
    heard.extend(world.signals::<PlayCue>().iter().map(|_| "cue".to_owned()));
    heard.extend(
        world
            .signals::<VfxBurst>()
            .iter()
            .map(|_| "burst".to_owned()),
    );
    heard.extend(world.signals::<StopCue>().iter().map(|(_, s)| {
        assert_eq!(s.cue, Some(cue()));
        "stop".to_owned()
    }));
    let rejected = world.signals::<ActionRejected>().iter();
    heard.extend(rejected.map(|(_, r)| format!("rejected {} {}", r.action, r.key)));
    world
        .resource::<Heard>()
        .unwrap()
        .0
        .lock()
        .unwrap()
        .extend(heard);
}

fn registry() -> TypeRegistry {
    let mut registry = support::registry();
    register_component::<Fighter>(&mut registry).unwrap();
    register_component::<Stunned>(&mut registry).unwrap();
    register_component::<PlayCue>(&mut registry).unwrap();
    register_component::<StopCue>(&mut registry).unwrap();
    register_component::<VfxBurst>(&mut registry).unwrap();
    registry
}

fn game(world: &mut World, _: &Outside) -> Schedule {
    world.insert_resource(Heard::default());
    let mut schedule = Schedule::new();
    let slash = system("game.slash", slash).predicted(&["Fighter", "PredictedActions"]);
    schedule.add_in(Phase::PostPhysics, slash);
    schedule.add_in(Phase::FrameEnd, system("game.listen", listen));
    schedule
}

/// A session of two players; the fighter is player 0's, with 30 stamina.
fn session(first: PeerLink, prediction: PredictionSection) -> (Session, EntityId) {
    let mut world = World::new();
    let e = world.spawn(&mut DeterministicIdGen::new(3)).unwrap();
    world.insert(e, Transform::default()).unwrap();
    let fighter = Fighter {
        stamina: 30,
        combo: 0,
    };
    world.insert(e, fighter).unwrap();
    world.insert(e, PredictedActions::default()).unwrap();
    world.insert(e, NetOwner { player: 0 }).unwrap();
    world.insert(e, NetPredicted::default()).unwrap();
    let game: Game = Arc::new(game);
    let predicts = prediction.enabled;
    let mut s = Session::with(world, World::new(), registry(), game);
    s.connect(first, prediction.clone());
    match predicts {
        true => s.until_predicting(0),
        false => s.ticks(60),
    }
    s.connect(link(10, 0, 0.0), prediction);
    s.ticks(40);
    (s, e)
}

/// Client 0 asks for a slash under its next key; returns the key.
fn ask(s: &mut Session, e: EntityId) -> u32 {
    let local = s.local(0, e);
    let actions = s.clients[0].world.get::<PredictedActions>(local).unwrap();
    let key = actions.next_key();
    let slash = StartAction {
        action: "slash".into(),
        key,
        aim: Vec3::ZERO,
    };
    s.raise(0, e, slash);
    key
}

fn mine(s: &Session, e: EntityId) -> Fighter {
    let local = s.local(0, e);
    *s.clients[0].world.get::<Fighter>(local).unwrap()
}

fn theirs(s: &Session, e: EntityId) -> Fighter {
    *s.server.world.get::<Fighter>(e).unwrap()
}

fn heard(world: &World) -> Vec<String> {
    world.resource::<Heard>().unwrap().0.lock().unwrap().clone()
}

#[test]
fn a_confirmed_action_starts_at_once_and_plays_once_for_everybody() {
    let (mut s, e) = session(link(75, 0, 0.0), on());
    ask(&mut s, e);
    s.tick();
    let after = Fighter {
        stamina: 20,
        combo: 1,
    };
    assert_eq!(mine(&s, e), after, "at once");
    assert_eq!(theirs(&s, e).stamina, 30);
    s.tick();
    assert_eq!(
        heard(&s.clients[0].world),
        ["cue", "burst"],
        "before a trip"
    );
    s.ticks(60);
    assert_eq!((mine(&s, e), theirs(&s, e)), (after, after));
    let once = ["cue", "burst"];
    assert_eq!(heard(&s.clients[0].world), once, "not the server's again");
    assert_eq!(heard(&s.clients[1].world), once, "the other player's");
    assert_eq!(heard(&s.server.world), once);
    let stats = s.clients[0].stats();
    assert_eq!((stats.corrections, stats.rejected_actions), (0, 0));
}

#[test]
fn a_rejected_action_rolls_back_its_effects() {
    let (mut s, e) = session(link(75, 0, 0.0), on());
    s.server.world.insert(e, Stunned {}).unwrap();
    let key = ask(&mut s, e);
    s.ticks(2);
    assert_eq!((mine(&s, e).stamina, mine(&s, e).combo), (20, 1));
    s.ticks(40);
    let untouched = Fighter {
        stamina: 30,
        combo: 0,
    };
    assert_eq!(theirs(&s, e), untouched);
    assert_eq!(mine(&s, e), untouched, "the combo isn't replicated either");
    let expected = ["cue", "burst", "stop", &format!("rejected slash {key}")];
    assert_eq!(heard(&s.clients[0].world), expected);
    assert!(heard(&s.clients[1].world).is_empty(), "nobody else saw it");
    let stats = s.clients[0].stats();
    assert_eq!((stats.corrections, stats.rejected_actions), (1, 1));
    // The next one works.
    s.server.world.remove::<Stunned>(e).unwrap();
    ask(&mut s, e);
    s.ticks(40);
    assert_eq!((mine(&s, e).combo, theirs(&s, e).combo), (1, 1));
    assert_eq!(heard(&s.clients[0].world).len(), 6);
    assert_eq!(s.clients[0].stats().corrections, 1);
}

#[test]
fn a_later_action_survives_the_rejection_of_an_earlier_one() {
    let (mut s, e) = session(link(75, 0, 0.0), on());
    s.server.world.insert(e, Stunned {}).unwrap();
    ask(&mut s, e);
    s.tick();
    let first = s.clients[0].world.resource::<SimClock>().unwrap().tick.0 - 1;
    s.ticks(5);
    ask(&mut s, e);
    // The stun ends on the server between the two arriving.
    while s
        .server
        .server(|s| s.inputs(PlayerId(0)).unwrap().processed())
        < Some(first)
    {
        s.tick();
    }
    s.server.world.remove::<Stunned>(e).unwrap();
    s.ticks(60);
    let one = Fighter {
        stamina: 20,
        combo: 1,
    };
    assert_eq!((mine(&s, e), theirs(&s, e)), (one, one));
    let stats = s.clients[0].stats();
    assert_eq!(stats.rejected_actions, 1);
    let list = heard(&s.clients[0].world);
    let count = |what: &str| list.iter().filter(|h| *h == what).count();
    assert_eq!((count("cue"), count("stop")), (2, 1), "{list:?}");
    assert_eq!(heard(&s.clients[1].world), ["cue", "burst"]);
}

#[test]
fn cosmetics_fire_once_across_reruns() {
    let (mut s, e) = session(link(75, 0, 0.0), on());
    ask(&mut s, e);
    // Every tick the server changes the stamina, so the slash's tick runs again and again.
    for _ in 0..20 {
        s.server.world.get_mut::<Fighter>(e).unwrap().stamina += 1;
        s.tick();
    }
    s.ticks(60);
    let stats = s.clients[0].stats();
    assert!(stats.corrections > 5 && stats.rerun_ticks > 20, "{stats:?}");
    assert_eq!(heard(&s.clients[0].world), ["cue", "burst"]);
    assert_eq!(mine(&s, e), theirs(&s, e));
    assert_eq!(theirs(&s, e).stamina, 40);
}

#[test]
fn a_cosmetic_the_client_did_not_predict_plays_from_the_server() {
    let (mut s, e) = session(link(75, 0, 0.0), on());
    s.server.world.signal(e, PlayCue::new(cue()));
    s.ticks(30);
    assert_eq!(heard(&s.clients[0].world), ["cue"]);
    // A server's cue like the one predicted: two in all, not one and not three.
    ask(&mut s, e);
    s.server.world.signal(e, PlayCue::new(cue()));
    s.ticks(60);
    assert_eq!(heard(&s.clients[0].world), ["cue", "cue", "burst", "cue"]);
}

#[test]
fn a_repeated_key_starts_one_action() {
    let (mut s, e) = session(link(20, 0, 0.0), on());
    ask(&mut s, e);
    ask(&mut s, e);
    s.tick();
    assert_eq!(mine(&s, e).combo, 1);
    s.ticks(40);
    assert_eq!((mine(&s, e).combo, theirs(&s, e).combo), (1, 1));
    assert_eq!(s.clients[0].stats().rejected_actions, 0);
}

#[test]
fn actions_settle_over_a_lossy_link() {
    let (mut s, e) = session(link(75, 20, 0.05), on());
    s.server.world.get_mut::<Fighter>(e).unwrap().stamina = 1000;
    s.ticks(60);
    for _ in 0..30 {
        ask(&mut s, e);
        s.ticks(11);
    }
    s.ticks(120);
    assert_eq!(mine(&s, e), theirs(&s, e), "{:?}", s.clients[0].stats());
    let rejected = s.clients[0].stats().rejected_actions;
    assert_eq!(u64::from(theirs(&s, e).combo) + rejected, 30);
}

#[test]
fn without_prediction_the_server_alone_decides() {
    let (mut s, e) = session(link(50, 0, 0.0), PredictionSection::default());
    ask(&mut s, e);
    s.ticks(3);
    assert_eq!(mine(&s, e).stamina, 30, "nothing before the trip");
    assert!(heard(&s.clients[0].world).is_empty());
    s.ticks(40);
    assert_eq!((mine(&s, e).stamina, theirs(&s, e).stamina), (20, 20));
    assert_eq!(heard(&s.clients[0].world), ["cue", "burst"]);
}
