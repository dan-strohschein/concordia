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

/// `text` shaped on one line (or at `width`) in the default style: Noto Sans 16 px.
fn text_size(text: &str, width: Option<f32>) -> [f32; 2] {
    let block = shape(
        &mut UiFonts::new(),
        &mut NoFonts,
        &UiText::plain(text),
        &ResolvedStyle::default(),
        width,
        None,
    );
    [block.width, block.height]
}

/// `text` on one line (Godot's `Label` and `Button` default: no autowrap).
fn one_line(text: &str) -> UiText {
    UiText {
        wrap: Wrap::None,
        ..UiText::plain(text)
    }
}

/// M21 21.97: Godot clamps every control to its combined minimum, max(`custom_minimum_size`,
/// `_get_minimum_size()`), and a `Label`, `Button` or container's own minimum is its text or its
/// children's. Pinned 20 × 10 boxes: a one-line label "Inventory full" grows to its text,
/// w × 21.792 (Noto Sans 16 px: (1069 + 293) / 1000 · 16); a button with 8 px padding to
/// w + 16 × 21.792 + 16; a clipped label keeps its width and takes one line's height; a 100 px
/// wide wrapping label keeps 100 and takes its wrapped height; a column with 5 px padding and a
/// 4 px gap over 50 × 20 and 30 × 40 boxes takes max(50, 30) + 10 = 60 by 20 + 4 + 40 + 10 = 74;
/// the label pinned at (370, 250)–(390, 260) growing up and left (`GROW_DIRECTION_BEGIN`) ends at
/// (390, 260). Before 21.97 the one-line labels grew only right and down (their text floor inside
/// the box), the clipped label stayed 10 tall, the wrapping one one line tall (21.792) and the
/// column 20 × 10.
#[test]
fn anchored_labels_buttons_and_containers_keep_their_contents_minimum() {
    let words = "Inventory full";
    let long = "Your bag is full: drop something to pick this up";
    let [tw, th] = text_size(words, None);
    let wrapped = text_size(long, Some(100.0));
    assert!((th - 21.792).abs() < 1e-3, "line height {th}");
    let mut t = Tree::new();
    let root = t.root(screen(400.0, 300.0), UiNode::default());
    let mut boxed = |offsets: [f32; 4], node: UiNode, text: Option<UiText>| {
        let id = t.child(
            root,
            UiNode {
                position: Position::Anchored(pinned(offsets)),
                ..node
            },
        );
        if let Some(text) = text {
            t.world.insert(id, text).unwrap();
        }
        id
    };
    let label = boxed(
        [10.0, 10.0, 30.0, 20.0],
        UiNode::default(),
        Some(one_line(words)),
    );
    let button = boxed(
        [10.0, 60.0, 30.0, 70.0],
        UiNode {
            padding: Edges::new(8.0, 8.0, 8.0, 8.0),
            ..UiNode::default()
        },
        Some(one_line(words)),
    );
    let clipped = boxed(
        [10.0, 120.0, 30.0, 130.0],
        UiNode::default(),
        Some(UiText {
            overflow: Overflow::Clip,
            ..one_line(words)
        }),
    );
    let wrapping = boxed(
        [200.0, 10.0, 300.0, 20.0],
        UiNode::default(),
        Some(UiText::plain(long)),
    );
    let column = boxed(
        [200.0, 200.0, 220.0, 210.0],
        UiNode {
            layout: Layout::Flex(Flex {
                direction: Direction::Column,
                align_items: Align::Start,
                ..Flex::default()
            }),
            padding: Edges::new(5.0, 5.0, 5.0, 5.0),
            gap: [4.0, 4.0],
            ..UiNode::default()
        },
        None,
    );
    for [w, h] in [[50.0, 20.0], [30.0, 40.0]] {
        t.child(
            column,
            UiNode {
                width: Length::Px(w),
                height: Length::Px(h),
                ..UiNode::default()
            },
        );
    }
    t.world.insert(button, UiButton::default()).unwrap();
    let leftward = t.child(
        root,
        UiNode {
            position: Position::Anchored(Anchored {
                grow_h: Grow::Begin,
                grow_v: Grow::Begin,
                ..pinned([370.0, 250.0, 390.0, 260.0])
            }),
            ..UiNode::default()
        },
    );
    t.world.insert(leftward, one_line(words)).unwrap();
    let l = t.layout([400.0, 300.0]);
    rect_is(&l, label, [10.0, 10.0, tw, th]);
    rect_is(&l, button, [10.0, 60.0, tw + 16.0, th + 16.0]);
    rect_is(&l, clipped, [10.0, 120.0, 20.0, th]);
    rect_is(&l, wrapping, [200.0, 10.0, 100.0, wrapped[1]]);
    assert!(wrapped[1] > 2.0 * th, "the long label wraps: {wrapped:?}");
    rect_is(&l, column, [200.0, 200.0, 60.0, 74.0]);
    rect_is(&l, leftward, [390.0 - tw, 260.0 - th, tw, th]);
}
