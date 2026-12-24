//! Node-level signals (M21 21.91, ADR-0526; 21.92, ADR-0527) against Godot's `Control`
//! documentation. Since 21.92 (the author's decision of 2026-12-20: input is processed at the
//! start of the frame, before gameplay, as in Unreal) `ui.interact` raises every signal for the
//! tick that sees the input, so handlers run on it, as Godot's do: what a test reads after a step
//! is that tick's deliveries, and nothing is left pending (21.91 delivered them a tick later).
//!
//! Layout: a 400 × 300 root; panel P (100, 100)–(300, 200) stops the pointer; inside it C
//! (120, 120)–(180, 160) stops it and B (200, 120)–(260, 160) is a button that passes it on
//! (Godot `MOUSE_FILTER_PASS`, the engine's `Auto`); an `Ignore` node I covers (100, 100)–(140,
//! 110).
//!
//! - **Hover** (`mouse_entered`/`mouse_exited`: the control's or any child's area): over C, P and
//!   C enter; moving to (250, 180), still in P, only C leaves; at (10, 10) P leaves. I never
//!   gets one.
//! - **Input** (`gui_input`): a press at (150, 140) reaches C only (C stops it), at C-local
//!   (30, 20); a press at (230, 140) reaches B at (30, 20), then P at (130, 40) (B passes it).
//!   A move from (150, 140) to (152, 141) is one motion of (2, 1) to C.
//! - **Visibility** (`visibility_changed`: its own `visible` or its tree's): hiding P raises
//!   false on P, C, B and I; showing it raises true on each; an unchanged tick raises nothing.
//! - **Buttons and capture** (21.92; Godot's `InputEventMouseButton.button_index` and its press
//!   grab, Unreal's mouse capture): a right press at (150, 140) reaches C as `Right`; dragged to
//!   (10, 10), outside every node, C still gets the motion at C-local (−110, −110) and the
//!   release; after that a move there reaches nobody.
//! - **Keys** (21.92; Godot's `gui_input` with `InputEventKey`, Unreal's `OnKeyDown`/`OnKeyUp`):
//!   with nothing focused a key reaches nobody; once a click focuses B, `A` down and up reach B.
//! - **Key bubbling** (21.98, ADR-0533; Godot propagates an unaccepted `gui_input` key to the
//!   parent Controls until one calls `accept_event`, Unreal bubbles `OnKeyDown` until `Handled`):
//!   with B focused and P accepting `ArrowLeft`, `ArrowLeft` reaches B then P (not the root), and
//!   focus stays on B; `A`, which nobody accepts, reaches B, P and the root.
//! - **Visibility on the tick of the change** (21.98, ADR-0533; Godot emits `visibility_changed`
//!   inside the `visible` set, Unreal fires `OnVisibilityChanged` inside `SetVisibility`): a
//!   `PostPhysics` handler hides P when B is pressed on tick N; a `FrameEnd` reader gets P's
//!   `UiVisibilityChanged` on tick N (21.91–21.97: N + 1), a second `PostPhysics` reader (it ran
//!   before the change) on N + 1, each once, and nothing is left pending.

mod common;

use common::play::{Play, at, click, key, mouse};
use concordia_ui::*;
use serde_json::{Value, json};

fn node(play: &mut Play, parent: &str, ltrb: [f32; 4], pointer: &str, more: Value) -> String {
    let [l, t, r, b] = ltrb;
    let mut c = json!({
        "Parent": parent,
        "UiNode": {
            "position": {"Anchored": {"offsets": {"left": l, "top": t, "right": r, "bottom": b}}},
            "pointer": pointer,
        },
    });
    for (k, v) in more.as_object().unwrap() {
        c[k] = v.clone();
    }
    play.spawn(c)
}

struct Rig {
    play: Play,
    p: String,
    c: String,
    b: String,
    i: String,
}

fn rig() -> Rig {
    let mut play = Play::new(1);
    let root = play.root();
    let p = node(
        &mut play,
        &root,
        [100.0, 100.0, 300.0, 200.0],
        "Stop",
        json!({}),
    );
    let c = node(&mut play, &p, [20.0, 20.0, 80.0, 60.0], "Stop", json!({}));
    let b = node(
        &mut play,
        &p,
        [100.0, 20.0, 160.0, 60.0],
        "Auto",
        json!({"UiButton": {}}),
    );
    let i = node(&mut play, &p, [0.0, 0.0, 40.0, 10.0], "Ignore", json!({}));
    Rig { play, p, c, b, i }
}

