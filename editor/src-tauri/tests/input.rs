//! Native viewport input (M1 phase 1.9d/e): mouse gestures over the viewport become camera moves
//! and gizmo drags in Rust, matching the web UI's Godot-style navigation. Positions are viewport
//! pixels with y down (like the page's).

use concordia_editor::input::{
    Action, Button, GizmoStep, Input, Nav, NavSettings, Navigator, Swipe,
};

fn down(button: Button, x: f64, y: f64, alt: bool, shift: bool) -> Input {
    Input::Down {
        button,
        x,
        y,
        alt,
        shift,
    }
}

fn nav(n: Nav) -> Option<Action> {
    Some(Action::Nav(n))
}

#[test]
fn middle_drag_orbits_by_the_pointer_delta() {
    let mut n = Navigator::default();
    assert_eq!(
        n.handle(down(Button::Middle, 100.0, 100.0, false, false), true),
        nav(Nav::default())
    );
    let moved = n.handle(Input::Drag { x: 110.0, y: 105.0 }, true);
    assert_eq!(
        moved,
        nav(Nav {
            orbit: Some([10.0, 5.0]),
            ..Nav::default()
        })
    );
    assert_eq!(n.handle(Input::Up, true), nav(Nav::default()));
    assert_eq!(
        n.handle(Input::Drag { x: 120.0, y: 95.0 }, true),
        None,
        "no drag after release"
    );
}

#[test]
fn shift_pans_and_alt_left_emulates_the_middle_button() {
    let mut n = Navigator::default();
    n.handle(down(Button::Left, 100.0, 100.0, true, true), true);
    let moved = n.handle(Input::Drag { x: 104.0, y: 100.0 }, true);
    assert_eq!(
        moved,
        nav(Nav {
            pan: Some([4.0, 0.0]),
            ..Nav::default()
        })
    );
}

#[test]
fn plain_left_clicks_and_presses_outside_the_viewport_go_to_the_page() {
    let mut n = Navigator::default();
    assert_eq!(
        n.handle(down(Button::Left, 100.0, 100.0, false, false), true),
        None,
        "selection stays in the web UI"
    );
    assert_eq!(n.handle(Input::Drag { x: 150.0, y: 100.0 }, true), None);
    assert_eq!(
        n.handle(down(Button::Middle, 100.0, 100.0, false, false), false),
        None,
        "outside the slot"
    );
}

#[test]
fn a_drag_that_leaves_the_viewport_keeps_steering() {
    let mut n = Navigator::default();
    n.handle(down(Button::Middle, 100.0, 100.0, false, false), true);
    assert!(
        n.handle(Input::Drag { x: 900.0, y: 100.0 }, false)
            .is_some()
    );
}

fn zoom(z: f32) -> Option<Action> {
    nav(Nav {
        zoom: Some(z),
        ..Nav::default()
    })
}

/// A vertical scroll: `precise` for a trackpad's pixel deltas, otherwise a wheel's line deltas.
/// (A precise scroll counts as a wheel here: these tests set the trackpad swipe to zoom.)
fn scroll(dy: f64, precise: bool) -> Input {
    Input::Scroll {
        dx: 0.0,
        dy,
        precise,
    }
}

/// A two-finger trackpad swipe (precise deltas, content-moves direction).
fn swipe(dx: f64, dy: f64) -> Input {
    Input::Scroll {
        dx,
        dy,
        precise: true,
    }
}

/// A navigator whose trackpad swipe zooms, as every swipe did before ADR-0383's trackpad step.
fn zooming_swipes() -> Navigator {
    let mut n = Navigator::default();
    n.set_settings(NavSettings::default().with_swipe(Swipe::Zoom));
    n
}

/// ADR-0383: zoom follows how far the scroll moved, not how many events it sent.
#[test]
fn zoom_follows_the_scroll_distance() {
    let mut n = zooming_swipes();
    // A wheel notch (one line) is one step; content moving up (dy > 0) zooms in.
    assert_eq!(n.handle(scroll(1.0, false), true), zoom(-1.0));
    assert_eq!(n.handle(scroll(-3.0, false), true), zoom(3.0));
    // A trackpad's pixels: 100 make one step, so 50 small events make a few steps, not 50.
    assert_eq!(n.handle(scroll(50.0, true), true), zoom(-0.5));
    assert_eq!(n.handle(scroll(-4.0, true), true), zoom(0.04));
    assert_eq!(n.handle(scroll(0.0, true), true), None);
    assert_eq!(n.handle(scroll(f64::NAN, true), true), None);
    assert_eq!(n.handle(scroll(1.0, false), false), None);
}

