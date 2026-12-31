//! Behavior profiles (M23a 23a.6, ADR-0303): layers, variants, overrides, off switches, live edits
//! and `ai.profile_check`, over the six profiles in `tests/profiles/`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use concordia_ai::{
    Actions, Agent, AiConfig, AiModule, AiTell, BbType, BbValue, BehaviorTree, Blackboard, Brain,
    Calls, Faction, Following, Given, Interests, Limit, LostSight, Memory, Moves, MovesSettings,
    NodeKind, Perceiver, Profile, Remembered, Sense, Settings, Spec, TaskKind, TurnPools, Variants,
    check_profile,
};
use concordia_api::{Engine, EngineConfig};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_terra::{Component, Schedule, SimLoop, World};
use serde_json::{Value, json};

const KINDS: [&str; 6] = ["swarmer", "brute", "archer", "caller", "guard", "goat"];

fn text(kind: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/profiles");
    std::fs::read_to_string(dir.join(format!("{kind}.profile.ron"))).unwrap()
}

fn profile(kind: &str) -> Profile {
    concordia_scene::read_document(&text(kind)).unwrap_or_else(|e| panic!("{kind}: {e}"))
}

/// A brain that waits, declaring every key the six profiles name.
fn brain() -> BehaviorTree {
    let mut keys = BTreeMap::new();
    for name in ["threat", "ward", "friend"] {
        keys.insert(name.to_owned(), BbType::Entity);
    }
    for name in ["stand_off", "wander_radius", "scared_by_loudness"] {
        keys.insert(name.to_owned(), BbType::Float);
    }
    let wait = Spec::new(NodeKind::Task(TaskKind::Wait { seconds: 1e6 }));
    BehaviorTree::build(keys, wait).unwrap()
}