fn hovers(play: &mut Play) -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = play
        .signals::<UiHoverChanged>()
        .into_iter()
        .map(|(e, s)| (e, s.hovered))
        .collect();
    v.sort();
    v
}

fn inputs(play: &mut Play) -> Vec<(String, UiPointerInput)> {
    play.signals::<UiPointerInput>()
}

/// Asserts the input tick left nothing for the next one.
fn nothing_pending(play: &mut Play) {
    let world = play.engine.play_world_mut().unwrap();
    assert!(world.pending_signals::<UiPointerInput>().is_empty());
    assert!(world.pending_signals::<UiHoverChanged>().is_empty());
    assert!(world.pending_signals::<UiKeyInput>().is_empty());
}

fn button(name: &str, pressed: bool) -> Value {
    json!({"MouseButton": {"button": name, "pressed": pressed}})
}

#[test]
fn hover_enters_the_node_and_its_ancestors_and_leaves_each_on_its_own() {
    let Rig {
        mut play, p, c, i, ..
    } = rig();
    play.tick(vec![at(150.0, 140.0)]);
    let got = hovers(&mut play);
    nothing_pending(&mut play);
    assert!(
        got.contains(&(p.clone(), true)) && got.contains(&(c.clone(), true)),
        "{got:?}"
    );
    assert!(!got.iter().any(|(e, _)| *e == i));
    play.tick(vec![]);
    assert!(hovers(&mut play).is_empty(), "no change, no signal");
    play.tick(vec![at(250.0, 180.0)]);
    assert_eq!(hovers(&mut play), vec![(c.clone(), false)]);
    play.tick(vec![at(10.0, 10.0)]);
    let got = hovers(&mut play);
    assert!(got.contains(&(p.clone(), false)) && !got.iter().any(|(e, _)| *e == c));
}

#[test]
fn pointer_events_reach_the_topmost_node_and_bubble_through_pass_nodes() {
    let Rig {
        mut play, p, c, b, ..
    } = rig();
    play.tick(vec![at(150.0, 140.0), mouse(true)]);
    let got = inputs(&mut play);
    let downs: Vec<_> = got
        .iter()
        .filter(|(_, e)| e.kind == UiPointerKind::ButtonDown)
        .collect();
    assert_eq!(downs.len(), 1, "{got:?}");
    assert_eq!(
        (downs[0].0.as_str(), downs[0].1.position),
        (c.as_str(), [30.0, 20.0])
    );
    assert_eq!(downs[0].1.button, Some(concordia_input::MouseButton::Left));
    nothing_pending(&mut play);
    play.tick(vec![mouse(false)]);
    play.tick(vec![at(152.0, 141.0)]);
    let got = inputs(&mut play);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (got[0].0.as_str(), got[0].1.kind),
        (c.as_str(), UiPointerKind::Motion)
    );
    assert_eq!(got[0].1.delta, [2.0, 1.0]);
    play.tick(vec![at(230.0, 140.0), mouse(true)]);
    // The tick's signals read back by entity; each receiver gets it once.
    let mut downs: Vec<(String, [f32; 2])> = inputs(&mut play)
        .into_iter()
        .filter(|(_, e)| e.kind == UiPointerKind::ButtonDown)
        .map(|(id, e)| (id, e.position))
        .collect();
    let mut want = vec![(b, [30.0, 20.0]), (p, [130.0, 40.0])];
    downs.sort_by(|x, y| x.0.cmp(&y.0));
    want.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(downs, want);
}

#[test]
fn hiding_a_node_changes_its_visibility_and_its_subtrees() {
    let Rig {
        mut play,
        p,
        c,
        b,
        i,
    } = rig();
    play.tick(vec![]);
    assert!(
        play.signals::<UiVisibilityChanged>().is_empty(),
        "first sight raises nothing"
    );
    let set = |play: &mut Play, visible: bool| {
        let mut node = play.get(&p, "UiNode");
        node["visible"] = json!(visible);
        play.ok(
            "component.set",
            json!({"entity": p, "component": "UiNode", "value": node, "world": "play"}),
        );
        play.tick(vec![]);
        let mut got: Vec<(String, bool)> = play
            .signals::<UiVisibilityChanged>()
            .into_iter()
            .map(|(e, s)| (e, s.visible))
            .collect();
        got.sort();
        got
    };
    let mut all = [p.clone(), c.clone(), b.clone(), i.clone()];
    all.sort();
    let hidden = set(&mut play, false);
    assert_eq!(
        hidden,
        all.iter().map(|e| (e.clone(), false)).collect::<Vec<_>>()
    );
    play.tick(vec![]);
    assert!(play.signals::<UiVisibilityChanged>().is_empty());
    let shown = set(&mut play, true);
    assert_eq!(
        shown,
        all.iter().map(|e| (e.clone(), true)).collect::<Vec<_>>()
    );
}

