//! Watching actors (M23a 23a.7, ADR-0303): their history and debug layers, neither of which may
//! change the game.

mod walkers;

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_ai::{
    Abort, AiModule, BehaviorTree, CmpOp, Consideration, Curve, History, HistoryEntry, Input,
    MEMORY_LAYER, Memory, NodeKind, PLACES_LAYER, Pace, Perceiver, QUERIES_LAYER, Remembered,
    SENSES_LAYER, Selection, Sense, Spec, Spot, Standing, TURNS_LAYER, TaskKind, Turn, Turns,
    UtilityOption,
};
use concordia_ai::{
    BbType, BbValue, Blackboard, BtState, Filter, Generator, Measure, Moment, PointScore,
    PositionQuery, Queries, Subject,
};
use concordia_api::{DebugGeometry, Engine, EngineConfig, EngineModule, WorldSel};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use serde_json::{Value, json};
use walkers::{Rig, build, rig, task, told, wait};

const LAYERS: [&str; 5] = [
    SENSES_LAYER,
    MEMORY_LAYER,
    TURNS_LAYER,
    PLACES_LAYER,
    QUERIES_LAYER,
];

fn history(r: &Rig, id: EntityId) -> Vec<HistoryEntry> {
    let history = r.world.resource::<History>().unwrap();
    history.since(id, 0).cloned().collect()
}

fn events(r: &Rig, id: EntityId) -> Vec<(u32, String, String)> {
    let entries = history(r, id).into_iter();
    entries.map(|e| (e.node, e.event, e.why)).collect()
}

fn said(node: u32, event: &str, why: &str) -> (u32, String, String) {
    (node, event.into(), why.into())
}

/// Always worth `score`.
fn worth(name: &str, score: f32) -> UtilityOption {
    UtilityOption {
        name: name.into(),
        weight: 1.0,
        considerations: vec![Consideration {
            input: Input::Constant(score),
            curve: Curve::Linear {
                slope: 1.0,
                intercept: 0.0,
            },
        }],
    }
}

#[test]
fn history_says_why_a_move_failed() {
    let mut r = rig(
        told(TaskKind::MoveTo {
            key: "goal".into(),
            follow: true,
            pace: Pace::Walk,
        }),
        1,
    );
    let me = r.actor(0.0, 0.0, None);
    r.step(3);
    assert_eq!(r.ended(me), Some(false));
    let failed: Vec<HistoryEntry> = history(&r, me)
        .into_iter()
        .filter(|e| e.event == "failed")
        .collect();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].kind, "MoveTo");
    assert!(!failed[0].why.is_empty());
}

/// Nodes: 0 utility selector, 1 and 2 waits.
#[test]
fn a_utility_choice_keeps_every_options_score() {
    let choice = Spec::new(NodeKind::UtilitySelector {
        options: vec![worth("nap", 0.25), worth("eat", 0.75)],
        selection: Selection::Best { momentum: 0.0 },
    });
    let mut r = rig(build(choice.children(vec![wait(), wait()])), 1);
    let me = r.actor(0.0, 0.0, None);
    r.step(2);
    let kept = history(&r, me);
    let chose = kept.iter().find(|e| e.event == "chose").unwrap();
    assert_eq!((chose.node, chose.child), (0, Some(1)));
    assert_eq!(chose.scores, [0.25, 0.75]);
    assert_eq!(chose.why, "utility");
}

/// Nodes: 0 selector, 1 condition, 2 wait, 3 wait.
#[test]
fn history_says_what_interrupted_a_task() {
    let calm = Spec::new(NodeKind::Condition {
        key: "in_danger".into(),
        op: CmpOp::Ne,
        value: BbValue::Bool(true),
        abort: Abort::SelfOnly,
    });
    let children = vec![calm.children(vec![wait()]), wait()];
    let mut r = rig(build(Spec::new(NodeKind::Selector).children(children)), 1);
    let me = r.actor(0.0, 0.0, None);
    r.step(5);
    let bb = r.world.get_mut::<Blackboard>(me).unwrap();
    bb.set("in_danger", BbValue::Bool(true)).unwrap();
    r.step(2);
    let told = events(&r, me);
    let stopped = said(2, "stopped", "its condition no longer holds");
    let at = told.iter().position(|e| *e == stopped).expect("stopped");
    let next = told.iter().position(|e| *e == said(3, "started", ""));
    assert!(next > Some(at), "{told:?}");
}

