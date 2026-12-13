//! Roles, ownership, the role-tag check and the module's play schedule (M22 22.2c).

#[path = "support/c.rs"]
mod c;

use bytes::Bytes;
use c::{Heal, Health, registry, server_world};
use concordia_api::EngineModule;
use concordia_core::time::TickRate;
use concordia_net::session::PlayerId;
use concordia_net_engine::bridge::PropertyTable;
use concordia_net_engine::module::{NetHandle, play_schedule};
use concordia_net_engine::roles::{check_role_tags, owner, owns, run_role};
use concordia_net_engine::rpc::{RpcCall, RpcRegistry, server_dispatch};
use concordia_net_engine::{NetEngineError, NetMap, NetModule, NetRole, NetSection};
use concordia_reflect::Reflect;
use concordia_replication::NetId;
use concordia_terra::{
    NetRunRole, Phase, Schedule, SimLoop, SystemCtx, View, World, WorldHash, processor,
};

fn heal_call(target: NetId, amount: u32) -> RpcCall {
    let args = concordia_reflect::wire::encode(&Heal { amount }, Heal::type_info()).unwrap();
    RpcCall {
        rpc: "Heal".into(),
        target,
        args: Bytes::from(args),
        reliable: true,
    }
}

/// The fixture world with every entity mapped to a network id (0, 1, 2).
fn mapped_world() -> (World, NetMap, [concordia_core::id::EntityId; 3]) {
    let (world, entities) = server_world();
    let mut map = NetMap::default();
    for (i, e) in entities.iter().enumerate() {
        map.insert(NetId(i as u32), *e);
    }
    (world, map, entities)
}

#[test]
fn owned_entities_accept_their_owners_input_only() {
    let (mut world, map, [a, b, unowned]) = mapped_world();
    let rpcs = RpcRegistry::from_registry(&registry()).unwrap();
    assert!(owns(&world, PlayerId(0), a) && !owns(&world, PlayerId(1), a));
    assert!(owns(&world, PlayerId(1), b) && !owns(&world, PlayerId(0), b));
    assert!(!owns(&world, PlayerId(0), unowned));

    server_dispatch(
        &mut world,
        &rpcs,
        PlayerId(0),
        &heal_call(NetId(0), 1),
        &map,
    )
    .unwrap();
    assert_eq!(world.pending_signal_count("Heal"), 1);

    for (player, target) in [(1, 0), (0, 1), (0, 2), (5, 2)] {
        let err = server_dispatch(
            &mut world,
            &rpcs,
            PlayerId(player),
            &heal_call(NetId(target), 1),
            &map,
        )
        .unwrap_err();
        assert!(matches!(err, NetEngineError::Rpc(_)), "{err}");
    }
    assert_eq!(
        world.pending_signal_count("Heal"),
        1,
        "refused calls raise nothing"
    );
}

#[test]
fn owner_reads_net_owner_and_follows_changes() {
    let (mut world, _, [a, _, unowned]) = mapped_world();
    assert_eq!(owner(&world, a), Some(PlayerId(0)));
    assert_eq!(owner(&world, unowned), None);
    world
        .get_mut::<concordia_net_engine::NetOwner>(a)
        .unwrap()
        .player = 3;
    assert!(owns(&world, PlayerId(3), a));
    assert!(!owns(&world, PlayerId(0), a));
    use concordia_core::id::IdSource;
    let missing = concordia_core::id::DeterministicIdGen::new(999)
        .next_id()
        .unwrap();
    assert!(!owns(&world, PlayerId(0), missing));
}

#[test]
fn run_role_maps_every_net_role() {
    assert_eq!(run_role(NetRole::Standalone), NetRunRole::Standalone);
    assert_eq!(run_role(NetRole::Server), NetRunRole::Server);
    assert_eq!(run_role(NetRole::Client), NetRunRole::Client);
}

fn writer(name: &str, client_only: bool) -> Schedule {
    let decl = processor(name, Phase::PostPhysics).writes::<Health>();
    let decl = if client_only {
        decl.client_only()
    } else {
        decl
    };
    let mut schedule = Schedule::new();
    schedule.add_processor(decl.run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}));
    schedule
}

