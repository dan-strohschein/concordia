//! Handing an edited brain to actors in play (M23b 23b.2, ADR-0304 E2 and E8).

use std::sync::Arc;
use std::time::{Duration, Instant};

use concordia_ai::{AiModule, BbType, BbValue, BehaviorTree, NodeKind, Spec, TaskKind};
use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig};
use concordia_replay::ReplayModule;
use serde_json::{Value, json};

const BRAIN: &str = "ai/pup.bt.ron";
const TAPE: &str = "tests/replays/pup.replay.ron";

fn wait(seconds: f32) -> Spec {
    Spec::new(NodeKind::Task(TaskKind::Wait { seconds }))
}

fn keys(names: &[(&str, BbType)]) -> std::collections::BTreeMap<String, BbType> {
    names.iter().map(|(k, ty)| ((*k).to_owned(), *ty)).collect()
}

/// Notes that it `met` someone, then waits.
fn first() -> BehaviorTree {
    let met = TaskKind::SetBlackboard {
        key: "mood".into(),
        value: BbValue::Text("met".into()),
    };
    let root =
        Spec::new(NodeKind::Sequence).children(vec![Spec::new(NodeKind::Task(met)), wait(90.0)]);
    BehaviorTree::build(keys(&[("mood", BbType::Text)]), root).unwrap()
}

/// Only waits, and declares a key the profile gives.
fn second(seconds: f32) -> BehaviorTree {
    let keys = keys(&[("mood", BbType::Text), ("stand_off", BbType::Float)]);
    BehaviorTree::build(keys, wait(seconds)).unwrap()
}

const PROFILE: &str = "Profile(format: 1, brain: \"ai/pup.bt.ron\", settings: (moves: (walk: 2.0), keys: {\"stand_off\": Float(3.0)}))";

struct Project {
    dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
    actor: Value,
}

impl Project {
    fn new(module: AiModule) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        std::fs::write(dir.path().join("ai/pup.profile.ron"), PROFILE).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.journal.sync = false;
        config.modules = vec![Arc::new(module), Arc::new(ReplayModule::new())];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut p = Self {
            dir,
            engine,
            session,
            actor: Value::Null,
        };
        p.brain(&first());
        p.ok("session.open", json!({"client": "t", "actor": "agent:t"}));
        let scene = json!({"path": "scenes/a.scene.ron", "name": "A"});
        p.ok("scene.new", scene);
        let agent = json!({"ai.Agent": {"profile": "ai/pup.profile.ron"}});
        p.actor = p.ok("entity.spawn", json!({"components": agent}))["id"].clone();
        p
    }

    fn live() -> Self {
        Self::new(AiModule::default().with_live_edits())
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let done = self.call(method, params);
        done.unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({"ticks": ticks}));
    }

    fn brain(&self, tree: &BehaviorTree) {
        let text = concordia_scene::write_document(tree).unwrap();
        std::fs::write(self.dir.path().join(BRAIN), text).unwrap();
    }

    fn apply(&mut self) -> Result<Value, ApiError> {
        self.call("ai.apply", json!({"path": BRAIN}))
    }

    /// `none`, `current` or `older`.
    fn play(&mut self) -> Value {
        self.ok("ai.brain_read", json!({"path": BRAIN}))["play"].clone()
    }

    fn blackboard(&mut self) -> Value {
        let ask = json!({"entity": self.actor, "component": "ai.Blackboard", "world": "play"});
        self.ok("component.get", ask)["value"]["values"].clone()
    }

    fn running(&mut self) -> Value {
        let ask = json!({"entity": self.actor});
        self.ok("ai.inspect", ask)["running"].clone()
    }

    fn walk(&mut self) -> Value {
        let ask = json!({"entity": self.actor, "component": "ai.Moves", "world": "play"});
        self.ok("component.get", ask)["value"]["walk"].clone()
    }

    fn record(&mut self) {
        self.ok("replay.record", json!({"action": "start", "path": TAPE}));
    }

    fn replays(&mut self, path: &str) -> bool {
        self.ok("replay.run", json!({"path": path}))["ok"] == true
    }
}

