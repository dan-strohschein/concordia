//! Guest copies of engine types (Lamplight's `lamplight-types/src/engine.rs`,
//! `concordia-script-guest`'s components, and the test and example modules' own copies) match the engine's types field for field: the wire layout is positional, so a field the engine adds (M4 4.7c's
//! `PointLight.shadows`) makes every read of that component fail inside the module.

use concordia_reflect::{Reflect, ShapeDesc, TypeInfo, TypeRegistry};
use lamplight_types::engine as mirror;

/// The M3 gate fixture's module is its own workspace (the gate copies it out), so its source is
/// compiled here as a module.
#[allow(dead_code)]
#[path = "../../fixtures/m3-studio-game/scripts/player_controller/src/lib.rs"]
mod player_controller;
use serde_json::Value;

/// The engine types the guests mirror, with every named type they refer to (no running engine).
fn engine_types() -> TypeRegistry {
    use concordia_script_protocol::{audio, input, tween, ui};
    let mut registry = TypeRegistry::new();
    macro_rules! register {
        ($($ty:ty),* $(,)?) => {
            $(registry.register::<$ty>().expect(stringify!($ty));)*
        };
    }
    register!(
        concordia_scene::builtin::Transform,
        concordia_scene::builtin::Name,
        concordia_scene::builtin::Parent,
        input::ActionValue,
        input::ActionState,
        input::InputActions,
        concordia_anim::AnimGraphPlayer,
        concordia_anim::ClipTimeline,
        concordia_anim::AnimEvent,
        concordia_anim::Tweens,
        tween::Transition,
        tween::Ease,
        tween::PropertyTween,
        concordia_physics::CharacterMotion,
        concordia_physics::ContactBegan,
        concordia_physics::ContactEnded,
        concordia_physics::BodyKind,
        concordia_physics::RigidBody,
        concordia_physics::AxisLocks,
        concordia_physics::Collider,
        concordia_physics::ColliderShape,
        concordia_physics::PhysicsLayer,
        concordia_physics::CollisionGroups,
        concordia_nav::NavAgent,
        concordia_nav::NavArrived,
        concordia_ai::AiCast,
        concordia_render_types::PointLight,
        concordia_render_types::LightScales,
        concordia_render_types::LocalShadowSettings,
        concordia_render_types::PcfKernel,
        audio::PlayCue,
        audio::AudioEmitter,
        audio::SetBusGain,
        ui::TextAlign,
        ui::VAlign,
        ui::Wrap,
        ui::Overflow,
        ui::TextRun,
        ui::TextEffect,
        ui::UiText,
        ui::Background,
        ui::GradientStop,
        ui::FillMode,
        ui::RadialFill,
        ui::UiProgress,
        ui::UiNode,
        ui::RenderTransform,
        ui::Length,
        ui::Edges,
        ui::Direction,
        ui::Align,
        ui::Justify,
        ui::Track,
        ui::Flex,
        ui::Grid,
        ui::Layout,
        ui::Grow,
        ui::Anchored,
        ui::Position,
        ui::PointerFilter,
        ui::UiBlend,
        concordia_terra_crowd::VehicleStatus,
        concordia_terra_crowd::VehicleState,
        concordia_terra::SimLod,
        concordia_assets::Mobility,
        concordia_assets::MeshRenderer,
        concordia_assets::Skinned,
        concordia_render_types::LodBias,
        concordia_render_types::CullBounds,
        concordia_render_types::Decal,
        concordia_render_types::DecalDistanceFade,
        concordia_script_protocol::vfx::VfxBurst,
    );
    registry
}

