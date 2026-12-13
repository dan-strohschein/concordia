//! Custom painting (M21 21.31): `UiCanvas` validation, the pure tessellation (strokes, mitres,
//! feathers, arcs, circles, polygon fills) and its draw list, mapped from the widget's local space
//! through the current transform, the root's canvas map and the frame's scale. Values derived by
//! hand; the GPU's drawing of triangles is checked in `concordia-render`'s `tests/ui.rs`.

mod common;

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use common::{Tree, close};
use concordia_api::{UiDrawList, UiFrame, UiPaint, UiQuad};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_ui::*;

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

// ---------------------------------------------------------------------------------------------
// Validation: each rule names its field.

#[test]
fn canvas_validation_names_the_element_and_field() {
    let bad = |e: DrawElement| {
        UiCanvas {
            elements: vec![DrawElement::Transform(IDENTITY), e],
            clip: true,
        }
        .check()
        .unwrap_err()
        .field_name()
        .unwrap()
        .to_owned()
    };
    let line = |from: [f32; 2]| DrawElement::Line {
        from,
        to: [1.0, 1.0],
        color: RED,
        width: 1.0,
        antialiased: false,
    };
    assert_eq!(bad(line([f32::NAN, 0.0])), "elements/1/from");
    assert_eq!(
        bad(DrawElement::Polyline {
            points: vec![[0.0, 0.0]],
            colors: vec![RED],
            width: 1.0,
            antialiased: false
        }),
        "elements/1/points"
    );
    assert_eq!(
        bad(DrawElement::Polyline {
            points: vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]],
            colors: vec![RED, GREEN],
            width: 1.0,
            antialiased: false
        }),
        "elements/1/colors"
    );
    assert_eq!(
        bad(DrawElement::Arc {
            center: [0.0; 2],
            radius: 4.0,
            start: 0.0,
            end: 1.0,
            points: 1,
            color: RED,
            width: 1.0,
            antialiased: false
        }),
        "elements/1/points"
    );
    assert_eq!(
        bad(DrawElement::Circle {
            center: [0.0; 2],
            radius: -1.0,
            color: RED,
            filled: true,
            width: 1.0,
            antialiased: false
        }),
        "elements/1/radius"
    );
    assert_eq!(
        bad(DrawElement::Rect {
            rect: [0.0, 0.0, -1.0, 1.0],
            color: RED,
            filled: true,
            width: 1.0
        }),
        "elements/1/rect"
    );
    assert_eq!(
        bad(DrawElement::Polygon {
            points: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            colors: vec![RED],
            uvs: vec![[0.0; 2]],
            texture: None
        }),
        "elements/1/uvs"
    );
    assert_eq!(
        bad(DrawElement::Texture {
            texture: "builtin:texture/x".parse().unwrap(),
            position: [0.0; 2],
            size: None,
            region: Some([0, 0, 0, 4]),
            tint: [1.0; 4]
        }),
        "elements/1/region"
    );
    assert_eq!(
        bad(DrawElement::Text {
            position: [0.0; 2],
            text: "x".into(),
            font: None,
            size: 0.0,
            color: RED,
            align: TextAlign::Start,
            width: None,
            outline: 0.0,
        }),
        "elements/1/size"
    );
    assert_eq!(
        bad(DrawElement::Transform([
            1.0,
            0.0,
            0.0,
            f32::INFINITY,
            0.0,
            0.0
        ])),
        "elements/1/transform"
    );
    let many = UiCanvas {
        elements: vec![DrawElement::Transform(IDENTITY); MAX_ELEMENTS + 1],
        clip: true,
    };
    assert_eq!(many.check().unwrap_err().field_name(), Some("elements"));
    // Godot's defaults are valid: a hairline (-1) and one color for many points.
    let mut ok = UiCanvas::default();
    ok.line([0.0; 2], [5.0, 5.0], RED, -1.0)
        .polyline(vec![[0.0; 2], [1.0, 0.0], [1.0, 1.0]], RED, 2.0)
        .circle([3.0; 2], 2.0, BLUE)
        .string([0.0, 12.0], "hi", 12.0, GREEN);
    assert!(ok.check().is_ok());
}

