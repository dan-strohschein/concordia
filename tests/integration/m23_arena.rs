//! The M23 test arena (M23c, `examples/m23-arena`): its rules of combat and its scenarios, played
//! through the keyboard. Combat is the sample's, not the engine's. 60 ticks a second.

use serde_json::{Value, json};

use crate::test_room::{ACTOR, Room, at, flat, held};

/// The arena, looked at tick by tick.
pub(crate) struct Arena(pub(crate) Room);

/// A fighter as one tick shows it.
#[derive(Debug, Clone)]
pub(crate) struct Fighter {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) at: [f64; 3],
    pub(crate) state: Value,
    pub(crate) all: Value,
}

impl Fighter {
    pub(crate) fn health(&self) -> f64 {
        self.state["health"].as_f64().unwrap()
    }

    /// Its blow's name and stage.
    pub(crate) fn blow(&self) -> Option<(&str, &str)> {
        let blow = &self.state["blow"];
        Some((blow["action"].as_str()?, blow["stage"].as_str()?))
    }

    pub(crate) fn winds_up(&self, action: &str) -> bool {
        self.blow() == Some((action, "WindUp"))
    }

    fn ticks_left(&self) -> u64 {
        self.state["blow"]["left"].as_u64().unwrap()
    }

    fn stands(&self) -> bool {
        self.state["fallen"].is_null()
    }
}

impl Arena {
    pub(crate) fn new(threads: usize) -> Self {
        let scene = "scenes/arena.scene.ron";
        Self(Room::of(threads, "m23-arena", "arena_rules", scene))
    }

    /// The arena with the scenario on `key` just started.
    pub(crate) fn playing(threads: usize, key: &str) -> Self {
        let mut arena = Self::new(threads);
        arena.0.tap(key);
        arena.0.step(2);
        arena
    }

    pub(crate) fn fighters(&mut self) -> Vec<Fighter> {
        let rows = self.0.all("arena.Fighter").into_iter();
        rows.map(|(id, all)| Fighter {
            id,
            name: all["Name"].as_str().unwrap().to_owned(),
            at: at(&all),
            state: all["arena.Fighter"].clone(),
            all,
        })
        .collect()
    }

