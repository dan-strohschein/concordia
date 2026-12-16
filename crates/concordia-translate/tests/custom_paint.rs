//! M21 21.31 acceptance: a GDScript control that paints itself (`_draw` with `draw_line`,
//! `draw_polyline`, `draw_arc`, `draw_circle`, `draw_colored_polygon`, `draw_rect`,
//! `draw_texture`, `draw_set_transform` and `draw_string`, redrawn by `queue_redraw`) resolves
//! every one of those calls to an entry naming `UiCanvas`, through the `custom_paint` idiom.

use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::{EngineTarget, Maps};

const RING: &str = r#"extends Control

var lit := false
var points: PackedVector2Array = []

func set_lit(value: bool) -> void:
	lit = value
	queue_redraw()

func _draw() -> void:
	var middle := size * 0.5
	draw_rect(Rect2(Vector2.ZERO, size), Color(0, 0, 0, 0.5))
	draw_rect(Rect2(Vector2.ZERO, size), Color.WHITE, false, 2.0)
	draw_colored_polygon(points, Color.RED)
	draw_polyline(points, Color.WHITE, 2.0, true)
	draw_arc(middle, 20.0, 0.0, TAU, 48, Color.GOLD, 1.6, true)
	draw_circle(middle, 6.0, Color.WHITE)
	draw_line(Vector2.ZERO, middle, Color.BLUE, -1.0)
	draw_set_transform(middle, 0.5, Vector2.ONE)
	draw_texture(null, Vector2.ZERO)
	draw_string(get_theme_default_font(), middle, "Lv 3")
"#;

const CALLS: [&str; 10] = [
    "CanvasItem.queue_redraw",
    "CanvasItem.draw_rect",
    "CanvasItem.draw_colored_polygon",
    "CanvasItem.draw_polyline",
    "CanvasItem.draw_arc",
    "CanvasItem.draw_circle",
    "CanvasItem.draw_line",
    "CanvasItem.draw_set_transform",
    "CanvasItem.draw_texture",
    "CanvasItem.draw_string",
];

#[test]
fn a_self_painting_control_maps_every_draw_call() {
    let maps = Maps::builtin().unwrap();
    let s = structure(RING, &maps.api).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    for expected in CALLS {
        let call = s
            .api_calls
            .iter()
            .find(|c| c.godot == expected)
            .unwrap_or_else(|| panic!("{expected} not found in {:#?}", s.api_calls));
        let want = match expected {
            "CanvasItem.draw_string" => ApiStatus::Partial,
            _ => ApiStatus::Mapped,
        };
        assert_eq!(call.status, want, "{expected}");
    }
}

/// Every `CanvasItem` paint entry targets `UiCanvas`, and `_draw` / `queue_redraw` name the
/// `custom_paint` idiom, which says to rebuild the canvas with a command.
#[test]
fn paint_entries_target_ui_canvas_through_the_custom_paint_idiom() {
    let maps = Maps::builtin().unwrap();
    let paint: Vec<_> = maps
        .api
        .entries
        .iter()
        .filter(|e| e.godot.starts_with("CanvasItem.draw_") || e.godot == "CanvasItem._draw")
        .collect();
    assert!(paint.len() >= 18, "{}", paint.len());
    for e in &paint {
        assert!(
            e.engine.iter().any(|t| matches!(
                t,
                EngineTarget::Component(c) if c.starts_with("UiCanvas")
            )),
            "{}",
            e.godot
        );
    }
    for key in ["CanvasItem._draw", "CanvasItem.queue_redraw"] {
        let e = maps.api.entries.iter().find(|e| e.godot == key).unwrap();
        assert_eq!(e.idiom.as_deref(), Some("custom_paint"), "{key}");
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
    }
    let idiom = maps.idioms.get("custom_paint").unwrap();
    assert!(idiom.rule.contains("UiCanvas") && idiom.rule.contains("command"));
}
