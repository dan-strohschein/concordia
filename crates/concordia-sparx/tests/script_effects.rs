//! Effects built by scripts (M21 21.50, ADR-0485): a `CreateEffect` carrying `.vfx.ron` text
//! is checked and encoded by the vfx module's builder into a `transient:effect/..` that the
//! renderer's and `vfx.finish`'s asset resolution read like an imported effect; a play world
//! without the builder, or a bad description, refuses it and changes nothing.

use std::sync::Arc;

use concordia_assets::{
    AssetKind, AssetRef, AssetSource, Builtin, EffectBuilder, ScriptEffects, TransientSession,
    decode, transient::apply_script_assets,
};
use concordia_core::transient::{TransientId, TransientKind};
use concordia_script_protocol::asset::{AssetCommand, AssetOp};
use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_sparx::engine::EffectLibrary;
use concordia_sparx::{Effect, ScriptEffectBuilder, read_effect};
use concordia_terra::World;

const EMBERS: &str = include_str!("fixtures/embers.vfx.ron");

fn create(n: u32, text: &str) -> (TransientId, QueuedAsset) {
    let id = TransientId::scripted(TransientKind::Effect, 4, n);
    let queued = QueuedAsset {
        actor: "script:fx".into(),
        processor: String::new(),
        tick: 0,
        created: Some(id),
        command: AssetCommand {
            op: AssetOp::CreateEffect(text.to_owned()),
            record: true,
        },
    };
    (id, queued)
}

fn play_world(queue: Vec<QueuedAsset>, builder: bool) -> World {
    let mut world = World::new();
    world.insert_resource(TransientSession::default());
    world.insert_resource(AssetQueue(queue));
    if builder {
        world.insert_resource(ScriptEffects(Arc::new(ScriptEffectBuilder)));
    }
    world
}

#[test]
fn the_builder_encodes_a_checked_effect_and_refuses_a_bad_one() {
    let bytes = ScriptEffectBuilder.build(EMBERS).unwrap();
    let effect: Effect = decode(&bytes).unwrap();
    assert_eq!(effect, read_effect(EMBERS).unwrap());
    let err = ScriptEffectBuilder.build("(emitters: oops)").unwrap_err();
    assert!(!err.is_empty());
}

#[test]
fn a_script_built_effect_resolves_like_an_imported_one() {
    let (good, queued_good) = create(0, EMBERS);
    let (bad, queued_bad) = create(1, "not an effect");
    let mut world = play_world(vec![queued_good, queued_bad], true);
    let refused = apply_script_assets(&mut world, &mut Builtin);
    assert_eq!(refused.len(), 1, "the bad description: {refused:#?}");
    let session = world.resource::<TransientSession>().unwrap();
    assert_eq!(session.assets.len(), 1);
    assert!(session.assets.effect_of(bad).is_err());
    let reference = AssetRef::Transient(good);
    let mut builtin = Builtin;
    let mut source = session.assets.over(&mut builtin);
    let bytes = source.artifact(&reference, AssetKind::VfxEffect).unwrap();
    let effect: Effect = decode(&bytes).unwrap();
    assert_eq!(effect, read_effect(EMBERS).unwrap());
    assert!(source.artifact(&reference, AssetKind::Mesh).is_err());
    let library = EffectLibrary::default();
    library.load_missing(std::slice::from_ref(&reference), &mut source);
    assert_eq!(
        library.get(&reference).as_deref(),
        Some(&read_effect(EMBERS).unwrap())
    );
}

#[test]
fn a_play_world_without_the_vfx_module_refuses_effects() {
    let (id, queued) = create(0, EMBERS);
    let mut world = play_world(vec![queued], false);
    let refused = apply_script_assets(&mut world, &mut Builtin);
    assert_eq!(refused.len(), 1);
    assert!(refused[0].error.contains("vfx module"), "{refused:#?}");
    let session = world.resource::<TransientSession>().unwrap();
    assert!(session.assets.effect_of(id).is_err());
}
