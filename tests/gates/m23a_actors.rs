//! M23a gate: Actor Intelligence, the engine. One session in the test room, played through the
//! keyboard, shows each behavior from what the actors do; the turn limits hold with fifty actors;
//! the session replays exactly; and the engine stays out of a game that doesn't ask for it.
//! Item 4's other half is `a_project_without_ai_adds_no_ai_work` (concordia-app), which
//! `just gate-tests M23a` also runs.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use concordia_api::{Engine, EngineConfig};
use concordia_app::Project;
use serde_json::{Value, json};

use crate::test_room::{Room, at, flat, held};

/// Ticks between looks at the room.
const LOOK: u32 = 10;

/// What a scene showed.
#[derive(Default)]
struct Seen {
    /// Every actor's place as seen from the player, look by look.
    places: BTreeMap<String, Vec<[f64; 2]>>,
    /// The kinds that flashed with an action.
    acted: BTreeSet<String>,
    /// Who held a turn to strike the player.
    struck: BTreeSet<String>,
    hashes: Vec<String>,
}

/// Plays `seconds`, looking at everyone six times a second.
fn watch(room: &mut Room, seconds: u32) -> Seen {
    let mut seen = Seen::default();
    for _ in 0..seconds * 60 / LOOK {
        seen.hashes.push(room.step(LOOK));
        let (player, [x, _, z]) = room.player();
        let actors = room.actors();
        assert!(held(&actors, &player, "strike") <= 2, "two strike at most");
        for actor in &actors {
            let (id, components) = actor;
            let [ax, _, az] = at(components);
            let places = seen.places.entry(id.clone()).or_default();
            places.push([ax - x, az - z]);
            if !components["room.Look"]["act"].is_null() {
                seen.acted.insert(name(components));
            }
            if held(std::slice::from_ref(actor), &player, "strike") > 0 {
                seen.struck.insert(id.clone());
            }
        }
    }
    seen
}

fn name(components: &Value) -> String {
    components["Name"].as_str().unwrap().to_owned()
}

/// The only actor called `who`.
fn only(room: &mut Room, who: &str) -> (String, Value) {
    let mut found = room.actors().into_iter().filter(|(_, c)| name(c) == who);
    let actor = found.next().unwrap_or_else(|| panic!("no {who}"));
    assert!(found.next().is_none(), "more than one {who}");
    actor
}

fn key(components: &Value, key: &str) -> Value {
    components["ai.Blackboard"]["values"][key].clone()
}

/// How often `actor` started a node of `kind` in the last seconds.
fn started(room: &mut Room, actor: &str, kind: &str) -> usize {
    let history = room.ok("ai.history", json!({"entity": actor, "seconds": 10.0}));
    let entries = history["entries"].as_array().unwrap().iter();
    entries
        .filter(|e| e["kind"] == kind && e["event"] == "started")
        .count()
}

/// Six swarmers surround the player on every side, go round to other sides, and take turns.
fn a_pack_hunts(room: &mut Room) -> Vec<String> {
    room.tap("Digit1");
    room.tap("Digit1");
    let seen = watch(room, 15);
    let sides: BTreeSet<[bool; 2]> = seen
        .places
        .values()
        .map(|p| p.last().unwrap().map(|along| along > 0.0))
        .collect();
    assert!(sides.len() >= 3, "surrounding: {sides:?}");
    let flanked = |p: &&Vec<[f64; 2]>| p.iter().any(|b| p[0][0] * b[0] + p[0][1] * b[1] < 0.0);
    assert!(
        seen.places.values().filter(flanked).count() >= 1,
        "flanking: someone gets to the far side of the player"
    );
    assert!(seen.struck.len() >= 3, "taking turns: {:?}", seen.struck);
    assert!(seen.acted.contains("Swarmer"));
    seen.hashes
}

