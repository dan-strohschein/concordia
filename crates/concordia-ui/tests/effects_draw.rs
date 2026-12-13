//! Text outlines and shadows, canvas outline strings and UI materials in the draw list (M21
//! 21.40). Frame scale 1 on a 400 × 300 root, so pixels are UI units.
//!
//! - **Outline:** each glyph draws twice, first in the outline colour from a mask dilated by the
//!   width (so its quad is `2 × width` larger, `width` up and left), then its fill.
//! - **Shadow:** a third pass, first, in the shadow colour, shifted by the offset.
//! - **Canvas outline string:** only the dilated pass, in the element's colour.
//! - **Material:** the box draws one texture quad of the material's bake, the box's size; a
//!   material reading the UV bakes a gradient (left black, right red).

mod common;

use common::Tree;
use concordia_api::{UiDrawList, UiFrame, UiPaint};
use concordia_assets::{AssetRef, read_material};
use concordia_core::id::EntityId;
use concordia_ui::*;

const WHITE: [f32; 4] = [1.0; 4];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const GREY: [f32; 4] = [0.2, 0.2, 0.2, 0.5];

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

fn draw(t: &Tree, assets: &mut MemoryAssets) -> UiDrawList {
    UiContext::default().draw(&t.world, assets, &UiFrame::new(400, 300))
}

/// A label "H" at 32 px in white with `style`.
fn label(style: UiStyle) -> UiDrawList {
    let mut t = Tree::new();
    let root = screen(&mut t);
    let id = t.child(root, pinned(10.0, 10.0, 210.0, 60.0));
    t.world.insert(id, UiText::plain("H")).unwrap();
    let style = UiStyle {
        font_size: Some(32.0),
        color: Some(WHITE),
        ..style
    };
    t.world.insert(id, style).unwrap();
    draw(&t, &mut MemoryAssets::default())
}

