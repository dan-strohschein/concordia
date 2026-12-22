//! M21 21.77: a box's place in its slot (Unreal's slot alignment), per-state tab looks
//! (CommonUI's tab button style) and per-state button pictures (Unreal's `FButtonStyle`).
//! Frame scale 1 and a 400 × 300 root, so pixels are UI units. Derived here:
//!
//! - **Stack slot** (0, 0)–(100, 100), a 40 × 20 child centred across and at the end down:
//!   (30, 80, 40, 20); a `Stretch` sibling fills (0, 0, 100, 100).
//! - **Row slot** (0, 200)–(400, 300), a 50 × 20 child centred across the line (its height):
//!   (0, 240, 50, 20).
//! - **Along the line** (M21 21.80, Unreal's fill slot with an alignment): a 100 px fixed child,
//!   then two growing 50 × 20 children share the other 300 px, 150 each: one centred in
//!   100..250 → x 150 (and centred across: y 240), one at the end of 250..400 → x 350 (stretched
//!   across: y 200, h 100); a growing `Stretch` child alone in a line fills it.

mod common;

use common::Tree;
use concordia_api::{UiDrawList, UiFrame, UiPaint};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_ui::*;

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREY: [f32; 4] = [0.2, 0.2, 0.2, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const GOLD: [f32; 4] = [1.0, 0.8, 0.0, 1.0];

fn screen(t: &mut Tree) -> EntityId {
    t.root(
        UiRoot {
            canvas: [400.0, 300.0],
            ..UiRoot::default()
        },
        UiNode::default(),
    )
}

fn pinned(l: f32, t: f32, r: f32, b: f32) -> UiNode {
    UiNode {
        position: Position::Anchored(Anchored {
            offsets: Edges::new(l, t, r, b),
            ..Anchored::default()
        }),
        ..UiNode::default()
    }
}

fn sized(w: f32, h: f32, align_h: Align, align_v: Align) -> UiNode {
    UiNode {
        min_width: Length::Px(w),
        min_height: Length::Px(h),
        align_h,
        align_v,
        ..UiNode::default()
    }
}

#[track_caller]
fn rect_is(r: Rect, want: [f32; 4]) {
    let got = [r.x, r.y, r.w, r.h];
    assert!(
        got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3),
        "{got:?} != {want:?}"
    );
}

#[test]
fn a_box_takes_its_alignment_in_a_stack_and_across_a_flex_line() {
    let mut t = Tree::new();
    let root = screen(&mut t);
    let stack = t.child(
        root,
        UiNode {
            layout: Layout::Stack,
            ..pinned(0.0, 0.0, 100.0, 100.0)
        },
    );
    let centred = t.child(stack, sized(40.0, 20.0, Align::Center, Align::End));
    let filling = t.child(stack, UiNode::default());
    let row = t.child(
        root,
        UiNode {
            layout: Layout::Flex(Flex::default()),
            ..pinned(0.0, 200.0, 400.0, 300.0)
        },
    );
    let across = t.child(row, sized(50.0, 20.0, Align::Stretch, Align::Center));
    let l = t.layout([400.0, 300.0]);
    rect_is(l.nodes[&centred].rect, [30.0, 80.0, 40.0, 20.0]);
    rect_is(l.nodes[&filling].rect, [0.0, 0.0, 100.0, 100.0]);
    rect_is(l.nodes[&across].rect, [0.0, 240.0, 50.0, 20.0]);
}

#[test]
fn a_growing_box_takes_its_alignment_along_its_flex_line() {
    let mut t = Tree::new();
    let root = screen(&mut t);
    let line = |t: &mut Tree, top: f32| {
        t.child(
            root,
            UiNode {
                layout: Layout::Flex(Flex::default()),
                ..pinned(0.0, top, 400.0, top + 100.0)
            },
        )
    };
    let row = line(&mut t, 200.0);
    let fixed = t.child(row, sized(100.0, 20.0, Align::Stretch, Align::Stretch));
    let grow = |w, h, ah, av| UiNode {
        grow: 1.0,
        ..sized(w, h, ah, av)
    };
    let centred = t.child(row, grow(50.0, 20.0, Align::Center, Align::Center));
    let end = t.child(row, grow(50.0, 20.0, Align::End, Align::Stretch));
    let other = line(&mut t, 0.0);
    let filling = t.child(other, grow(50.0, 20.0, Align::Stretch, Align::Start));
    let l = t.layout([400.0, 300.0]);
    rect_is(l.nodes[&fixed].rect, [0.0, 200.0, 100.0, 100.0]);
    rect_is(l.nodes[&centred].rect, [150.0, 240.0, 50.0, 20.0]);
    rect_is(l.nodes[&end].rect, [350.0, 200.0, 50.0, 100.0]);
    rect_is(l.nodes[&filling].rect, [0.0, 0.0, 400.0, 20.0]);
}