/// The component round-trips through JSON and postcard (the scene and journal formats).
#[test]
fn canvas_round_trips_through_json_and_postcard() {
    let mut c = UiCanvas::default();
    c.set_transform([4.0, 5.0], 0.5, [2.0, 1.0])
        .arc([1.0, 2.0], 3.0, 0.0, PI, 16, RED, 2.0)
        .colored_polygon(vec![[0.0; 2], [4.0, 0.0], [0.0, 4.0]], BLUE)
        .string([0.0, 10.0], "Hello", 14.0, GREEN);
    let json = serde_json::to_string(&c).unwrap();
    assert_eq!(serde_json::from_str::<UiCanvas>(&json).unwrap(), c);
    let bytes = postcard::to_allocvec(&c).unwrap();
    assert_eq!(postcard::from_bytes::<UiCanvas>(&bytes).unwrap(), c);
}

// ---------------------------------------------------------------------------------------------
// Tessellation.

fn area(t: &Tri) -> f32 {
    let [a, b, c] = t.points;
    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
}

fn total_area(tris: &[Tri]) -> f32 {
    tris.iter().map(area).sum()
}

fn has_point(tris: &[Tri], p: [f32; 2]) -> bool {
    tris.iter()
        .flat_map(|t| t.points)
        .any(|q| close(q[0], p[0]) && close(q[1], p[1]))
}

/// A 4 px line from (0, 10) to (20, 10): one quad, y 8..12, 80 px².
#[test]
fn stroke_of_a_segment_is_a_quad_of_its_width() {
    let tris = stroke(&[[0.0, 10.0], [20.0, 10.0]], &[RED], 4.0, false);
    assert_eq!(tris.len(), 2);
    assert!(close(total_area(&tris), 80.0));
    for p in [[0.0, 8.0], [0.0, 12.0], [20.0, 8.0], [20.0, 12.0]] {
        assert!(has_point(&tris, p), "{p:?} in {tris:?}");
    }
    assert!(tris.iter().flat_map(|t| t.colors).all(|c| c == RED));
}

/// Feathered: rings at ±2.5 (alpha 0) and ±1.5 (alpha 1), so the coverage integrates to the
/// width: core 3 px plus two half-pixel ramps = 4 px × 20 px.
#[test]
fn feathered_stroke_ramps_one_pixel_across_each_edge() {
    let tris = stroke(&[[0.0, 10.0], [20.0, 10.0]], &[RED], 4.0, true);
    assert_eq!(tris.len(), 6);
    assert!(close(total_area(&tris), 100.0));
    let alpha_at = |y: f32| {
        tris.iter()
            .flat_map(|t| t.points.into_iter().zip(t.colors))
            .find(|(p, _)| close(p[1], y))
            .map(|(_, c)| c[3])
    };
    assert_eq!(alpha_at(7.5), Some(0.0));
    assert_eq!(alpha_at(8.5), Some(1.0));
    assert_eq!(alpha_at(11.5), Some(1.0));
    assert_eq!(alpha_at(12.5), Some(0.0));
}

/// A hairline is one pixel; a half-pixel line is one pixel at half alpha.
#[test]
fn hairlines_and_thin_lines_are_one_pixel() {
    assert_eq!(hairline_width(-1.0, 3.0), 1.0);
    assert_eq!(hairline_width(0.0, 3.0), 1.0);
    assert_eq!(hairline_width(2.0, 3.0), 6.0);
    let thin = stroke(&[[0.0, 0.0], [10.0, 0.0]], &[RED], 0.5, false);
    assert!(close(total_area(&thin), 10.0));
    assert!(thin.iter().flat_map(|t| t.colors).all(|c| c[3] == 0.5));
}

/// A right-angle corner at (10, 0) of a 2 px line: the mitre's outer point is (11, -1) and its
/// inner point (9, 1), √2 half-widths out along the bisector.
#[test]
fn polyline_joins_are_mitred() {
    let tris = stroke(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], &[RED], 2.0, false);
    assert_eq!(tris.len(), 4);
    assert!(has_point(&tris, [11.0, -1.0]), "{tris:?}");
    assert!(has_point(&tris, [9.0, 1.0]), "{tris:?}");
    // Area: two 10 × 2 strips sharing the corner square (1 × 1 in, 1 × 1 out of each).
    assert!(close(total_area(&tris), 40.0));
}