#[test]
fn the_settings_scale_zoom_orbit_and_pan() {
    let mut n = Navigator::default();
    n.set_settings(
        NavSettings::new(0.5, 2.0, 0.25, true)
            .unwrap()
            .with_swipe(Swipe::Zoom),
    );
    // Inverted and halved: content up now zooms out, by half.
    assert_eq!(n.handle(scroll(1.0, false), true), zoom(0.5));
    n.handle(down(Button::Middle, 100.0, 100.0, false, false), true);
    assert_eq!(
        n.handle(Input::Drag { x: 110.0, y: 104.0 }, true),
        nav(Nav {
            orbit: Some([20.0, 8.0]),
            ..Nav::default()
        })
    );
    n.handle(Input::Up, true);
    n.handle(down(Button::Middle, 100.0, 100.0, false, true), true);
    assert_eq!(
        n.handle(Input::Drag { x: 108.0, y: 100.0 }, true),
        nav(Nav {
            pan: Some([2.0, 0.0]),
            ..Nav::default()
        })
    );
}

#[test]
fn settings_outside_their_range_are_refused() {
    assert_eq!(
        NavSettings::default(),
        NavSettings::new(1.0, 1.0, 1.0, false).unwrap()
    );
    for bad in [0.0, 0.05, 5.5, f32::NAN, f32::INFINITY] {
        assert!(
            NavSettings::new(bad, 1.0, 1.0, false).is_err(),
            "zoom {bad}"
        );
        assert!(
            NavSettings::new(1.0, bad, 1.0, false).is_err(),
            "orbit {bad}"
        );
        assert!(NavSettings::new(1.0, 1.0, bad, false).is_err(), "pan {bad}");
    }
    let err = NavSettings::new(9.0, 1.0, 1.0, false).unwrap_err();
    assert!(err.contains("zoom sensitivity"), "{err}");
}

#[test]
fn queued_moves_merge_into_one() {
    let a = Nav {
        orbit: Some([1.0, 2.0]),
        ..Nav::default()
    };
    let b = Nav {
        orbit: Some([3.0, -1.0]),
        zoom: Some(1.0),
        ..Nav::default()
    };
    assert_eq!(
        a.merge(b),
        Nav {
            orbit: Some([4.0, 1.0]),
            zoom: Some(1.0),
            ..Nav::default()
        }
    );
}

#[test]
fn pressing_a_gizmo_handle_drags_it_natively() {
    let mut n = Navigator::default();
    let shown = std::rc::Rc::new(std::cell::Cell::new(true));
    let gizmo = shown.clone();
    // The engine's hit-test: the x handle's tip at (160, 100), within 10 px, while shown.
    n.set_hit_test(Box::new(move |x, y| {
        (gizmo.get() && (x - 160.0).hypot(y - 100.0) <= 10.0)
            .then(|| ("e1".to_owned(), "x".to_owned()))
    }));
    let begin = n.handle(down(Button::Left, 163.0, 98.0, false, false), true);
    assert_eq!(
        begin,
        Some(Action::Gizmo(GizmoStep::Begin {
            entity: "e1".into(),
            axis: "x".into(),
            x: 163.0,
            y: 98.0
        }))
    );
    assert_eq!(
        n.handle(Input::Drag { x: 180.0, y: 98.0 }, true),
        Some(Action::Gizmo(GizmoStep::Move { x: 180.0, y: 98.0 }))
    );
    assert_eq!(
        n.handle(Input::Up, true),
        Some(Action::Gizmo(GizmoStep::End))
    );
    assert_eq!(
        n.handle(down(Button::Left, 100.0, 100.0, false, false), true),
        None,
        "a miss is a page click"
    );
    shown.set(false);
    assert_eq!(
        n.handle(down(Button::Left, 160.0, 100.0, false, false), true),
        None,
        "no gizmo, no drag"
    );
}

#[test]
fn view_updates_to_the_page_are_throttled_but_the_last_always_arrives() {
    use concordia_editor::input::Throttle;
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    let ms = |n| t0 + Duration::from_millis(n);
    let mut throttle = Throttle::new(Duration::from_millis(16));
    assert_eq!(
        throttle.offer(1, ms(0)),
        Some(1),
        "the first passes at once"
    );
    assert_eq!(throttle.offer(2, ms(5)), None, "too soon: held");
    assert_eq!(throttle.offer(3, ms(9)), None, "a newer one replaces it");
    assert!(throttle.has_pending());
    assert_eq!(
        throttle.flush(),
        Some(3),
        "the latest is delivered when things go quiet"
    );
    assert_eq!(throttle.flush(), None);
    assert_eq!(
        throttle.offer(4, ms(20)),
        Some(4),
        "after the interval, passes again"
    );
}