    /// The first fighter called `name`.
    pub(crate) fn the(&mut self, name: &str) -> Fighter {
        let mut all = self.fighters().into_iter();
        all.find(|f| f.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
    }

    pub(crate) fn count(&mut self, name: &str) -> usize {
        let all = self.fighters();
        all.iter().filter(|f| f.name == name && f.stands()).count()
    }

    /// Steps until `seen`, one tick at a time, for at most `seconds`.
    pub(crate) fn until(&mut self, seconds: u32, what: &str, seen: impl Fn(&mut Self) -> bool) {
        for _ in 0..seconds * 60 {
            if seen(self) {
                return;
            }
            self.0.step(1);
        }
        panic!("not within {seconds} s: {what}");
    }

    /// Gives the player health enough to outlast a long fight.
    pub(crate) fn toughen(&mut self) {
        let player = self.the("Player").id;
        self.set(&player, &json!({"health": 100_000.0, "most": 100_000.0}));
    }

    /// Changes a fighter's state.
    fn set(&mut self, fighter: &str, patch: &Value) {
        let change = json!({
            "entity": fighter, "component": "arena.Fighter", "patch": patch, "world": "play",
            "actor": ACTOR,
        });
        self.0.ok("component.patch", change);
    }

    /// The wind-up of the brute's first slam has just begun.
    fn slam_begins() -> Self {
        let mut arena = Self::playing(2, "Digit2");
        arena.until(15, "a slam", |a| a.the("Brute").winds_up("slam"));
        arena
    }

    fn slam_lands(&mut self) {
        self.until(2, "the slam's end", |a| !a.the("Brute").winds_up("slam"));
    }
}

/// What is held on the player from `pool` now.
pub(crate) fn turns(fighters: &[Fighter], pool: &str) -> u64 {
    let player = &fighters.iter().find(|f| f.name == "Player").unwrap().id;
    let all: Vec<_> = fighters
        .iter()
        .map(|f| (f.id.clone(), f.all.clone()))
        .collect();
    held(&all, player, pool)
}

#[test]
fn every_arena_profile_passes_the_checker() {
    let mut arena = Arena::new(2);
    for kind in ["swarmer", "brute", "archer", "caller", "guard", "boss"] {
        let path = format!("ai/{kind}.profile.ron");
        let checked = arena.0.ok("ai.profile_check", json!({"path": path}));
        assert_eq!(checked["problems"], json!([]), "{kind}");
    }
}

/// 25 health, and not before the circle has been there for almost a second.
#[test]
fn a_warning_shows_before_every_heavy_strike() {
    let mut arena = Arena::playing(2, "Digit2");
    let (mut warned, mut slams) = (0, 0);
    let mut health = 100.0;
    for _ in 0..12 * 60 {
        arena.0.step(1);
        let brute = arena.the("Brute");
        let now = arena.the("Player").health();
        match arena.0.all("ai.Danger").len() {
            0 => {
                if brute.blow() == Some(("slam", "Recover")) && warned > 0 {
                    assert!(warned >= 50, "only {warned} ticks of warning");
                    slams += 1;
                }
                warned = 0;
            }
            _ => {
                assert_eq!(now, health, "nothing hurts before the slam lands");
                warned += 1;
            }
        }
        health = now;
    }
    assert!(slams >= 2, "{slams} slams");
}

#[test]
fn leaving_the_warning_area_avoids_the_hit() {
    let mut stays = Arena::slam_begins();
    let before = stays.the("Player").health();
    stays.slam_lands();
    stays.0.step(2);
    assert_eq!(stays.the("Player").health(), before - 25.0);

    let mut leaves = Arena::slam_begins();
    leaves.0.key("S", true);
    leaves.slam_lands();
    leaves.0.step(2);
    assert_eq!(leaves.the("Player").health(), before);
}

#[test]
fn a_dodge_as_the_blow_lands_avoids_the_hit() {
    let mut arena = Arena::slam_begins();
    let before = arena.the("Player").health();
    arena.until(2, "the last moment", |a| a.the("Brute").ticks_left() <= 5);
    arena.0.tap("Space");
    arena.slam_lands();
    arena.0.step(2);
    assert_eq!(arena.the("Player").health(), before);
}

#[test]
fn an_interrupt_during_the_wind_up_stops_the_strike() {
    let mut arena = Arena::slam_begins();
    let before = arena.the("Player").health();
    arena.0.tap("K");
    arena.slam_lands();
    let brute = arena.the("Brute");
    assert_eq!(brute.blow(), Some(("slam", "Reel")));
    assert_eq!(brute.health(), 95.0);
    arena.0.step(2);
    assert!(arena.0.all("ai.Danger").is_empty(), "the warning went");
    arena.0.step(30);
    assert_eq!(arena.the("Player").health(), before, "it never landed");
}

/// Only a heavy blow interrupts.
#[test]
fn a_quick_blow_hurts_but_does_not_interrupt() {
    let mut arena = Arena::slam_begins();
    arena.0.tap("J");
    arena.0.step(12);
    let brute = arena.the("Brute");
    assert_eq!(brute.health(), 110.0);
    assert!(brute.winds_up("slam"));
}

/// The player strikes from a metre away, facing the guard.
#[test]
fn the_guard_and_player_cannot_hurt_each_other() {
    let mut arena = Arena::playing(2, "Digit5");
    for fighter in arena.fighters() {
        if !["Player", "Guard"].contains(&fighter.name.as_str()) {
            arena.set(&fighter.id, &json!({"fallen": 50}));
        }
    }
    let mut near = 0;
    for _ in 0..12 {
        let [x, y, z] = arena.the("Guard").at;
        let beside = json!({
            "entity": arena.the("Player").id, "component": "Transform", "world": "play",
            "patch": {"translation": [x, y, z + 1.0]}, "actor": ACTOR,
        });
        arena.0.ok("component.patch", beside);
        near += usize::from(flat(arena.the("Guard").at, arena.the("Player").at) < 2.0);
        arena.0.tap("K");
        arena.0.step(40);
        let (guard, player) = (arena.the("Guard"), arena.the("Player"));
        assert_eq!((guard.health(), player.health()), (200.0, 100.0));
    }
    assert_eq!(near, 12, "always within reach");
}

#[test]
fn the_guard_fights_beside_the_player() {
    let mut arena = Arena::playing(2, "Digit5");
    arena.until(10, "a strike", |a| a.the("Guard").winds_up("strike"));
    arena.until(20, "a foe felled", |a| a.count("Swarmer") < 3);
    assert_eq!(arena.0.errors(), json!([]));
}

/// The shout brings two swarmers, and those far away come too.
#[test]
fn a_caller_brings_help_then_runs_from_the_player() {
    let mut arena = Arena::playing(2, "Digit4");
    assert_eq!(arena.count("Swarmer"), 2);
    arena.until(6, "help", |a| a.count("Swarmer") == 4);
    arena.toughen();
    arena.until(12, "the far ones", |a| {
        let player = a.the("Player").at;
        let all = a.fighters();
        let mut swarm = all.iter().filter(|f| f.name == "Swarmer");
        swarm.all(|f| flat(f.at, player) < 10.0)
    });
    let start = arena.the("Caller").at;
    arena.0.key("W", true);
    arena.until(8, "it runs", |a| flat(a.the("Caller").at, start) > 5.0);
}

/// They shoot in turn from a distance, and arrows hurt.
#[test]
fn archers_keep_away_and_shoot_one_at_a_time() {
    let mut arena = Arena::playing(2, "Digit3");
    let mut far = 0;
    for _ in 0..120 {
        arena.0.step(5);
        let all = arena.fighters();
        let player = all.iter().find(|f| f.name == "Player").unwrap().at;
        let archers: Vec<_> = all.iter().filter(|f| f.name == "Archer").collect();
        assert!(archers.iter().filter(|a| a.winds_up("shoot")).count() <= 1);
        far += archers.iter().filter(|a| flat(a.at, player) > 5.0).count();
    }
    assert!(far > 200, "{far} of 240 looks at a distance");
    assert!(arena.the("Player").health() < 100.0);
}

/// Marks at 66% and 33%. It calls for help only after the first, and is furious after the second.
#[test]
fn each_phase_starts_at_its_health_mark_once() {
    let mut arena = Arena::playing(4, "Digit7");
    arena.toughen();
    let mut phases = vec![0];
    let mut seen = std::collections::BTreeSet::new();
    for tick in 0..90 * 60 {
        // One blow after another, turning to the nearest foe.
        if tick % 20 == 0 {
            arena.0.key("J", true);
        } else if tick % 20 == 1 {
            arena.0.key("J", false);
        }
        arena.0.step(1);
        let all = arena.fighters();
        let Some(boss) = all.iter().find(|f| f.name == "Boss" && f.stands()) else {
            break;
        };
        let phase = boss.state["phase"].as_u64().unwrap();
        if phase != *phases.last().unwrap() {
            phases.push(phase);
        }
        let share = boss.health() / 500.0;
        let due = u64::from(share <= 0.66) + u64::from(share <= 0.33);
        assert_eq!(phase, due, "at {share}");
        if let Some((action, _)) = boss.blow() {
            seen.insert((phase, action.to_owned()));
        }
    }
    assert_eq!(phases, [0, 1, 2]);
    let did = |phase, action: &str| seen.contains(&(phase, action.to_owned()));
    assert!(
        did(0, "crush") && did(1, "rally") && did(2, "flurry"),
        "{seen:?}"
    );
    assert!(!did(0, "rally") && !did(0, "flurry") && !did(1, "flurry"));
}

/// The most turns held at once by the crowd of fifty, over 8 seconds.
fn most_at_once(hard: bool) -> (u64, u64) {
    let mut arena = Arena::new(4);
    if hard {
        arena.0.tap("H");
    }
    arena.0.tap("Digit0");
    arena.0.step(2);
    assert_eq!(arena.fighters().len(), 51);
    let mut most = (0, 0);
    for _ in 0..48 {
        arena.0.step(10);
        let all = arena.fighters();
        most.0 = turns(&all, "strike").max(most.0);
        most.1 = turns(&all, "shoot").max(most.1);
    }
    assert_eq!(arena.0.errors(), json!([]));
    most
}

#[test]
fn normal_lets_two_of_fifty_strike_at_once() {
    assert_eq!(most_at_once(false), (2, 1));
}

#[test]
fn hard_lets_more_strike() {
    assert_eq!(most_at_once(true), (4, 2));
}

#[test]
fn the_fallen_player_is_left_alone_and_starts_again() {
    let mut arena = Arena::playing(2, "Digit1");
    arena.until(60, "a fall", |a| !a.the("Player").stands());
    arena.0.step(10 * 60);
    let all = arena.fighters();
    assert!(
        all.iter().all(|f| f.blow().is_none()),
        "nobody strikes the fallen"
    );
    arena.0.tap("R");
    arena.0.step(5);
    let player = arena.the("Player");
    assert!(player.stands());
    assert_eq!(player.health(), 100.0);
    assert_eq!(arena.count("Swarmer"), 6);
    assert_eq!(arena.fighters().len(), 7, "the earlier six left");
}

/// Changing scenario leaves no bodies, arrows or warnings behind.
#[test]
fn a_new_scenario_clears_the_last() {
    let mut arena = Arena::playing(2, "Digit7");
    let shown = |a: &mut Arena| a.0.all("MeshRenderer").len();
    let boss = shown(&mut arena);
    arena.0.tap("Digit6");
    arena.0.step(6 * 60);
    arena.0.tap("Digit7");
    arena.0.step(5);
    assert_eq!(shown(&mut arena), boss);
    assert!(arena.0.all("ai.Danger").is_empty());
}
