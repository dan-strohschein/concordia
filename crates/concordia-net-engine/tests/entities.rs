//! 22.3-pre-d: real entities on clients. Every side loads the same scene (the engine's own
//! `Transform` and `Parent`); scripts spawn prefabs and templates on the server.

#[path = "support/agent_d.rs"]
mod support;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use concordia_core::id::{DeterministicIdGen, EntityId, IdSource, PrefabId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::time::TickRate;
use concordia_net_engine::record::NetSession;
use concordia_net_engine::{
    NetEntity, NetOrigin, NetOwner, NetParent, NetParentLink, NetReplicated, NetSource,
};
use concordia_reflect::TypeRegistry;
use concordia_replication::NetId;
use concordia_scene::builtin::{Inactive, Name, OwnedBy, Parent, Tags, Transform, world_transform};
use concordia_scene::{
    EntityDoc, FORMAT_VERSION, PrefabDoc, PrefabLibrary, PrefabPart, PrefabSource, SpawnOrigin,
};
use concordia_script::protocol::prefab::{PrefabSpawn, SpawnTransform};
use concordia_script::protocol::{Batch, Command, ProcessorDesc, RunOutput, TickContext};
use concordia_script::{
    HostConfig, LinkedModule, ModuleDesc, ModuleSource, ScriptBackend, ScriptHost, Templates,
    TestBackend,
};
use concordia_terra::{Schedule, SimLoop, World};
use concordia_terra_sim::{Template, TemplateLibrary};
use support::{Health, Session, registry, section, transform};

const BAT: &str = "enemies/bat.prefab.ron";

fn id(n: u64) -> EntityId {
    DeterministicIdGen::new(n).next_id().unwrap()
}

/// The entities of the scene.
struct Ids {
    /// Networked by `Health`.
    crate_: EntityId,
    /// Networked by the `NetReplicated` marker.
    door: EntityId,
    /// Scenery: a transform and a parent, nothing else.
    rock: EntityId,
    /// Scenery that others are parented to, away from the origin.
    group: EntityId,
}

fn ids() -> Ids {
    Ids {
        crate_: id(101),
        door: id(102),
        rock: id(103),
        group: id(104),
    }
}

fn put(world: &mut World, entity: EntityId, name: &str, at: [f32; 3]) {
    world.spawn_with_id(entity).unwrap();
    world.insert(entity, Name(name.into())).unwrap();
    world.insert(entity, transform(at)).unwrap();
}

fn scene() -> World {
    let mut world = World::new();
    let ids = ids();
    put(&mut world, ids.crate_, "Crate", [1.0, 0.0, 0.0]);
    world.insert(ids.crate_, Health { hp: 50 }).unwrap();
    put(&mut world, ids.door, "Door", [2.0, 0.0, 0.0]);
    world.insert(ids.door, NetReplicated).unwrap();
    put(&mut world, ids.group, "Group", [0.0, 0.0, 5.0]);
    put(&mut world, ids.rock, "Rock", [3.0, 0.0, 0.0]);
    world.insert(ids.rock, Parent(ids.group)).unwrap();
    world
}

/// A bat: a networked root, a plain wing under it and a networked claw under the wing.
fn bat() -> PrefabDoc {
    let (root, wing, claw) = (id(201), id(202), id(203));
    let entity = |id: EntityId, components: Vec<(&str, Box<dyn concordia_reflect::DynReflect>)>| {
        EntityDoc::new(
            id,
            components
                .into_iter()
                .map(|(n, v)| (n.to_owned(), v))
                .collect(),
        )
    };
    PrefabDoc {
        format: FORMAT_VERSION,
        id: PrefabId::try_from(id(200).as_uuid()).unwrap(),
        name: "Bat".into(),
        root,
        entities: vec![
            entity(
                root,
                vec![
                    ("Name", Box::new(Name("Bat".into()))),
                    ("Tags", Box::new(Tags(vec!["mesh".into()]))),
                    ("Transform", Box::new(Transform::default())),
                    ("Health", Box::new(Health { hp: 10 })),
                ],
            ),
            entity(
                wing,
                vec![
                    ("Name", Box::new(Name("Wing".into()))),
                    ("Transform", Box::new(transform([0.0, 1.0, 0.0]))),
                    ("Parent", Box::new(Parent(root))),
                ],
            ),
            entity(
                claw,
                vec![
                    ("Name", Box::new(Name("Claw".into()))),
                    ("Transform", Box::new(transform([0.0, 0.0, 1.0]))),
                    ("Parent", Box::new(Parent(wing))),
                    ("Health", Box::new(Health { hp: 3 })),
                ],
            ),
        ],
    }
}

/// Serves the bat and nothing else.
struct OnlyBats;

impl PrefabSource for OnlyBats {
    fn prefab(&self, reference: &str) -> Result<Arc<PrefabDoc>, String> {
        match reference {
            BAT => Ok(Arc::new(bat())),
            other => Err(format!("no prefab {other:?}")),
        }
    }
}

fn templates(registry: &TypeRegistry) -> Templates {
    let slime = Template::new(
        "slime",
        "A slime.",
        [
            ("Name", serde_json::json!("Slime")),
            (
                "Transform",
                serde_json::to_value(Transform::default()).unwrap(),
            ),
            ("Health", serde_json::json!({"hp": 4})),
        ],
    );
    BTreeMap::from([(
        "slime".to_owned(),
        Arc::new(slime.compile(registry).unwrap()),
    )])
}

/// A script that records whatever commands the test hands it.
#[derive(Default)]
struct Orders(Mutex<Vec<Command>>);

impl LinkedModule for Orders {
    fn describe(&self) -> Result<ModuleDesc, String> {
        Ok(ModuleDesc {
            name: "orders".into(),
            processors: vec![ProcessorDesc {
                name: "orders.run".into(),
                ..ProcessorDesc::default()
            }],
            ..ModuleDesc::default()
        })
    }

