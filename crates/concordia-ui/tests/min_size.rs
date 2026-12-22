//! M21 21.93: Godot's minimum sizes. A `Control` is never smaller than its custom minimum size
//! nor than what its content needs (a `TextureRect`'s `expand_mode`), also when anchored and as
//! its parent resizes. Every value is computed by hand from Godot's class reference.

mod common;

use common::Tree;
use concordia_api::{UiFrame, UiPaint};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_ui::*;

fn screen(w: f32, h: f32) -> UiRoot {
    UiRoot {
        canvas: [w, h],
        ..UiRoot::default()
    }
}

/// Pinned by offsets `[left, top, right, bottom]` with zero anchors.
fn pinned(offsets: [f32; 4]) -> Anchored {
    Anchored {
        offsets: Edges::new(offsets[0], offsets[1], offsets[2], offsets[3]),
        ..Anchored::default()
    }
}

fn anchored(a: Anchored, min: [f32; 2]) -> UiNode {
    let px = |v: f32| if v > 0.0 { Length::Px(v) } else { Length::Auto };
    UiNode {
        position: Position::Anchored(a),
        min_width: px(min[0]),
        min_height: px(min[1]),
        ..UiNode::default()
    }
}

fn texture() -> AssetRef {
    "builtin:texture/test_50x40".parse().unwrap()
}

/// A 50 × 40 picture drawn as `mode`, adding `expand` to its box's minimum.
fn picture(mode: ImageMode, expand: ImageExpand) -> UiImage {
    UiImage {
        image: texture(),
        region: None,
        mode,
        expand,
        tint: [1.0; 4],
        flip_h: false,
        flip_v: false,
        states: ImageStates::default(),
    }
}

fn assets() -> MemoryAssets {
    let mut assets = MemoryAssets::default();
    assets.insert_image(&texture(), ImageData::solid(50, 40, [255; 4]));
    assets
}

#[track_caller]
fn rect_is(layout: &UiLayout, id: EntityId, want: [f32; 4]) {
    let r = layout.nodes[&id].rect;
    let got = [r.x, r.y, r.w, r.h];
    assert!(
        got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3),
        "{got:?} != {want:?}"
    );
}

/// Godot's `TextureRect` minimum size per `expand_mode`, for a 50 × 40 texture in a box now
/// 60 × 100: KEEP_SIZE (50, 40), IGNORE_SIZE (0, 0), FIT_WIDTH (100, 0), FIT_WIDTH_PROPORTIONAL
/// (100 · 50/40 = 125, 0), FIT_HEIGHT (0, 60), FIT_HEIGHT_PROPORTIONAL (0, 60 · 40/50 = 48).
#[test]
fn expand_modes_give_godots_minimum_sizes() {
    let (tex, now) = ([50.0, 40.0], [60.0, 100.0]);
    let cases = [
        (ImageExpand::Keep, [50.0, 40.0]),
        (ImageExpand::Ignore, [0.0, 0.0]),
        (ImageExpand::FitWidth, [100.0, 0.0]),
        (ImageExpand::FitWidthProportional, [125.0, 0.0]),
        (ImageExpand::FitHeight, [0.0, 60.0]),
        (ImageExpand::FitHeightProportional, [0.0, 48.0]),
    ];
    for (mode, want) in cases {
        assert_eq!(mode.min_size(tex, now), want, "{mode:?}");
    }
    // A texture without area gives the proportional modes nothing.
    let flat = ImageExpand::FitWidthProportional.min_size([50.0, 0.0], now);
    assert_eq!(flat, [0.0, 0.0]);
}