fn variants(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

// ---- Layers, without a world

#[test]
fn six_kinds_say_what_they_need_in_a_small_file() {
    for kind in KINDS {
        let profile = profile(kind);
        let again: Profile =
            concordia_scene::read_document(&concordia_scene::write_document(&profile).unwrap())
                .unwrap();
        assert_eq!(profile, again, "{kind} survives writing");
        assert_eq!(check_profile(&profile, |_| Ok(brain())), [], "{kind}");
    }
}

#[test]
fn two_kinds_share_one_brain() {
    let (quick, slow) = (profile("swarmer"), profile("brute"));
    assert_eq!(quick.brain, slow.brain);
    assert_ne!(quick.settings.moves, slow.settings.moves);
}

#[test]
fn a_layer_changes_only_what_it_names() {
    let swarmer = profile("swarmer");
    let none = Settings::default();
    let base = swarmer.resolve([], &none);
    let hard = swarmer.resolve(&variants(&["hard"]), &none);
    let (was, now) = (&base.actions["bite"], &hard.actions["bite"]);
    assert_eq!((was.cooldown, now.cooldown), (Some(1.2), Some(0.8)));
    assert_eq!(was.weight, now.weight);
    assert_eq!(base.actions["leap"], hard.actions["leap"]);
    assert_eq!(base.moves, hard.moves);
}

#[test]
fn variants_stack_in_order_and_overrides_come_last() {
    let mut p = profile("swarmer");
    let faster = |walk| Settings {
        moves: MovesSettings {
            walk: Some(walk),
            ..MovesSettings::default()
        },
        ..Settings::default()
    };
    p.variants = BTreeMap::from([("a".into(), faster(4.0)), ("b".into(), faster(5.0))]);
    let walk = |names: &[&str], overrides: &Settings| {
        p.resolve(&variants(names), overrides).moves.walk.unwrap()
    };
    let none = Settings::default();
    assert_eq!(walk(&["a", "b"], &none), 5.0);
    assert_eq!(walk(&["b", "a"], &none), 4.0);
    assert_eq!(walk(&["a", "b"], &faster(9.0)), 9.0);
    assert_eq!(walk(&["nonsense"], &none), 3.0);
}

#[test]
fn a_choice_is_replaced_whole_and_answers_are_merged_by_topic() {
    let mut p = profile("goat");
    let night = p.variants.entry("night".into()).or_default();
    night.lost_sight = Some(LostSight::Search {
        seconds: 2.0,
        radius: 3.0,
    });
    night.calls.answers = Some(BTreeMap::from([("bell".into(), true)]));
    let settings = p.resolve(&variants(&["night"]), &Settings::default());
    assert_eq!(settings.lost_sight, p.variants["night"].lost_sight);
    let answers = settings.calls.answers.unwrap();
    assert_eq!(answers.len(), 2, "{answers:?}");
}

#[test]
fn a_misspelt_setting_is_refused_with_its_name() {
    let wrong = text("archer").replace("sight_range: 28.0", "sigth_range: 28.0");
    let error = concordia_scene::read_document::<Profile>(&wrong)
        .unwrap_err()
        .to_string();
    assert!(error.contains("sigth_range"), "{error}");
}

// ---- In a world

struct Setup {
    world: World,
    sim: SimLoop,
    ids: DeterministicIdGen,
    jobs: JobSystem,
}

fn setup() -> Setup {
    setup_with(KINDS.map(|k| (k, profile(k))))
}

fn setup_with<const N: usize>(profiles: [(&str, Profile); N]) -> Setup {
    let mut world = World::new();
    world.insert_resource(SimRng::new(3));
    let brains = profiles.iter().map(|(_, p)| (p.brain.clone(), brain()));
    world.insert_resource(concordia_ai::Trees::from_trees(brains));
    let by_path = profiles.map(|(kind, p)| (kind.to_owned(), Ok(p)));
    world.insert_resource(concordia_ai::Profiles::new(by_path.into()));
    concordia_ai::insert_ai_resources(&mut world);
    let mut schedule = Schedule::new();
    concordia_ai::add_ai_processors(&mut schedule, AiConfig::default());
    let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    Setup {
        world,
        sim,
        ids: DeterministicIdGen::new(9),
        jobs: JobSystem::new(std::num::NonZeroUsize::MIN).unwrap(),
    }
}

impl Setup {
    fn bare(&mut self) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let place = concordia_scene::builtin::Transform::default();
        self.world.insert(id, place).unwrap();
        id
    }

    fn actor(&mut self, kind: &str) -> EntityId {
        let id = self.bare();
        self.agent(id, |a| a.profile = kind.into());
        self.step(5);
        id
    }

    fn agent(&mut self, id: EntityId, change: impl FnOnce(&mut Agent)) {
        let mut agent = self.world.get::<Agent>(id).cloned().unwrap_or_default();
        change(&mut agent);
        self.world.insert(id, agent).unwrap();
    }

    fn wear(&mut self, id: EntityId, names: &[&str]) {
        self.agent(id, |a| a.variants = variants(names));
        self.step(5);
    }

    fn edit<C: Component + Clone>(&mut self, id: EntityId, change: impl FnOnce(&mut C)) {
        let mut c = self.get::<C>(id);
        change(&mut c);
        self.world.insert(id, c).unwrap();
    }

    fn get<C: Component + Clone>(&self, id: EntityId) -> C {
        self.world.get::<C>(id).cloned().unwrap()
    }

    fn has<C: Component>(&self, id: EntityId) -> bool {
        self.world.get::<C>(id).is_some()
    }

    fn key(&self, id: EntityId, key: &str) -> Option<BbValue> {
        self.get::<Blackboard>(id).get(key).cloned()
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }
}

