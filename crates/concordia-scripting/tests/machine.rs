//! M21 21.58: a session's machine facts are probed once on its first tick (with the renderer's
//! GPU name), logged as an external input, and read back from the log in a replay.

use concordia_core::external::{ExternalInputs, ExternalRecord};
use concordia_script::protocol::report::{MACHINE_SOURCE, MachineFacts, MachineGpu};
use concordia_scripting::{probe_machine, seed_machine};
use concordia_terra::World;

fn facts(gpu: &str) -> MachineFacts {
    MachineFacts {
        os: "TestOS".into(),
        os_version: "1.0".into(),
        cpu: "Test CPU".into(),
        gpu: gpu.into(),
    }
}

#[test]
fn the_first_tick_probes_once_with_the_gpu_and_logs_it() {
    let mut world = World::new();
    world.insert_resource(MachineGpu("Test GPU".into()));
    let mut probes = 0;
    seed_machine(&mut world, 0, |gpu| {
        probes += 1;
        facts(gpu)
    });
    seed_machine(&mut world, 1, |_| unreachable!("seeded once"));
    assert_eq!(probes, 1);
    assert_eq!(world.resource::<MachineFacts>(), Some(&facts("Test GPU")));
    let log = &world.resource::<ExternalInputs>().unwrap().applied;
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].source, MACHINE_SOURCE);
    assert_eq!(log[0].payload, facts("Test GPU").payload());
}

#[test]
fn a_replay_reads_the_logged_facts_not_this_machine() {
    let record = ExternalRecord {
        tick: 0,
        source: MACHINE_SOURCE.into(),
        payload: facts("Recorded GPU").payload(),
    };
    let mut world = World::new();
    world.insert_resource(ExternalInputs::playing(vec![record]));
    seed_machine(&mut world, 0, |_| unreachable!("a replay never probes"));
    assert_eq!(
        world.resource::<MachineFacts>(),
        Some(&facts("Recorded GPU"))
    );

    let mut empty = World::new();
    empty.insert_resource(ExternalInputs::playing(Vec::new()));
    seed_machine(&mut empty, 0, |_| unreachable!());
    assert_eq!(
        empty.resource::<MachineFacts>(),
        Some(&MachineFacts::default())
    );
}

#[test]
fn the_probe_reads_this_machine() {
    let probed = probe_machine("Named GPU");
    assert!(!probed.os.is_empty());
    assert_eq!(probed.gpu, "Named GPU");
}
