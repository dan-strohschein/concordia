//! Position queries (M23a 23a.2, ADR-0301): generators, filters and scores against hand-computed
//! points, the per-tick budget, and cover and reachability on a real navmesh.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_ai::{
    AiConfig, AiModule, Asking, BbType, BbValue, BehaviorTree, Blackboard, Brain, BtState, Curve,
    Filter, Generator, JudgedPoint, Level, Measure, NodeKind, Place, Places, PointScore,
    PositionQuery, Queries, QueryStats, Spec, Subject, TaskKind, Trees, add_ai_processors,
    insert_ai_resources,
};
use concordia_api::{Engine, EngineConfig};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_scene::builtin::Transform;
use concordia_terra::{Schedule, SimLoop, World, WorldHash};
use serde_json::{Value, json};

const OPEN: Level<'static> = Level {
    mesh: None,
    has_navmesh: false,
    physics: None,
};

fn target() -> Subject {
    Subject::Key("target".into())
}

fn query(generator: Generator) -> PositionQuery {
    PositionQuery {
        generator,
        filters: Vec::new(),
        scores: Vec::new(),
        on_navmesh: true,
    }
}

fn ring(radii: &[f32], count: u32) -> Generator {
    Generator::Ring {
        around: target(),
        radii: radii.to_vec(),
        count,
    }
}

/// The asker at `me`; the target at (10, 0, 0), facing +Z.
fn places(me: Vec3) -> Places {
    let who = World::new().spawn(&mut DeterministicIdGen::new(1)).unwrap();
    let there = Place::entity(who, Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY);
    Places {
        me: Place::point(me),
        keys: BTreeMap::from([("target".into(), there)]),
        mates: Vec::new(),
    }
}

fn close(a: Vec3, b: [f32; 3]) -> bool {
    a.distance(Vec3::from_array(b)) < 1e-4
}

fn judge_all(q: &PositionQuery, places: &Places) -> Vec<JudgedPoint> {
    let points = q.points(places);
    (0..)
        .zip(points)
        .map(|(i, p)| q.judge(i, p, places, &OPEN))
        .collect()
}

fn best(judged: &[JudgedPoint]) -> &JudgedPoint {
    let kept = judged.iter().filter(|j| j.dropped.is_none());
    kept.reduce(|a, b| if b.score > a.score { b } else { a })
        .unwrap()
}

#[test]
fn each_generator_makes_its_hand_computed_points() {
    let p = places(Vec3::ZERO);
    let points = query(ring(&[2.0, 4.0], 4)).points(&p);
    let expected = [
        [10.0, 0.0, 2.0],
        [12.0, 0.0, 0.0],
        [10.0, 0.0, -2.0],
        [8.0, 0.0, 0.0],
        [10.0, 0.0, 4.0],
        [14.0, 0.0, 0.0],
        [10.0, 0.0, -4.0],
        [6.0, 0.0, 0.0],
    ];
    assert_eq!(points.len(), 8);
    assert!(
        points.iter().zip(expected).all(|(a, b)| close(*a, b)),
        "{points:?}"
    );
    let grid = Generator::Grid {
        around: Subject::Me,
        half_extent: 1.5,
        spacing: 1.5,
    };
    let points = query(grid).points(&p);
    assert_eq!(points.len(), 9);
    assert!(
        close(points[0], [-1.5, 0.0, -1.5]) && close(points[5], [1.5, 0.0, 0.0]),
        "{points:?}"
    );
    // Within 1.5 m of the middle: the grid without its corners.
    let nav = Generator::NavPoints {
        around: Subject::Me,
        radius: 1.5,
        spacing: 1.5,
    };
    assert_eq!(query(nav).points(&p).len(), 5);
    let hidden = Generator::HiddenFrom {
        around: Subject::Me,
        radius: 1.5,
        spacing: 1.5,
        from: target(),
        eye_height: 1.6,
    };
    let q = query(hidden);
    assert_eq!(q.points(&p).len(), 5);
    let judged = judge_all(&q, &p);
    assert!(
        judged
            .iter()
            .all(|j| j.dropped.as_deref() == Some("in plain sight")),
        "nothing hides anyone here: {judged:?}"
    );
}

