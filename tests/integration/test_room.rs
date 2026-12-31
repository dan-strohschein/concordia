//! The M23 test room (M23a 23a.7, `examples/m23-test-room`): its keys, its actors and its replay.
//! Everything goes through the keyboard, as the author plays it. 60 ticks a second.

use std::num::NonZeroUsize;

use concordia_api::{Engine, EngineConfig};
use concordia_app::Project;
use serde_json::{Value, json};

pub(crate) const ACTOR: &str = "agent:test";

pub(crate) struct Room {
    _dir: tempfile::TempDir,
    pub(crate) engine: Engine,
    session: concordia_core::id::SessionId,
    tick: u64,
}

impl Room {
    pub(crate) fn new(threads: usize) -> Self {
        let scene = "scenes/test_room.scene.ron";
        Self::of(threads, "m23-test-room", "test_room_rules", scene)
    }

    /// `scene` of another example, whose rules module is `rules`.
    pub(crate) fn of(threads: usize, example: &str, rules: &str, scene: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        concordia_tests::copy_example(example, root).unwrap();
        let built = concordia_tests::wasm_fixture_path(rules).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::copy(built, root.join(format!("build/{rules}.wasm"))).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = EngineConfig::new(root);
        config.deterministic_ids = Some(5);
        config.threads = NonZeroUsize::new(threads).unwrap();
        config.modules = project.modules().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut room = Self {
            _dir: dir,
            engine,
            session,
            tick: 0,
        };
        room.ok("scene.open", json!({"path": scene}));
        room.step(2);
        room
    }

    pub(crate) fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    pub(crate) fn step(&mut self, ticks: u32) -> String {
        self.tick += u64::from(ticks);
        let hash = self.ok("sim.step", json!({"ticks": ticks}))["world_hash"].clone();
        hash.as_str().unwrap().to_owned()
    }

    pub(crate) fn key(&mut self, key: &str, pressed: bool) {
        let event = json!({"tick": self.tick, "event": {"Key": {"key": key, "pressed": pressed}}});
        self.ok("input.inject", json!({"events": [event], "actor": ACTOR}));
    }

    /// Presses and lets go of `key`: two ticks.
    pub(crate) fn tap(&mut self, key: &str) {
        self.key(key, true);
        self.step(1);
        self.key(key, false);
        self.step(1);
    }

    pub(crate) fn all(&mut self, component: &str) -> Vec<(String, Value)> {
        self.some(component, None)
    }

    /// Everyone with `component`, showing only `select` (none: everything).
    pub(crate) fn some(
        &mut self,
        component: &str,
        select: Option<&[&str]>,
    ) -> Vec<(String, Value)> {
        let page = self.ok(
            "query.run",
            json!({"with": [component], "select": select, "world": "play", "limit": 1000}),
        );
        let rows = page["rows"].as_array().unwrap().iter();
        rows.map(|r| (r["id"].as_str().unwrap().into(), r["components"].clone()))
            .collect()
    }

    pub(crate) fn player(&mut self) -> (String, [f64; 3]) {
        let (id, components) = self.all("room.Walker").remove(0);
        (id, at(&components))
    }

    /// Every actor but the player.
    pub(crate) fn actors(&mut self) -> Vec<(String, Value)> {
        self.all("ai.Agent")
    }

    /// How far the only actor is from the player.
    pub(crate) fn distance(&mut self) -> f64 {
        let player = self.player().1;
        flat(at(&self.actors()[0].1), player)
    }

    pub(crate) fn errors(&mut self) -> Value {
        self.ok("log.tail", json!({"level": "warn"}))["records"].clone()
    }
}

pub(crate) fn at(components: &Value) -> [f64; 3] {
    let t = &components["Transform"]["translation"];
    [0, 1, 2].map(|i| t[i].as_f64().unwrap())
}