#[test]
fn every_button_reaches_the_node_and_a_press_captures_the_pointer() {
    use concordia_input::MouseButton;
    let Rig { mut play, c, .. } = rig();
    play.tick(vec![at(150.0, 140.0), button("Right", true)]);
    let got = inputs(&mut play);
    let downs: Vec<_> = got
        .iter()
        .filter(|(_, e)| e.kind == UiPointerKind::ButtonDown)
        .map(|(id, e)| (id.clone(), e.button))
        .collect();
    assert_eq!(downs, vec![(c.clone(), Some(MouseButton::Right))]);
    // Dragged off every node: the capture keeps C as the receiver.
    play.tick(vec![at(10.0, 10.0)]);
    let got = inputs(&mut play);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (got[0].0.as_str(), got[0].1.kind, got[0].1.position),
        (c.as_str(), UiPointerKind::Motion, [-110.0, -110.0])
    );
    play.tick(vec![button("Right", false)]);
    let got = inputs(&mut play);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (got[0].0.as_str(), got[0].1.kind, got[0].1.button),
        (
            c.as_str(),
            UiPointerKind::ButtonUp,
            Some(MouseButton::Right)
        )
    );
    // Released: over nothing, nothing hears the pointer.
    play.tick(vec![at(12.0, 12.0)]);
    assert!(inputs(&mut play).is_empty());
}

#[test]
fn keys_reach_the_focused_node() {
    let Rig { mut play, b, .. } = rig();
    play.tick(vec![key("A", true)]);
    assert!(play.signals::<UiKeyInput>().is_empty(), "nothing has focus");
    play.tick(vec![key("A", false)]);
    click(&mut play, 230.0, 140.0);
    // Since 21.98 an unaccepted key also bubbles to B's ancestors (see the bubbling test).
    let focused = |play: &mut Play, b: &str| -> Vec<(String, UiKeyInput)> {
        let all = play.signals::<UiKeyInput>();
        assert_eq!(all.len(), 3, "B, P and the root: {all:?}");
        all.into_iter().filter(|(id, _)| id == b).collect()
    };
    play.tick(vec![key("A", true)]);
    let down = focused(&mut play, &b);
    nothing_pending(&mut play);
    play.tick(vec![key("A", false)]);
    let up = focused(&mut play, &b);
    let a = concordia_input::KeyCode::A;
    assert_eq!(
        (down, up),
        (
            vec![(
                b.clone(),
                UiKeyInput {
                    key: a,
                    pressed: true,
                    echo: false,
                }
            )],
            vec![(
                b,
                UiKeyInput {
                    key: a,
                    pressed: false,
                    echo: false,
                }
            )]
        )
    );
}

#[test]
fn a_key_bubbles_from_the_focused_node_to_the_first_ancestor_that_accepts_it() {
    use concordia_input::KeyCode;
    let Rig { mut play, p, b, .. } = rig();
    play.tick(vec![]);
    play.ok(
        "component.set",
        json!({"entity": p, "component": "UiKeyAccept", "value": {"keys": ["ArrowLeft"]}, "world": "play"}),
    );
    click(&mut play, 230.0, 140.0);
    let receivers = |play: &mut Play, k: KeyCode| -> Vec<String> {
        play.signals::<UiKeyInput>()
            .into_iter()
            .filter(|(_, e)| e.key == k && e.pressed)
            .map(|(id, _)| id)
            .collect()
    };
    play.tick(vec![key("ArrowLeft", true)]);
    let mut want = vec![b.clone(), p.clone()];
    want.sort();
    let mut got = receivers(&mut play, KeyCode::ArrowLeft);
    got.sort();
    assert_eq!(
        got, want,
        "B ignores it, P accepts it, the root never sees it"
    );
    let focused: UiState = serde_json::from_value(play.get(&b, "UiState")).unwrap();
    assert!(focused.focused, "an accepted arrow doesn't move focus");
    play.tick(vec![key("ArrowLeft", false)]);
    play.tick(vec![key("A", true)]);
    let got = receivers(&mut play, KeyCode::A);
    assert_eq!(
        got.len(),
        3,
        "unaccepted, A reaches B, P and the root: {got:?}"
    );
    assert!(got.contains(&b) && got.contains(&p));
}