/// Every mirrored engine type.
fn mirrors() -> Vec<&'static TypeInfo> {
    vec![
        mirror::Transform::type_info(),
        mirror::ActionValue::type_info(),
        mirror::ActionState::type_info(),
        mirror::InputActions::type_info(),
        mirror::CharacterMotion::type_info(),
        mirror::AnimGraphPlayer::type_info(),
        mirror::ClipTimeline::type_info(),
        mirror::AnimEvent::type_info(),
        mirror::NavAgent::type_info(),
        mirror::NavArrived::type_info(),
        mirror::AiCast::type_info(),
        mirror::ContactBegan::type_info(),
        mirror::ContactEnded::type_info(),
        mirror::PointLight::type_info(),
        mirror::LightScales::type_info(),
        mirror::LocalShadowSettings::type_info(),
        mirror::PcfKernel::type_info(),
        mirror::PlayCue::type_info(),
        mirror::AudioEmitter::type_info(),
        mirror::TextAlign::type_info(),
        mirror::VAlign::type_info(),
        mirror::Wrap::type_info(),
        mirror::Overflow::type_info(),
        mirror::TextRun::type_info(),
        concordia_script_guest::ui::TextEffect::type_info(),
        mirror::UiText::type_info(),
        lamplight_types::ui::Background::type_info(),
        lamplight_types::ui::GradientStop::type_info(),
        lamplight_types::ui::FillMode::type_info(),
        lamplight_types::ui::RadialFill::type_info(),
        lamplight_types::ui::UiProgress::type_info(),
        lamplight_types::ui::UiNode::type_info(),
        lamplight_types::ui::RenderTransform::type_info(),
        lamplight_types::ui::Length::type_info(),
        lamplight_types::ui::Edges::type_info(),
        lamplight_types::ui::Direction::type_info(),
        lamplight_types::ui::Align::type_info(),
        lamplight_types::ui::Justify::type_info(),
        lamplight_types::ui::Track::type_info(),
        lamplight_types::ui::Flex::type_info(),
        lamplight_types::ui::Grid::type_info(),
        lamplight_types::ui::Layout::type_info(),
        lamplight_types::ui::Grow::type_info(),
        lamplight_types::ui::Anchored::type_info(),
        lamplight_types::ui::Position::type_info(),
        lamplight_types::ui::PointerFilter::type_info(),
        lamplight_types::ui::UiBlend::type_info(),
        mirror::Transition::type_info(),
        mirror::Ease::type_info(),
        mirror::PropertyTween::type_info(),
        mirror::Tweens::type_info(),
        mirror::VehicleStatus::type_info(),
        mirror::VehicleState::type_info(),
        mirror::SimLod::type_info(),
        mirror::SetBusGain::type_info(),
    ]
}

/// What the wire depends on: names, types and variants, without docs, ranges, widgets, defaults or
/// replication rules.
/// Guests hold an `AssetRef` as its string (the same bytes on the wire).
fn skeleton(shape: &ShapeDesc) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(map) => {
                for key in [
                    "docs",
                    "range",
                    "widget",
                    "default",
                    "optional",
                    "deny_unknown",
                    "replicated",
                ] {
                    map.remove(key);
                }
                if map.get("Named").is_some_and(|n| n == "AssetRef") {
                    map.insert("Named".into(), Value::from("String"));
                }
                map.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(shape).expect("a shape serializes");
    strip(&mut v);
    v
}

