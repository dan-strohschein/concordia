//! World queries from a script run (M21 21.27): traces, overlaps and bones reach the services in
//! the world's `QueryServices`; `is_paused` reads `GamePause`; `set_paused` applies at the end of
//! the phase; without services a query is an error the module sees, not a fault.

use std::sync::Arc;

use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_core::math::{Quat, Vec3};
use concordia_script::conformance::Rig;
use concordia_script::protocol::QueryServices;
use concordia_script::protocol::query::{
    BonePose, BoneService, BoneSpace, OverlapQuery, TraceHit, TraceQuery, TraceService,
};
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_guest::{Module, ModuleDesc, Phase, QueryFilter, RunCtx, processor};
use concordia_terra::GamePause;

/// The `n`th id of a fixed generator.
fn id(n: usize) -> EntityId {
    let mut ids = DeterministicIdGen::new(1);
    (0..n).map(|_| ids.next_id().unwrap()).last().unwrap()
}

/// Traces a line along -Z, overlaps a sphere, asks for a bone and logs the answers; pauses on
/// tick 1 and resumes on tick 3.
struct Asker;

impl Module for Asker {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "q".into(),
            version: 1,
            processors: vec![processor("q.ask", Phase::PostPhysics).build()],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let filter = QueryFilter {
            ignore: vec![id(9)],
            ..QueryFilter::default()
        };
        let hit = ctx.line_trace(Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0), &filter);
        let near = ctx.overlap(
            concordia_script_guest::QueryShape::Sphere(1.0),
            Vec3::ZERO,
            Quat::IDENTITY,
            &filter,
        );
        let bone = ctx.bone_transform(id(5), "hand", BoneSpace::World);
        let line = format!(
            "tick {} paused {} hit {:?} near {:?} bone {:?}",
            ctx.tick(),
            ctx.is_paused(),
            hit.map(|h| h.map(|h| h.distance)),
            near.map(|n| n.len()),
            bone.map(|b| b.translation.x),
        );
        ctx.log(&line);
        match ctx.tick() {
            1 => ctx.set_paused(true),
            3 => ctx.set_paused(false),
            _ => {}
        }
        Ok(())
    }
}

/// Answers every trace with one hit 4 m away; an overlap with one entity per layer.
struct FakePhysics;

impl TraceService for FakePhysics {
    fn trace(&self, query: &TraceQuery) -> Result<Vec<TraceHit>, String> {
        assert_eq!(query.filter.ignore, vec![id(9)]);
        assert!(!query.multi);
        Ok(vec![TraceHit {
            entity: id(1),
            position: Vec3::new(0.0, 0.0, -4.0),
            normal: Vec3::Z,
            distance: 4.0,
        }])
    }

    fn overlap(&self, query: &OverlapQuery) -> Result<Vec<EntityId>, String> {
        Ok(vec![id(1); query.filter.layers.count_ones() as usize])
    }
}

struct FakeBones;

impl BoneService for FakeBones {
    fn bone(&self, _: EntityId, bone: &str, space: BoneSpace) -> Result<BonePose, String> {
        assert_eq!((bone, space), ("hand", BoneSpace::World));
        Ok(BonePose {
            translation: Vec3::new(2.5, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        })
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Asker>()
        .load(&ModuleSource::Linked("q".into()))
        .unwrap()
}

fn messages(rig: &Rig) -> Vec<String> {
    rig.host.logs().into_iter().map(|l| l.message).collect()
}

#[test]
fn a_script_queries_the_world_and_pauses_the_game() {
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    rig.world.insert_resource(QueryServices {
        traces: Some(Arc::new(FakePhysics)),
        bones: Some(Arc::new(FakeBones)),
    });
    rig.step(5);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let logs = messages(&rig);
    assert_eq!(logs.len(), 5, "{logs:#?}");
    assert_eq!(
        logs[0],
        "tick 0 paused false hit Ok(Some(4.0)) near Ok(16) bone Ok(2.5)"
    );
    // Paused at the end of tick 1's phase, resumed at the end of tick 3's.
    let paused: Vec<bool> = logs.iter().map(|l| l.contains("paused true")).collect();
    assert_eq!(paused, [false, false, true, true, false], "{logs:#?}");
    assert_eq!(
        rig.world.resource::<GamePause>().map(|p| p.paused),
        Some(false)
    );
}

#[test]
fn without_services_queries_are_errors_the_module_sees() {
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    rig.step(1);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let logs = messages(&rig);
    assert!(
        logs[0].contains("hit Err(\"traces need the physics module"),
        "{logs:?}"
    );
    assert!(logs[0].contains("bone Err("), "{logs:?}");
}