fn draw(t: &Tree, assets: &mut MemoryAssets) -> UiDrawList {
    UiContext::default().draw(&t.world, assets, &UiFrame::new(400, 300))
}

/// Tabs "A" and "B", B selected: a gold-titled red box for the selected tab, a grey box for the
/// others, a blue title for a hovered one.
fn tabs(hovered: Option<u32>) -> (Tree, EntityId) {
    tabs_padded(hovered, [None, None])
}

/// `tabs` with the selected and unselected looks' padding.
fn tabs_padded(hovered: Option<u32>, padding: [Option<Edges>; 2]) -> (Tree, EntityId) {
    let mut t = Tree::new();
    let root = screen(&mut t);
    let id = t.child(
        root,
        UiNode {
            layout: Layout::Stack,
            ..pinned(0.0, 0.0, 400.0, 300.0)
        },
    );
    let look = |background: Option<[f32; 4]>, color: Option<[f32; 4]>, padding| TabLook {
        style: UiStyle {
            background: background.map(Background::Solid),
            color,
            ..UiStyle::default()
        },
        image: None,
        padding,
    };
    let styles = TabStyles {
        selected: look(Some(RED), Some(GOLD), padding[0]),
        unselected: look(Some(GREY), None, padding[1]),
        hovered: look(None, Some(BLUE), None),
    };
    let tabs = UiTabs {
        selected: 1,
        titles: vec!["A".into(), "B".into()],
        styles,
    };
    t.world.insert(id, tabs).unwrap();
    t.world
        .insert(
            id,
            UiState {
                hovered: hovered.is_some(),
                item: hovered,
                ..UiState::default()
            },
        )
        .unwrap();
    t.child(id, UiNode::default());
    t.child(id, UiNode::default());
    (t, id)
}

fn tab_rects(t: &Tree, id: EntityId) -> Vec<Rect> {
    let l = t.layout([400.0, 300.0]);
    let Some(Parts::Tabs { tabs }) = l.parts.get(&id) else {
        panic!("{:?}", l.parts.get(&id));
    };
    tabs.iter().map(|tab| tab.rect).collect()
}

/// The fill of the quad covering `r` exactly, and the glyph colours drawn inside it.
fn tab_drawn(list: &UiDrawList, r: Rect) -> (UiPaint, Vec<[f32; 4]>) {
    let want = [r.x, r.y, r.w, r.h];
    let fill = list
        .quads
        .iter()
        .find(|q| q.rect.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3))
        .unwrap_or_else(|| panic!("no quad at {want:?}"))
        .paint
        .clone();
    let inside =
        |q: &&concordia_api::UiQuad| q.rect[0] >= r.x && q.rect[0] + q.rect[2] <= r.x + r.w + 1e-3;
    let glyphs = list
        .quads
        .iter()
        .filter(inside)
        .filter_map(|q| match q.paint {
            UiPaint::Glyph { color, .. } => Some(color),
            _ => None,
        })
        .collect();
    (fill, glyphs)
}

#[test]
fn tabs_draw_each_state_in_its_look() {
    let (t, id) = tabs(None);
    let rects = tab_rects(&t, id);
    let list = draw(&t, &mut MemoryAssets::default());
    let (fill, glyphs) = tab_drawn(&list, rects[1]);
    assert_eq!(fill, UiPaint::Solid(RED));
    assert!(
        !glyphs.is_empty() && glyphs.iter().all(|c| *c == GOLD),
        "{glyphs:?}"
    );
    let (fill, glyphs) = tab_drawn(&list, rects[0]);
    assert_eq!(fill, UiPaint::Solid(GREY));
    assert!(
        !glyphs.is_empty() && glyphs.iter().all(|c| *c != BLUE),
        "{glyphs:?}"
    );

    // The pointer over the unselected tab: its hovered title colour over its unselected box.
    let (t, id) = tabs(Some(0));
    let list = draw(&t, &mut MemoryAssets::default());
    let (fill, glyphs) = tab_drawn(&list, tab_rects(&t, id)[0]);
    assert_eq!(fill, UiPaint::Solid(GREY));
    assert!(
        !glyphs.is_empty() && glyphs.iter().all(|c| *c == BLUE),
        "{glyphs:?}"
    );
}