#[test]
fn a_profile_alone_makes_an_actor() {
    let mut s = setup();
    let goat = s.actor("goat");
    assert_eq!(s.get::<Brain>(goat).tree, "ai/grazer.graph.ron");
    assert_eq!(s.get::<Faction>(goat).name, "animals");
    assert_eq!(s.get::<Moves>(goat).walk, 1.0);
    assert_eq!(s.get::<Moves>(goat).turn, Moves::default().turn);
    assert_eq!(s.get::<Perceiver>(goat).eye_height, 0.8);
    assert!(s.get::<Interests>(goat).by_name.contains_key("friend"));
    assert_eq!(s.get::<Following>(goat).lost_sight, LostSight::Stop);
    assert!(s.get::<Calls>(goat).answers["dinner"]);
    assert_eq!(s.key(goat, "wander_radius"), Some(BbValue::Float(8.0)));
    assert!(!s.has::<TurnPools>(goat) && !s.has::<Actions>(goat));
    let guard = s.actor("guard");
    assert_eq!(s.get::<Following>(guard).beyond_home, Limit::At(20.0));
    assert_eq!(s.get::<TurnPools>(guard).pools["strike"].limit, 2);
    assert_eq!(s.get::<Actions>(guard).by_name["strike"].cooldown, 1.5);
}

#[test]
fn home_is_where_an_actor_first_appeared() {
    let mut tree = brain();
    tree.keys.insert("home".into(), BbType::Vec3);
    let mut s = setup();
    let trees = KINDS.map(|k| (profile(k).brain, tree.clone()));
    s.world
        .insert_resource(concordia_ai::Trees::from_trees(trees));
    let id = s.bare();
    s.edit::<concordia_scene::builtin::Transform>(id, |t| t.translation.x = 7.0);
    s.agent(id, |a| a.profile = "goat".into());
    s.step(5);
    s.edit::<concordia_scene::builtin::Transform>(id, |t| t.translation.x = 9.0);
    s.step(5);
    assert_eq!(s.get::<concordia_ai::Home>(id).position, [7.0, 0.0, 0.0]);
    assert_eq!(s.key(id, "home"), Some(BbValue::Vec3([7.0, 0.0, 0.0])));
    let position = [1.0, 2.0, 3.0];
    s.world.insert(id, concordia_ai::Home { position }).unwrap();
    s.step(2);
    assert_eq!(s.key(id, "home"), Some(BbValue::Vec3(position)));
}

#[test]
fn a_profile_fills_only_what_the_entity_leaves_out() {
    let mut s = setup();
    let id = s.bare();
    let own = Moves {
        walk: 9.0,
        ..Moves::default()
    };
    s.world.insert(id, own).unwrap();
    s.agent(id, |a| a.profile = "swarmer".into());
    s.step(5);
    assert_eq!(s.get::<Moves>(id).walk, 9.0, "its own");
    assert_eq!(s.get::<Moves>(id).run, 6.5, "the profile's");
    assert_eq!(s.get::<Agent>(id).overrides.moves.walk, Some(9.0));
}

#[test]
fn a_variant_changes_a_limit_in_play() {
    let mut s = setup();
    let id = s.actor("swarmer");
    s.wear(id, &["frightened"]);
    assert!(!s.get::<Actions>(id).by_name["leap"].enabled);
    assert_eq!(s.key(id, "stand_off"), Some(BbValue::Float(9.0)));
    s.wear(id, &[]);
    assert!(s.get::<Actions>(id).by_name["leap"].enabled);
    assert_eq!(s.key(id, "stand_off"), Some(BbValue::Float(4.0)));
    assert_eq!(s.get::<Agent>(id).overrides, Settings::default());
}

#[test]
fn everyones_variant_reaches_those_who_have_it_and_those_who_come_later() {
    let mut s = setup();
    let (swarmer, goat) = (s.actor("swarmer"), s.actor("goat"));
    let world = s.bare();
    let hard = Variants {
        variants: variants(&["hard"]),
    };
    s.world.insert(world, hard).unwrap();
    s.step(5);
    let later = s.actor("swarmer");
    for id in [swarmer, later] {
        assert_eq!(s.get::<Actions>(id).by_name["bite"].cooldown, 0.8);
    }
    assert_eq!(s.get::<Moves>(goat).walk, 1.0, "it has no such variant");
    s.world.insert(world, Variants::default()).unwrap();
    s.step(5);
    assert_eq!(s.get::<Actions>(swarmer).by_name["bite"].cooldown, 1.2);
}