pub(crate) fn flat(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The turns held on `player` in `pool`, by cost.
pub(crate) fn held(actors: &[(String, Value)], player: &str, pool: &str) -> u64 {
    let turns = actors
        .iter()
        .filter_map(|(_, c)| c["ai.Turns"]["held"].as_array());
    turns
        .flatten()
        .filter(|t| t["on"] == player && t["pool"] == pool)
        .map(|t| t["cost"].as_u64().unwrap())
        .sum()
}

#[test]
fn every_profile_passes_the_checker() {
    let mut room = Room::new(2);
    for kind in ["swarmer", "brute", "archer", "caller", "guard", "goat"] {
        let path = format!("ai/{kind}.profile.ron");
        let checked = room.ok("ai.profile_check", json!({"path": path}));
        assert_eq!(checked["problems"], json!([]), "{kind}");
    }
}

/// Every key, over 22 seconds: whoever is in the room, the same on 1 thread and on 8.
#[test]
fn the_test_room_replays_exactly_at_1_and_8_threads() {
    let play = |threads| {
        let mut room = Room::new(threads);
        let mut hashes = Vec::new();
        for key in [
            "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "KeyHold", "N", "F", "B",
            "C", "G", "G", "T", "T", "Digit0", "R", "Digit1",
        ] {
            match key {
                "KeyHold" => room.key("W", true),
                key => room.tap(key),
            }
            for _ in 0..5 {
                hashes.push(room.step(15));
            }
        }
        assert_eq!(room.actors().len(), 3);
        (hashes, room.errors())
    };
    let (one, errors) = play(1);
    assert_eq!(errors, json!([]));
    assert_eq!(one, play(8).0);
}

/// 38 of the fifty want to strike, 8 to shoot.
#[test]
fn fifty_actors_keep_to_the_players_limits() {
    let mut room = Room::new(4);
    room.tap("Digit0");
    assert_eq!(room.actors().len(), 50);
    let player = room.player().0;
    let mut most = [0; 3];
    for _ in 0..120 {
        room.step(10);
        let actors = room.actors();
        for (most, pool) in most.iter_mut().zip(["strike", "shoot", "close"]) {
            *most = held(&actors, &player, pool).max(*most);
        }
    }
    assert_eq!(most, [2, 1, 8], "strike, shoot, close");
    assert_eq!(room.errors(), json!([]));
}

/// A pack of six stands around the player on every side, not in a heap on one.
#[test]
fn a_pack_surrounds_the_player() {
    let mut room = Room::new(2);
    room.tap("Digit1");
    room.tap("Digit1");
    room.step(8 * 60);
    let player = room.player().1;
    let mut sides = [0; 4];
    for (_, actor) in room.actors() {
        let [x, _, z] = at(&actor);
        let (x, z) = (x - player[0], z - player[2]);
        sides[usize::from(x > 0.0) * 2 + usize::from(z > 0.0)] += 1;
        assert!(x.hypot(z) < 6.0, "it closed in: {x} {z}");
    }
    assert!(sides.iter().filter(|n| **n > 0).count() >= 3, "{sides:?}");
}

/// An action flashes for half a second and nudges a player who stands still.
#[test]
fn an_action_shows_and_nudges_the_player() {
    let mut room = Room::new(2);
    let start = room.player().1;
    room.tap("Digit1");
    let mut showed = false;
    for _ in 0..60 {
        room.step(10);
        showed |= room
            .all("room.Look")
            .iter()
            .any(|(_, c)| !c["room.Look"]["act"].is_null());
    }
    assert!(showed);
    assert!(flat(room.player().1, start) > 0.2);
}

#[test]
fn a_goat_follows_the_player_and_runs_from_a_loud_noise() {
    let mut room = Room::new(2);
    room.tap("Digit6");
    room.key("W", true);
    room.step(3 * 60);
    room.key("W", false);
    room.step(4 * 60);
    let near = room.distance();
    assert!(near < 5.0, "it follows: {near}");
    room.tap("N");
    room.step(3 * 60);
    let away = room.distance();
    assert!(away > near + 4.0, "it ran: {near} to {away}");
}

/// Its mind is off while the player walks off, so it stays behind; the bell then calls it.
#[test]
fn a_goat_comes_when_the_dinner_bell_rings() {
    let mut room = Room::new(2);
    room.tap("Digit6");
    room.tap("T");
    room.key("W", true);
    room.step(4 * 60);
    room.key("W", false);
    room.tap("T");
    let far = room.distance();
    assert!(far > 10.0, "{far}");
    room.tap("B");
    room.step(8 * 60);
    let near = room.distance();
    assert!(near < 5.0, "it came: {near}");
}

#[test]
fn a_guard_goes_for_whoever_threatens_the_player() {
    let mut room = Room::new(2);
    room.tap("Digit5");
    room.step(2 * 60);
    assert!(room.distance() < 8.0);
    room.tap("Digit1");
    let mut struck = false;
    for _ in 0..80 {
        room.step(10);
        let mut actors = room.actors().into_iter();
        let guard = actors.find(|(_, c)| c["Name"] == "Guard").unwrap().1;
        struck |= !guard["room.Look"]["act"].is_null();
    }
    assert!(struck);
}

#[test]
fn actors_with_their_minds_off_stand_still_and_start_again() {
    let mut room = Room::new(2);
    room.tap("Digit1");
    room.step(60);
    room.tap("T");
    // They brake first.
    room.step(60);
    let places =
        |room: &mut Room| -> Vec<[f64; 3]> { room.actors().iter().map(|(_, c)| at(c)).collect() };
    let before = places(&mut room);
    room.step(2 * 60);
    let moved = |a: &[[f64; 3]], b: &[[f64; 3]]| {
        let far = a.iter().zip(b).map(|(a, b)| flat(*a, *b));
        far.fold(0.0, f64::max)
    };
    assert!(moved(&before, &places(&mut room)) < 0.05);
    room.tap("T");
    room.step(2 * 60);
    assert!(moved(&before, &places(&mut room)) > 0.5);
}

/// The frightened run: nobody is left near the player.
#[test]
fn a_frightened_pack_runs_away() {
    let mut room = Room::new(2);
    room.tap("Digit1");
    room.step(3 * 60);
    room.tap("G");
    room.step(3 * 60);
    let player = room.player().1;
    for (_, actor) in room.actors() {
        let away = flat(at(&actor), player);
        assert!(away > 7.0, "{away}");
    }
}

#[test]
fn clearing_the_room_leaves_only_the_player() {
    let mut room = Room::new(2);
    let bodies = room.all("MeshRenderer").len();
    room.tap("Digit0");
    room.step(10);
    assert!(room.all("MeshRenderer").len() > bodies + 99);
    room.tap("R");
    room.step(5);
    assert!(room.actors().is_empty());
    assert_eq!(room.all("MeshRenderer").len(), bodies);
}