#[test]
fn a_client_only_writer_of_a_replicated_component_fails_the_role_check() {
    let table = PropertyTable::build(&registry()).unwrap();
    let err = check_role_tags(&writer("smooth_hp", true), &table).unwrap_err();
    let text = err.to_string();
    assert!(matches!(err, NetEngineError::Roles(_)));
    assert!(
        text.contains("smooth_hp") && text.contains("Health"),
        "{text}"
    );
}

#[test]
fn server_and_shared_writers_and_client_readers_pass_the_role_check() {
    let table = PropertyTable::build(&registry()).unwrap();
    check_role_tags(&writer("sim", false), &table).unwrap();
    let mut server = Schedule::new();
    server.add_processor(
        processor("auth", Phase::PostPhysics)
            .writes::<Health>()
            .server_only()
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    server.add_processor(
        processor("show", Phase::PostPhysics)
            .reads::<Health>()
            .client_only()
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    check_role_tags(&server, &table).unwrap();
}

fn names(schedule: &Schedule) -> (Vec<String>, Vec<String>) {
    (
        schedule.names().into_iter().map(str::to_owned).collect(),
        schedule
            .tick_end_system_names()
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

#[test]
fn the_play_schedule_adds_receive_and_send_and_tags_the_role() {
    let handle = NetHandle::new(NetSection::default());
    for (role, run) in [
        (NetRole::Server, NetRunRole::Server),
        (NetRole::Client, NetRunRole::Client),
        (NetRole::Standalone, NetRunRole::Standalone),
    ] {
        let schedule = play_schedule(role, &handle);
        assert_eq!(
            names(&schedule),
            (vec!["net.receive".into()], vec!["net.send".into()])
        );
        assert_eq!(schedule.net_role(), run);
    }
}

fn hashes(with_net: bool) -> Vec<WorldHash> {
    let (mut world, _) = server_world();
    let schedule = if with_net {
        play_schedule(NetRole::Standalone, &NetHandle::default())
    } else {
        Schedule::new()
    };
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = concordia_core::jobs::JobSystem::new(std::num::NonZeroUsize::MIN).unwrap();
    (0..5)
        .map(|_| {
            sim.step(&mut world, &jobs, 1);
            world.state_hash().unwrap()
        })
        .collect()
}

#[test]
fn idle_net_systems_leave_standalone_hashes_unchanged() {
    assert_eq!(hashes(false), hashes(true));
}

#[test]
fn a_handle_without_a_driver_is_idle_and_keeps_its_section() {
    let section = NetSection {
        max_players: 9,
        ..NetSection::default()
    };
    let handle = NetHandle::new(section.clone());
    assert!(!handle.is_running());
    assert_eq!(handle.with(|d| d.role()), None);
    assert!(handle.take().is_none());
    assert_eq!(handle.section(), &section);
    assert_eq!(handle.clone().section().max_players, 9);
}

#[test]
fn the_module_checks_its_section_and_adds_nothing_standalone() {
    let bad = NetSection {
        max_players: 0,
        ..NetSection::default()
    };
    assert!(matches!(
        NetModule::new(bad),
        Err(NetEngineError::Config(_))
    ));
    let module = NetModule::new(NetSection::default()).unwrap();
    assert_eq!(module.name(), "net");
    let setup = module.start_play(&mut World::new()).unwrap();
    assert!(setup.schedule.names().is_empty() && setup.state.is_none());
    assert!(!module.methods().is_empty(), "the net.* tools come with it");
}

#[test]
fn the_server_rejects_a_bad_section_before_touching_the_transport() {
    let (_hub, transport) =
        concordia_net::memory::MemoryHub::new(concordia_net_engine::config::channels().unwrap());
    let section = NetSection {
        budget_bytes_per_tick: 10,
        ..c::server_section()
    };
    let result = concordia_net_engine::driver::NetServer::new(
        Box::new(transport),
        section,
        &registry(),
        concordia_net::session::ServerSecret::from_seed(1),
        c::build(),
        TickRate::HZ_60,
    );
    assert!(matches!(result, Err(NetEngineError::Config(_))));
}
