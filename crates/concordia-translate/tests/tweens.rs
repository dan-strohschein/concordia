//! Tween map entries (M21 21.30): Godot's `Tween`, its tweeners and `create_tween` map onto
//! `Timelines`, the `TweenControl`/`TweenStep`/`TweenCallback`/`TweenFinished` signals and the
//! SDK's builder, and a script sequencing tweens translates with every tween call mapped.

use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::{EngineTarget, Maps};

fn fixture() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tweens/pulse.gd"),
    )
    .unwrap()
}

#[test]
fn tween_entries_are_mapped_onto_timelines_and_their_signals() {
    let maps = Maps::builtin().unwrap();
    let component = |n: &str| EngineTarget::Component(n.into());
    for (key, target) in [
        ("Node.create_tween", component("TweenControl")),
        ("SceneTree.create_tween", component("Timelines")),
        ("Tween.tween_property", component("TimelineProperty")),
        ("Tween.tween_method", component("TweenStep")),
        ("Tween.tween_callback", component("TweenCallback")),
        ("Tween.tween_interval", component("Timeline.length")),
        ("Tween.set_ease", component("PropertyTween.ease")),
        ("Tween.set_trans", component("PropertyTween.transition")),
        ("Tween.parallel", component("Timeline.tracks")),
        ("Tween.chain", component("Timeline.tracks")),
        ("Tween.set_parallel", component("Timeline.tracks")),
        ("Tween.set_loops", component("Timeline.loops")),
        (
            "Tween.set_ignore_time_scale",
            component("Timeline.ignore_time_dilation"),
        ),
        ("Tween.kill", component("TweenControl")),
        ("Tween.is_valid", component("Timelines")),
        ("Tween.is_running", component("Timelines")),
        ("Tween.finished", component("TweenFinished")),
        ("Tween.bind_node", component("Timelines")),
        (
            "PropertyTweener.set_delay",
            component("PropertyTween.delay"),
        ),
        ("CallbackTweener.set_delay", component("TimelineEvent.time")),
        ("MethodTweener.set_delay", component("TimelineValue.start")),
        ("PropertyTweener.from", component("PropertyTween.from")),
        (
            "PropertyTweener.as_relative",
            component("TimelineProperty.relative"),
        ),
    ] {
        let (class, member) = key.rsplit_once('.').unwrap();
        let e = maps
            .api
            .resolve_member(class, member)
            .unwrap_or_else(|| panic!("no entry for {key}"));
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
        assert!(e.engine.contains(&target), "{key}: {:?}", e.engine);
    }
    for class in [
        "PropertyTweener",
        "MethodTweener",
        "CallbackTweener",
        "IntervalTweener",
    ] {
        assert_eq!(
            maps.api.classes.get(class).map(String::as_str),
            Some("Tweener")
        );
    }
}

#[test]
fn a_script_sequencing_tweens_translates_as_mapped() {
    let maps = Maps::builtin().unwrap();
    let s = structure(&fixture(), &maps.api).unwrap_or_else(|e| panic!("{e}"));
    for key in [
        "Node.create_tween",
        "Tween.is_valid",
        "Tween.kill",
        "Tween.set_parallel",
        "Tween.set_ignore_time_scale",
        "Tween.tween_property",
        "Tween.set_trans",
        "Tween.set_ease",
        "Tween.tween_method",
        "Tweener.set_delay",
        "Tween.chain",
        "Tween.tween_interval",
        "Tween.tween_callback",
        "Tween.set_loops",
        "Tween.parallel",
        "PropertyTweener.as_relative",
        "PropertyTweener.from",
    ] {
        let call = s
            .api_calls
            .iter()
            .find(|c| c.godot == key)
            .unwrap_or_else(|| panic!("no call to {key}: {:#?}", s.api_calls));
        assert_eq!(call.status, ApiStatus::Mapped, "{key}");
    }
    let unresolved: Vec<_> = s
        .api_calls
        .iter()
        // `_done.bind(3)` names a method, which the resolver leaves to the translator.
        .filter(|c| c.status == ApiStatus::Unresolved && !c.godot.ends_with(".bind"))
        .map(|c| &c.godot)
        .collect();
    assert!(unresolved.is_empty(), "{unresolved:?}");
}