/// A hairpin's mitre is cut at four half-widths rather than shooting off.
#[test]
fn sharp_mitres_are_limited() {
    let tris = stroke(&[[0.0, 0.0], [10.0, 0.0], [0.0, 0.1]], &[RED], 2.0, false);
    let far = tris
        .iter()
        .flat_map(|t| t.points)
        .map(|p| p[0])
        .fold(0.0, f32::max);
    assert!(far <= 10.0 + 4.0 + 1e-3, "{far}");
    assert!(far > 11.0, "the join still reaches past the corner: {far}");
}

/// A square outline whose last point repeats its first closes: four segments, every corner
/// mitred (no butt ends), and its area is the 12 × 12 outer square less the 8 × 8 inner one.
#[test]
fn a_repeated_first_point_closes_the_outline() {
    let square = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [0.0, 10.0],
        [0.0, 0.0],
    ];
    let tris = stroke(&square, &[RED], 2.0, false);
    assert_eq!(tris.len(), 8);
    assert!(close(total_area(&tris), 144.0 - 64.0));
    assert!(has_point(&tris, [-1.0, -1.0]));
    assert!(has_point(&tris, [1.0, 1.0]));
}

/// Repeated points are dropped (with their colors); one point draws nothing.
#[test]
fn degenerate_strokes_draw_nothing_or_skip_repeats() {
    assert!(stroke(&[[1.0, 1.0], [1.0, 1.0]], &[RED], 2.0, false).is_empty());
    let tris = stroke(
        &[[0.0, 0.0], [0.0, 0.0], [10.0, 0.0]],
        &[RED, GREEN, BLUE],
        2.0,
        false,
    );
    assert_eq!(tris.len(), 2);
    assert!(
        tris.iter()
            .flat_map(|t| t.colors)
            .all(|c| c == RED || c == BLUE)
    );
}

/// Per-point colors ride on their points.
#[test]
fn polyline_colors_follow_their_points() {
    let tris = stroke(&[[0.0, 0.0], [10.0, 0.0]], &[RED, BLUE], 2.0, false);
    for t in &tris {
        for (p, c) in t.points.iter().zip(t.colors) {
            assert_eq!(c, if p[0] < 5.0 { RED } else { BLUE });
        }
    }
}

/// Five points over a half turn from 0: (r, 0) ... (−r, 0), y down so π/2 is (0, r); a full
/// turn ends exactly on its start.
#[test]
fn arc_points_run_clockwise_on_screen_and_full_turns_close() {
    let pts = arc_points([10.0, 10.0], 4.0, 0.0, PI, 5);
    assert_eq!(pts.len(), 5);
    assert!(close(pts[0][0], 14.0) && close(pts[0][1], 10.0));
    assert!(close(pts[2][0], 10.0) && close(pts[2][1], 14.0));
    assert!(close(pts[4][0], 6.0) && close(pts[4][1], 10.0));
    let full = arc_points([0.0; 2], 3.0, 1.0, 1.0 + TAU, 33);
    assert_eq!(full.first(), full.last());
}

/// Chords within a quarter pixel: n = ⌈π / acos(1 − 0.25 / r)⌉, from 8 to 1024.
#[test]
fn circle_segments_grow_with_the_radius() {
    assert_eq!(circle_segments(0.1), 8);
    assert_eq!(circle_segments(f32::NAN), 8);
    let r: f32 = 50.0;
    let want = (PI / (1.0 - 0.25 / r).acos()).ceil() as u32;
    assert_eq!(circle_segments(r), want);
    assert!(circle_segments(10.0) < circle_segments(100.0));
    assert_eq!(circle_segments(1.0e9), 1024);
}

/// An L (concave, 6 points, area 75): four triangles that sum to its area in either winding;
/// a bow tie (self-crossing) and a line (no area) draw nothing.
#[test]
fn polygons_fill_concave_shapes_in_either_winding() {
    let l = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 5.0],
        [5.0, 5.0],
        [5.0, 10.0],
        [0.0, 10.0],
    ];
    let colors = [RED, GREEN, BLUE, RED, GREEN, BLUE];
    let tris = fill_polygon(&l, &colors, &[]);
    assert_eq!(tris.len(), 4);
    assert!(close(total_area(&tris), 75.0));
    for t in &tris {
        for (p, c) in t.points.iter().zip(t.colors) {
            let i = l.iter().position(|q| q == p).unwrap();
            assert_eq!(c, colors[i], "per-vertex colors stay on their points");
        }
    }
    let reversed: Vec<[f32; 2]> = l.iter().rev().copied().collect();
    assert!(close(
        total_area(&fill_polygon(&reversed, &[RED], &[])),
        75.0
    ));
    let bow_tie = [[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]];
    assert!(fill_polygon(&bow_tie, &[RED], &[]).is_empty());
    assert!(fill_polygon(&[[0.0; 2], [1.0, 1.0], [2.0, 2.0]], &[RED], &[]).is_empty());
}