/// In flow (an `HBoxContainer` 60 tall: children fill its height; a `VBoxContainer` 100 wide:
/// children fill its width) each picture's box is measured at its expand mode's minimum.
/// Row, height 60: KEEP 50 wide, IGNORE 0, FIT_WIDTH 60, FIT_WIDTH_PROPORTIONAL 60 · 1.25 = 75,
/// so they sit at x = 0, 50, 50, 110. Column, width 100: KEEP 40 tall, IGNORE 0, FIT_HEIGHT 100,
/// FIT_HEIGHT_PROPORTIONAL 100 · 0.8 = 80, at y = 0, 40, 40, 140.
#[test]
fn pictures_in_flow_measure_at_their_expand_mode() {
    let line = |direction| UiNode {
        layout: Layout::Flex(Flex {
            direction,
            justify: Justify::Start,
            align_items: Align::Stretch,
            ..Flex::default()
        }),
        ..UiNode::default()
    };
    let mut t = Tree::new();
    let root = t.root(screen(800.0, 600.0), UiNode::default());
    let row = t.child(
        root,
        UiNode {
            height: Length::Px(60.0),
            ..line(Direction::Row)
        },
    );
    let column = t.child(
        root,
        UiNode {
            position: Position::Anchored(pinned([0.0, 100.0, 100.0, 600.0])),
            ..line(Direction::Column)
        },
    );
    let mut kids = |parent, modes: [ImageExpand; 4]| {
        modes.map(|m| {
            let kid = t.child(parent, UiNode::default());
            t.world.insert(kid, picture(ImageMode::Scale, m)).unwrap();
            kid
        })
    };
    let r = kids(
        row,
        [
            ImageExpand::Keep,
            ImageExpand::Ignore,
            ImageExpand::FitWidth,
            ImageExpand::FitWidthProportional,
        ],
    );
    let c = kids(
        column,
        [
            ImageExpand::Keep,
            ImageExpand::Ignore,
            ImageExpand::FitHeight,
            ImageExpand::FitHeightProportional,
        ],
    );
    let l = t.layout_with([800.0, 600.0], &mut assets());
    rect_is(&l, r[0], [0.0, 0.0, 50.0, 60.0]);
    rect_is(&l, r[1], [50.0, 0.0, 0.0, 60.0]);
    rect_is(&l, r[2], [50.0, 0.0, 60.0, 60.0]);
    rect_is(&l, r[3], [110.0, 0.0, 75.0, 60.0]);
    rect_is(&l, c[0], [0.0, 100.0, 100.0, 40.0]);
    rect_is(&l, c[1], [0.0, 140.0, 100.0, 0.0]);
    rect_is(&l, c[2], [0.0, 140.0, 100.0, 100.0]);
    rect_is(&l, c[3], [0.0, 240.0, 100.0, 80.0]);
}

/// Anchored boxes keep their minimum size (Godot's `custom_minimum_size`), at any window size:
/// offsets (10, 10)–(20, 20) with a 50 × 40 minimum give (10, 10, 50 × 40); a full-rect box
/// with a 300 × 200 minimum fills a 400 × 300 window, and in a 150 × 80 one stays 300 × 200,
/// at (0, 0) growing right and down, or centred, (150 − 300)/2 = −75 and (80 − 200)/2 = −60,
/// growing both ways.
#[test]
fn anchored_boxes_keep_their_minimum_size_as_the_window_resizes() {
    let full = |grow| Anchored {
        anchors: Edges::new(0.0, 0.0, 1.0, 1.0),
        grow_h: grow,
        grow_v: grow,
        ..Anchored::default()
    };
    let build = || {
        let mut t = Tree::new();
        let root = t.root(
            UiRoot {
                canvas: [400.0, 300.0],
                stretch: Stretch::Disabled,
                ..UiRoot::default()
            },
            UiNode::default(),
        );
        let small = t.child(
            root,
            anchored(pinned([10.0, 10.0, 20.0, 20.0]), [50.0, 40.0]),
        );
        let end = t.child(root, anchored(full(Grow::End), [300.0, 200.0]));
        let both = t.child(root, anchored(full(Grow::Both), [300.0, 200.0]));
        (t, [small, end, both])
    };
    let (t, [small, end, both]) = build();
    let wide = t.layout([400.0, 300.0]);
    rect_is(&wide, small, [10.0, 10.0, 50.0, 40.0]);
    rect_is(&wide, end, [0.0, 0.0, 400.0, 300.0]);
    rect_is(&wide, both, [0.0, 0.0, 400.0, 300.0]);
    let narrow = t.layout([150.0, 80.0]);
    rect_is(&narrow, small, [10.0, 10.0, 50.0, 40.0]);
    rect_is(&narrow, end, [0.0, 0.0, 300.0, 200.0]);
    rect_is(&narrow, both, [-75.0, -60.0, 300.0, 200.0]);
}

