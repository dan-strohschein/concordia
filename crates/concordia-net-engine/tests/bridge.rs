//! 22.2a: the Terra replication bridge. Property table, `TerraSource`, network ids, client apply
//! and the presentation check, server to client through wave 1's replicator (bit-packed values).

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::time::{Tick, TickRate};
use concordia_net_engine::bridge::{
    NetIdCounter, PropertyTable, TerraSource, apply_to_world, assign_net_ids, check_presentation,
};
use concordia_net_engine::relevance::{replica_for, replicator_for};
use concordia_net_engine::{NetEngineError, NetEntity, NetMap, NetOwner, NetSection};
use concordia_net_wire::Quantize;
use concordia_reflect::{
    DynamicValue, NetQuantize, Reflect, Replicated, ShapeDesc, TypeDesc, TypeInfo, TypeRegistry,
};
use concordia_replication::snapshot::{ClientReplica, Replicator};
use concordia_replication::{
    Budget, ConnectionId, PropertyCondition, Relevance, ReplicatedEntity, ReplicationSource,
};
use concordia_scene::builtin::Transform;
use concordia_terra::{SimClock, World, register_component, register_dynamic_component};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Replicated `hp` and quantized `frac`, an unmarked `secret`, and a string (arena) `label`.
#[derive(Debug, Clone, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Health {
    #[reflect(replicated)]
    hp: f32,
    secret: u32,
    #[reflect(replicated(range(min = 0.0, max = 1.0, bits = 8)))]
    frac: f32,
    #[reflect(replicated)]
    label: String,
}

/// Only the owner sees `gold`.
#[derive(Debug, Clone, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Purse {
    #[reflect(replicated(owner_only))]
    gold: u32,
}

/// Not replicated at all.
#[derive(Debug, Clone, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Local {
    value: u32,
}

/// A guest-side script component, described the way a module describes it.
#[derive(Debug, Clone, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Shield {
    #[reflect(replicated)]
    strength: f32,
    #[reflect(replicated(skip_owner))]
    regen: f32,
    cooldown: f32,
}

/// Gets presentation-only status at runtime.
#[derive(Debug, Clone, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Glow {
    #[reflect(replicated)]
    level: f32,
}

struct Everyone;

impl Relevance for Everyone {
    fn is_relevant(&self, _: ConnectionId, _: [f32; 3], _: &ReplicatedEntity) -> bool {
        true
    }
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn registry() -> TypeRegistry {
    let mut r = TypeRegistry::new();
    concordia_net_engine::register_types(&mut r).unwrap();
    register_component::<Health>(&mut r).unwrap();
    register_component::<Purse>(&mut r).unwrap();
    register_component::<Local>(&mut r).unwrap();
    register_component::<Transform>(&mut r).unwrap();
    r
}

/// A copy of `T`'s description named `name`, optionally presentation-only.
fn desc_of<T: Reflect>(name: &str, presentation: bool) -> TypeDesc {
    let mut desc = T::type_info().to_desc();
    desc.name = name.to_owned();
    desc.presentation = presentation;
    desc
}

/// One server, one client connection with its own world.
struct Session {
    table: PropertyTable,
    server: World,
    server_map: NetMap,
    replicator: Replicator,
    clients: Vec<Client>,
}

struct Client {
    connection: ConnectionId,
    world: World,
    map: NetMap,
    replica: ClientReplica,
}

impl Session {
    fn new(table: PropertyTable, players: &[u32]) -> Self {
        let mut replicator = replicator_for(&NetSection::default(), &table).unwrap();
        let clients = players
            .iter()
            .map(|&p| {
                let connection = ConnectionId(p);
                replicator
                    .add_connection(connection, Budget::new(16 * 1024).unwrap(), [0.0; 3])
                    .unwrap();
                Client {
                    connection,
                    world: World::new(),
                    map: NetMap::default(),
                    replica: replica_for(&table).unwrap(),
                }
            })
            .collect();
        Self {
            table,
            server: World::new(),
            server_map: NetMap::default(),
            replicator,
            clients,
        }
    }