#[test]
fn what_repeats_is_counted_not_listed() {
    let again = Spec::new(NodeKind::Loop { count: 0 });
    let tree = again.children(vec![task(TaskKind::Wait { seconds: 0.05 })]);
    let mut r = rig(build(tree), 1);
    let me = r.actor(0.0, 0.0, None);
    r.step(600);
    let kept = history(&r, me);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(kept.iter().all(|e| e.times > 50), "{kept:?}");
    assert!(kept.iter().all(|e| e.last_tick > 550), "{kept:?}");
}

fn moments(r: &Rig, id: EntityId) -> Vec<Moment> {
    let history = r.world.resource::<History>().unwrap();
    history.moments(id, 0).cloned().collect()
}

fn write(r: &mut Rig, id: EntityId, key: &str, value: BbValue) {
    let bb = r.world.get_mut::<Blackboard>(id).unwrap();
    bb.set(key, value).unwrap();
}

/// Nodes: 0 loop, 1 sequence, 2 and 3 waits.
#[test]
fn moments_are_exact_where_entries_only_count() {
    let pause = |seconds| task(TaskKind::Wait { seconds });
    let both = Spec::new(NodeKind::Sequence).children(vec![pause(0.1), pause(0.2)]);
    let mut r = rig(
        build(Spec::new(NodeKind::Loop { count: 0 }).children(vec![both])),
        1,
    );
    let me = r.actor(0.0, 0.0, None);
    r.step(120);
    let kept = moments(&r, me);
    assert!(kept.len() > 8 && kept.len() < 20, "{kept:?}");
    assert!(kept.windows(2).all(|w| w[0].tick < w[1].tick));
    // Each shows the one wait that ran from then on, in turn.
    let ran: Vec<u32> = kept.iter().map(|m| *m.running.last().unwrap()).collect();
    assert!(ran.windows(2).all(|w| w[0] != w[1]), "{ran:?}");
    assert!(kept.iter().flat_map(|m| &m.did).all(|e| e.times == 1));
    // The state now is the last moment's.
    let state = r.world.get::<BtState>(me).unwrap();
    assert_eq!(kept.last().unwrap().running, state.running());
}

#[test]
fn taking_back_what_it_learned_gives_what_it_knew() {
    let mut r = rig(build(wait()), 1);
    let me = r.actor(0.0, 0.0, None);
    r.step(2);
    write(&mut r, me, "in_danger", BbValue::Bool(true));
    r.step(2);
    write(&mut r, me, "place", BbValue::Vec3([1.0, 0.0, 2.0]));
    r.step(2);
    write(&mut r, me, "in_danger", BbValue::None);
    r.step(2);
    let learned: Vec<_> = moments(&r, me)
        .into_iter()
        .flat_map(|m| m.learned)
        .collect();
    let change = |was, now| concordia_ai::KeyChange {
        key: "in_danger".into(),
        was,
        now,
    };
    let yes = BbValue::Bool(true);
    let told = [
        change(BbValue::None, yes.clone()),
        change(yes, BbValue::None),
    ];
    assert_eq!(learned, told, "no positions, and nothing twice");
    let history = r.world.resource::<History>().unwrap();
    assert!(!history.knows(me).unwrap().contains_key("in_danger"));
    assert!(!history.knows(me).unwrap().contains_key("place"));
}

#[test]
fn a_number_that_keeps_changing_is_one_moment() {
    let keys = BTreeMap::from([
        ("worry".to_owned(), BbType::Float),
        ("goal".to_owned(), BbType::Entity),
    ]);
    let tree = BehaviorTree::build(keys, wait()).unwrap();
    let mut r = rig(tree, 1);
    let me = r.actor(0.0, 0.0, None);
    r.step(1);
    for i in 1..=50 {
        write(&mut r, me, "worry", BbValue::Float(i as f32));
        r.step(1);
    }
    let kept = moments(&r, me);
    let last = kept.last().unwrap();
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!(last.learned[0].was, BbValue::None);
    assert_eq!(last.learned[0].now, BbValue::Float(50.0));
}