#[test]
fn applying_a_brain_keeps_what_actors_know() {
    let mut p = Project::live();
    assert_eq!(p.play(), "none");
    p.step(5);
    assert_eq!(p.play(), "current");
    assert_eq!(p.blackboard(), json!({"mood": {"Text": "met"}}));
    assert_eq!(p.running()[1]["node"], 2);

    p.brain(&second(50.0));
    p.step(5);
    assert_eq!(p.running()[1]["node"], 2, "an edit alone changes nothing");
    assert_eq!(p.play(), "older");
    let done = p.apply().unwrap();
    assert_eq!(done["restarted"], false);
    p.step(3);
    assert_eq!(p.play(), "current");
    assert_eq!(p.running(), json!([{"node": 0, "kind": "Wait"}]));
    // It still knows what it knew, and has what its profile gives the new key.
    let knows = json!({"mood": {"Text": "met"}, "stand_off": {"Float": 3.0}});
    assert_eq!(p.blackboard(), knows);
    // What it was doing was stopped, not forgotten.
    let actor = json!({"entity": p.actor});
    let entries = p.ok("ai.history", actor)["entries"].clone();
    let stopped = |e: &Value| e["event"] == "stopped" && e["node"] == 2;
    assert!(entries.as_array().unwrap().iter().any(stopped), "{entries}");
    // Nothing swaps twice: the new wait goes on.
    let before = entries.as_array().unwrap().len();
    p.step(30);
    let actor = json!({"entity": p.actor});
    let after = p.ok("ai.history", actor)["entries"].clone();
    assert_eq!(after.as_array().unwrap().len(), before, "{after}");
}

#[test]
fn moments_from_before_an_applied_brain_are_gone() {
    let mut p = Project::live();
    p.step(5);
    let steps = |p: &mut Project| -> Vec<u64> {
        let actor = json!({"entity": p.actor});
        let moments = p.ok("ai.history", actor)["moments"].clone();
        let ran = moments.as_array().unwrap().iter();
        ran.flat_map(|m| m["running"].as_array().unwrap().clone())
            .map(|n| n.as_u64().unwrap())
            .collect()
    };
    assert!(steps(&mut p).contains(&2), "the old brain's wait");
    p.brain(&second(50.0));
    p.apply().unwrap();
    p.step(3);
    // The new brain has one step: number 2 would say nothing about it.
    let ran = steps(&mut p);
    assert!(!ran.is_empty() && ran.iter().all(|n| *n == 0), "{ran:?}");
}