// M18 18.3 (ADR-0381): while another workspace tab shows, the native view is hidden and its input
// must not take presses, drags or wheel turns meant for the tab's page content.
#[test]
fn a_hidden_viewport_passes_every_event_through() {
    let mut n = Navigator::default();
    n.set_visible(false);
    assert_eq!(
        n.handle(down(Button::Middle, 100.0, 100.0, false, false), true),
        None
    );
    assert_eq!(
        n.handle(down(Button::Left, 100.0, 100.0, true, false), true),
        None
    );
    assert_eq!(n.handle(scroll(3.0, false), true), None);
    n.set_visible(true);
    assert_eq!(
        n.handle(down(Button::Middle, 100.0, 100.0, false, false), true),
        nav(Nav::default())
    );
}

#[test]
fn hiding_the_viewport_drops_a_drag_in_progress() {
    let mut n = Navigator::default();
    n.handle(down(Button::Middle, 100.0, 100.0, false, false), true);
    n.set_visible(false);
    n.set_visible(true);
    assert_eq!(n.handle(Input::Drag { x: 120.0, y: 95.0 }, true), None);
    assert_eq!(n.handle(Input::Up, true), None);
}

#[test]
fn the_pages_settings_are_read_and_checked() {
    let read = |v: serde_json::Value| serde_json::from_value::<NavSettings>(v);
    let ok = read(serde_json::json!({
        "zoomSensitivity": 0.5, "orbitSensitivity": 2.0, "panSensitivity": 0.25, "invertZoom": true,
        "trackpadSwipe": "orbit"
    }));
    assert_eq!(
        ok.unwrap(),
        NavSettings::new(0.5, 2.0, 0.25, true)
            .unwrap()
            .with_swipe(Swipe::Orbit)
    );
    let unknown = read(serde_json::json!({
        "zoomSensitivity": 1.0, "orbitSensitivity": 1.0, "panSensitivity": 1.0, "invertZoom": false,
        "trackpadSwipe": "spin"
    }));
    assert!(unknown.is_err());
    let high = read(serde_json::json!({
        "zoomSensitivity": 50.0, "orbitSensitivity": 1.0, "panSensitivity": 1.0, "invertZoom": false,
        "trackpadSwipe": "pan"
    }));
    assert!(high.unwrap_err().to_string().contains("zoom sensitivity"));
    assert!(read(serde_json::json!({"zoomSensitivity": 1.0})).is_err());
}

fn pan(dx: f32, dy: f32) -> Option<Action> {
    nav(Nav {
        pan: Some([dx, dy]),
        ..Nav::default()
    })
}

/// ADR-0383, the author's choice: a two-finger swipe pans; a mouse wheel still zooms.
#[test]
fn a_trackpad_swipe_pans_by_default_and_a_wheel_zooms() {
    let mut n = Navigator::default();
    // The scene follows the fingers, like a drag.
    assert_eq!(n.handle(swipe(6.0, -4.0), true), pan(6.0, -4.0));
    assert_eq!(n.handle(scroll(1.0, false), true), zoom(-1.0));
    assert_eq!(n.handle(swipe(0.0, 0.0), true), None);
    assert_eq!(n.handle(swipe(5.0, 5.0), false), None);
    n.set_settings(NavSettings::new(1.0, 1.0, 0.5, false).unwrap());
    assert_eq!(n.handle(swipe(6.0, -4.0), true), pan(3.0, -2.0));
}

#[test]
fn the_swipe_setting_can_orbit_or_zoom_instead() {
    let mut n = Navigator::default();
    n.set_settings(NavSettings::default().with_swipe(Swipe::Orbit));
    assert_eq!(
        n.handle(swipe(6.0, -4.0), true),
        nav(Nav {
            orbit: Some([6.0, -4.0]),
            ..Nav::default()
        })
    );
    n.set_settings(NavSettings::default().with_swipe(Swipe::Zoom));
    assert_eq!(n.handle(swipe(30.0, 50.0), true), zoom(-0.5));
}

/// Pinching zooms so the scene follows the fingers: spreading them by 10% is one step in.
#[test]
fn pinching_zooms_with_the_fingers() {
    fn steps(n: &mut Navigator, by: f64) -> f32 {
        match n.handle(Input::Magnify { by }, true) {
            Some(Action::Nav(Nav { zoom: Some(z), .. })) => z,
            other => panic!("expected a zoom, got {other:?}"),
        }
    }
    let mut n = Navigator::default();
    assert!((steps(&mut n, 0.1) - -1.0).abs() < 1e-4);
    assert!((steps(&mut n, -0.0909091) - 1.0).abs() < 1e-4);
    assert_eq!(n.handle(Input::Magnify { by: 0.0 }, true), None);
    assert_eq!(
        n.handle(Input::Magnify { by: -1.0 }, true),
        None,
        "a pinch to nothing"
    );
    assert_eq!(n.handle(Input::Magnify { by: f64::NAN }, true), None);
    assert_eq!(n.handle(Input::Magnify { by: 0.1 }, false), None);
}