/// An anchored picture is never smaller than its expand mode's minimum (Godot clamps a control
/// to its combined minimum size): offsets 20 × 20 give KEEP_SIZE the texture's 50 × 40 and
/// IGNORE_SIZE its 20 × 20; offsets 40 × 40 give FIT_WIDTH_PROPORTIONAL 40 · 1.25 = 50 wide;
/// a 60 × 60 custom minimum with IGNORE_SIZE stays 60 × 60.
#[test]
fn anchored_pictures_keep_their_expand_modes_minimum() {
    let mut t = Tree::new();
    let root = t.root(screen(400.0, 300.0), UiNode::default());
    let mut pic = |offsets, min, expand| {
        let id = t.child(root, anchored(pinned(offsets), min));
        t.world
            .insert(id, picture(ImageMode::Scale, expand))
            .unwrap();
        id
    };
    let keep = pic([0.0, 0.0, 20.0, 20.0], [0.0; 2], ImageExpand::Keep);
    let ignore = pic([100.0, 0.0, 120.0, 20.0], [0.0; 2], ImageExpand::Ignore);
    let fit = pic(
        [0.0, 100.0, 40.0, 140.0],
        [0.0; 2],
        ImageExpand::FitWidthProportional,
    );
    let icon = pic(
        [11.0, 200.0, 71.0, 260.0],
        [60.0, 60.0],
        ImageExpand::Ignore,
    );
    let l = t.layout_with([400.0, 300.0], &mut assets());
    rect_is(&l, keep, [0.0, 0.0, 50.0, 40.0]);
    rect_is(&l, ignore, [100.0, 0.0, 20.0, 20.0]);
    rect_is(&l, fit, [0.0, 100.0, 50.0, 40.0]);
    rect_is(&l, icon, [11.0, 200.0, 60.0, 60.0]);
}

/// Drawn rects (Godot's stretch modes in the box the expand mode left): the 60 × 60 IGNORE_SIZE
/// icon with STRETCH_KEEP draws the texture at its 50 × 40 at the box's corner (11, 200); a
/// 20 × 20 IGNORE_SIZE box with STRETCH_SCALE squeezes it to 20 × 20; the FIT_WIDTH_PROPORTIONAL
/// box (50 × 40) with STRETCH_SCALE fills it.
#[test]
fn pictures_draw_in_the_box_their_expand_mode_left() {
    let mut t = Tree::new();
    let root = t.root(screen(400.0, 300.0), UiNode::default());
    let mut pic = |offsets, min, mode, expand| {
        let id = t.child(root, anchored(pinned(offsets), min));
        t.world.insert(id, picture(mode, expand)).unwrap();
    };
    pic(
        [11.0, 200.0, 71.0, 260.0],
        [60.0, 60.0],
        ImageMode::Keep,
        ImageExpand::Ignore,
    );
    pic(
        [100.0, 0.0, 120.0, 20.0],
        [0.0; 2],
        ImageMode::Scale,
        ImageExpand::Ignore,
    );
    pic(
        [0.0, 100.0, 40.0, 140.0],
        [0.0; 2],
        ImageMode::Scale,
        ImageExpand::FitWidthProportional,
    );
    let list = UiContext::default().draw(&t.world, &mut assets(), &UiFrame::new(400, 300));
    let mut rects: Vec<[f32; 4]> = list
        .quads
        .iter()
        .filter(|q| matches!(q.paint, UiPaint::Texture { .. }))
        .map(|q| q.rect)
        .collect();
    rects.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(
        rects,
        vec![
            [0.0, 100.0, 50.0, 40.0],
            [11.0, 200.0, 50.0, 40.0],
            [100.0, 0.0, 20.0, 20.0],
        ]
    );
}

/// A node's blend reaches its own quads only (Godot's canvas item material is the item's own):
/// the subtract box's background is subtracted; its child mixes.
#[test]
fn a_nodes_blend_reaches_its_own_quads() {
    let mut t = Tree::new();
    let root = t.root(screen(400.0, 300.0), UiNode::default());
    let solid = |color| UiStyle {
        background: Some(Background::Solid(color)),
        ..UiStyle::default()
    };
    let slot = t.child(
        root,
        UiNode {
            blend: UiBlend::Subtract,
            ..anchored(pinned([0.0, 0.0, 60.0, 60.0]), [0.0; 2])
        },
    );
    t.world.insert(slot, solid([0.1, 0.1, 0.1, 0.6])).unwrap();
    let cell = t.child(slot, anchored(pinned([5.0, 5.0, 55.0, 55.0]), [0.0; 2]));
    t.world.insert(cell, solid([1.0, 0.0, 0.0, 1.0])).unwrap();
    let list = UiContext::default().draw(&t.world, &mut assets(), &UiFrame::new(400, 300));
    let blend_of = |color: [f32; 4]| {
        list.quads
            .iter()
            .find(|q| q.paint == UiPaint::Solid(color))
            .map(|q| q.blend)
    };
    assert_eq!(blend_of([0.1, 0.1, 0.1, 0.6]), Some(UiBlend::Subtract));
    assert_eq!(blend_of([1.0, 0.0, 0.0, 1.0]), Some(UiBlend::Mix));
}