#[test]
fn two_applies_before_a_tick_and_one_after_a_profile_edit_all_land() {
    let mut p = Project::live();
    p.step(5);
    for seconds in [40.0, 50.0] {
        p.brain(&second(seconds));
        p.apply().unwrap();
    }
    p.step(3);
    assert_eq!(p.running(), json!([{"node": 0, "kind": "Wait"}]));
    assert_eq!(p.play(), "current");
    std::fs::write(
        p.dir.path().join("ai/pup.profile.ron"),
        PROFILE.replace("walk: 2.0", "walk: 4.5"),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    p.engine.poll(Instant::now());
    p.brain(&first());
    p.apply().unwrap();
    p.step(5);
    assert_eq!(p.walk(), 4.5);
    assert_eq!(p.running()[1]["node"], 2);
}

#[test]
fn a_broken_brain_is_refused_and_actors_keep_theirs() {
    let mut p = Project::live();
    p.step(5);
    let lost = Spec::new(NodeKind::Task(TaskKind::FindPosition {
        query: "ai/gone.query.ron".into(),
        key: "place".into(),
    }));
    let lost = BehaviorTree::build(keys(&[("place", BbType::Vec3)]), lost).unwrap();
    for text in [
        "BehaviorTree(oops".to_owned(),
        concordia_scene::write_document(&lost).unwrap(),
    ] {
        std::fs::write(p.dir.path().join(BRAIN), text).unwrap();
        let refused = p.apply().unwrap_err();
        assert_eq!(refused.kind, ApiErrorKind::InvalidParams, "{refused:?}");
        p.step(5);
        assert_eq!(p.running()[1]["node"], 2);
    }
    assert!(
        p.call("ai.apply", json!({"path": "ai/none.bt.ron"}))
            .is_err()
    );
}

#[test]
fn a_brain_that_failed_to_load_starts_once_it_is_applied() {
    let mut p = Project::live();
    std::fs::write(p.dir.path().join(BRAIN), "BehaviorTree(oops").unwrap();
    p.step(5);
    p.brain(&first());
    assert_eq!(p.play(), "older");
    p.apply().unwrap();
    p.step(5);
    assert_eq!(p.blackboard()["mood"], json!({"Text": "met"}));
}

#[test]
fn brains_are_applied_only_during_play_in_development() {
    let mut p = Project::live();
    assert_eq!(p.apply().unwrap_err().kind, ApiErrorKind::NotPlaying);
    let mut shipped = Project::new(AiModule::default());
    shipped.step(5);
    let refused = shipped.apply().unwrap_err();
    assert_eq!(refused.kind, ApiErrorKind::NotPermitted);
    assert_eq!(shipped.play(), "none", "it can't tell, and can't apply");
}

#[test]
fn a_name_alone_leaves_the_brain_current() {
    let mut p = Project::live();
    p.step(5);
    let mut named = first();
    named.nodes[0].name = "Say hello".into();
    p.brain(&named);
    assert_eq!(p.play(), "current");
}

#[test]
fn applying_while_recording_asks_first() {
    let mut p = Project::live();
    p.record();
    p.step(20);
    p.brain(&second(50.0));
    let refused = p.apply().unwrap_err();
    assert_eq!(refused.kind, ApiErrorKind::PlayRecorded);
    assert!(refused.message.contains(TAPE), "{refused:?}");
    p.step(20);
    assert_eq!(p.running()[1]["node"], 2, "play goes on as it was");
    let stopped = p.ok("replay.record", json!({"action": "stop"}));
    assert_eq!(stopped["tick"], 40, "and so does the recording");
    p.brain(&first());
    assert!(p.replays(TAPE));
}

#[test]
fn apply_and_restart_keeps_the_old_recording() {
    let mut p = Project::live();
    p.record();
    p.step(20);
    p.brain(&second(50.0));
    let restart = json!({"path": BRAIN, "restart": true});
    let done = p.ok("ai.apply", restart.clone());
    let next = "tests/replays/pup-2.replay.ron";
    let made = json!({"restarted": true, "saved": TAPE, "recording": next});
    assert_eq!(done, made);
    p.step(10);
    assert_eq!(p.running(), json!([{"node": 0, "kind": "Wait"}]));
    let stopped = p.ok("replay.record", json!({"action": "stop"}));
    assert_eq!(
        (&stopped["path"], &stopped["tick"]),
        (&json!(next), &json!(10))
    );
    assert!(p.replays(next));
    // The old one replays with the brain it was made with.
    p.brain(&first());
    assert!(p.replays(TAPE));

    // The next name is free, and with nothing recorded a restart isn't needed.
    p.record();
    p.step(5);
    let again = p.ok("ai.apply", restart.clone());
    assert_eq!(again["recording"], "tests/replays/pup-3.replay.ron");
    p.ok("replay.record", json!({"action": "stop"}));
    assert_eq!(p.ok("ai.apply", restart)["restarted"], false);
}

#[test]
fn a_broken_brain_does_not_end_a_recording() {
    let mut p = Project::live();
    p.record();
    p.step(5);
    std::fs::write(p.dir.path().join(BRAIN), "BehaviorTree(oops").unwrap();
    let restart = json!({"path": BRAIN, "restart": true});
    assert!(p.call("ai.apply", restart).is_err());
    p.step(5);
    let stopped = p.ok("replay.record", json!({"action": "stop"}));
    assert_eq!(stopped["tick"], 10);
}

#[test]
fn a_profile_edit_waits_for_the_recording_to_end() {
    let mut p = Project::live();
    p.record();
    p.step(5);
    let edited = PROFILE.replace("walk: 2.0", "walk: 4.5");
    std::fs::write(p.dir.path().join("ai/pup.profile.ron"), edited).unwrap();
    let notice = |p: &mut Project| {
        std::thread::sleep(Duration::from_millis(300));
        p.engine.poll(Instant::now());
        p.step(5);
        p.walk()
    };
    assert_eq!(notice(&mut p), 2.0);
    p.ok("replay.record", json!({"action": "stop"}));
    assert_eq!(notice(&mut p), 4.5);
}