struct Game {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Game {
    /// One actor that senses, on a tree that picks between two waits.
    fn new() -> (Self, EntityId) {
        let pause = |seconds| task(TaskKind::Wait { seconds });
        let pick = Spec::new(NodeKind::RandomSelector {
            weights: vec![1.0, 1.0],
        });
        let tree = BehaviorTree::build(
            BTreeMap::new(),
            Spec::new(NodeKind::Loop { count: 0 })
                .children(vec![pick.children(vec![pause(0.1), pause(0.2)])]),
        );
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        let text = concordia_scene::write_document(&tree.unwrap()).unwrap();
        std::fs::write(dir.path().join("ai/fidget.bt.ron"), text).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.journal.sync = false;
        config.modules = vec![Arc::new(AiModule::default())];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut game = Self {
            _dir: dir,
            engine,
            session,
        };
        game.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        game.ok(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
        );
        let place = json!({"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]});
        let senses = serde_json::to_value(Perceiver::default()).unwrap();
        let actor = game.ok(
            "entity.spawn",
            json!({"components": {"Transform": place, "ai.Perceiver": senses, "ai.Brain": {"tree": "ai/fidget.bt.ron"}}}),
        );
        let id = serde_json::from_value(actor["id"].clone()).unwrap();
        (game, id)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn hash(&self) -> concordia_terra::WorldHash {
        let world = self.engine.world(WorldSel::play).unwrap();
        world.state_hash().unwrap()
    }
}

#[test]
fn history_reads_do_not_change_the_world_hash() {
    let (mut watched, actor) = Game::new();
    let (mut alone, _) = Game::new();
    for _ in 0..20 {
        for game in [&mut watched, &mut alone] {
            game.ok("sim.step", json!({"ticks": 6}));
        }
        let before = watched.hash();
        let told = watched.ok("ai.history", json!({"entity": actor}));
        assert!(!told["entries"].as_array().unwrap().is_empty());
        // The moment it is in is told, however short the time asked for.
        let told = watched.ok("ai.history", json!({"entity": actor, "seconds": 0.0}));
        let now = watched.ok("ai.inspect", json!({"entity": actor}));
        let nodes = now["running"].as_array().unwrap().iter();
        let running: Vec<Value> = nodes.map(|n| n["node"].clone()).collect();
        assert_eq!(told["moments"].as_array().unwrap().len(), 1);
        assert_eq!(told["moments"][0]["running"], json!(running));
        for layer in LAYERS {
            let _ = watched.engine.debug_geometry(layer, WorldSel::play);
        }
        assert_eq!(watched.hash(), before);
    }
    assert_eq!(watched.hash(), alone.hash());
}

#[test]
fn history_goes_back_only_as_far_as_asked() {
    let (mut game, actor) = Game::new();
    game.ok("sim.step", json!({"ticks": 300}));
    let all = game.ok("ai.history", json!({"entity": actor, "seconds": 60.0}));
    let now = all["tick"].as_u64().unwrap();
    let ticks = |told: &Value| -> Vec<u64> {
        let entries = told["entries"].as_array().unwrap().iter();
        entries.map(|e| e["last_tick"].as_u64().unwrap()).collect()
    };
    let late = game.ok("ai.history", json!({"entity": actor, "seconds": 0.25}));
    assert!(ticks(&late).iter().all(|t| *t + 15 >= now), "{late}");
    assert!(ticks(&late).len() < ticks(&all).len(), "{all}");
    let bad = json!({"entity": "01a20aa9-117f-7705-839a-1431a2f86fe3"});
    assert!(game.engine.call(game.session, "ai.history", bad).is_err());
}

/// What `layer` draws in `r`.
fn drawn(r: &Rig, layer: &str) -> DebugGeometry {
    concordia_ai::debug_geometry(&r.world, layer).unwrap_or_default()
}

fn flat(a: Vec3, b: Vec3) -> f32 {
    Vec3::new(a.x - b.x, 0.0, a.z - b.z).length()
}

/// An actor at the origin looking along +Z.
fn watcher() -> (Rig, EntityId) {
    let mut r = rig(build(wait()), 1);
    let me = r.actor(0.0, 0.0, None);
    (r, me)
}

#[test]
fn the_senses_layer_draws_the_cone_and_the_hearing() {
    let (mut r, me) = watcher();
    r.put(
        me,
        Perceiver {
            sight_range: 10.0,
            sight_fov: 90.0,
            hearing_range: 6.0,
            ..Perceiver::default()
        },
    );
    let g = drawn(&r, SENSES_LAYER);
    // The cone is 45 degrees to each side of +Z, 10 m long.
    assert!(!g.triangles.is_empty());
    for corner in g.triangles.iter().flat_map(|t| t.points) {
        let d = flat(corner, Vec3::ZERO);
        assert!(d < 1e-3 || (d - 10.0).abs() < 1e-3);
        assert!(corner.x.abs() <= corner.z + 1e-3, "{corner}");
    }
    let heard = g.lines.iter().filter(|l| {
        (flat(l.from, Vec3::ZERO) - 6.0).abs() < 1e-3 && (flat(l.to, Vec3::ZERO) - 6.0).abs() < 1e-3
    });
    assert_eq!(heard.count(), 36);
}

#[test]
fn memory_turns_and_places_are_drawn_where_they_are() {
    let (mut r, me) = watcher();
    let foe = r.thing(0.0, 8.0);
    r.put(
        me,
        Memory {
            entries: vec![Remembered {
                entity: foe,
                position: [3.0, 0.0, 4.0],
                strength: 0.5,
                last_tick: 0,
                sense: Sense::Sight,
            }],
        },
    );
    let turn = Turn {
        node: 0,
        on: foe,
        pool: "melee".into(),
        cost: 1,
        since: 0,
    };
    r.put(
        me,
        Turns {
            held: vec![turn],
            ..Turns::default()
        },
    );
    let spot = Spot {
        node: 0,
        around: foe,
        radius: 2.0,
        at: Some([2.0, 0.0, 8.0]),
    };
    r.put(me, Standing { spots: vec![spot] });
    let reaches = |layer: &str, x: f32, z: f32| {
        let lines = drawn(&r, layer).lines;
        lines
            .iter()
            .any(|l| flat(l.from, Vec3::ZERO) < 1e-3 && flat(l.to, Vec3::new(x, 0.0, z)) < 1e-3)
    };
    assert!(reaches(MEMORY_LAYER, 3.0, 4.0));
    assert!(reaches(TURNS_LAYER, 0.0, 8.0));
    assert!(reaches(PLACES_LAYER, 2.0, 8.0));
}

#[test]
fn a_position_querys_points_are_drawn_by_how_good_they_are() {
    const QUERY: &str = "near.query.ron";
    let find = TaskKind::FindPosition {
        query: QUERY.into(),
        key: "place".into(),
    };
    let mut r = rig(told(find), 1);
    let to_goal = || Measure::Distance(Subject::Key("goal".into()));
    // Four points 2 m around it; the goal is 10 m ahead, so they are 8, 10.2 (twice) and 12 m away.
    let query = PositionQuery {
        generator: Generator::Ring {
            around: Subject::Me,
            radii: vec![2.0],
            count: 4,
        },
        filters: vec![Filter::Within {
            measure: to_goal(),
            min: None,
            max: Some(11.0),
        }],
        scores: vec![PointScore {
            measure: to_goal(),
            range: (12.0, 8.0),
            curve: Curve::Linear {
                slope: 1.0,
                intercept: 0.0,
            },
        }],
        on_navmesh: false,
    };
    let queries = Queries::new([(QUERY.to_owned(), Ok(query))]);
    r.world.insert_resource(queries);
    let goal = r.thing(0.0, 10.0);
    r.actor(0.0, 0.0, Some(goal));
    r.step(1);
    let lines = drawn(&r, QUERIES_LAYER).lines;
    assert_eq!(lines.len(), 8, "a cross for each point");
    let color = |x: f32, z: f32| {
        let at = |l: &&concordia_api::DebugLine| {
            flat((l.from + l.to) * 0.5, Vec3::new(x, 0.0, z)) < 1e-3
        };
        lines.iter().find(at).expect("a cross there").color
    };
    let ([best, ..], [fair, ..]) = (color(0.0, 2.0), color(2.0, 0.0));
    assert!(
        best < 1e-3 && fair > 0.3,
        "greener is better: {best} {fair}"
    );
    let [red, green, ..] = color(0.0, -2.0);
    assert!(red > 0.8 && green < 0.2, "dropped, so red");
}

#[test]
fn the_module_names_its_layers() {
    assert_eq!(AiModule::default().debug_layers(), LAYERS);
}
