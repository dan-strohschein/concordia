//! M21 21.58: a dropdown's option icons (Godot's `OptionButton.set_item_icon`, Unreal's combo box
//! item widgets) and a spin box's display prefix and suffix (Godot's `SpinBox.suffix`, Unreal's
//! `SSpinBox` unit display).
//!
//! Fixture: a 400 × 300 root; the dropdown pinned at (100, 50)–(250, 80), open, three options,
//! icons on 0 and 2. The face's icon is a line-height square at the content's left, centered
//! (y = 50 + (30 − lh) / 2); a row's icon is the row height less its padding, square, at
//! `ROW_TEXT_X` in from the list's left; a row without an icon has none. In flow, icons widen
//! the dropdown by lh + `ICON_GAP`.

mod common;

use common::{Tree, checker, font_bytes, metrics};
use concordia_api::{UiFrame, UiPaint};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_ui::*;

fn line_height() -> f32 {
    metrics(&font_bytes("NotoSans-Regular.ttf")).line_height(16.0)
}

fn icon() -> AssetRef {
    "builtin:texture/rank_icon".parse().unwrap()
}

fn root(t: &mut Tree) -> EntityId {
    t.root(
        UiRoot {
            canvas: [400.0, 300.0],
            ..UiRoot::default()
        },
        UiNode::default(),
    )
}

fn pinned() -> UiNode {
    UiNode {
        position: Position::Anchored(Anchored {
            offsets: Edges::new(100.0, 50.0, 250.0, 80.0),
            ..Anchored::default()
        }),
        ..UiNode::default()
    }
}

fn options() -> Vec<String> {
    vec!["Common".into(), "Rare".into(), "Unique".into()]
}

fn dropdown(t: &mut Tree, node: UiNode, icons: Vec<Option<AssetRef>>) -> EntityId {
    let root = root(t);
    let id = t.child(root, node);
    let dropdown = UiDropdown {
        options: options(),
        selected: Some(0),
        open: true,
        icons,
        ..UiDropdown::default()
    };
    t.world.insert(id, dropdown).unwrap();
    id
}

#[track_caller]
fn rect_is(got: Rect, want: [f32; 4]) {
    for (a, b) in [got.x, got.y, got.w, got.h].into_iter().zip(want) {
        assert!((a - b).abs() < 1e-3, "{got:?} != {want:?}");
    }
}

#[test]
fn icons_sit_left_of_the_face_and_each_row() {
    let lh = line_height();
    let row = lh + 2.0 * ROW_PAD;
    let mut t = Tree::new();
    let id = dropdown(&mut t, pinned(), vec![Some(icon()), None, Some(icon())]);
    let l = t.layout([400.0, 300.0]);
    let Some(Parts::Dropdown {
        face_icon: Some((face, at)),
        list: Some(list),
        ..
    }) = l.parts.get(&id)
    else {
        panic!("{:?}", l.parts.get(&id));
    };
    assert_eq!(face, &icon());
    rect_is(*at, [100.0, 50.0 + (30.0 - lh) / 2.0, lh, lh]);
    let side = row - 2.0 * ROW_PAD;
    let icons: Vec<Option<[f32; 4]>> = list
        .rows
        .iter()
        .map(|r| r.icon.as_ref().map(|(_, a)| [a.x, a.y, a.w, a.h]))
        .collect();
    assert!(icons[1].is_none(), "row 1 has no icon");
    rect_is(
        Rect::new(icons[0].unwrap()[0], icons[0].unwrap()[1], side, side),
        [100.0 + ROW_TEXT_X, 80.0 + ROW_PAD, side, side],
    );
    let r2 = icons[2].unwrap();
    rect_is(
        Rect::new(r2[0], r2[1], r2[2], r2[3]),
        [100.0 + ROW_TEXT_X, 80.0 + 2.0 * row + ROW_PAD, side, side],
    );
}

#[test]
fn icons_widen_a_dropdown_in_flow_and_no_icon_leaves_it_as_it_was() {
    let width = |icons: Vec<Option<AssetRef>>| {
        let mut t = Tree::new();
        let id = dropdown(&mut t, UiNode::default(), icons);
        t.layout([400.0, 300.0]).nodes[&id].rect.w
    };
    let plain = width(Vec::new());
    assert!((width(vec![None, None]) - plain).abs() < 1e-3);
    let with = width(vec![None, Some(icon())]);
    assert!(
        (with - plain - (line_height() + ICON_GAP)).abs() < 1e-3,
        "{with} vs {plain}"
    );
}

#[test]
fn loaded_icons_draw_as_textures_on_the_face_and_rows() {
    let mut t = Tree::new();
    dropdown(&mut t, pinned(), vec![Some(icon()), None, Some(icon())]);
    let mut assets = MemoryAssets::default();
    assets.insert_image(
        &icon(),
        checker(8, 8, 2, [255, 0, 0, 255], [0, 0, 255, 255]),
    );
    let list = UiContext::default().draw(&t.world, &mut assets, &UiFrame::new(400, 300));
    let textured = list
        .quads
        .iter()
        .filter(|q| matches!(q.paint, UiPaint::Texture { .. }))
        .count();
    assert_eq!(textured, 3, "the face and rows 0 and 2");

    let mut bare = MemoryAssets::default();
    let list = UiContext::default().draw(&t.world, &mut bare, &UiFrame::new(400, 300));
    assert!(
        !list
            .quads
            .iter()
            .any(|q| matches!(q.paint, UiPaint::Texture { .. })),
        "an icon that isn't loaded draws nothing"
    );
}

#[test]
fn more_icons_than_options_is_an_error() {
    let d = UiDropdown {
        options: vec!["a".into()],
        icons: vec![None, Some(icon())],
        ..UiDropdown::default()
    };
    assert!(d.check().unwrap_err().to_string().contains("icons"));
    assert_eq!(d.icon(0), None);
    assert_eq!(d.icon(1), Some(&icon()));
    assert_eq!(d.icon(9), None);
}

#[test]
fn a_spin_box_shows_its_prefix_and_suffix_and_reads_typed_text_with_or_without_them() {
    let spin = UiSpinBox {
        value: 25.0,
        decimals: 1,
        prefix: "+".into(),
        suffix: "%".into(),
        ..UiSpinBox::default()
    };
    spin.check().unwrap();
    assert_eq!(spin.format(25.0), "+25.0%");
    assert_eq!(spin.parse("+25.0%"), Some(25.0));
    assert_eq!(spin.parse(" 40 "), Some(40.0));
    assert_eq!(spin.parse("40%"), Some(40.0));
    assert_eq!(spin.parse("%"), None);
    let plain = UiSpinBox::default();
    assert_eq!(plain.format(3.0), "3");
    let long = UiSpinBox {
        suffix: "x".repeat(MAX_AFFIX + 1),
        ..UiSpinBox::default()
    };
    assert!(long.check().unwrap_err().to_string().contains("suffix"));
    let control = UiSpinBox {
        prefix: "\n".into(),
        ..UiSpinBox::default()
    };
    assert!(control.check().is_err());
}
