//! Focus from gameplay (M21 21.49; Unreal's `SetFocus`, `HasKeyboardFocus` and navigation rules;
//! Godot's `grab_focus`, `release_focus`, `gui_get_focus_owner`, `find_valid_focus_neighbor`)
//! and the gamepad's default UI navigation.
//!
//! Buttons A (0, 0)–(40, 40) and B (100, 0)–(140, 40) on a 400 × 300 root; D, disabled, below.
//! A `UiFocusRequest` raised between ticks is delivered on the next one, before its input:
//! `focus: true` focuses a focusable widget, `false` unfocuses the widget that has focus. Every
//! focusable widget carries its resolved `UiNavigation`: A's right and next are B, B's left and
//! previous are A (Tab order wraps, so A's previous is B too). The starter map's `ui_right`
//! reads the d-pad, so a d-pad right press moves focus from A to B.

mod common;

use common::play::{Play, click, tap};
use concordia_core::id::EntityId;
use concordia_ui::*;
use serde_json::json;

fn state(play: &mut Play, id: &str) -> UiState {
    serde_json::from_value(play.get(id, "UiState")).unwrap_or_default()
}

fn id(s: &str) -> EntityId {
    serde_json::from_value(json!(s)).unwrap()
}

fn request(play: &mut Play, widget: &str, focus: bool) {
    let world = play.engine.play_world_mut().unwrap();
    world.signal(id(widget), UiFocusRequest { focus });
}

fn pad(button: &str, pressed: bool) -> serde_json::Value {
    json!({"GamepadButton": {"gamepad": 0, "button": button, "pressed": pressed}})
}

#[test]
fn scripts_set_and_clear_focus_and_read_the_navigation() {
    let mut play = Play::new(1);
    let root = play.root();
    let a = play.pinned(&root, [0.0, 0.0, 40.0, 40.0], json!({"UiButton": {}}));
    let b = play.pinned(&root, [100.0, 0.0, 140.0, 40.0], json!({"UiButton": {}}));
    let d = play.pinned(
        &root,
        [0.0, 100.0, 40.0, 140.0],
        json!({"UiButton": {}, "UiState": {"disabled": true}}),
    );
    play.tick(vec![]);
    let nav: UiNavigation = serde_json::from_value(play.get(&a, "UiNavigation")).unwrap();
    assert_eq!(
        (nav.right, nav.next, nav.prev),
        (Some(id(&b)), Some(id(&b)), Some(id(&b)))
    );
    assert_eq!(nav.toward(NavDir::Left), None, "nothing left of A");
    assert!(
        play.get(&d, "UiNavigation").is_null(),
        "a disabled widget has none"
    );

    request(&mut play, &b, true);
    play.tick(vec![]);
    assert!(state(&mut play, &b).focused);
    let changed = play.signals::<UiFocusChanged>();
    assert_eq!(changed, [(b.clone(), UiFocusChanged { focused: true })]);

    request(&mut play, &d, true);
    play.tick(vec![]);
    assert!(state(&mut play, &b).focused, "a disabled widget ignores it");
    request(&mut play, &a, false);
    play.tick(vec![]);
    assert!(
        state(&mut play, &b).focused,
        "only the focused widget gives focus up"
    );
    request(&mut play, &b, false);
    play.tick(vec![]);
    assert!(!state(&mut play, &b).focused);
}

#[test]
fn the_gamepad_moves_focus_by_default() {
    let mut play = Play::new(1);
    let root = play.root();
    let a = play.pinned(&root, [0.0, 0.0, 40.0, 40.0], json!({"UiButton": {}}));
    let b = play.pinned(&root, [100.0, 0.0, 140.0, 40.0], json!({"UiButton": {}}));
    request(&mut play, &a, true);
    play.tick(vec![]);
    assert!(state(&mut play, &a).focused);
    play.tick(vec![pad("DPadRight", true)]);
    play.tick(vec![pad("DPadRight", false)]);
    assert!(state(&mut play, &b).focused, "d-pad right");
}

/// M21 21.51 (gap 64): `UiFocus.mode` (Unreal's `SetIsFocusable`, Godot's `focus_mode`). A
/// `None` button never takes focus (click, Tab, script) but still presses; a `Click` button
/// takes it from a click or a script, and Tab passes it by.
#[test]
fn a_widget_can_refuse_focus_or_take_it_by_click_only() {
    let mut play = Play::new(1);
    let root = play.root();
    let a = play.pinned(&root, [0.0, 0.0, 40.0, 40.0], json!({"UiButton": {}}));
    let never = play.pinned(
        &root,
        [100.0, 0.0, 140.0, 40.0],
        json!({"UiButton": {}, "UiFocus": {"mode": "None"}}),
    );
    let by_click = play.pinned(
        &root,
        [200.0, 0.0, 240.0, 40.0],
        json!({"UiButton": {}, "UiFocus": {"mode": "Click"}}),
    );
    play.tick(vec![]);
    let nav: UiNavigation = serde_json::from_value(play.get(&a, "UiNavigation")).unwrap();
    assert_eq!(
        (nav.right, nav.next),
        (None, Some(id(&a))),
        "navigation skips both"
    );
    assert!(play.get(&never, "UiNavigation").is_null());
    assert!(play.get(&by_click, "UiNavigation").is_null());

    click(&mut play, 120.0, 20.0);
    assert!(
        !state(&mut play, &never).focused,
        "a click doesn't focus it"
    );
    let pressed = play.signals::<UiPressed>();
    assert!(
        pressed.iter().any(|(w, _)| *w == never),
        "it still presses: {pressed:?}"
    );
    request(&mut play, &never, true);
    play.tick(vec![]);
    assert!(!state(&mut play, &never).focused, "nor does a script");

    click(&mut play, 220.0, 20.0);
    assert!(state(&mut play, &by_click).focused, "a click focuses it");
    tap(&mut play, "Tab");
    assert!(
        state(&mut play, &a).focused,
        "Tab goes on to the navigable button"
    );
    tap(&mut play, "Tab");
    assert!(
        state(&mut play, &a).focused,
        "and stays there: the others are skipped"
    );
    request(&mut play, &by_click, true);
    play.tick(vec![]);
    assert!(state(&mut play, &by_click).focused, "a script focuses it");

    // A script turns focus off at run time by writing the component.
    play.ok(
        "component.set",
        json!({"entity": a, "component": "UiFocus", "value": {"mode": "None"}, "world": "play"}),
    );
    play.tick(vec![]);
    assert!(
        play.get(&a, "UiNavigation").is_null(),
        "{:?}",
        play.get(&a, "UiFocus")
    );
}