    /// Assigns ids, sends one packet to every client, acknowledges it and applies it.
    fn sync(&mut self) -> Result<(), NetEngineError> {
        assign_net_ids(&mut self.server, &self.table, &mut self.server_map)?;
        let source = TerraSource {
            world: &self.server,
            table: &self.table,
            map: &self.server_map,
        };
        for client in &mut self.clients {
            let packet = self
                .replicator
                .build_packet(client.connection, &source, &Everyone)?;
            let applied = client.replica.apply(&packet)?;
            for ack in client.replica.take_acks() {
                self.replicator.ack(client.connection, ack)?;
            }
            apply_to_world(
                &mut client.world,
                &self.table,
                &client.replica,
                &applied,
                &mut client.map,
            )?;
        }
        Ok(())
    }

    fn client(&self, i: usize) -> &Client {
        &self.clients[i]
    }
}

impl Client {
    /// The local entity for the server's `entity`.
    fn local(&self, server_map: &NetMap, entity: EntityId) -> EntityId {
        let net = server_map.net(entity).expect("server entity has a net id");
        self.map.entity(net).expect("client linked the entity")
    }
}

fn spawn(world: &mut World, seed: u64) -> EntityId {
    world.spawn(&mut DeterministicIdGen::new(seed)).unwrap()
}

fn health(hp: f32, frac: f32, label: &str) -> Health {
    Health {
        hp,
        secret: 99,
        frac,
        label: label.into(),
    }
}

#[test]
fn a_marked_field_replicates_and_an_unmarked_one_does_not() -> TestResult {
    let mut s = Session::new(PropertyTable::build(&registry())?, &[1]);
    let e = spawn(&mut s.server, 1);
    s.server.insert(e, health(5.0, 0.3, "hi"))?;
    s.server.insert(e, Local { value: 7 })?;
    s.sync()?;

    let c = s.client(0);
    let local = c.local(&s.server_map, e);
    let got = c.world.get::<Health>(local).expect("Health replicated");
    assert_eq!(got.hp, 5.0);
    assert_eq!(got.label, "hi");
    assert_eq!(got.secret, 0, "unmarked fields stay at their default");
    let step = Quantize::Range {
        min: 0.0,
        max: 1.0,
        bits: 8,
    }
    .max_error()?;
    assert!((got.frac - 0.3).abs() <= step + 1e-6, "frac {}", got.frac);
    assert!(
        c.world.get::<Local>(local).is_none(),
        "unreplicated components stay on the server"
    );
    assert_eq!(c.world.get::<NetEntity>(local).map(|n| n.id), Some(0));

    s.server.get_mut::<Health>(e).unwrap().hp = 8.0;
    s.server.get_mut::<Health>(e).unwrap().secret = 1234;
    s.sync()?;
    let c = s.client(0);
    let got = c.world.get::<Health>(c.local(&s.server_map, e)).unwrap();
    assert_eq!(got.hp, 8.0);
    assert_eq!(got.secret, 0);
    Ok(())
}

#[test]
fn presentation_components_cannot_be_replicated() -> TestResult {
    // A runtime-described (script) type that says it is presentation-only.
    let mut reg = registry();
    register_dynamic_component(&mut reg, &desc_of::<Glow>("ScriptGlow", true))?;
    let err = PropertyTable::build(&reg).unwrap_err();
    assert!(matches!(err, NetEngineError::Marks(_)), "{err}");
    assert!(err.to_string().contains("ScriptGlow.level"), "{err}");
    assert!(check_presentation(&reg, &World::new()).is_err());

    // A Rust type the world declares presentation-only.
    let mut reg = registry();
    register_component::<Glow>(&mut reg)?;
    let mut world = World::new();
    check_presentation(&reg, &world)?;
    world.register_presentation::<Glow>();
    let err = check_presentation(&reg, &world).unwrap_err();
    assert!(err.to_string().contains("Glow.level"), "{err}");
    Ok(())
}

#[test]
fn script_components_replicate() -> TestResult {
    let module = concordia_script::ModuleDesc {
        name: "shields".into(),
        version: 1,
        components: vec![concordia_script_guest::describe_type::<Shield>()],
        ..Default::default()
    };
    // The description crosses the guest boundary as JSON.
    let module: concordia_script::ModuleDesc =
        serde_json::from_str(&serde_json::to_string(&module)?)?;
    let build = || -> Result<TypeRegistry, Box<dyn std::error::Error>> {
        let mut reg = TypeRegistry::new();
        concordia_net_engine::register_types(&mut reg)?;
        concordia_script::register_module(&mut reg, &module)?;
        Ok(reg)
    };
    let (server_reg, client_reg) = (build()?, build()?);
    let table = PropertyTable::build(&server_reg)?;
    let fields: Vec<(&str, &str, PropertyCondition)> = table
        .properties()
        .iter()
        .map(|p| (p.component, p.field, p.condition))
        .collect();
    assert_eq!(
        fields,
        [
            ("NetOrigin", "from", PropertyCondition::InitialOnly),
            ("NetOwner", "player", PropertyCondition::All),
            ("NetParent", "link", PropertyCondition::All),
            ("NetPredicted", "on", PropertyCondition::OwnerOnly),
            ("PredictedActions", "newest", PropertyCondition::OwnerOnly),
            ("PredictedActions", "earlier", PropertyCondition::OwnerOnly),
            ("Shield", "strength", PropertyCondition::All),
            ("Shield", "regen", PropertyCondition::SkipOwner),
        ]
    );
    assert_eq!(
        PropertyTable::build(&client_reg)?.len(),
        table.len(),
        "server and client build the same table"
    );

    let info = server_reg.get_by_name("Shield").unwrap().info();
    let mut s = Session::new(table, &[1]);
    let e = spawn(&mut s.server, 2);
    let value = json!({"strength": 3.5, "regen": 0.25, "cooldown": 9.0});
    s.server
        .insert_dynamic(e, DynamicValue::from_json(info, value)?)?;
    s.sync()?;
    let c = s.client(0);
    let got = c.world.get_json(c.local(&s.server_map, e), "Shield")?;
    assert_eq!(got["strength"], 3.5);
    assert_eq!(got["regen"], 0.25);
    assert_eq!(got["cooldown"], 0.0, "unmarked script fields stay default");
    Ok(())
}

#[test]
fn property_ids_follow_component_name_then_field_order() -> TestResult {
    let mut forward = registry();
    register_dynamic_component(&mut forward, &desc_of::<Glow>("Aura", false))?;
    let mut backward = TypeRegistry::new();
    register_dynamic_component(&mut backward, &desc_of::<Glow>("Aura", false))?;
    register_component::<Transform>(&mut backward)?;
    register_component::<Purse>(&mut backward)?;
    register_component::<Local>(&mut backward)?;
    register_component::<Health>(&mut backward)?;
    concordia_net_engine::register_types(&mut backward)?;

    let names = |t: &PropertyTable| -> Vec<(u16, String)> {
        t.properties()
            .iter()
            .map(|p| (p.id.0, format!("{}.{}", p.component, p.field)))
            .collect()
    };
    let a = PropertyTable::build(&forward)?;
    let b = PropertyTable::build(&backward)?;
    assert_eq!(names(&a), names(&b));
    assert_eq!(
        names(&a).into_iter().map(|(_, n)| n).collect::<Vec<_>>(),
        [
            "Aura.level",
            "Health.hp",
            "Health.frac",
            "Health.label",
            "NetOrigin.from",
            "NetOwner.player",
            "NetParent.link",
            "NetPredicted.on",
            "PredictedActions.newest",
            "PredictedActions.earlier",
            "Purse.gold",
            "Transform.translation",
            "Transform.rotation",
            "Transform.scale",
        ]
    );
    assert_eq!(
        a.component_names().collect::<Vec<_>>(),
        [
            "Aura",
            "Health",
            "NetOrigin",
            "NetOwner",
            "NetParent",
            "NetPredicted",
            "PredictedActions",
            "Purse",
            "Transform"
        ],
        "components without replicated fields are left out"
    );
    let ids: Vec<u16> = a.rules().map(|(id, _)| id.0).collect();
    assert_eq!(ids, (0..14).collect::<Vec<u16>>());
    Ok(())
}

#[test]
fn marks_map_to_replication_conditions_and_wire_rules() -> TestResult {
    let table = PropertyTable::build(&registry())?;
    let find = |name: &str| {
        *table
            .properties()
            .iter()
            .find(|p| format!("{}.{}", p.component, p.field) == name)
            .unwrap()
    };
    assert_eq!(find("Purse.gold").condition, PropertyCondition::OwnerOnly);
    assert_eq!(find("Health.hp").quantize, Quantize::Exact);
    assert_eq!(
        find("Health.frac").quantize,
        Quantize::Range {
            min: 0.0,
            max: 1.0,
            bits: 8
        }
    );
    assert_eq!(table.property(find("Purse.gold").id).unwrap().field, "gold");
    assert!(
        table
            .property(concordia_replication::PropertyId(999))
            .is_none()
    );
    Ok(())
}

/// `T`'s description with field `field` given `quantize`.
fn with_rule<T: Reflect>(name: &str, field: &str, quantize: NetQuantize) -> TypeDesc {
    let mut desc = desc_of::<T>(name, false);
    let ShapeDesc::Struct { fields, .. } = &mut desc.shape else {
        panic!("a struct");
    };
    let f = fields.iter_mut().find(|f| f.name == field).unwrap();
    f.replicated = Some(Replicated {
        quantize,
        ..Replicated::default()
    });
    desc
}

#[test]
fn a_quantize_rule_the_field_cannot_take_is_refused() -> TestResult {
    let range = NetQuantize::Range {
        min: 0.0,
        max: 10.0,
        bits: 8,
    };
    for (name, field, rule) in [
        ("RangedString", "label", range),
        ("RangedInt", "secret", range),
        ("RotatedFloat", "hp", NetQuantize::Rotation { bits: 12 }),
    ] {
        let mut reg = TypeRegistry::new();
        register_dynamic_component(&mut reg, &with_rule::<Health>(name, field, rule))?;
        let err = PropertyTable::build(&reg).unwrap_err();
        assert!(matches!(err, NetEngineError::Marks(_)), "{err}");
        assert!(
            err.to_string().contains(&format!("{name}.{field}")),
            "{err}"
        );
    }
    let mut reg = TypeRegistry::new();
    register_dynamic_component(
        &mut reg,
        &with_rule::<Health>("UnitFloat", "hp", NetQuantize::Unit { bits: 10 }),
    )?;
    PropertyTable::build(&reg)?;
    Ok(())
}

#[test]
fn net_ids_are_monotonic_and_never_reused() -> TestResult {
    let table = PropertyTable::build(&registry())?;
    let mut world = World::new();
    let mut map = NetMap::default();
    let mut ids = DeterministicIdGen::new(3);
    let a = world.spawn(&mut ids)?;
    let b = world.spawn(&mut ids)?;
    let plain = world.spawn(&mut ids)?;
    world.insert(a, health(1.0, 0.0, ""))?;
    world.insert(b, NetOwner { player: 2 })?;
    world.insert(plain, Local { value: 1 })?;
    assign_net_ids(&mut world, &table, &mut map)?;
    assert_eq!(world.get::<NetEntity>(a).map(|n| n.id), Some(0));
    assert_eq!(world.get::<NetEntity>(b).map(|n| n.id), Some(1));
    assert!(
        world.get::<NetEntity>(plain).is_none(),
        "nothing to replicate"
    );
    assert_eq!(map.len(), 2);

    world.despawn(a)?;
    let c = world.spawn(&mut ids)?;
    world.insert(c, Purse { gold: 1 })?;
    assign_net_ids(&mut world, &table, &mut map)?;
    assert_eq!(
        map.entity(concordia_replication::NetId(0)),
        None,
        "despawned ids leave"
    );
    assert_eq!(
        world.get::<NetEntity>(c).map(|n| n.id),
        Some(2),
        "0 is never reused"
    );
    assert_eq!(
        world.resource::<NetIdCounter>().map(NetIdCounter::peek),
        Some(3)
    );

    // Idempotent once everything has an id.
    assign_net_ids(&mut world, &table, &mut map)?;
    assert_eq!(map.len(), 2);
    assert_eq!(
        world.resource::<NetIdCounter>().map(NetIdCounter::peek),
        Some(3)
    );
    Ok(())
}

#[test]
fn clashing_net_entity_ids_get_fresh_ones() -> TestResult {
    let table = PropertyTable::build(&registry())?;
    let mut world = World::new();
    let mut map = NetMap::default();
    let mut ids = DeterministicIdGen::new(4);
    let first = world.spawn(&mut ids)?;
    let copy = world.spawn(&mut ids)?;
    for e in [first, copy] {
        world.insert(e, NetEntity { id: 5 })?;
        world.insert(e, health(1.0, 0.0, ""))?;
    }
    assign_net_ids(&mut world, &table, &mut map)?;
    assert_eq!(world.get::<NetEntity>(first).map(|n| n.id), Some(5));
    let fresh = world.get::<NetEntity>(copy).unwrap().id;
    assert!(fresh > 5, "the clash got {fresh}");
    assert_eq!(map.entity(concordia_replication::NetId(fresh)), Some(copy));
    assert_eq!(map.len(), 2);
    Ok(())
}

#[test]
fn source_reports_owner_position_tick_and_archetype() -> TestResult {
    let table = PropertyTable::build(&registry())?;
    let mut world = World::new();
    let mut clock = SimClock::new(TickRate::HZ_60);
    clock.tick = Tick(42);
    world.insert_resource(clock);
    let mut map = NetMap::default();
    let e = spawn(&mut world, 5);
    world.insert(e, NetOwner { player: 3 })?;
    world.insert(e, Purse { gold: 4 })?;
    world.insert(
        e,
        Transform {
            translation: [1.0, 2.0, 3.0].into(),
            ..Transform::default()
        },
    )?;
    let bare = spawn(&mut world, 6);
    world.insert(bare, health(1.0, 0.0, ""))?;
    assign_net_ids(&mut world, &table, &mut map)?;
    let source = TerraSource {
        world: &world,
        table: &table,
        map: &map,
    };
    assert_eq!(source.tick(), 42);
    let entities = source.entities();
    assert_eq!(entities.len(), 2);
    assert!(
        entities.windows(2).all(|w| w[0].id < w[1].id),
        "NetId order"
    );
    let owned = entities.iter().find(|r| Some(r.id) == map.net(e)).unwrap();
    assert_eq!(owned.owner, Some(ConnectionId(3)));
    assert_eq!(owned.position, [1.0, 2.0, 3.0]);
    assert_eq!(
        table.archetype_names(&owned.archetype)?,
        ["NetOwner", "Purse", "Transform"]
    );
    let ids: Vec<u16> = owned.properties.iter().map(|p| p.id.0).collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "PropertyId order");
    let other = entities
        .iter()
        .find(|r| Some(r.id) == map.net(bare))
        .unwrap();
    assert_eq!(other.owner, None);
    assert_eq!(other.position, [0.0; 3]);
    Ok(())
}