// ---------------------------------------------------------------------------------------------
// The draw list.

/// A node pinned at UI (x, y, w × h).
fn pinned(x: f32, y: f32, w: f32, h: f32) -> UiNode {
    UiNode {
        position: Position::Anchored(Anchored {
            offsets: Edges::new(x, y, x + w, y + h),
            ..Anchored::default()
        }),
        ..UiNode::default()
    }
}

/// Canvas 800 × 400 (Scale/Keep) in a 1600 × 900 frame: ×2, offset (0, 50). The canvas node at
/// UI (10, 10, 100 × 50) is pixels (20, 70, 200 × 100); local (x, y) → (20 + 2x, 70 + 2y).
fn painted(canvas: UiCanvas) -> (Tree, EntityId) {
    let mut t = Tree::new();
    let root = t.root(
        UiRoot {
            canvas: [800.0, 400.0],
            stretch: Stretch::Scale,
            ..UiRoot::default()
        },
        UiNode::default(),
    );
    let node = t.child(root, pinned(10.0, 10.0, 100.0, 50.0));
    t.world.insert(node, canvas).unwrap();
    (t, node)
}

fn draw_with(t: &Tree, assets: &mut MemoryAssets) -> UiDrawList {
    UiContext::default().draw(&t.world, assets, &UiFrame::new(1600, 900))
}

fn draw(t: &Tree) -> UiDrawList {
    draw_with(t, &mut MemoryAssets::default())
}

fn triangles(list: &UiDrawList) -> Vec<&UiQuad> {
    list.quads
        .iter()
        .filter(|q| matches!(q.paint, UiPaint::Triangle { .. }))
        .collect()
}

fn corners(list: &UiDrawList) -> Vec<[f32; 2]> {
    triangles(list)
        .iter()
        .flat_map(|q| match q.paint {
            UiPaint::Triangle { points, .. } => points,
            _ => unreachable!(),
        })
        .collect()
}

fn has(points: &[[f32; 2]], p: [f32; 2]) -> bool {
    points
        .iter()
        .any(|q| close(q[0], p[0]) && close(q[1], p[1]))
}

#[track_caller]
fn rect4(got: [f32; 4], want: [f32; 4]) {
    assert!(
        got.iter().zip(want).all(|(a, b)| close(*a, b)),
        "{got:?} != {want:?}"
    );
}

/// A 2-unit line across the middle (local y 25) is pixels (20, 120) → (220, 120), 4 px wide;
/// its triangles are clipped to the widget (20, 70)–(220, 170), each with its bounds as rect.
#[test]
fn a_line_maps_to_pixels_and_clips_to_the_widget() {
    let mut c = UiCanvas::default();
    c.line([0.0, 25.0], [100.0, 25.0], RED, 2.0);
    let (t, _) = painted(c);
    let list = draw(&t);
    let tris = triangles(&list);
    assert_eq!(tris.len(), 2);
    let pts = corners(&list);
    for p in [[20.0, 118.0], [20.0, 122.0], [220.0, 118.0], [220.0, 122.0]] {
        assert!(has(&pts, p), "{p:?} in {pts:?}");
    }
    for q in tris {
        rect4(q.clip, [20.0, 70.0, 220.0, 170.0]);
        let UiPaint::Triangle { points, .. } = q.paint else {
            unreachable!()
        };
        let xs = points.map(|p| p[0]);
        let ys = points.map(|p| p[1]);
        let lo = [
            xs.iter().copied().fold(f32::MAX, f32::min),
            ys.iter().copied().fold(f32::MAX, f32::min),
        ];
        assert!(close(q.rect[0], lo[0]) && close(q.rect[1], lo[1]));
    }
}

/// `clip: false` leaves the node's own clip (none here).
#[test]
fn an_unclipped_canvas_draws_past_its_widget() {
    let mut c = UiCanvas {
        clip: false,
        ..UiCanvas::default()
    };
    c.line([0.0, 25.0], [500.0, 25.0], RED, 2.0);
    let (t, _) = painted(c);
    let list = draw(&t);
    assert!(triangles(&list).iter().all(|q| q.clip[2] > 1.0e6));
}