#[test]
fn an_actors_own_variants_win_over_everyones() {
    let mut p = profile("swarmer");
    let walk = |walk| Settings {
        moves: MovesSettings {
            walk: Some(walk),
            ..MovesSettings::default()
        },
        ..Settings::default()
    };
    p.variants = BTreeMap::from([("a".into(), walk(4.0)), ("b".into(), walk(5.0))]);
    let mut s = setup_with([("swarmer", p)]);
    let id = s.actor("swarmer");
    let world = s.bare();
    for (everyones, own, expected) in [("a", "b", 5.0), ("b", "a", 4.0)] {
        let everyones = Variants {
            variants: variants(&[everyones]),
        };
        s.world.insert(world, everyones).unwrap();
        s.wear(id, &[own]);
        assert_eq!(s.get::<Moves>(id).walk, expected, "{own}, its own");
    }
}

#[test]
fn a_key_only_a_variant_gives_goes_with_it() {
    let mut p = profile("swarmer");
    let far = Settings {
        keys: BTreeMap::from([("wander_radius".into(), BbValue::Float(20.0))]),
        ..Settings::default()
    };
    p.variants = BTreeMap::from([("roaming".into(), far)]);
    let mut s = setup_with([("swarmer", p)]);
    let id = s.actor("swarmer");
    assert_eq!(s.key(id, "wander_radius"), None);
    s.wear(id, &["roaming"]);
    assert_eq!(s.key(id, "wander_radius"), Some(BbValue::Float(20.0)));
    s.wear(id, &[]);
    assert_eq!(s.key(id, "wander_radius"), None);
    assert_eq!(s.key(id, "stand_off"), Some(BbValue::Float(4.0)));
}

/// The brain stays the same, so nothing else empties its blackboard.
#[test]
fn whom_an_interest_tracked_is_forgotten_with_the_variant_that_gave_it() {
    let ward = profile("guard").settings.interests["ward"].clone();
    let mut p = profile("swarmer");
    let protects = Settings {
        interests: BTreeMap::from([("ward".into(), ward)]),
        ..Settings::default()
    };
    p.variants = BTreeMap::from([("protects".into(), protects)]);
    let mut s = setup_with([("swarmer", p)]);
    let id = s.actor("swarmer");
    let leader = s.bare();
    let side = Faction {
        name: "town_leader".into(),
    };
    s.world.insert(leader, side).unwrap();
    let seen = Remembered {
        entity: leader,
        position: [0.0; 3],
        strength: 1.0,
        last_tick: 0,
        sense: Sense::Sight,
    };
    let memory = Memory {
        entries: vec![seen],
    };
    s.world.insert(id, memory).unwrap();
    s.wear(id, &["protects"]);
    assert_eq!(s.key(id, "ward"), Some(BbValue::Entity(leader)));
    s.wear(id, &[]);
    assert!(!s.get::<Interests>(id).by_name.contains_key("ward"));
    assert_eq!(s.key(id, "ward"), None);
}

#[test]
fn a_scripts_change_wins_until_it_is_cleared() {
    let mut s = setup();
    let id = s.actor("brute");
    s.edit::<Moves>(id, |m| m.turn = 10.0);
    let tell = AiTell {
        key: "stand_off".into(),
        value: BbValue::Float(1.0),
    };
    s.world.signal(id, tell);
    s.step(5);
    s.wear(id, &["hard"]);
    assert_eq!(s.get::<Moves>(id).turn, 10.0, "not the variant's 150");
    assert_eq!(s.key(id, "stand_off"), Some(BbValue::Float(1.0)));
    let overrides = s.get::<Agent>(id).overrides;
    assert_eq!(overrides.moves.turn, Some(10.0));
    assert_eq!(overrides.moves.walk, None, "only what was changed");
    s.agent(id, |a| a.overrides = Settings::default());
    s.step(5);
    assert_eq!(s.get::<Moves>(id).turn, 150.0);
    assert_eq!(s.key(id, "stand_off"), Some(BbValue::Float(2.5)));
}

