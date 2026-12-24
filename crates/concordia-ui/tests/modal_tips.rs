//! M21 21.109: modal boxes, key repeats, tooltips that hold widgets and root order.
//!
//! Expected values come from the behaviours they copy (no engine source read):
//! - **Modal** (UMG's modal with `SetInputMode` UI-only and a focus target; Godot's exclusive
//!   `Popup`/`AcceptDialog`): while shown the pointer reaches only its subtree, the pointer and
//!   the keys are consumed, focus moves to its first widget and Tab wraps inside it. With
//!   `close_on_outside_press` a press outside hides it (Godot's `Popup`); with `close_on_cancel`
//!   Escape does (`dialog_close_on_escape`).
//! - **Key repeat** (Godot's `is_echo`, Unreal's `IE_Repeat`): an echo of ↓ moves focus again as
//!   a press does, and reaches the focused node's `UiKeyInput` with `echo` set.
//! - **Widget tooltip** (Unreal's `SetToolTip(UWidget*)`, Godot's `_make_custom_tooltip`): the
//!   content root is laid out only while the tooltip shows, `TIP_OFFSET` (12, 18) from the hover
//!   point at its minimum size: hovering (150, 120) with an 80 × 40 tree puts it at
//!   (162, 138)–(242, 178). It is never hit: the pointer over it still hovers what is below.
//! - **Root order**: roots of equal `z` draw by `UiNode.order`, then id (what `move_child` sets).

mod common;

use common::play::{Play, at, click, key, tap};
use concordia_input::ConsumedActions;
use concordia_ui::*;
use serde_json::{Value, json};

fn state(play: &mut Play, id: &str) -> UiState {
    serde_json::from_value(play.get(id, "UiState")).unwrap_or_default()
}

fn pressed(play: &mut Play, id: &str) -> usize {
    play.signals::<UiPressed>()
        .iter()
        .filter(|(e, _)| e == id)
        .count()
}

fn visible(play: &mut Play, id: &str) -> bool {
    play.get(id, "UiNode")["visible"] != false
}

/// A root with a button behind (10, 10)–(90, 40) and a modal panel (100, 100)–(300, 200)
/// holding a button (120, 120)–(200, 150).
fn dialog(play: &mut Play, modal: Value) -> (String, String, String) {
    let root = play.root();
    let behind = play.pinned(&root, [10.0, 10.0, 90.0, 40.0], json!({"UiButton": {}}));
    let panel = play.pinned(
        &root,
        [100.0, 100.0, 300.0, 200.0],
        json!({ "UiModal": modal }),
    );
    let ok = play.pinned(&panel, [20.0, 20.0, 100.0, 50.0], json!({"UiButton": {}}));
    (behind, panel, ok)
}

#[test]
fn a_modal_holds_the_pointer_the_keys_and_focus() {
    let mut play = Play::new(1);
    let (behind, _, ok) = dialog(&mut play, json!({}));
    play.tick(vec![at(50.0, 25.0)]);
    assert!(state(&mut play, &ok).focused, "focus moves into the modal");
    let consumed = play.resource::<ConsumedActions>().unwrap();
    assert!(consumed.pointer_consumed() && consumed.keys_consumed());
    assert!(
        !state(&mut play, &behind).hovered,
        "the pointer doesn't reach below"
    );
    click(&mut play, 50.0, 25.0);
    assert_eq!(pressed(&mut play, &behind), 0, "blocked");
    tap(&mut play, "Tab");
    assert!(state(&mut play, &ok).focused, "Tab stays inside");
    assert!(!state(&mut play, &behind).focused);
    click(&mut play, 150.0, 130.0);
    assert_eq!(pressed(&mut play, &ok), 1, "its own widgets work");
}

#[test]
fn a_modal_closes_on_an_outside_press_or_cancel_when_asked() {
    let mut play = Play::new(1);
    let (behind, panel, _) = dialog(&mut play, json!({"close_on_outside_press": true}));
    click(&mut play, 150.0, 190.0);
    assert!(visible(&mut play, &panel), "a press inside keeps it");
    click(&mut play, 50.0, 25.0);
    assert!(!visible(&mut play, &panel), "a press outside hides it");
    assert_eq!(pressed(&mut play, &behind), 0, "and is used up");
    click(&mut play, 50.0, 25.0);
    assert_eq!(pressed(&mut play, &behind), 1, "below works once it's gone");

    let mut play = Play::new(1);
    let (_, panel, _) = dialog(&mut play, json!({"close_on_cancel": true}));
    click(&mut play, 50.0, 25.0);
    assert!(visible(&mut play, &panel), "no outside close asked");
    tap(&mut play, "Escape");
    assert!(!visible(&mut play, &panel), "Escape hides it");

    let mut play = Play::new(1);
    let (_, panel, _) = dialog(&mut play, json!({}));
    tap(&mut play, "Escape");
    assert!(visible(&mut play, &panel), "no cancel close asked");
}