/// The canvas draws after its node's background and before its children.
#[test]
fn canvas_paints_over_its_widget_and_under_its_children() {
    let mut c = UiCanvas::default();
    c.line([0.0, 0.0], [10.0, 0.0], RED, 1.0);
    let (mut t, node) = painted(c);
    t.world
        .insert(
            node,
            UiStyle {
                background: Some(Background::Solid(BLUE)),
                ..UiStyle::default()
            },
        )
        .unwrap();
    let child = t.child(node, pinned(0.0, 0.0, 10.0, 10.0));
    t.world
        .insert(
            child,
            UiStyle {
                background: Some(Background::Solid(GREEN)),
                ..UiStyle::default()
            },
        )
        .unwrap();
    let list = draw(&t);
    let at = |f: &dyn Fn(&UiPaint) -> bool| list.quads.iter().position(|q| f(&q.paint)).unwrap();
    let background = at(&|p| *p == UiPaint::Solid(BLUE));
    let line = at(&|p| matches!(p, UiPaint::Triangle { .. }));
    let kid = at(&|p| *p == UiPaint::Solid(GREEN));
    assert!(background < line && line < kid, "{background} {line} {kid}");
}

/// Upright rects stay quads: filled is a solid quad (20, 70, 40 × 20) for local (0, 0, 20 × 10);
/// an outline of width 2 is a border of 4 px centred on the edges.
#[test]
fn upright_rects_are_quads() {
    let mut c = UiCanvas::default();
    c.rect([0.0, 0.0, 20.0, 10.0], RED).push(DrawElement::Rect {
        rect: [0.0, 0.0, 100.0, 50.0],
        color: BLUE,
        filled: false,
        width: 2.0,
    });
    let (t, _) = painted(c);
    let list = draw(&t);
    assert!(triangles(&list).is_empty());
    let solid = list
        .quads
        .iter()
        .find(|q| q.paint == UiPaint::Solid(RED))
        .unwrap();
    rect4(solid.rect, [20.0, 70.0, 40.0, 20.0]);
    let outline = list.quads.iter().find(|q| q.border_color == BLUE).unwrap();
    rect4(outline.rect, [18.0, 68.0, 204.0, 104.0]);
    assert_eq!((outline.border, &outline.paint), (4.0, &UiPaint::None));
}

/// Turned a quarter turn about local (50, 25), a 20 × 10 rect centred there stands 10 × 20:
/// local (50 − y, 25 + x), so corners (45..55, 15..35), pixels (110..130, 100..140).
#[test]
fn a_rotated_rect_becomes_triangles() {
    let mut c = UiCanvas::default();
    c.set_transform([50.0, 25.0], FRAC_PI_2, [1.0, 1.0])
        .rect([-10.0, -5.0, 20.0, 10.0], RED);
    let (t, _) = painted(c);
    let list = draw(&t);
    assert_eq!(triangles(&list).len(), 2);
    let pts = corners(&list);
    for p in [
        [130.0, 100.0],
        [130.0, 140.0],
        [110.0, 140.0],
        [110.0, 100.0],
    ] {
        assert!(has(&pts, p), "{p:?} in {pts:?}");
    }
}

/// A transform applies to what follows it only; `IDENTITY` resets it.
#[test]
fn transforms_apply_to_later_elements() {
    let mut c = UiCanvas::default();
    c.rect([0.0, 0.0, 1.0, 1.0], RED)
        .set_transform([10.0, 0.0], 0.0, [2.0, 2.0])
        .rect([0.0, 0.0, 1.0, 1.0], GREEN)
        .push(DrawElement::Transform(IDENTITY))
        .rect([0.0, 0.0, 1.0, 1.0], BLUE);
    let (t, _) = painted(c);
    let list = draw(&t);
    let rect_of = |color| {
        list.quads
            .iter()
            .find(|q| q.paint == UiPaint::Solid(color))
            .unwrap()
            .rect
    };
    rect4(rect_of(RED), [20.0, 70.0, 2.0, 2.0]);
    rect4(rect_of(GREEN), [40.0, 70.0, 4.0, 4.0]);
    rect4(rect_of(BLUE), [20.0, 70.0, 2.0, 2.0]);
}