#[test]
fn changed_ticks_follow_writes_to_their_component() -> TestResult {
    let table = PropertyTable::build(&registry())?;
    let mut world = World::new();
    let mut map = NetMap::default();
    let e = spawn(&mut world, 7);
    world.insert(e, health(1.0, 0.0, ""))?;
    world.insert(e, NetOwner { player: 1 })?;
    assign_net_ids(&mut world, &table, &mut map)?;
    let ticks = |world: &World, map: &NetMap| -> Vec<(String, u64)> {
        let source = TerraSource {
            world,
            table: &table,
            map,
        };
        let entity = source.entities().remove(0);
        entity
            .properties
            .iter()
            .map(|p| {
                let prop = table.property(p.id).unwrap();
                (prop.component.to_owned(), p.changed_tick)
            })
            .collect()
    };
    let tick_of = |all: &[(String, u64)], c: &str| all.iter().find(|(n, _)| n == c).unwrap().1;
    let before = ticks(&world, &map);
    world
        .query::<&mut NetOwner>()?
        .for_each(&mut world, |_, o| o.player = 2);
    let after_query = ticks(&world, &map);
    assert!(tick_of(&after_query, "NetOwner") > tick_of(&before, "NetOwner"));
    assert_eq!(tick_of(&after_query, "Health"), tick_of(&before, "Health"));
    world.get_mut::<Health>(e).unwrap().hp = 2.0;
    let after_write = ticks(&world, &map);
    assert!(tick_of(&after_write, "Health") > tick_of(&after_query, "Health"));
    Ok(())
}