/// Beside: 60° to 120° from its facing, and the side nearer the asker.
fn flank() -> PositionQuery {
    PositionQuery {
        filters: vec![Filter::Within {
            measure: Measure::Angle(target()),
            min: Some(60.0),
            max: Some(120.0),
        }],
        scores: vec![PointScore {
            measure: Measure::Distance(Subject::Me),
            range: (30.0, 0.0),
            curve: Curve::Linear {
                slope: 1.0,
                intercept: 0.0,
            },
        }],
        ..query(ring(&[4.0], 8))
    }
}

#[test]
fn a_flank_query_lands_beside_the_target() {
    let p = places(Vec3::ZERO);
    let judged = judge_all(&flank(), &p);
    let kept: Vec<u32> = judged
        .iter()
        .filter(|j| j.dropped.is_none())
        .map(|j| j.index)
        .collect();
    assert_eq!(kept, [2, 6], "the points at 90° on each side: {judged:?}");
    let best = best(&judged);
    assert!(
        close(Vec3::from_array(best.position), [6.0, 0.0, 0.0]),
        "{best:?}"
    );
    // 6 m on a scale from 30 (0) to 0 (1).
    assert!((best.score - 0.8).abs() < 1e-5, "{best:?}");
    let front = judged[0].dropped.as_deref().unwrap();
    assert!(front.contains("Angle") && front.contains("0.00"), "{front}");
}

struct Setup {
    world: World,
    sim: SimLoop,
    ids: DeterministicIdGen,
}

fn seeker_tree() -> BehaviorTree {
    let keys = BTreeMap::from([
        ("target".into(), BbType::Entity),
        ("spot".into(), BbType::Vec3),
    ]);
    let task = |k| Spec::new(NodeKind::Task(k));
    let find = TaskKind::FindPosition {
        query: "flank.query.ron".into(),
        key: "spot".into(),
    };
    let root = Spec::new(NodeKind::Sequence)
        .children(vec![task(find), task(TaskKind::Wait { seconds: 1e6 })]);
    BehaviorTree::build(keys, root).unwrap()
}

fn setup(points_per_tick: u32) -> Setup {
    let mut world = World::new();
    world.insert_resource(SimRng::new(3));
    world.insert_resource(Trees::from_trees([("a.bt.ron".to_owned(), seeker_tree())]));
    world.insert_resource(Queries::new([("flank.query.ron".to_owned(), Ok(flank()))]));
    insert_ai_resources(&mut world);
    let mut schedule = Schedule::new();
    let config = AiConfig {
        query_points_per_tick: points_per_tick,
        ..AiConfig::default()
    };
    add_ai_processors(&mut schedule, config);
    let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    Setup {
        world,
        sim,
        ids: DeterministicIdGen::new(9),
    }
}

impl Setup {
    fn thing(&mut self, x: f32) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: Vec3::new(x, 0.0, 0.0),
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
        id
    }

    fn seeker(&mut self, x: f32, target: EntityId) -> EntityId {
        let id = self.thing(x);
        let mut bb = Blackboard::for_tree(&seeker_tree());
        bb.set("target", BbValue::Entity(target)).unwrap();
        self.world.insert(id, bb).unwrap();
        self.world.insert(id, BtState::default()).unwrap();
        let tree = "a.bt.ron".into();
        self.world.insert(id, Brain { tree }).unwrap();
        id
    }

    fn step(&mut self, ticks: u32, threads: usize) {
        let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
        self.sim.step(&mut self.world, &jobs, ticks);
    }

    fn spot(&self, id: EntityId) -> Option<Vec3> {
        match self.world.get::<Blackboard>(id)?.get("spot")? {
            BbValue::Vec3(v) => Some(Vec3::from_array(*v)),
            _ => None,
        }
    }
}

#[test]
fn a_query_over_budget_finishes_on_a_later_tick() {
    // Two actors ask for 8 points each, at 5 points a tick: 16 points take 4 ticks.
    let mut s = setup(5);
    let target = s.thing(10.0);
    let a = s.seeker(0.0, target);
    let b = s.seeker(20.0, target);
    s.step(1, 1);
    let mut judged = Vec::new();
    for _ in 0..3 {
        s.step(1, 1);
        judged.push(s.world.resource::<QueryStats>().unwrap().points);
    }
    assert!(
        s.spot(a).is_none() || s.spot(b).is_none(),
        "one still waits"
    );
    // Once started, a query keeps the places it began with.
    let far = Transform {
        translation: Vec3::new(99.0, 0.0, 0.0),
        ..Transform::default()
    };
    s.world.insert(target, far).unwrap();
    s.step(1, 1);
    judged.push(s.world.resource::<QueryStats>().unwrap().points);
    assert_eq!(judged, [5, 5, 5, 1]);
    assert!(
        close(s.spot(a).unwrap(), [6.0, 0.0, 0.0]),
        "{:?}",
        s.spot(a)
    );
    assert!(
        close(s.spot(b).unwrap(), [14.0, 0.0, 0.0]),
        "{:?}",
        s.spot(b)
    );
    assert!(s.world.get::<Asking>(a).unwrap().waiting.is_empty());
}