/// The named types a shape refers to (to check nested mirrors too).
fn referenced(shape: &ShapeDesc, out: &mut Vec<String>) {
    let mut v = serde_json::to_value(shape).expect("a shape serializes");
    fn walk(v: &mut Value, out: &mut Vec<String>) {
        match v {
            Value::Object(map) => {
                if let Some(Value::String(name)) = map.get("Named") {
                    out.push(name.clone());
                }
                map.values_mut().for_each(|v| walk(v, out));
            }
            Value::Array(items) => items.iter_mut().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    walk(&mut v, out);
}

/// How `mirrors` differ from the engine types they copy (empty: in step).
fn drift(mirrors: &[&'static TypeInfo]) -> Vec<String> {
    let registry = engine_types();
    let mut drift = Vec::new();
    for info in mirrors {
        let ours = info.to_desc();
        let Some(theirs) = registry.get_by_name(info.name).map(|e| e.info().to_desc()) else {
            drift.push(format!("{}: not an engine type", info.name));
            continue;
        };
        if skeleton(&ours.shape) != skeleton(&theirs.shape) {
            drift.push(format!(
                "{}:\n  mirror {}\n  engine {}",
                info.name,
                skeleton(&ours.shape),
                skeleton(&theirs.shape)
            ));
        }
        let mut nested = Vec::new();
        referenced(&theirs.shape, &mut nested);
        drift.extend(
            nested
                .into_iter()
                .filter(|n| registry.get_by_name(n).is_some())
                .filter(|n| !n.chars().next().is_some_and(char::is_lowercase))
                .filter(|n| !mirrors.iter().any(|m| m.name == n) && !BUILT_IN.contains(&n.as_str()))
                .map(|n| format!("{}: refers to {n}, which has no mirror", info.name)),
        );
    }
    drift
}

#[test]
fn lamplight_mirrors_match_the_engine_types() {
    let drift = drift(&mirrors());
    assert!(
        drift.is_empty(),
        "mirrors out of date:\n{}",
        drift.join("\n")
    );
}

/// `concordia-script-guest`'s own copies of engine components (ADR-0062), which every script
/// game reads and writes: a field the engine adds (M21 21.78's `RigidBody.locks`) breaks them.
#[test]
fn script_guest_mirrors_match_the_engine_types() {
    use concordia_script_guest::{physics, scene};
    let drift = drift(&[
        physics::BodyKind::type_info(),
        physics::RigidBody::type_info(),
        physics::AxisLocks::type_info(),
        physics::Collider::type_info(),
        physics::ColliderShape::type_info(),
        physics::PhysicsLayer::type_info(),
        physics::CollisionGroups::type_info(),
        scene::Transform::type_info(),
        scene::Name::type_info(),
        scene::Parent::type_info(),
        scene::Mobility::type_info(),
        scene::MeshRenderer::type_info(),
        scene::Skinned::type_info(),
        scene::LodBias::type_info(),
        scene::CullBounds::type_info(),
    ]);
    assert!(
        drift.is_empty(),
        "script-guest mirrors out of date:\n{}",
        drift.join("\n")
    );
}

/// Fails with `what`'s drift when `mirrors` differ from the engine types.
fn assert_in_step(what: &str, mirrors: &[&'static TypeInfo]) {
    let drift = drift(mirrors);
    assert!(
        drift.is_empty(),
        "{what} mirrors out of date:\n{}",
        drift.join("\n")
    );
}

/// The procgen test module's own copies (M21 21.9): a stale `PointLight` (M21 21.78) failed its
/// `procgen.build` processor, so the module made no run-time assets.
#[test]
fn procgen_guest_mirrors_match_the_engine_types() {
    assert_in_step(
        "procgen-guest",
        &[
            procgen_guest::PointLight::type_info(),
            procgen_guest::LightScales::type_info(),
            procgen_guest::LocalShadowSettings::type_info(),
            procgen_guest::PcfKernel::type_info(),
            procgen_guest::Decal::type_info(),
            procgen_guest::DecalDistanceFade::type_info(),
        ],
    );
}

/// The nav test module's copies (2.5b.1).
#[test]
fn nav_guest_mirrors_match_the_engine_types() {
    assert_in_step(
        "nav-guest",
        &[
            nav_guest::AnimEvent::type_info(),
            nav_guest::NavArrived::type_info(),
            nav_guest::NavAgent::type_info(),
        ],
    );
}

/// The input test module's copies (2.10a).
#[test]
fn input_guest_mirrors_match_the_engine_types() {
    assert_in_step(
        "input-guest",
        &[
            input_guest::ActionValue::type_info(),
            input_guest::ActionState::type_info(),
            input_guest::InputActions::type_info(),
            input_guest::CharacterMotion::type_info(),
        ],
    );
}

/// The audio test module's copy (2.7a.2).
#[test]
fn audio_guest_mirrors_match_the_engine_types() {
    assert_in_step("audio-guest", &[audio_guest::PlayCue::type_info()]);
}

/// The M3 studio game's player controller copies.
#[test]
fn player_controller_mirrors_match_the_engine_types() {
    assert_in_step(
        "player-controller",
        &[
            player_controller::ActionValue::type_info(),
            player_controller::ActionState::type_info(),
            player_controller::InputActions::type_info(),
            player_controller::Transform::type_info(),
        ],
    );
}

/// The Godot sample port's script copies.
#[test]
fn grove_port_mirrors_match_the_engine_types() {
    use grove_port::engine;
    assert_in_step(
        "grove-port",
        &[
            engine::Transform::type_info(),
            engine::ActionValue::type_info(),
            engine::ActionState::type_info(),
            engine::InputActions::type_info(),
            engine::CharacterMotion::type_info(),
            engine::Mobility::type_info(),
            engine::MeshRenderer::type_info(),
            engine::AudioEmitter::type_info(),
            engine::ContactBegan::type_info(),
        ],
    );
}

/// The Sparx example's shard timer copy (M11).
#[test]
fn shard_timer_mirrors_match_the_engine_types() {
    assert_in_step("shard-timer", &[shard_timer::VfxBurst::type_info()]);
}

/// Named types the guest gets from `concordia-core` and `concordia-script-guest`, or holds as a
/// string (`AssetRef`): not mirrors.
const BUILT_IN: [&str; 6] = ["Vec2", "Vec3", "Quat", "EntityId", "String", "AssetRef"];
