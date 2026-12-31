//! M23c gate: the lean test arena, M23's acceptance. A mixed fight and the boss, played through
//! the keyboard, replay exactly at 1 and 8 threads (item 1), use every feature in the line-up
//! (item 2) and never break the strike limit (item 3). Item 4, the frame rate, is measured on the
//! author's Mac, and item 5 is the author's own playthrough.

use std::collections::BTreeSet;

use serde_json::json;

use crate::m23_arena::{Arena, turns};

/// Ticks between looks.
const LOOK: u32 = 6;

/// What a session did, and its hashes.
#[derive(Debug, Default, PartialEq)]
struct Session {
    hashes: Vec<String>,
    did: BTreeSet<String>,
}

/// Plays `seconds` of the scenario on `key`, striking all the while.
fn fight(arena: &mut Arena, session: &mut Session, key: &str, seconds: u32) {
    arena.0.tap(key);
    arena.0.step(2);
    arena.toughen();
    for look in 0..seconds * 60 / LOOK {
        match look % 40 {
            39 => arena.0.tap("Space"),
            20 => arena.0.tap("K"),
            n if n % 4 == 0 => arena.0.tap("J"),
            _ => drop(arena.0.step(2)),
        }
        session.hashes.push(arena.0.step(LOOK - 2));
        let all = arena.fighters();
        assert!(turns(&all, "strike") <= 2, "two strike at most");
        assert!(turns(&all, "shoot") <= 1, "one shoots at most");
        for fighter in &all {
            if let Some((action, stage)) = fighter.blow() {
                let stage = if stage == "Reel" { " interrupted" } else { "" };
                let did = format!("{} {action}{stage}", fighter.name);
                session.did.insert(did);
            }
            if fighter.name == "Boss" {
                let phase = fighter.state["phase"].as_u64().unwrap();
                session.did.insert(format!("Boss phase {phase}"));
            }
        }
    }
}

fn session(threads: usize) -> Session {
    let mut arena = Arena::new(threads);
    let mut session = Session::default();
    fight(&mut arena, &mut session, "Digit6", 25);
    fight(&mut arena, &mut session, "Digit7", 60);
    assert_eq!(arena.0.errors(), json!([]));
    session
}

#[test]
fn m23c_gate_the_fights_replay_exactly_and_use_the_whole_line_up() {
    let (one, eight) = std::thread::scope(|s| {
        let one = s.spawn(|| session(1));
        let eight = s.spawn(|| session(8));
        (one.join().unwrap(), eight.join().unwrap())
    });
    assert_eq!(one, eight);
    for expected in [
        "Swarmer bite",
        "Brute slam",
        "Archer shoot",
        "Caller howl",
        "Guard strike",
        "Boss crush",
        "Boss rally",
        "Boss flurry",
        "Boss phase 1",
        "Boss phase 2",
        "Player heavy",
    ] {
        assert!(one.did.contains(expected), "{expected}: {:?}", one.did);
    }
}