    fn run(
        &self,
        _: &str,
        _: TickContext,
        _: &Batch,
        _: &mut dyn FnMut(&str),
    ) -> Result<RunOutput, String> {
        Ok(RunOutput {
            writes: Vec::new(),
            commands: std::mem::take(&mut *self.0.lock().unwrap()),
        })
    }
}

/// A session whose server world also runs a script.
struct Game {
    session: Session,
    orders: Arc<Orders>,
    sim: SimLoop,
    jobs: JobSystem,
}

impl Game {
    fn new(radius: f32) -> Self {
        Self::before_joining(radius, |_| {})
    }

    /// `change` edits the server's world after it loaded the scene, before any client joins.
    fn before_joining(radius: f32, change: impl FnOnce(&mut World)) -> Self {
        let mut registry = registry();
        let orders = Arc::new(Orders::default());
        let module = TestBackend::new()
            .link_value("orders", Arc::clone(&orders) as Arc<dyn LinkedModule>)
            .load(&ModuleSource::Linked("orders".into()))
            .unwrap();
        let host = ScriptHost::load(module, &mut registry, HostConfig { session_seed: 1 }).unwrap();
        let templates = templates(&registry);
        let mut schedule = Schedule::new();
        for p in host.processors(&registry, &templates).unwrap() {
            schedule.add_processor(p);
        }
        let mut world = scene();
        world.insert_resource(PrefabLibrary(Some(Arc::new(OnlyBats))));
        world.insert_resource(TemplateLibrary(Arc::new(templates)));
        let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut World::new()).unwrap();
        let session = Session::in_scene(section(radius, 0), &registry, &world, 1, change);
        Self {
            session,
            orders,
            sim,
            jobs: JobSystem::new(NonZeroUsize::MIN).unwrap(),
        }
    }

    /// Runs `commands` on the server as a script; returns the entities that appeared.
    fn script(&mut self, commands: Vec<Command>) -> Vec<EntityId> {
        let before = self.session.world.entity_ids_sorted();
        *self.orders.0.lock().unwrap() = commands;
        self.sim.step(&mut self.session.world, &self.jobs, 1);
        let mut after = self.session.world.entity_ids_sorted();
        after.retain(|e| !before.contains(e));
        after
    }

    fn spawn_bat(&mut self, at: [f32; 3]) -> Vec<EntityId> {
        let root = concordia_script::protocol::Target::Pending(0);
        let spawn = PrefabSpawn {
            transform: Some(SpawnTransform::at(Vec3::from_array(at))),
            ..PrefabSpawn::new(root, BAT)
        };
        self.script(vec![
            Command::Spawn(Vec::new()),
            Command::SpawnPrefab(Box::new(spawn)),
        ])
    }

    fn sync(&mut self) {
        self.session.ticks(4);
    }

    fn server(&mut self) -> &mut World {
        &mut self.session.world
    }

    fn client(&mut self) -> &mut World {
        &mut self.session.clients[0].world
    }

    /// The client's entity for the server's `entity`.
    fn local(&self, entity: EntityId) -> Option<EntityId> {
        let net = self.session.server.map().net(entity)?;
        self.session.clients[0].entity(net)
    }
}

fn named(world: &World, name: &str) -> Vec<EntityId> {
    world
        .iter::<Name>()
        .filter(|(_, n)| n.0 == name)
        .map(|(e, _)| e)
        .collect()
}