fn crowd(threads: usize) -> (WorldHash, Vec<Option<Vec3>>) {
    let mut s = setup(37);
    let target = s.thing(10.0);
    let ids: Vec<EntityId> = (0..40).map(|i| s.seeker(i as f32, target)).collect();
    s.step(30, threads);
    let spots = ids.iter().map(|id| s.spot(*id)).collect();
    (s.world.state_hash().unwrap(), spots)
}

#[test]
fn queries_give_the_same_answer_at_1_and_8_threads() {
    let one = crowd(1);
    assert!(one.1.iter().all(Option::is_some), "everyone was answered");
    assert_eq!(one, crowd(8));
}

#[test]
fn a_query_that_cannot_work_is_refused_by_name() {
    let refused = |q: PositionQuery| q.validate().unwrap_err();
    assert!(refused(query(ring(&[2.0], 0))).contains("no points"));
    assert!(refused(query(ring(&[-2.0], 8))).contains("radii"));
    assert!(refused(query(ring(&[1.0, 2.0], 600))).contains("1200 points"));
    let fine_grid = Generator::Grid {
        around: Subject::Me,
        half_extent: 100.0,
        spacing: 1e-9,
    };
    assert!(refused(query(fine_grid)).contains("the most is 1024"));
    let mut q = flank();
    q.scores[0].range = (3.0, 3.0);
    assert!(refused(q).contains("range"));
    let mut q = flank();
    q.filters = vec![Filter::Within {
        measure: Measure::PathLength,
        min: Some(5.0),
        max: Some(1.0),
    }];
    assert!(refused(q).contains("keeps nothing"));
}

/// A floor with a tall wall across its middle, an asker on the near side and a watcher beyond.
struct Yard {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
    asker: Value,
}