fn echo(name: &str) -> Value {
    json!({"Key": {"key": name, "pressed": true, "echo": true}})
}

#[test]
fn key_repeats_move_focus_again_and_reach_the_focused_node() {
    let mut play = Play::new(1);
    let root = play.root();
    let ids: Vec<String> = [10.0, 110.0, 210.0]
        .into_iter()
        .map(|y| play.pinned(&root, [10.0, y, 90.0, y + 20.0], json!({"UiButton": {}})))
        .collect();
    tap(&mut play, "Tab");
    assert!(state(&mut play, &ids[0]).focused);
    play.tick(vec![key("ArrowDown", true)]);
    assert!(state(&mut play, &ids[1]).focused, "the press");
    play.tick(vec![echo("ArrowDown")]);
    assert!(state(&mut play, &ids[2]).focused, "the repeat moves again");
    let heard: Vec<UiKeyInput> = play
        .signals::<UiKeyInput>()
        .into_iter()
        .filter(|(e, _)| *e == ids[1])
        .map(|(_, k)| k)
        .collect();
    assert_eq!(
        heard,
        [UiKeyInput {
            key: concordia_input::KeyCode::ArrowDown,
            pressed: true,
            echo: true,
        }],
        "the node focused when the repeat arrived hears it as an echo"
    );
    play.tick(vec![key("ArrowDown", false)]);
    assert!(state(&mut play, &ids[2]).focused, "a release doesn't move");
}

#[test]
fn a_widget_tooltip_shows_its_tree_at_the_tooltip_and_is_never_hit() {
    let mut play = Play::new(1);
    let root = play.root();
    let tip = play.spawn(json!({
        "UiRoot": {"canvas": [400.0, 300.0], "z": 50},
        "UiNode": {"min_width": {"Px": 80.0}, "min_height": {"Px": 40.0}},
        "UiStyle": {"background": {"Solid": [0.1, 0.1, 0.1, 1.0]}},
    }));
    let icon = play.spawn(json!({
        "Parent": tip,
        "UiNode": {"min_width": {"Px": 16.0}, "min_height": {"Px": 16.0}},
        "UiStyle": {"background": {"Solid": [1.0, 0.0, 0.0, 1.0]}},
    }));
    play.pinned(
        &root,
        [100.0, 100.0, 200.0, 140.0],
        json!({"UiButton": {}, "UiTooltip": {"delay_ticks": 2, "content": tip}}),
    );
    let below = play.pinned(&root, [160.0, 140.0, 260.0, 200.0], json!({"UiButton": {}}));
    let laid = |play: &mut Play| -> Vec<(String, [f32; 4])> {
        let report = play.ok("ui.inspect", json!({"world": "play"}));
        report["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["root"] == tip.as_str())
            .map(|n| {
                let r = &n["rect"];
                let f = |k: &str| r[k].as_f64().unwrap() as f32;
                (
                    n["entity"].as_str().unwrap().to_owned(),
                    [f("x"), f("y"), f("w"), f("h")],
                )
            })
            .collect()
    };
    play.tick(vec![]);
    assert!(laid(&mut play).is_empty(), "hidden before any hover");
    play.tick(vec![at(150.0, 120.0)]);
    assert!(laid(&mut play).is_empty(), "still waiting out the delay");
    play.tick(vec![]);
    let nodes = laid(&mut play);
    let root_rect = nodes.iter().find(|(e, _)| *e == tip).map(|(_, r)| *r);
    assert_eq!(root_rect, Some([162.0, 138.0, 80.0, 40.0]), "{nodes:?}");
    assert!(nodes.iter().any(|(e, _)| *e == icon), "its children show");
    // Over the tooltip's box the pointer reaches the button below.
    play.tick(vec![at(200.0, 160.0)]);
    assert!(state(&mut play, &below).hovered, "the tooltip isn't hit");
    assert!(laid(&mut play).is_empty(), "leaving the owner hides it");
}

#[test]
fn roots_of_equal_z_draw_in_node_order() {
    let mut play = Play::new(1);
    let first = play.spawn(json!({"UiRoot": {"canvas": [400.0, 300.0]}, "UiNode": {"order": 1}}));
    let second = play.spawn(json!({"UiRoot": {"canvas": [400.0, 300.0]}, "UiNode": {"order": 0}}));
    let report = play.ok("ui.inspect", json!({"world": "edit"}));
    let roots: Vec<&str> = report["roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["entity"].as_str().unwrap())
        .collect();
    assert_eq!(
        roots,
        [second.as_str(), first.as_str()],
        "order 0 first (behind)"
    );
}