fn only(world: &World, name: &str) -> EntityId {
    let found = named(world, name);
    assert_eq!(found.len(), 1, "one {name}: {found:?}");
    found[0]
}

fn place(world: &World, entity: EntityId) -> Vec3 {
    world_transform(world, entity).unwrap().w_axis.truncate()
}

#[test]
fn a_moving_entity_moves_on_the_client() {
    let mut g = Game::new(100.0);
    let ids = ids();
    for (tick, entity) in [ids.crate_, ids.door].into_iter().enumerate() {
        let to = Transform {
            translation: Vec3::new(1.234_567, 0.1, 4.0 + tick as f32),
            rotation: Quat::from_rotation_y(0.7),
            scale: Vec3::new(1.0, 2.0, 3.0),
        };
        g.server().insert(entity, to).unwrap();
        g.sync();
        let got = *g.client().get::<Transform>(entity).unwrap();
        assert_eq!(got.translation, to.translation, "translation is exact");
        assert_eq!(got.scale, to.scale, "scale is exact");
        assert!(
            got.rotation.angle_between(to.rotation) < 1e-3,
            "{:?} is not near {:?}",
            got.rotation,
            to.rotation
        );
    }
}

#[test]
fn a_transform_no_rule_can_carry_holds_back_only_itself() {
    let mut g = Game::new(100.0);
    let ids = ids();
    let broken = Transform {
        rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
        ..transform([1.0, 0.0, 0.0])
    };
    g.server().insert(ids.crate_, broken).unwrap();
    g.server()
        .insert(ids.door, transform([9.0, 0.0, 0.0]))
        .unwrap();
    g.sync();
    assert_eq!(place(g.client(), ids.door).x, 9.0);
    let kept = g.client().get::<Transform>(ids.crate_).unwrap().rotation;
    assert_eq!(kept, Quat::IDENTITY, "the last good rotation stays");
}

#[test]
fn scenery_is_not_replicated() {
    let mut g = Game::new(100.0);
    let ids = ids();
    for entity in [ids.rock, ids.group] {
        assert!(g.session.server.map().net(entity).is_none());
        g.server()
            .insert(entity, transform([0.0, 9.0, 0.0]))
            .unwrap();
    }
    g.sync();
    assert_eq!(g.session.server.map().len(), 2, "the crate and the door");
    let client = g.client();
    assert_eq!(
        client.get::<Transform>(ids.rock).unwrap().translation.y,
        0.0
    );
    assert!(client.get::<Inactive>(ids.rock).is_none(), "scenery stays");
}

#[test]
fn a_scene_entity_is_linked_not_duplicated() {
    let mut g = Game::new(100.0);
    let ids = ids();
    g.sync();
    assert_eq!(g.local(ids.crate_), Some(ids.crate_));
    assert_eq!(g.local(ids.door), Some(ids.door));
    let client = g.client();
    let mut there = client.entity_ids_sorted();
    // The client's own session entity (`NetConnection`) is no part of the scene.
    there.retain(|e| client.get::<NetSession>(*e).is_none());
    assert_eq!(there.len(), 4, "the scene and no more");
    assert_eq!(only(client, "Crate"), ids.crate_);
}

#[test]
fn a_prefab_spawned_in_play_arrives_whole() {
    let mut g = Game::new(100.0);
    let spawned = g.spawn_bat([4.0, 0.0, 0.0]);
    assert_eq!(spawned.len(), 3);
    g.sync();
    let bat = only(g.server(), "Bat");
    let claw = only(g.server(), "Claw");
    let client_bat = only(g.client(), "Bat");
    let client_claw = only(g.client(), "Claw");
    assert_eq!(g.local(bat), Some(client_bat));
    assert_eq!(g.local(claw), Some(client_claw), "inner entities match up");
    let client = g.client();
    assert!(
        client.get::<Tags>(client_bat).unwrap().has("mesh"),
        "unreplicated parts too"
    );
    let wing = only(client, "Wing");
    assert_eq!(client.get::<Parent>(wing), Some(&Parent(client_bat)));
    assert_eq!(client.get::<Parent>(client_claw), Some(&Parent(wing)));
    assert_eq!(place(client, client_claw), Vec3::new(4.0, 1.0, 1.0));

    // A second one is its own instance, and one going takes only its own parts.
    g.spawn_bat([8.0, 0.0, 0.0]);
    g.sync();
    assert_eq!(named(g.client(), "Wing").len(), 2);
    for e in spawned {
        g.server().despawn(e).unwrap();
    }
    g.sync();
    assert!(!g.client().contains(client_bat) && !g.client().contains(wing));
    let left = only(g.client(), "Claw");
    assert_eq!(place(g.client(), left), Vec3::new(8.0, 1.0, 1.0));
}