/// The leftmost glyph's x in `r`, from its left edge.
fn first_glyph_x(list: &UiDrawList, r: Rect) -> f32 {
    list.quads
        .iter()
        .filter(|q| matches!(q.paint, UiPaint::Glyph { .. }))
        .filter(|q| q.rect[0] >= r.x && q.rect[0] + q.rect[2] <= r.x + r.w + 1e-3)
        .map(|q| q.rect[0] - r.x)
        .fold(f32::MAX, f32::min)
}

/// M21 21.80: each tab is sized by its state's padding (Godot's tab box content margins) and its
/// title drawn inside it; the row is as tall as the tallest padding. Against the default (12 px
/// across, 6 px down): the unselected A padded 10 / 8 is 4 px narrower and its title 2 px further
/// left; the selected B padded 4 / 2 is 16 px narrower; the row is 4 px taller (8 + 8 vs 6 + 6).
#[test]
fn tabs_take_their_padding_from_their_looks() {
    let (t, id) = tabs(None);
    let plain = tab_rects(&t, id);
    let plain_x = first_glyph_x(&draw(&t, &mut MemoryAssets::default()), plain[0]);
    let padding = [
        Some(Edges::new(4.0, 2.0, 4.0, 2.0)),
        Some(Edges::new(10.0, 8.0, 10.0, 8.0)),
    ];
    let (t, id) = tabs_padded(None, padding);
    let padded = tab_rects(&t, id);
    rect_is(padded[0], [0.0, 0.0, plain[0].w - 4.0, plain[0].h + 4.0]);
    rect_is(
        padded[1],
        [padded[0].w, 0.0, plain[1].w - 16.0, plain[0].h + 4.0],
    );
    let x = first_glyph_x(&draw(&t, &mut MemoryAssets::default()), padded[0]);
    assert!((x - (plain_x - 2.0)).abs() < 1e-3, "{x} vs {plain_x}");
}

#[test]
fn an_image_button_draws_its_state_picture() {
    let rest: AssetRef = "builtin:texture/rest".parse().unwrap();
    let hover: AssetRef = "builtin:texture/hover".parse().unwrap();
    let mut assets = MemoryAssets::default();
    assets.insert_image(&rest, ImageData::solid(10, 10, [255, 0, 0, 255]));
    assets.insert_image(&hover, ImageData::solid(10, 10, [0, 0, 255, 255]));
    let pixel = |hovered: bool, assets: &mut MemoryAssets| {
        let mut t = Tree::new();
        let root = screen(&mut t);
        let id = t.child(root, pinned(0.0, 0.0, 10.0, 10.0));
        t.world.insert(id, UiButton::default()).unwrap();
        let image = UiImage {
            image: rest.clone(),
            region: None,
            mode: ImageMode::Scale,
            expand: Default::default(),
            tint: [1.0; 4],
            flip_h: false,
            flip_v: false,
            states: ImageStates {
                hovered: Some(hover.clone()),
                ..ImageStates::default()
            },
        };
        t.world.insert(id, image).unwrap();
        t.world
            .insert(
                id,
                UiState {
                    hovered,
                    ..UiState::default()
                },
            )
            .unwrap();
        let list = draw(&t, assets);
        assert_eq!(list.textures.len(), 1);
        list.textures[0].pixels[..4].to_vec()
    };
    assert_eq!(pixel(false, &mut assets), [255, 0, 0, 255]);
    assert_eq!(pixel(true, &mut assets), [0, 0, 255, 255]);
    // Pressed falls back to the hovered picture; disabled to the resting one.
    let img = UiImage {
        image: rest.clone(),
        region: None,
        mode: ImageMode::Scale,
        expand: Default::default(),
        tint: [1.0; 4],
        flip_h: false,
        flip_v: false,
        states: ImageStates {
            hovered: Some(hover.clone()),
            ..ImageStates::default()
        },
    };
    assert_eq!(img.for_state(WidgetState::Pressed), &hover);
    assert_eq!(img.for_state(WidgetState::Disabled), &rest);
}