#[test]
fn owner_only_fields_reach_only_the_owner_and_others_get_defaults() -> TestResult {
    let mut s = Session::new(PropertyTable::build(&registry())?, &[1, 2]);
    let e = spawn(&mut s.server, 8);
    s.server.insert(e, NetOwner { player: 2 })?;
    s.server.insert(e, Purse { gold: 50 })?;
    s.sync()?;
    let (other, owner) = (s.client(0), s.client(1));
    let purse = |c: &Client| c.world.get::<Purse>(c.local(&s.server_map, e)).cloned();
    assert_eq!(purse(owner), Some(Purse { gold: 50 }));
    assert_eq!(
        purse(other),
        Some(Purse { gold: 0 }),
        "the component exists at its default"
    );
    Ok(())
}

#[test]
fn server_despawns_reach_the_client() -> TestResult {
    let mut s = Session::new(PropertyTable::build(&registry())?, &[1]);
    let keep = spawn(&mut s.server, 9);
    let gone = spawn(&mut s.server, 10);
    for e in [keep, gone] {
        s.server.insert(e, health(1.0, 0.5, "x"))?;
    }
    s.sync()?;
    let local_gone = s.client(0).local(&s.server_map, gone);
    let local_keep = s.client(0).local(&s.server_map, keep);
    s.server.despawn(gone)?;
    for _ in 0..3 {
        s.sync()?;
    }
    let c = s.client(0);
    assert!(!c.world.contains(local_gone));
    assert!(c.world.contains(local_keep));
    assert_eq!(c.map.len(), 1);
    Ok(())
}