#[test]
fn an_interest_a_script_takes_out_stays_out() {
    let mut s = setup();
    let id = s.actor("guard");
    s.edit::<Interests>(id, |i| {
        i.by_name.remove("ward");
    });
    s.wear(id, &["off_duty"]);
    let interests = s.get::<Interests>(id).by_name;
    assert!(!interests["ward"].enabled && !interests["threat"].enabled);
}

#[test]
fn another_profile_takes_off_what_only_the_first_gave() {
    let mut s = setup();
    let id = s.actor("guard");
    let mut bb = s.get::<Blackboard>(id);
    bb.set("ward", BbValue::Entity(id)).unwrap();
    s.world.insert(id, bb).unwrap();
    s.agent(id, |a| a.profile = "swarmer".into());
    s.step(5);
    assert_eq!(s.get::<Brain>(id).tree, "ai/skirmisher.graph.ron");
    assert!(!s.has::<TurnPools>(id) && !s.has::<Following>(id));
    assert_eq!(s.get::<Faction>(id).name, "swarm");
    assert_eq!(s.key(id, "ward"), None, "nobody tracks it any more");
    assert_eq!(s.key(id, "stand_off"), Some(BbValue::Float(4.0)));
}

#[test]
fn another_profile_starts_the_shared_brain_afresh_and_a_variant_does_not() {
    let mut s = setup();
    let id = s.actor("swarmer");
    s.step(60);
    let clock = |s: &Setup| s.get::<concordia_ai::BtState>(id).time;
    let before = clock(&s);
    s.wear(id, &["hard"]);
    assert!(clock(&s) > before);
    s.agent(id, |a| {
        a.profile = "brute".into();
        a.variants.clear();
    });
    s.step(5);
    assert!(clock(&s) < before, "it decides from the top");
}

#[test]
fn every_default_behaviour_can_be_switched_off() {
    let mut p = profile("guard");
    let off = "Profile(format: 1, brain: \"b\", variants: {\"off\": (\
        moves: (face_travel: false, can_dodge: false), \
        senses: (sight_range: 0.0, hearing_range: 0.0), \
        interests: {\"ward\": (enabled: false), \"threat\": (enabled: false)}, \
        lost_sight: Stop, give_up: (after_seconds: Never, beyond_home: Never), \
        calls: (answers: {\"help\": false}, pass_on: false, join: false), \
        pools: {\"strike\": (hold_seconds: 0.0)}, \
        actions: {\"strike\": (enabled: false)})})";
    let off: Profile = concordia_scene::read_document(off).unwrap();
    p.variants = off.variants;
    let mut s = setup_with([("guard", p)]);
    let id = s.actor("guard");
    s.wear(id, &["off"]);
    let (moves, senses) = (s.get::<Moves>(id), s.get::<Perceiver>(id));
    assert!(!moves.face_travel && !moves.can_dodge);
    assert_eq!((senses.sight_range, senses.hearing_range), (0.0, 0.0));
    let tracks = s.get::<Interests>(id).by_name;
    assert!(tracks.values().all(|i| !i.enabled));
    let stop = Following {
        lost_sight: LostSight::Stop,
        ..Following::default()
    };
    assert_eq!(s.get::<Following>(id), stop);
    assert!(!s.get::<Calls>(id).answers["help"]);
    assert_eq!(s.get::<TurnPools>(id).pools["strike"].hold_seconds, 0.0);
    assert!(!s.get::<Actions>(id).by_name["strike"].enabled);
}

#[test]
fn an_unknown_profile_leaves_the_actor_as_it_is() {
    let mut s = setup();
    let id = s.actor("goat");
    s.agent(id, |a| a.profile = "ghost".into());
    s.step(5);
    assert_eq!(s.get::<Given>(id).profile, "goat");
    assert_eq!(s.get::<Moves>(id).walk, 1.0);
}

