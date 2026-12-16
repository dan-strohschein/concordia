//! M21 21.11: a gameplay module scatters instances at run time. Its processor adds instances to
//! each field entity's `InstancedMesh`, moves a range of them each tick and limits how many
//! draw; the edits queue with the run's other asset commands, apply in order to the component,
//! and journal only the range each tick changed (what reaches the renderer).

use std::sync::Arc;

use concordia_assets::transient::apply_script_assets;
use concordia_assets::{Builtin, InstancedMesh, MeshRenderer, TransientSession};
use concordia_reflect::Reflect;
use concordia_script::conformance::Rig;
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_guest::{
    InstanceData, Module, ModuleDesc, Phase, RunCtx, describe_type, processor,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Marks an entity the module scatters onto.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "s.Field", default)]
struct Field {
    /// Instances to scatter.
    count: u32,
}

/// Scatters `count` instances on tick 0, then lifts instances 4 … 7 by the tick each tick.
struct Scatter;

impl Module for Scatter {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "s".into(),
            version: 1,
            components: vec![describe_type::<Field>()],
            processors: vec![
                processor("s.scatter", Phase::PostPhysics)
                    .reads::<Field>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let fields: Vec<Field> = ctx.read()?;
        let ids = ctx.ids().to_vec();
        let tick = ctx.tick() as f32;
        for (id, field) in ids.into_iter().zip(fields) {
            if ctx.tick() == 0 {
                let scattered = (0..field.count)
                    .map(|k| InstanceData {
                        translation: [k as f32, 0.0, 0.0],
                        custom: [k as f32, 0.0, 0.0, 0.0],
                        ..InstanceData::default()
                    })
                    .collect();
                ctx.add_instances(id, scattered)?;
                ctx.set_visible_instances(id, Some(field.count - 2))?;
                continue;
            }
            let lifted = (4..8)
                .map(|k| InstanceData {
                    translation: [k as f32, tick, 0.0],
                    color: [1.0, 0.5, 0.5, 1.0],
                    ..InstanceData::default()
                })
                .collect();
            ctx.set_instances(id, 4, lifted)?;
        }
        Ok(())
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Scatter>()
        .load(&ModuleSource::Linked("s".into()))
        .unwrap()
}

#[test]
fn a_module_scatters_and_moves_instances_at_run_time() {
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    rig.world.insert_resource(TransientSession::default());
    let field = rig.spawn(&[("s.Field", json!({"count": 16}))]);
    let r = MeshRenderer::default();
    rig.world
        .insert(field, InstancedMesh::new(r.mesh, r.material, Vec::new()))
        .unwrap();
    rig.step(1);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let refused = apply_script_assets(&mut rig.world, &mut Builtin);
    assert!(refused.is_empty(), "{refused:?}");
    let m = rig.world.get::<InstancedMesh>(field).unwrap();
    assert_eq!(m.instances.len(), 16);
    assert_eq!(m.drawn().len(), 14);
    assert_eq!(m.instances[9].transform.translation.x, 9.0);
    assert_eq!(m.instances[9].custom[0], 9.0);
    let seen = m.edits.stamp();

    rig.step(1);
    let refused = apply_script_assets(&mut rig.world, &mut Builtin);
    assert!(refused.is_empty(), "{refused:?}");
    let m = rig.world.get::<InstancedMesh>(field).unwrap();
    assert_eq!(m.instances[5].transform.translation.y, 1.0);
    assert_eq!(m.instances[5].color, [1.0, 0.5, 0.5, 1.0]);
    assert_eq!(
        m.instances[3].transform.translation.y, 0.0,
        "outside the range"
    );
    assert_eq!(
        m.edits.since(seen),
        Some(4..8),
        "only the moved range is re-sent"
    );
}