/// A 50 × 40 image's region (0, 0, 25 × 20) at local (5, 5): pixels (30, 80, 50 × 40), its uvs
/// pulled in half a texel (0.5 / 50, 0.5 / 40). Rotated, it becomes two textured triangles.
#[test]
fn images_draw_as_quads_or_textured_triangles() {
    let image: AssetRef = "builtin:texture/canvas_50x40".parse().unwrap();
    let mut assets = MemoryAssets::default();
    assets.insert_image(&image, ImageData::solid(50, 40, [255, 0, 0, 255]));
    let element = DrawElement::Texture {
        texture: image.clone(),
        position: [5.0, 5.0],
        size: None,
        region: Some([0, 0, 25, 20]),
        tint: [1.0; 4],
    };
    let mut c = UiCanvas::default();
    c.push(element.clone());
    let (t, _) = painted(c);
    let list = draw_with(&t, &mut assets);
    let quad = list
        .quads
        .iter()
        .find(|q| matches!(q.paint, UiPaint::Texture { .. }))
        .unwrap();
    rect4(quad.rect, [30.0, 80.0, 50.0, 40.0]);
    let UiPaint::Texture { uv, .. } = quad.paint else {
        unreachable!()
    };
    rect4(uv, [0.01, 0.0125, 0.49, 0.4875]);
    let mut turned = UiCanvas::default();
    turned.set_transform([0.0; 2], 0.3, [1.0; 2]).push(element);
    let (t, _) = painted(turned);
    let list = draw_with(&t, &mut assets);
    let tris = triangles(&list);
    assert_eq!(tris.len(), 2);
    assert!(tris.iter().all(|q| matches!(
        q.paint,
        UiPaint::Triangle {
            texture: Some(0),
            ..
        }
    )));
    // A missing image draws nothing.
    let mut missing = UiCanvas::default();
    missing.push(DrawElement::Polygon {
        points: vec![[0.0; 2], [5.0, 0.0], [0.0, 5.0]],
        colors: vec![RED],
        uvs: vec![[0.0; 2]; 3],
        texture: Some("builtin:texture/nowhere".parse().unwrap()),
    });
    let (t, _) = painted(missing);
    assert!(draw(&t).quads.is_empty());
}

