//! Script asset commands (M21 21.9): checked with the rest of a run's output, named from the
//! run's seed, and queued in the world in plan order at the end of the phase. A bad command
//! faults the run and nothing of it applies; the module's own SDK calls see the errors first.

use std::sync::Arc;

use concordia_core::transient::{TransientId, TransientKind};
use concordia_script::conformance::{Rig, SESSION_SEED};
use concordia_script::protocol::asset::{AssetCommand, AssetOp, MeshArrays};
use concordia_script::protocol::{AssetQueue, RunOutput};
use concordia_script::{
    Batch, Command, LinkedModule, ModuleSource, ScriptBackend, ScriptFault, ScriptModule,
    TestBackend, TickContext, processor_seed,
};
use concordia_script_guest::{
    MeshBuilder, MeshPatch, Module, ModuleDesc, Phase, RunCtx, material, processor,
};

/// Makes a triangle and a material once, then moves the triangle every tick (unrecorded).
struct Maker;

impl Module for Maker {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "a".into(),
            version: 1,
            processors: vec![processor("a.make", Phase::PostPhysics).build()],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let mut b = MeshBuilder::new();
        for p in [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            b.add_vertex(p);
        }
        let mesh = b.commit(ctx)?;
        let params = vec![material::albedo([0.0, 1.0, 0.0, 1.0])];
        ctx.create_material(material::DEFAULT_MATERIAL, params)?;
        // A bad call is an error here, in the module's code; it records nothing.
        let wrong = ctx.patch_mesh(mesh, MeshPatch::default());
        ctx.log(&wrong.unwrap_err());
        ctx.set_recording(false);
        let patch = MeshPatch {
            positions: vec![[0.0, 0.0, ctx.tick() as f32]],
            ..MeshPatch::default()
        };
        ctx.patch_mesh(mesh, patch)
    }
}

fn load<M: Module>() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<M>()
        .load(&ModuleSource::Linked("a".into()))
        .unwrap()
}

fn queued(rig: &Rig) -> Vec<concordia_script::protocol::QueuedAsset> {
    rig.world
        .resource::<AssetQueue>()
        .map(|q| q.0.clone())
        .unwrap_or_default()
}

#[test]
fn asset_commands_queue_in_order_named_from_the_run_seed() {
    let mut rig = Rig::with_host(load::<Maker>(), 1, &[], |_| {});
    rig.step(2);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let q = queued(&rig);
    assert_eq!(q.len(), 6, "3 commands per tick: {q:#?}");
    for (tick, run) in q.chunks(3).enumerate() {
        let seed = processor_seed(SESSION_SEED, tick as u64, "a.make");
        let names: Vec<_> = run.iter().map(|a| a.created).collect();
        let expected = [
            Some(TransientId::scripted(TransientKind::Mesh, seed, 0)),
            Some(TransientId::scripted(TransientKind::Material, seed, 1)),
            None,
        ];
        assert_eq!(names, expected);
        assert!(
            run.iter()
                .all(|a| a.actor == "script:a" && a.tick == tick as u64)
        );
        let records: Vec<bool> = run.iter().map(|a| a.command.record).collect();
        assert_eq!(records, [true, true, false]);
    }
    assert!(q[0].created != q[3].created, "each tick's run names anew");
}

/// A module whose run returns `output` as is (no SDK checks), in `phase`.
struct Raw {
    phase: concordia_script::protocol::Phase,
    output: RunOutput,
}

impl LinkedModule for Raw {
    fn describe(&self) -> Result<ModuleDesc, String> {
        Ok(ModuleDesc {
            name: "a".into(),
            version: 1,
            processors: vec![processor("a.raw", self.phase).build()],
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
        Ok(self.output.clone())
    }
}

fn raw(phase: concordia_script::protocol::Phase, commands: Vec<Command>) -> Rig {
    let module = Arc::new(Raw {
        phase,
        output: RunOutput {
            writes: Vec::new(),
            commands,
        },
    });
    let loaded = TestBackend::new()
        .link_value("a", module)
        .load(&ModuleSource::Linked("a".into()))
        .unwrap();
    Rig::with_host(loaded, 1, &[], |_| {})
}

fn asset(op: AssetOp) -> Command {
    Command::Asset(Box::new(AssetCommand { op, record: true }))
}

#[test]
fn a_bad_asset_command_faults_the_run_and_applies_nothing() {
    let bad = MeshArrays {
        positions: vec![[0.0; 3]; 3],
        indices: vec![0, 1, 3],
        ..MeshArrays::default()
    };
    let good = MeshArrays {
        indices: vec![0, 1, 2],
        ..bad.clone()
    };
    let commands = vec![
        asset(AssetOp::CreateMesh(good)),
        Command::Spawn(Vec::new()),
        asset(AssetOp::CreateMesh(bad)),
    ];
    let mut rig = raw(concordia_script::protocol::Phase::PostPhysics, commands);
    let before = rig.world.len();
    rig.step(1);
    let faults = rig.host.faults();
    assert_eq!(faults.len(), 1, "{faults:?}");
    let ScriptFault::Protocol(why) = &faults[0].fault else {
        panic!("{faults:?}");
    };
    assert!(why.contains("asset command: mesh indices[2]: 3"), "{why}");
    assert!(queued(&rig).is_empty(), "nothing of the run applied");
    assert_eq!(rig.world.len(), before, "not even its spawn");
}

#[test]
fn presentation_processors_make_no_assets() {
    let mesh = MeshArrays {
        positions: vec![[0.0; 3]; 3],
        indices: vec![0, 1, 2],
        ..MeshArrays::default()
    };
    let commands = vec![asset(AssetOp::CreateMesh(mesh))];
    let mut rig = raw(concordia_script::protocol::Phase::Presentation, commands);
    rig.step(1);
    assert_eq!(rig.host.faults().len(), 1);
    assert!(queued(&rig).is_empty());
}