#[test]
fn part_of_a_prefab_can_go_while_the_rest_stays() {
    let mut g = Game::new(100.0);
    g.spawn_bat([4.0, 0.0, 0.0]);
    g.sync();
    let claw = only(g.server(), "Claw");
    let local = g.local(claw).unwrap();
    g.server().despawn(claw).unwrap();
    g.sync();
    assert!(g.client().get::<Inactive>(local).is_some());
    let bat = only(g.client(), "Bat");
    assert!(g.client().get::<Inactive>(bat).is_none());
}

#[test]
fn a_template_spawned_in_play_arrives_whole() {
    let mut g = Game::new(100.0);
    let spawned = g.script(vec![Command::SpawnTemplate("slime".into())]);
    g.sync();
    let slime = only(g.client(), "Slime");
    assert_eq!(g.local(spawned[0]), Some(slime));
    g.server().despawn(spawned[0]).unwrap();
    g.sync();
    assert!(!g.client().contains(slime));
}

#[test]
fn what_a_client_hangs_on_an_entity_goes_with_it() {
    let mut g = Game::new(100.0);
    let spawned = g.script(vec![Command::SpawnTemplate("slime".into())]);
    g.sync();
    let slime = only(g.client(), "Slime");
    // As a client-only system does: a shape, and a part on that.
    let (shape, part) = (id(901), id(902));
    let client = g.client();
    for (entity, parent) in [(shape, slime), (part, shape)] {
        client.spawn_with_id(entity).unwrap();
        client.insert(entity, Parent(parent)).unwrap();
    }
    g.server().despawn(spawned[0]).unwrap();
    g.sync();
    for entity in [slime, shape, part] {
        assert!(!g.client().contains(entity), "{entity} is gone");
    }
}

#[test]
fn a_scene_entity_leaving_relevance_comes_back_whole() {
    let mut g = Game::new(10.0);
    let ids = ids();
    let player = g.session.clients[0].player();
    let viewer = g.session.spawn_player(player, [0.0; 3]);
    // Owned, not parented: `Inactive` doesn't reach it through the hierarchy.
    let body = ids.rock;
    g.client().insert(body, OwnedBy(ids.crate_)).unwrap();
    g.sync();
    assert!(g.client().get::<NetEntity>(ids.crate_).is_some());

    g.session.move_to(viewer, [500.0, 0.0, 0.0]);
    g.sync();
    let client = g.client();
    for e in [ids.crate_, ids.door, body] {
        assert!(
            client.get::<Inactive>(e).is_some(),
            "{e} is put away, not lost"
        );
    }
    assert!(client.get::<NetEntity>(ids.crate_).is_none());

    g.session.set_hp(ids.crate_, 7);
    g.session.move_to(viewer, [0.0; 3]);
    g.sync();
    assert_eq!(g.local(ids.crate_), Some(ids.crate_));
    let client = g.client();
    for e in [ids.crate_, ids.door, body] {
        assert!(client.get::<Inactive>(e).is_none(), "{e} is back");
    }
    assert_eq!(client.get::<Health>(ids.crate_).unwrap().hp, 7);
    assert_eq!(only(client, "Crate"), ids.crate_);

    g.server().despawn(ids.crate_).unwrap();
    g.sync();
    assert!(g.client().get::<Inactive>(ids.crate_).is_some());
}

#[test]
fn a_scene_entity_gone_before_the_join_is_inactive_after_it() {
    let ids = ids();
    let mut g = Game::before_joining(100.0, |world| world.despawn(ids.crate_).unwrap());
    let client = g.client();
    assert!(client.get::<Inactive>(ids.crate_).is_some());
    for e in [ids.rock, ids.group] {
        assert!(client.get::<Inactive>(e).is_none(), "scenery stays");
    }
    g.sync();
    assert!(g.client().get::<Inactive>(ids.door).is_none());
}