/// An L-shaped polygon (area 75 local) fills with four triangles covering 75 × 2² px².
#[test]
fn polygons_fill_in_pixels() {
    let mut c = UiCanvas::default();
    c.colored_polygon(
        vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 5.0],
            [5.0, 5.0],
            [5.0, 10.0],
            [0.0, 10.0],
        ],
        GREEN,
    );
    let (t, _) = painted(c);
    let list = draw(&t);
    let tris: Vec<Tri> = triangles(&list)
        .iter()
        .map(|q| match q.paint {
            UiPaint::Triangle {
                points,
                colors,
                uvs,
                ..
            } => Tri {
                points,
                colors,
                uvs,
            },
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(tris.len(), 4);
    assert!(close(total_area(&tris), 300.0));
}

/// A filled antialiased circle of radius 10 at local (50, 25) (pixels (120, 120), radius 20):
/// its fill reaches 19.5 px and a feather band runs from 19.5 (opaque) to 20.5 (clear).
#[test]
fn antialiased_circles_feather_their_edge() {
    let mut c = UiCanvas::default();
    c.push(DrawElement::Circle {
        center: [50.0, 25.0],
        radius: 10.0,
        color: RED,
        filled: true,
        width: -1.0,
        antialiased: true,
    });
    let (t, _) = painted(c);
    let list = draw(&t);
    let n = circle_segments(20.0) as usize;
    assert_eq!(triangles(&list).len(), (n - 2) + 2 * n);
    for q in triangles(&list) {
        let UiPaint::Triangle { points, colors, .. } = q.paint else {
            unreachable!()
        };
        for (p, col) in points.iter().zip(colors) {
            let d = ((p[0] - 120.0).powi(2) + (p[1] - 120.0).powi(2)).sqrt();
            match col[3] == 0.0 {
                true => assert!((d - 20.5).abs() < 1e-3, "{d}"),
                false => assert!((d - 19.5).abs() < 1e-3, "{d}"),
            }
        }
    }
    let mut outline = UiCanvas::default();
    outline.push(DrawElement::Circle {
        center: [50.0, 25.0],
        radius: 10.0,
        color: RED,
        filled: false,
        width: 1.0,
        antialiased: false,
    });
    let (t, _) = painted(outline);
    assert_eq!(
        triangles(&draw(&t)).len(),
        2 * n,
        "a closed ring of n segments"
    );
}

/// "Hi" at local baseline (0, 20): two glyph quads whose bottoms sit on pixel baseline
/// 70 + 2 × 20 = 110 (H and i have no descenders), left edge near x = 20.
#[test]
fn text_draws_glyphs_from_its_baseline() {
    let mut c = UiCanvas::default();
    c.string([0.0, 20.0], "Hi", 16.0, GREEN);
    let (t, _) = painted(c);
    let list = draw(&t);
    let glyphs: Vec<&UiQuad> = list
        .quads
        .iter()
        .filter(|q| matches!(q.paint, UiPaint::Glyph { .. }))
        .collect();
    assert_eq!(glyphs.len(), 2);
    for g in &glyphs {
        let bottom = g.rect[1] + g.rect[3];
        assert!((bottom - 110.0).abs() <= 2.0, "{:?}", g.rect);
        let UiPaint::Glyph { color, .. } = g.paint else {
            unreachable!()
        };
        assert_eq!(color, GREEN);
    }
    assert!(
        (glyphs[0].rect[0] - 20.0).abs() <= 4.0,
        "{:?}",
        glyphs[0].rect
    );
}

/// A hidden canvas widget draws nothing; drawing the same world twice gives the same list.
#[test]
fn hidden_canvases_draw_nothing_and_drawing_is_deterministic() {
    let mut c = UiCanvas::default();
    c.circle([50.0, 25.0], 10.0, RED)
        .line([0.0; 2], [9.0, 9.0], BLUE, 3.0);
    let (mut t, node) = painted(c);
    assert_eq!(draw(&t), draw(&t));
    let mut hidden = pinned(10.0, 10.0, 100.0, 50.0);
    hidden.visible = false;
    t.world.insert(node, hidden).unwrap();
    assert!(triangles(&draw(&t)).is_empty());
}

/// An invalid canvas is reported and dropped; the node still lays out.
#[test]
fn an_invalid_canvas_is_reported_and_dropped() {
    let mut c = UiCanvas::default();
    c.line([f32::NAN, 0.0], [1.0, 1.0], RED, 1.0);
    let (t, node) = painted(c);
    let layout = t.layout([1600.0, 900.0]);
    assert!(
        layout
            .problems
            .iter()
            .any(|(e, err)| *e == node && err.field_name() == Some("elements/0/from"))
    );
    assert!(layout.nodes.contains_key(&node));
    assert!(triangles(&draw(&t)).is_empty());
}

/// Performance: a busy skill-tree-like canvas (300 feathered 64-point polylines, 300
/// antialiased circles, 300 32-gons and 100 labels) draws within budget.
#[test]
fn a_busy_canvas_draws_within_budget() {
    let mut c = UiCanvas::default();
    for i in 0..300 {
        let y = (i % 50) as f32;
        let points = (0..64)
            .map(|k| [k as f32 * 1.5, y + (k as f32 * 0.3).sin() * 3.0])
            .collect();
        c.push(DrawElement::Polyline {
            points,
            colors: vec![RED],
            width: 2.0,
            antialiased: true,
        });
        c.push(DrawElement::Circle {
            center: [(i % 100) as f32, y],
            radius: 6.0,
            color: GREEN,
            filled: true,
            width: -1.0,
            antialiased: true,
        });
        let ring = arc_points([(i % 100) as f32, y], 5.0, 0.0, TAU, 33);
        c.colored_polygon(ring[..32].to_vec(), BLUE);
    }
    for i in 0..100 {
        c.string([0.0, i as f32 % 50.0], format!("Node {i}"), 12.0, GREEN);
    }
    assert!(c.check().is_ok());
    let (t, _) = painted(c);
    let mut ctx = UiContext::default();
    let mut assets = MemoryAssets::default();
    let frame = UiFrame::new(1600, 900);
    ctx.draw(&t.world, &mut assets, &frame); // warm the atlas
    let start = std::time::Instant::now();
    let list = ctx.draw(&t.world, &mut assets, &frame);
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    assert!(triangles(&list).len() > 100_000);
    let budget = if cfg!(debug_assertions) { 400.0 } else { 40.0 };
    assert!(ms < budget, "{ms:.1} ms (budget {budget} ms)");
}