/// Frightened, they all run.
fn the_pack_flees(room: &mut Room) -> Vec<String> {
    let distances = |room: &mut Room| -> Vec<f64> {
        let player = room.player().1;
        room.actors()
            .iter()
            .map(|(_, c)| flat(at(c), player))
            .collect()
    };
    room.tap("G");
    let hashes = watch(room, 4).hashes;
    let away = distances(room);
    assert!(away.iter().all(|d| *d > 7.0), "fleeing: {away:?}");
    room.tap("G");
    room.tap("R");
    hashes
}

/// A brute that hasn't noticed the player comes when the caller tells it.
fn a_caller_calls(room: &mut Room) -> Vec<String> {
    room.tap("T");
    room.tap("Digit2");
    room.key("S", true);
    room.step(150);
    room.key("S", false);
    room.tap("T");
    let mut hashes = watch(room, 1).hashes;
    assert!(
        key(&only(room, "Brute").1, "threat").is_null(),
        "it saw nobody"
    );
    room.tap("Digit4");
    let seen = watch(room, 6);
    assert!(seen.acted.contains("Caller"));
    let brute = only(room, "Brute").1;
    assert_eq!(key(&brute, "call"), json!({"Text": "to_me"}), "calling");
    let player = room.player().0;
    assert_eq!(key(&brute, "threat"), json!({"Entity": player}));
    room.tap("R");
    hashes.extend(seen.hashes);
    hashes
}

/// The ally stays near the player, and goes for whoever comes.
fn an_ally_guards(room: &mut Room) -> Vec<String> {
    room.tap("Digit5");
    let mut hashes = watch(room, 3).hashes;
    assert!(room.distance() < 5.0, "staying near: {}", room.distance());
    room.tap("Digit1");
    let seen = watch(room, 10);
    assert!(seen.acted.contains("Guard"));
    room.tap("R");
    hashes.extend(seen.hashes);
    hashes
}

/// The goat wanders while it doesn't care for the player, then follows, then runs from a noise.
fn an_animal_lives(room: &mut Room) -> Vec<String> {
    room.tap("G");
    room.tap("Digit6");
    let wandering = watch(room, 8);
    let (goat, _) = only(room, "Goat");
    assert!(started(room, &goat, "Wander") > 0, "wandering");
    let path = &wandering.places[&goat];
    let far = path
        .iter()
        .map(|p| (p[0] - path[0][0]).hypot(p[1] - path[0][1]));
    assert!(far.fold(0.0, f64::max) > 1.0, "it walks about");
    room.tap("G");
    room.tap("R");
    room.tap("Digit6");
    room.key("W", true);
    let mut hashes = wandering.hashes;
    hashes.extend(watch(room, 3).hashes);
    room.key("W", false);
    hashes.extend(watch(room, 4).hashes);
    let near = room.distance();
    assert!(near < 5.0, "following: {near}");
    room.tap("N");
    hashes.extend(watch(room, 3).hashes);
    let away = room.distance();
    assert!(away > near + 4.0, "running: {near} to {away}");
    room.tap("R");
    hashes
}

/// Items 1 and 3.
#[test]
fn a_session_shows_every_behavior_and_replays_at_1_and_8_threads() {
    let play = |threads| {
        let mut room = Room::new(threads);
        let scenes: [fn(&mut Room) -> Vec<String>; 5] = [
            a_pack_hunts,
            the_pack_flees,
            a_caller_calls,
            an_ally_guards,
            an_animal_lives,
        ];
        let hashes: Vec<String> = scenes.iter().flat_map(|scene| scene(&mut room)).collect();
        assert_eq!(room.errors(), json!([]));
        hashes
    };
    assert_eq!(play(1), play(8));
}