mod same_tick {
    use std::sync::{Arc, Mutex};

    use concordia_api::{ApiError, EngineModule, PlaySetup};
    use concordia_core::id::EntityId;
    use concordia_terra::{Phase, SystemCtx, World, system};

    use super::*;

    /// Ticks on which each reader saw a `UiVisibilityChanged` on P, and the tick P was hidden.
    #[derive(Default, Debug)]
    pub struct Log {
        pub hidden: Option<u64>,
        pub frame_end: Vec<u64>,
        pub post_physics: Vec<u64>,
    }

    #[derive(Debug)]
    pub struct Hider {
        pub log: Arc<Mutex<Log>>,
        pub panel: Arc<Mutex<Option<EntityId>>>,
    }

    impl EngineModule for Hider {
        fn name(&self) -> &'static str {
            "test.hider"
        }

        fn start_play(&self, _: &mut World) -> Result<PlaySetup, ApiError> {
            let mut setup = PlaySetup::default();
            let seen = |log: Arc<Mutex<Log>>, panel: Arc<Mutex<Option<EntityId>>>, late: bool| {
                move |world: &mut World, ctx: &SystemCtx<'_>| {
                    let p = panel.lock().unwrap().unwrap();
                    let n = world
                        .signals::<UiVisibilityChanged>()
                        .iter()
                        .filter(|(id, _)| *id == p)
                        .count();
                    let mut log = log.lock().unwrap();
                    let list = match late {
                        true => &mut log.frame_end,
                        false => &mut log.post_physics,
                    };
                    list.extend(std::iter::repeat_n(ctx.tick.0, n));
                }
            };
            let (log, panel) = (self.log.clone(), self.panel.clone());
            setup.schedule.add_in(
                Phase::PostPhysics,
                system(
                    "test.hide",
                    move |world: &mut World, ctx: &SystemCtx<'_>| {
                        if world.signals::<UiPressed>().is_empty() {
                            return;
                        }
                        let p = panel.lock().unwrap().unwrap();
                        if let Some(node) = world.get_mut::<UiNode>(p) {
                            node.visible = false;
                            log.lock().unwrap().hidden = Some(ctx.tick.0);
                        }
                    },
                ),
            );
            setup.schedule.add_in(
                Phase::PostPhysics,
                system(
                    "test.post_physics_reader",
                    seen(self.log.clone(), self.panel.clone(), false),
                )
                .after_if_present("test.hide"),
            );
            setup.schedule.add_in(
                Phase::FrameEnd,
                system(
                    "test.frame_end_reader",
                    seen(self.log.clone(), self.panel.clone(), true),
                ),
            );
            Ok(setup)
        }
    }
}

#[test]
fn hiding_a_panel_in_a_handler_raises_visibility_changed_on_that_tick() {
    use std::sync::{Arc, Mutex};
    let log = Arc::new(Mutex::new(same_tick::Log::default()));
    let panel = Arc::new(Mutex::new(None));
    let hider = same_tick::Hider {
        log: log.clone(),
        panel: panel.clone(),
    };
    let mut play = Play::with_modules(1, vec![Arc::new(hider)]);
    let root = play.root();
    let p = node(
        &mut play,
        &root,
        [100.0, 100.0, 300.0, 200.0],
        "Stop",
        json!({}),
    );
    let _b = node(
        &mut play,
        &p,
        [100.0, 20.0, 160.0, 60.0],
        "Auto",
        json!({"UiButton": {}}),
    );
    *panel.lock().unwrap() = Some(serde_json::from_value(json!(p)).unwrap());
    play.tick(vec![]);
    click(&mut play, 230.0, 140.0);
    let shown_now: Vec<(String, bool)> = play
        .signals::<UiVisibilityChanged>()
        .into_iter()
        .filter(|(id, _)| *id == p)
        .map(|(id, s)| (id, s.visible))
        .collect();
    assert_eq!(
        shown_now,
        vec![(p.clone(), false)],
        "read after the tick of the change"
    );
    {
        let world = play.engine.play_world_mut().unwrap();
        assert!(world.pending_signals::<UiVisibilityChanged>().is_empty());
    }
    play.tick(vec![]);
    play.tick(vec![]);
    let log = log.lock().unwrap();
    let n = log.hidden.expect("the handler hid P");
    assert_eq!(
        log.frame_end,
        vec![n],
        "a later phase reads it on the tick of the change"
    );
    assert_eq!(
        log.post_physics,
        vec![n + 1],
        "a reader that ran before the change reads it once, at its next run"
    );
}