fn at(x: f32, y: f32, z: f32) -> Value {
    json!({"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

fn solid(position: Value, half: [f32; 3]) -> Value {
    json!({"Transform": position, "RigidBody": {"kind": "Static"},
        "Collider": {"shape": {"Box": {"half_extents": half}}}})
}

impl Yard {
    fn new(wall_half_x: f32) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        let wait = Spec::new(NodeKind::Task(TaskKind::Wait { seconds: 1e6 }));
        let tree = BehaviorTree::build(seeker_tree().keys, wait).unwrap();
        let text = concordia_scene::write_document(&tree).unwrap();
        std::fs::write(dir.path().join("ai/idle.bt.ron"), text).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.journal.sync = false;
        config.modules = vec![
            Arc::new(concordia_physics::PhysicsModule::default()),
            Arc::new(concordia_nav::NavModule::default()),
            Arc::new(AiModule::default()),
        ];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut yard = Self {
            _dir: dir,
            engine,
            session,
            asker: Value::Null,
        };
        yard.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        yard.ok(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
        );
        yard.spawn(solid(at(0.0, -0.5, 0.0), [10.0, 0.5, 10.0]));
        yard.spawn(solid(at(0.0, 2.0, 0.0), [wall_half_x, 2.0, 0.5]));
        yard.spawn(json!({"Transform": at(0.0, 0.0, 0.0), "NavMeshVolume": {"half_extents": [12.0, 5.0, 12.0]}}));
        let watcher = yard.spawn(json!({"Transform": at(0.0, 0.0, 6.0)}));
        let values = json!({"target": {"Entity": watcher}});
        let keys = json!({"target": "Entity", "spot": "Vec3"});
        yard.asker = yard.spawn(json!({
            "Transform": at(0.0, 0.0, -6.0), "ai.Brain": {"tree": "ai/idle.bt.ron"},
            "ai.Blackboard": {"keys": keys, "values": values, "version": 0},
        }));
        yard.ok("sim.step", json!({"ticks": 2}));
        yard
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn spawn(&mut self, components: Value) -> Value {
        self.ok("entity.spawn", json!({"components": components}))["id"].clone()
    }

    fn run(&mut self, query: &str) -> Value {
        std::fs::write(self._dir.path().join("ai/q.query.ron"), query).unwrap();
        let entity = self.asker.clone();
        self.ok(
            "ai.query_run",
            json!({"entity": entity, "query": "ai/q.query.ron", "limit": 1000}),
        )
    }
}

fn kept(run: &Value) -> Vec<(f64, f64)> {
    let points = run["points"].as_array().unwrap().iter();
    points
        .filter(|p| p["dropped"].is_null())
        .map(|p| {
            (
                p["position"][0].as_f64().unwrap(),
                p["position"][2].as_f64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_cover_query_breaks_line_of_sight() {
    // The wall spans x ±3 at z ±0.5; the watcher stands at z = 6.
    let mut yard = Yard::new(3.0);
    let run = yard.run(
        r#"PositionQuery(
            generator: HiddenFrom(around: Me, radius: 8.0, spacing: 2.0, from: Key("target")),
            scores: [(measure: Distance(Me), range: (10.0, 0.0))],
        )"#,
    );
    let hidden = kept(&run);
    assert!(!hidden.is_empty(), "{run}");
    // From z = 6, the wall's far corners (±3, 0.5) shade |x| < 3 × (6 − z) / 5.5 behind it.
    for (x, z) in &hidden {
        assert!(
            *z < 0.0 && x.abs() <= 3.0 * (6.0 - z) / 5.5 + 0.3,
            "({x}, {z}) isn't in the shade"
        );
    }
    assert!(hidden.contains(&(0.0, -6.0)), "{hidden:?}");
    assert_eq!(
        run["best"]["position"][2], -6.0,
        "where it stands is the nearest cover: {run}"
    );
    let seen = yard.run(
        r#"PositionQuery(
            generator: NavPoints(around: Me, radius: 8.0, spacing: 2.0),
            filters: [SeenBy(from: Key("target"))],
        )"#,
    );
    let made = run["made"].as_u64().unwrap() as usize;
    let off = run["points"].as_array().unwrap().iter();
    let off = off.filter(|p| p["dropped"] == "off the navmesh").count();
    assert_eq!(
        hidden.len() + kept(&seen).len() + off,
        made,
        "every point is one or the other"
    );
}

#[test]
fn unreachable_points_are_dropped() {
    // The wall reaches both edges: beyond it is another island.
    let mut yard = Yard::new(10.0);
    let run = yard.run(
        r#"PositionQuery(
            generator: Grid(around: Me, half_extent: 12.0, spacing: 3.0),
            filters: [Reachable],
        )"#,
    );
    let here = kept(&run);
    assert!(
        !here.is_empty() && here.iter().all(|(_, z)| *z < 0.0),
        "{here:?}"
    );
    let whys: Vec<&str> = run["points"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["dropped"].as_str())
        .collect();
    assert!(
        whys.contains(&"unreachable") && whys.contains(&"off the navmesh"),
        "{whys:?}"
    );
    assert_eq!(run["dropped"].as_u64().unwrap() as usize, whys.len());
    let by_path = yard.run(
        r#"PositionQuery(
            generator: Grid(around: Me, half_extent: 12.0, spacing: 3.0),
            scores: [(measure: PathLength, range: (50.0, 0.0))],
        )"#,
    );
    assert_eq!(kept(&by_path), here, "a path measure drops the same points");
}

#[test]
fn query_run_names_what_is_wrong() {
    let mut yard = Yard::new(3.0);
    std::fs::write(
        yard._dir.path().join("ai/q.query.ron"),
        "PositionQuery(generator: Rnig())",
    )
    .unwrap();
    let params = json!({"entity": yard.asker, "query": "ai/q.query.ron"});
    let e = yard
        .engine
        .call(yard.session, "ai.query_run", params.clone())
        .unwrap_err();
    assert!(
        e.message.contains("Rnig") && e.message.contains("Ring"),
        "{}",
        e.message
    );
    let lost = r#"PositionQuery(generator: Ring(around: Key("nobody"), radii: [2.0], count: 4))"#;
    std::fs::write(yard._dir.path().join("ai/q.query.ron"), lost).unwrap();
    let e = yard
        .engine
        .call(yard.session, "ai.query_run", params)
        .unwrap_err();
    assert!(e.message.contains("nobody"), "{}", e.message);
}