#[test]
fn unchanged_values_are_not_rewritten_on_the_client() -> TestResult {
    let mut s = Session::new(PropertyTable::build(&registry())?, &[1]);
    let e = spawn(&mut s.server, 11);
    s.server.insert(e, health(1.0, 0.5, "steady"))?;
    s.sync()?;
    let local = s.client(0).local(&s.server_map, e);
    let tick = s.client(0).world.component_change_tick(local, "Health");
    let hash = s.client(0).world.state_hash();
    for _ in 0..3 {
        s.sync()?;
    }
    assert_eq!(
        s.client(0).world.component_change_tick(local, "Health"),
        tick
    );
    assert_eq!(s.client(0).world.state_hash(), hash);
    Ok(())
}

#[test]
fn malformed_archetypes_are_refused() -> TestResult {
    let table = PropertyTable::build(&registry())?;
    assert!(table.archetype_names("")?.is_empty());
    assert_eq!(table.archetype_names("0,6")?, ["Health", "Purse"]);
    for bad in ["x", "1,0", "0,0", "99", "0,,1", "-1"] {
        let err = table.archetype_names(bad).unwrap_err();
        assert!(matches!(err, NetEngineError::World(_)), "{bad}: {err}");
    }
    Ok(())
}

#[test]
fn a_client_with_a_different_table_reports_it() -> TestResult {
    let mut server_reg = registry();
    register_dynamic_component(&mut server_reg, &desc_of::<Glow>("Zebra", false))?;
    let server_table = PropertyTable::build(&server_reg)?;
    let client_table = PropertyTable::build(&registry())?;
    let mut replicator = replicator_for(&NetSection::default(), &server_table)?;
    replicator.add_connection(ConnectionId(1), Budget::new(4096)?, [0.0; 3])?;
    let mut world = World::new();
    let mut map = NetMap::default();
    let e = spawn(&mut world, 12);
    let zebra: &'static TypeInfo = server_reg.get_by_name("Zebra").unwrap().info();
    world.insert_dynamic(e, DynamicValue::from_json(zebra, json!({"level": 1.0}))?)?;
    assign_net_ids(&mut world, &server_table, &mut map)?;
    let source = TerraSource {
        world: &world,
        table: &server_table,
        map: &map,
    };
    let packet = replicator.build_packet(ConnectionId(1), &source, &Everyone)?;
    // The client's table has no Zebra: the packet or its apply must fail, never silently pass.
    let mut replica = replica_for(&client_table)?;
    let failed = match replica.apply(&packet) {
        Err(_) => true,
        Ok(applied) => {
            let mut client = World::new();
            let mut client_map = NetMap::default();
            apply_to_world(
                &mut client,
                &client_table,
                &replica,
                &applied,
                &mut client_map,
            )
            .is_err()
        }
    };
    assert!(failed);
    Ok(())
}

/// Marked with a prediction tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
struct Near {
    /// A metre either way is fine.
    #[reflect(replicated(tolerance = 1.5, owner_only))]
    x: f32,
}

#[test]
fn a_prediction_tolerance_reaches_the_table() -> TestResult {
    let mut reg = registry();
    register_component::<Near>(&mut reg)?;
    let table = PropertyTable::build(&reg)?;
    let of = |component: &str, field: &str| {
        let mut all = table.properties().iter();
        all.find(|p| p.component == component && p.field == field)
            .unwrap()
            .tolerance
    };
    assert_eq!(of("Near", "x"), 1.5);
    assert_eq!(of("Transform", "translation"), 0.01);
    assert_eq!(of("Health", "hp"), 0.0);
    Ok(())
}
