//! The `.vfx.ron` format: canonical round trips and the reflected schema (M11 11.1a).

use concordia_reflect::{Reflect, schema_for};
use concordia_sparx::{Effect, read_effect, write_effect};
use proptest::prelude::*;

const EMBERS: &str = include_str!("fixtures/embers.vfx.ron");

fn embers() -> Effect {
    read_effect(EMBERS).expect("the outline's example is valid")
}

#[test]
fn effect_roundtrips_canonically() {
    let effect = embers();
    let text = write_effect(&effect).expect("writes");
    insta::assert_snapshot!("embers_canonical", text);
    assert_eq!(read_effect(&text).expect("reads back"), effect);
    assert_eq!(
        write_effect(&read_effect(&text).expect("reads")).expect("writes"),
        text
    );
}

/// A sprite's `cast_shadows` (M10 10.3b) is written off by default and round trips when on.
#[test]
fn sprite_cast_shadows_round_trips() {
    let off = write_effect(&embers()).expect("writes");
    assert!(off.contains("cast_shadows: false"), "{off}");
    let mut effect = embers();
    let mut turned = 0;
    for emitter in effect.emitters.values_mut() {
        for renderer in &mut emitter.renderers {
            if let concordia_sparx::format::RendererDesc::Sprite {
                cast_shadows,
                blend,
                ..
            } = renderer
            {
                // Additive sprites can't cast; the example's embers become smoke.
                *blend = concordia_sparx::format::Blend::PremultipliedAlpha;
                *cast_shadows = true;
                turned += 1;
            }
        }
    }
    let on = write_effect(&effect).expect("writes");
    assert!(turned > 0, "the example has a sprite");
    assert_eq!(on.matches("cast_shadows: true").count(), turned, "{on}");
    assert_eq!(read_effect(&on).expect("reads back"), effect);
}

#[test]
fn schema_snapshot_of_vfx_types() {
    insta::assert_json_snapshot!("vfx_effect_schema", schema_for(Effect::type_info()));
}

/// One edit an author or agent might make to the example.
#[derive(Debug, Clone)]
enum Edit {
    Capacity(u32),
    Rate(f32),
    Param(String, f32),
    Attribute(String),
    DropModule(usize),
    Burst(f32, u32),
}

fn edit() -> impl Strategy<Value = Edit> {
    let name = "[a-z][a-z0-9_]{0,8}";
    prop_oneof![
        (1u32..=4_194_304).prop_map(Edit::Capacity),
        (0.0f32..1.0e6).prop_map(Edit::Rate),
        (name, -1.0e6f32..1.0e6).prop_map(|(n, v)| Edit::Param(n, v)),
        name.prop_map(|n| Edit::Attribute(format!("x_{n}"))),
        (0usize..5).prop_map(Edit::DropModule),
        (0.0f32..100.0, 0u32..10_000).prop_map(|(t, c)| Edit::Burst(t, c)),
    ]
}

fn apply(effect: &mut Effect, edit: &Edit) {
    use concordia_sparx::format::{AttrType, ParamValue, SpawnRule, Value};
    let emitter = effect.emitters.get_mut("embers").expect("embers");
    match edit {
        Edit::Capacity(n) => emitter.capacity = *n,
        Edit::Rate(r) => emitter.spawn.push(SpawnRule::Rate {
            per_second: ParamValue::Lit(Value::F32(*r)),
            jitter: 0.0,
        }),
        Edit::Param(name, v) => {
            effect.params.insert(name.clone(), Value::F32(*v));
        }
        Edit::Attribute(name) => {
            emitter.attributes.insert(name.clone(), AttrType::Float3);
        }
        Edit::DropModule(i) => {
            if *i < emitter.update_stack.len() {
                emitter.update_stack.remove(*i);
            }
        }
        Edit::Burst(at, count) => emitter.spawn.push(SpawnRule::Burst {
            at: *at,
            count: *count,
            every: None,
            most: None,
        }),
    }
}

proptest! {
    #[test]
    fn effect_text_is_canonical_after_any_edit(edits in prop::collection::vec(edit(), 1..6)) {
        let mut effect = embers();
        for e in &edits {
            apply(&mut effect, e);
        }
        let text = write_effect(&effect).expect("writes");
        let back = read_effect(&text).expect("an edited valid effect reads back");
        prop_assert_eq!(&back, &effect);
        prop_assert_eq!(write_effect(&back).expect("writes"), text);
    }
}
