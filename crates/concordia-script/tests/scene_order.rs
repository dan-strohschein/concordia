//! M21 21.109: sibling order, the entity-exists query and the cursor mode from a script run.
//!
//! Expected values follow Godot's `move_child` (negative `to_index` counts from the end) and
//! UMG's `InsertChildAt` (out of range clamps): the UI siblings' `UiNode.order` are renumbered
//! 0.. in their new order, non-UI siblings keep none. `is_instance_valid` (Unreal's `IsValid`)
//! reads the world as the phase began, so an entity despawned during a run still exists until
//! the phase ends, as Godot's `queue_free` keeps a node until the frame ends.

use std::sync::{Arc, OnceLock};

use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_scene::builtin::Parent;
use concordia_script::conformance::Rig;
use concordia_script::protocol::input::CursorMode;
use concordia_script::protocol::ui::UiNode;
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_guest::{Module, ModuleDesc, Phase, RunCtx, processor};

/// The parent, its UI children a, b, c (orders 0, 1, 2), a plain child, an entity the module
/// despawns and an id never spawned.
struct Ids {
    parent: EntityId,
    a: EntityId,
    b: EntityId,
    c: EntityId,
    plain: EntityId,
    doomed: EntityId,
    never: EntityId,
}

static IDS: OnceLock<Ids> = OnceLock::new();

fn ids() -> &'static Ids {
    IDS.get_or_init(|| {
        let mut ids = DeterministicIdGen::new(109);
        let mut next = || ids.next_id().unwrap();
        Ids {
            parent: next(),
            a: next(),
            b: next(),
            c: next(),
            plain: next(),
            doomed: next(),
            never: next(),
        }
    })
}

/// Tick 0: moves c first, probes existence and despawns `doomed`. Tick 1: moves c last (-1),
/// tries to move the plain child, probes again and captures the cursor.
struct Orderer;

impl Module for Orderer {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "o".into(),
            version: 1,
            processors: vec![processor("o.order", Phase::PostPhysics).build()],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let ids = ids();
        let probe = format!(
            "tick {} a {} doomed {} never {}",
            ctx.tick(),
            ctx.entity_exists(ids.a)?,
            ctx.entity_exists(ids.doomed)?,
            ctx.entity_exists(ids.never)?
        );
        ctx.log(&probe);
        match ctx.tick() {
            0 => {
                ctx.move_child(ids.c, 0);
                ctx.despawn(ids.doomed);
            }
            1 => {
                ctx.move_child(ids.c, -1);
                ctx.move_child(ids.plain, 0);
                ctx.set_cursor_mode(CursorMode::Captured);
            }
            _ => {}
        }
        Ok(())
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Orderer>()
        .load(&ModuleSource::Linked("o".into()))
        .unwrap()
}

fn orders(rig: &Rig) -> [i32; 3] {
    let ids = ids();
    [ids.a, ids.b, ids.c].map(|id| rig.world.get::<UiNode>(id).unwrap().order)
}

#[test]
fn move_child_renumbers_ui_siblings_and_entity_exists_reads_the_phase_start() {
    let ids = ids();
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    rig.world.spawn_with_id(ids.parent).unwrap();
    for (i, id) in [ids.a, ids.b, ids.c].into_iter().enumerate() {
        let node = UiNode {
            order: i as i32,
            ..UiNode::default()
        };
        rig.world
            .spawn_with_id(id)
            .unwrap()
            .insert(node)
            .unwrap()
            .insert(Parent(ids.parent))
            .unwrap();
    }
    rig.world
        .spawn_with_id(ids.plain)
        .unwrap()
        .insert(Parent(ids.parent))
        .unwrap();
    rig.world.spawn_with_id(ids.doomed).unwrap();
    assert!(rig.world.resource::<CursorMode>().is_none());

    rig.step(1);
    assert_eq!(orders(&rig), [1, 2, 0], "c moved first: c, a, b");
    rig.step(1);
    assert_eq!(orders(&rig), [0, 1, 2], "c moved last (-1): a, b, c");
    assert!(
        rig.world.get::<UiNode>(ids.plain).is_none(),
        "a child without a UiNode isn't ordered (the move is refused)"
    );
    assert_eq!(
        rig.world.resource::<CursorMode>(),
        Some(&CursorMode::Captured)
    );
    let probes: Vec<String> = rig
        .host
        .logs()
        .iter()
        .filter(|l| l.message.starts_with("tick"))
        .map(|l| l.message.clone())
        .collect();
    assert_eq!(
        probes,
        [
            "tick 0 a true doomed true never false",
            "tick 1 a true doomed false never false",
        ],
        "a despawn during the run shows from the next phase"
    );
}