#[test]
fn an_unchanged_actor_is_left_alone() {
    let mut s = setup();
    let id = s.actor("archer");
    s.edit::<Moves>(id, |m| m.walk = 7.0);
    s.step(30);
    assert_eq!(s.get::<Moves>(id).walk, 7.0);
    assert_eq!(s.get::<Agent>(id).overrides, Settings::default());
}

// ---- The checker

#[test]
fn profile_check_names_each_mistake() {
    let wrong = "Profile(format: 1, brain: \"ai/b.bt.ron\", settings: (\
        senses: (sight_range: 10.0), \
        interests: {\"thraet\": ()}, \
        keys: {\"stand_of\": Float(1.0), \"stand_off\": Bool(true)}, \
        actions: {\"far\": (max_range: 12.0), \"odd\": (min_range: 5.0, max_range: 2.0)}), \
        variants: {\
          \"night\": (senses: (sight_range: 1.0), actions: {\"odd\": (max_range: 8.0)}), \
          \"typo\": (actions: {\"fra\": (cooldown: 1.0)}), \
          \"lost\": (brain: \"ai/gone.bt.ron\")})";
    let wrong: Profile = concordia_scene::read_document(wrong).unwrap();
    let act = TaskKind::Act {
        action: "wave".into(),
        target_key: String::new(),
        limit_seconds: 1.0,
    };
    let tree = BehaviorTree::build(brain().keys, Spec::new(NodeKind::Task(act))).unwrap();
    let load = |path: &str| match path {
        "ai/b.bt.ron" => Ok(tree.clone()),
        other => Err(format!("{other} is missing")),
    };
    let found = check_profile(&wrong, load);
    let mut places: Vec<&str> = found.iter().map(|p| p.at.as_str()).collect();
    places.sort_unstable();
    assert_eq!(
        places,
        [
            "settings.actions.far",
            "settings.actions.odd",
            "settings.actions.wave",
            "settings.interests.thraet",
            "settings.keys.stand_of",
            "settings.keys.stand_off",
            "variants.lost.brain",
            "variants.night.actions.far",
            "variants.night.actions.odd",
            "variants.typo.actions.fra",
        ],
        "{found:#?}"
    );
}

// ---- A project on disk

struct Project {
    dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
    actor: Value,
}

const PUP: &str = "Profile(format: 1, brain: \"ai/pup.bt.ron\", settings: (moves: (walk: 2.0), keys: {\"stand_off\": Float(3.0)}), variants: {\"quick\": (moves: (run: 8.0))})";

impl Project {
    fn new(module: AiModule) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        let tree = concordia_scene::write_document(&brain()).unwrap();
        for name in ["pup", "other"] {
            std::fs::write(dir.path().join(format!("ai/{name}.bt.ron")), &tree).unwrap();
        }
        std::fs::write(dir.path().join("ai/pup.profile.ron"), PUP).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.journal.sync = false;
        config.modules = vec![Arc::new(module)];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut p = Self {
            dir,
            engine,
            session,
            actor: Value::Null,
        };
        p.ok("session.open", json!({"client": "t", "actor": "agent:t"}));
        p.ok(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
        );
        let agent = json!({"profile": "ai/pup.profile.ron", "variants": ["quick"]});
        p.actor = p.ok("entity.spawn", json!({"components": {"ai.Agent": agent}}))["id"].clone();
        p.ok("sim.step", json!({"ticks": 5}));
        p
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn write(&self, text: &str) {
        std::fs::write(self.dir.path().join("ai/pup.profile.ron"), text).unwrap();
    }

    /// Lets the engine notice changed files, then plays on.
    fn notice(&mut self) {
        std::thread::sleep(Duration::from_millis(300));
        self.engine.poll(Instant::now());
        self.ok("sim.step", json!({"ticks": 5}));
    }

    fn component(&mut self, name: &str) -> Value {
        let actor = self.actor.clone();
        self.ok(
            "component.get",
            json!({"entity": actor, "component": name, "world": "play"}),
        )["value"]
            .clone()
    }