/// Item 2, looked at on every tick for a minute.
#[test]
fn fifty_actors_never_break_a_turn_limit_in_a_minute() {
    let mut room = Room::new(8);
    room.tap("Digit0");
    assert_eq!(room.actors().len(), 50);
    let player = room.player().0;
    let mut most = [0; 3];
    for tick in 0..60 * 60 {
        room.step(1);
        let actors = room.some("ai.Turns", Some(&["ai.Turns"]));
        for ((most, pool), limit) in most
            .iter_mut()
            .zip(["strike", "shoot", "close"])
            .zip([2, 1, 8])
        {
            let now = held(&actors, &player, pool);
            assert!(now <= limit, "tick {tick}: {now} hold {pool}");
            *most = now.max(*most);
        }
    }
    assert_eq!(most, [2, 1, 8], "every limit was reached, so it was tested");
}

/// The engine's schema index for a project whose manifest is `manifest`.
fn schema(manifest: &str) -> Value {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.modules = Project::load(dir.path()).unwrap().modules().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    engine.call(session, "schema.get", json!({})).unwrap()["schema"].clone()
}

/// Every name in a schema index: types, components and methods.
fn names(schema: &Value) -> BTreeSet<String> {
    match schema {
        Value::String(name) => BTreeSet::from([name.clone()]),
        Value::Array(items) => items.iter().flat_map(names).collect(),
        Value::Object(fields) => {
            let inside = fields.values().flat_map(names);
            inside.chain(fields.keys().cloned()).collect()
        }
        _ => BTreeSet::new(),
    }
}

/// Item 4: without `[ai]` there is no AI component or method to use.
#[test]
fn a_project_without_ai_knows_no_ai() {
    let ai = |manifest| -> Vec<String> {
        let all = names(&schema(manifest)).into_iter();
        all.filter(|n| n.starts_with("ai.")).collect()
    };
    assert_eq!(ai("[physics]\n"), Vec::<String>::new());
    assert!(ai("[physics]\n[ai]\n").contains(&"ai.Agent".to_owned()));
}

/// Item 5: what is fought, and how, is the game's. `ai.Damaged` is older (M4 4.12).
#[test]
fn nothing_the_engine_offers_is_named_after_enemies_or_combat() {
    const WORDS: [&str; 12] = [
        "enemy", "enemies", "foe", "hostile", "monster", "combat", "fight", "attack", "weapon",
        "damage", "kill", "boss",
    ];
    let all = names(&schema("[ai]\n[physics]\n"));
    let ours: Vec<&String> = all
        .iter()
        .filter(|n| n.starts_with("ai.") || n.starts_with("behavior."))
        .collect();
    assert!(ours.len() > 30, "{ours:?}");
    let named = |n: &&&String| WORDS.iter().any(|w| n.to_lowercase().contains(w));
    let found: Vec<_> = ours.iter().filter(named).collect();
    assert_eq!(found, [&"ai.Damaged"]);
}

/// Item 6, a report only: the AI's share of a tick with fifty actors, against the planned 2 ms.
/// A wave shared with other systems counts whole, so this errs high. Release builds only.
#[test]
fn ai_time_with_fifty_actors_is_reported() {
    if cfg!(debug_assertions) {
        eprintln!("skipped: a debug build's times say nothing");
        return;
    }
    let mut room = Room::new(8);
    room.tap("Digit0");
    room.step(300);
    let (mut ai, mut all) = (Vec::new(), Vec::new());
    for _ in 0..600 {
        let start = Instant::now();
        let (mut last, mut mine) = (start, 0.0);
        room.engine
            .step_play_observed(&mut |label: &str, _: &_| {
                let now = Instant::now();
                if label.contains("ai.") {
                    mine += (now - last).as_secs_f64() * 1000.0;
                }
                last = now;
            })
            .unwrap();
        ai.push(mine);
        all.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    for (what, times) in [("AI", &mut ai), ("whole tick", &mut all)] {
        times.sort_by(f64::total_cmp);
        let (middle, slow) = (times[times.len() / 2], times[times.len() * 99 / 100]);
        eprintln!("M23a item 6: {what}: median {middle:.2} ms, 99th percentile {slow:.2} ms");
    }
}