/// The glyph quads, in order: (rect, color).
fn glyphs(list: &UiDrawList) -> Vec<([f32; 4], [f32; 4])> {
    list.quads
        .iter()
        .filter_map(|q| match q.paint {
            UiPaint::Glyph { color, .. } => Some((q.rect, color)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_outlined_label_draws_a_dilated_pass_under_its_fill() {
    let plain = glyphs(&label(UiStyle::default()));
    assert_eq!(plain.len(), 1);
    let outlined = glyphs(&label(UiStyle {
        text_outline: Some(TextOutline {
            width: 3.0,
            color: BLACK,
        }),
        ..UiStyle::default()
    }));
    assert_eq!(outlined.len(), 2, "outline then fill: {outlined:?}");
    let ([ox, oy, ow, oh], oc) = outlined[0];
    let ([fx, fy, fw, fh], fc) = outlined[1];
    assert_eq!((oc, fc), (BLACK, WHITE));
    assert_eq!(outlined[1].0, plain[0].0, "the fill is where it was");
    assert!((fx - ox - 3.0).abs() <= 1.0 && (fy - oy - 3.0).abs() <= 1.0);
    assert!((ow - fw - 6.0).abs() <= 1.0 && (oh - fh - 6.0).abs() <= 1.0);
}

#[test]
fn a_shadowed_label_draws_an_offset_pass_first() {
    let plain = glyphs(&label(UiStyle::default()));
    let shadowed = glyphs(&label(UiStyle {
        text_shadow: Some(TextShadow {
            offset: [2.0, 3.0],
            color: GREY,
            outline: 0.0,
        }),
        text_outline: Some(TextOutline {
            width: 1.0,
            color: BLACK,
        }),
        ..UiStyle::default()
    }));
    assert_eq!(shadowed.len(), 3, "shadow, outline, fill: {shadowed:?}");
    let ([sx, sy, sw, sh], sc) = shadowed[0];
    let [px, py, pw, ph] = plain[0].0;
    assert_eq!(sc, GREY);
    assert_eq!([sx - px, sy - py, sw - pw, sh - ph], [2.0, 3.0, 0.0, 0.0]);
    assert_eq!(shadowed[2].1, WHITE);
}

#[test]
fn a_canvas_outline_string_draws_only_the_outline() {
    let mut t = Tree::new();
    let root = screen(&mut t);
    let id = t.child(root, pinned(0.0, 0.0, 200.0, 100.0));
    let mut canvas = UiCanvas::default();
    canvas.string([10.0, 50.0], "H", 32.0, WHITE);
    canvas.string_outline([10.0, 50.0], "H", 32.0, 2.0, BLACK);
    t.world.insert(id, canvas).unwrap();
    let list = draw(&t, &mut MemoryAssets::default());
    let got = glyphs(&list);
    assert_eq!(got.len(), 2, "{got:?}");
    let ([fx, fy, fw, fh], fc) = got[0];
    let ([ox, oy, ow, oh], oc) = got[1];
    assert_eq!((fc, oc), (WHITE, BLACK));
    assert!((fx - ox - 2.0).abs() <= 1.0 && (fy - oy - 2.0).abs() <= 1.0);
    assert!((ow - fw - 4.0).abs() <= 1.0 && (oh - fh - 4.0).abs() <= 1.0);
}

/// A UI material whose colour is the UV's u in red, opaque.
fn gradient() -> concordia_assets::Material {
    read_material(
        r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "uv": (op: "input.uv0"),
            "split": (op: "vector.split", inputs: { "v": Link("uv", "out") }),
            "rgba": (op: "vector.combine", inputs: { "x": Link("split", "x"), "w": Value(Float(1.0)) }),
        },
        drives: { "fill.base_color": Link("rgba", "xyzw") },
    ),
)"#,
    )
    .unwrap()
}

#[test]
fn a_material_box_draws_its_bake() {
    let reference: AssetRef = "asset:0193c1d4-0000-7000-8000-0000000021a0"
        .parse()
        .unwrap();
    let mut assets = MemoryAssets::default();
    assets.insert_material(&reference, gradient());
    let mut t = Tree::new();
    let root = screen(&mut t);
    let id = t.child(root, pinned(20.0, 30.0, 84.0, 46.0));
    let style = UiStyle {
        background: Some(Background::Material {
            material: reference,
            texture: None,
            tint: WHITE,
        }),
        ..UiStyle::default()
    };
    t.world.insert(id, style).unwrap();
    let list = draw(&t, &mut assets);
    let quad = list
        .quads
        .iter()
        .find(|q| matches!(q.paint, UiPaint::Texture { .. }))
        .expect("a texture quad");
    assert_eq!(quad.rect, [20.0, 30.0, 64.0, 16.0]);
    let UiPaint::Texture { texture, uv, tint } = quad.paint else {
        unreachable!()
    };
    assert_eq!((uv, tint), ([0.0, 0.0, 1.0, 1.0], WHITE));
    let bake = &list.textures[texture as usize];
    assert_eq!((bake.width, bake.height), (64, 16), "one texel a pixel");
    let px = |x: usize| &bake.pixels[x * 4..x * 4 + 4];
    assert!(px(0)[0] < 40, "left is dark: {:?}", px(0));
    assert!(px(63)[0] > 240, "right is red: {:?}", px(63));
    assert_eq!((px(63)[1], px(63)[2], px(63)[3]), (0, 0, 255));
    assert!(
        (1..64).all(|x| px(x)[0] >= px(x - 1)[0]),
        "red rises left to right"
    );
}

#[test]
fn a_bake_is_kept_until_what_it_reads_changes() {
    let m = gradient();
    let input = BakeIn {
        texture: None,
        tint: WHITE,
        rect: [0.0, 0.0, 32.0, 8.0],
        viewport: [400.0, 300.0],
        time: 0.0,
    };
    let later = BakeIn { time: 5.0, ..input };
    assert_eq!(
        bake_key(&m, &input),
        bake_key(&m, &later),
        "the time isn't read"
    );
    let wider = BakeIn {
        rect: [0.0, 0.0, 33.0, 8.0],
        ..input
    };
    assert_ne!(bake_key(&m, &input), bake_key(&m, &wider));
    let huge = BakeIn {
        rect: [0.0, 0.0, 5000.0, 0.2],
        ..input
    };
    assert_eq!(huge.resolution(), [MAX_BAKE, 1]);
}

#[test]
fn a_surface_material_does_not_fill_a_box() {
    let surface = read_material(r#"(nodes: { "s": Slab(()) }, root: "s")"#).unwrap();
    let input = BakeIn {
        texture: None,
        tint: WHITE,
        rect: [0.0, 0.0, 4.0, 4.0],
        viewport: [4.0, 4.0],
        time: 0.0,
    };
    let why = bake(&surface, &input, &mut MemoryAssets::default()).unwrap_err();
    assert!(why.contains("Ui-domain"), "{why}");
}