    fn walk(&mut self) -> Value {
        self.component("ai.Moves")["walk"].clone()
    }
}

#[test]
fn a_profile_loads_with_its_brain_and_inspect_says_where_settings_come_from() {
    let mut p = Project::new(AiModule::default());
    let actor = p.actor.clone();
    let seen = p.ok("ai.inspect", json!({"entity": actor}));
    assert_eq!(seen["profile"], "ai/pup.profile.ron");
    assert_eq!(seen["tree"], "ai/pup.bt.ron");
    let layer = |setting: &str| {
        let all = seen["settings"].as_array().unwrap();
        let one = all.iter().find(|s| s["setting"] == setting);
        one.unwrap_or_else(|| panic!("{setting} in {all:?}"))["layer"].clone()
    };
    assert_eq!(layer("moves.walk"), "profile");
    assert_eq!(layer("moves.run"), "variant quick");
    assert_eq!(layer("keys.stand_off"), "profile");
}

#[test]
fn an_edit_during_play_changes_actors_at_once() {
    let mut p = Project::new(AiModule::default().with_live_edits());
    assert_eq!(p.walk(), 2.0);
    let clock = p.component("ai.BtState")["time"].as_f64().unwrap();
    p.write(&PUP.replace("walk: 2.0", "walk: 4.5"));
    p.notice();
    assert_eq!(p.walk(), 4.5);
    assert!(p.component("ai.BtState")["time"].as_f64().unwrap() > clock);
    p.write("Profile(oops");
    p.notice();
    assert_eq!(p.walk(), 4.5, "a mistake changes nothing");
    p.write(&PUP.replace("ai/pup.bt.ron", "ai/other.bt.ron"));
    p.notice();
    assert_eq!(p.walk(), 2.0);
    let brain = p.component("ai.Brain");
    assert_eq!(brain["tree"], "ai/other.bt.ron", "loaded during play");
}

#[test]
fn a_shipped_game_never_looks_at_the_file_again() {
    let mut p = Project::new(AiModule::default());
    p.write(&PUP.replace("walk: 2.0", "walk: 4.5"));
    p.notice();
    assert_eq!(p.walk(), 2.0);
}

#[test]
fn profile_check_reads_the_file_and_refuses_impossible_values() {
    let mut p = Project::new(AiModule::default());
    let path = json!({"path": "ai/pup.profile.ron"});
    assert_eq!(
        p.ok("ai.profile_check", path.clone())["problems"],
        json!([])
    );
    p.write(&PUP.replace("walk: 2.0", "walk: -2.0"));
    let session = p.session;
    let error = p
        .engine
        .call(session, "ai.profile_check", path)
        .unwrap_err();
    assert!(error.message.contains("settings.moves.walk"), "{error:?}");
}

#[test]
fn profile_check_names_a_brain_whose_query_is_broken() {
    let mut p = Project::new(AiModule::default());
    let find = Spec::new(NodeKind::Task(TaskKind::FindPosition {
        query: "ai/spot.query.ron".into(),
        key: "place".into(),
    }));
    let keys = [
        ("place".to_owned(), BbType::Vec3),
        ("stand_off".to_owned(), BbType::Float),
    ];
    let tree = BehaviorTree::build(keys.into(), find).unwrap();
    let text = concordia_scene::write_document(&tree).unwrap();
    std::fs::write(p.dir.path().join("ai/pup.bt.ron"), text).unwrap();
    std::fs::write(p.dir.path().join("ai/spot.query.ron"), "PositionQuery(oops").unwrap();
    let checked = p.ok("ai.profile_check", json!({"path": "ai/pup.profile.ron"}));
    assert_eq!(checked["problems"].as_array().unwrap().len(), 1);
    let problem = checked["problems"][0]["problem"].as_str().unwrap();
    assert!(problem.contains("ai/spot.query.ron"), "{problem}");
}