#[test]
fn a_child_follows_its_replicated_parent() {
    let mut g = Game::new(100.0);
    let ids = ids();
    // The child's network id is the lower one, so it arrives first.
    let child = g.session.spawn([0.0, 1.0, 0.0], 1);
    g.session.tick();
    let parent = g.session.spawn([5.0, 0.0, 0.0], 2);
    g.server().insert(child, Parent(parent)).unwrap();
    g.sync();
    let (local_child, local_parent) = (g.local(child).unwrap(), g.local(parent).unwrap());
    assert_ne!(local_parent, parent, "ids differ between sides");
    assert_eq!(
        g.client().get::<Parent>(local_child),
        Some(&Parent(local_parent))
    );
    g.session.move_to(parent, [6.0, 0.0, 0.0]);
    g.sync();
    assert_eq!(place(g.client(), local_child), Vec3::new(6.0, 1.0, 0.0));

    // Swapped, under scenery, and let go.
    g.server().remove::<Parent>(child).unwrap();
    g.server().insert(parent, Parent(child)).unwrap();
    g.sync();
    assert!(g.client().get::<Parent>(local_child).is_none());
    assert_eq!(
        g.client().get::<Parent>(local_parent),
        Some(&Parent(local_child))
    );
    // And back: the child comes first, while its new parent still hangs under it.
    g.server().remove::<Parent>(parent).unwrap();
    g.server().insert(child, Parent(parent)).unwrap();
    g.sync();
    assert_eq!(
        g.client().get::<Parent>(local_child),
        Some(&Parent(local_parent))
    );
    g.server().insert(child, Parent(ids.group)).unwrap();
    g.sync();
    assert_eq!(
        g.client().get::<Parent>(local_child),
        Some(&Parent(ids.group))
    );
}

#[test]
fn a_child_waits_for_a_parent_that_arrives_later() {
    let mut g = Game::new(100.0);
    let child = g.session.spawn([0.0, 1.0, 0.0], 1);
    // A parent the client has not heard of: the link names the next network id.
    g.session.tick();
    let next = NetId(g.session.net(child).0 + 1);
    g.sync();
    let local = g.local(child).unwrap();
    let link = NetParentLink::Networked(next.0);
    g.client().insert(local, NetParent { link }).unwrap();
    g.session.set_hp(child, 2);
    g.sync();
    assert!(g.client().get::<Parent>(local).is_none());
    let parent = g.session.spawn([5.0, 0.0, 0.0], 2);
    g.sync();
    assert_eq!(g.session.net(parent), next);
    let expected = Parent(g.local(parent).unwrap());
    assert_eq!(g.client().get::<Parent>(local), Some(&expected));
}

#[test]
fn a_bad_origin_falls_back_to_a_bare_entity() {
    let mut g = Game::new(100.0);
    let ids = ids();
    let part = |prefab: &str, node: EntityId| {
        NetSource::Spawned(SpawnOrigin::Prefab(PrefabPart {
            prefab: prefab.into(),
            instance: id(900),
            node,
            at: None,
        }))
    };
    let nan = NetSource::Spawned(SpawnOrigin::Prefab(PrefabPart {
        prefab: BAT.into(),
        instance: id(901),
        node: id(201),
        at: Some(transform([f32::NAN, 0.0, 0.0])),
    }));
    let bad = [
        NetSource::Scene(id(999)),
        NetSource::Scene(ids.crate_),
        part("no/such.prefab.ron", id(201)),
        part("../../etc/passwd.prefab.ron", id(201)),
        part("", id(201)),
        part(BAT, id(999)),
        nan,
        NetSource::Spawned(SpawnOrigin::Template("dragon".into())),
    ];
    let before = g.client().entity_ids_sorted().len();
    let count = bad.len();
    for (hp, from) in (1000..).zip(bad) {
        // Out of sight while the server tags its real origin; the bad one replaces that.
        let entity = g.session.spawn([1000.0, 0.0, 0.0], hp);
        g.sync();
        assert!(g.local(entity).is_none());
        g.server()
            .insert(entity, NetOrigin { from: from.clone() })
            .unwrap();
        g.session.move_to(entity, [1.0, 0.0, 0.0]);
        g.sync();
        let local = g
            .local(entity)
            .unwrap_or_else(|| panic!("{from:?} still arrives"));
        assert_ne!(local, ids.crate_, "{from:?}");
        assert_eq!(g.client().get::<Health>(local).unwrap().hp, hp);
        assert!(g.client().get::<Name>(local).is_none(), "bare: {from:?}");
    }
    let client = g.client();
    assert_eq!(
        client.entity_ids_sorted().len(),
        before + count,
        "nothing half-made"
    );
    assert_eq!(client.get::<Health>(ids.crate_).unwrap().hp, 50);
}

#[test]
fn an_owner_on_scenery_enrols_it() {
    let mut g = Game::new(100.0);
    let ids = ids();
    g.server().insert(ids.rock, NetOwner { player: 9 }).unwrap();
    g.sync();
    assert_eq!(g.local(ids.rock), Some(ids.rock));
    assert_eq!(g.client().get::<Parent>(ids.rock), Some(&Parent(ids.group)));
}
