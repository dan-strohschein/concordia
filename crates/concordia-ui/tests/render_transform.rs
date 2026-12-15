//! A widget's render transform and colour multiply (M21 21.49; Unreal's `SetRenderTransform`,
//! `SetRenderTransformPivot`, `SetColorAndOpacity`; Godot's `Control.scale`, `rotation`,
//! `pivot_offset`, `modulate`, `self_modulate`). Frame scale 1 on a 400 × 300 root, so pixels
//! are UI units.
//!
//! - **Scale 2 about the centre:** box A at (100, 100), 100 × 50, centre (150, 125): a point p
//!   draws at 2p − (150, 125), so the quad keeps its laid-out rect and carries the transform
//!   columns [2, 0, 0, 2, −150, −125]; its child B at (110, 110) carries the same (transforms
//!   compose down the tree); layout is unchanged.
//! - **Modulate:** A's `modulate` (1, 0.5, 1, 1) and `self_modulate` (1, 1, 0.5, 1) tint A's white
//!   box (1, 0.5, 0.5, 1) and B's white box (1, 0.5, 1, 1) (`self_modulate` is A's alone).
//! - **Hit testing** follows the drawing: A turned 90° about its centre covers x 125..175,
//!   y 75..175, so (150, 80) hits A (outside its laid-out box) and (110, 110) hits nothing
//!   (inside the laid-out box, outside the turned one).

mod common;

use common::{Tree, close};
use concordia_api::{UiDrawList, UiFrame, UiPaint};
use concordia_core::id::EntityId;
use concordia_ui::*;

const WHITE: [f32; 4] = [1.0; 4];

fn screen(t: &mut Tree) -> EntityId {
    t.root(
        UiRoot {
            canvas: [400.0, 300.0],
            ..UiRoot::default()
        },
        UiNode::default(),
    )
}

fn pinned(x: f32, y: f32, w: f32, h: f32) -> UiNode {
    UiNode {
        position: Position::Anchored(Anchored {
            offsets: Edges::new(x, y, x + w, y + h),
            ..Anchored::default()
        }),
        ..UiNode::default()
    }
}

fn white() -> UiStyle {
    UiStyle {
        background: Some(Background::Solid(WHITE)),
        ..UiStyle::default()
    }
}

fn draw(t: &Tree) -> UiDrawList {
    UiContext::default().draw(
        &t.world,
        &mut MemoryAssets::default(),
        &UiFrame::new(400, 300),
    )
}

/// A (scaled or turned by `render`, modulated) holding B; returns (tree, A, B).
fn scene(render: RenderTransform) -> (Tree, EntityId, EntityId) {
    let mut t = Tree::new();
    let root = screen(&mut t);
    let a = t.child(
        root,
        UiNode {
            render,
            modulate: [1.0, 0.5, 1.0, 1.0],
            self_modulate: [1.0, 1.0, 0.5, 1.0],
            ..pinned(100.0, 100.0, 100.0, 50.0)
        },
    );
    t.world.insert(a, white()).unwrap();
    let b = t.child(a, pinned(10.0, 10.0, 20.0, 20.0));
    t.world.insert(b, white()).unwrap();
    (t, a, b)
}

#[test]
fn a_scaled_box_and_its_subtree_draw_through_the_transform_and_tint() {
    let scale = RenderTransform {
        scale: [2.0, 2.0],
        ..RenderTransform::default()
    };
    let (t, a, _) = scene(scale);
    let layout = t.layout([400.0, 300.0]);
    assert_eq!(
        layout.nodes[&a].rect,
        Rect::new(100.0, 100.0, 100.0, 50.0),
        "layout ignores it"
    );
    let list = draw(&t);
    assert_eq!(list.quads.len(), 2);
    let (qa, qb) = (&list.quads[0], &list.quads[1]);
    assert_eq!(qa.rect, [100.0, 100.0, 100.0, 50.0]);
    assert_eq!(qb.rect, [110.0, 110.0, 20.0, 20.0]);
    for q in [qa, qb] {
        let want = [2.0, 0.0, 0.0, 2.0, -150.0, -125.0];
        assert!(
            q.transform.iter().zip(want).all(|(g, w)| close(*g, w)),
            "{:?}",
            q.transform
        );
    }
    assert_eq!(qa.paint, UiPaint::Solid([1.0, 0.5, 0.5, 1.0]));
    assert_eq!(qb.paint, UiPaint::Solid([1.0, 0.5, 1.0, 1.0]));
}

#[test]
fn an_untransformed_box_draws_as_before() {
    let mut t = Tree::new();
    let root = screen(&mut t);
    let a = t.child(root, pinned(10.0, 10.0, 20.0, 20.0));
    t.world.insert(a, white()).unwrap();
    let q = &draw(&t).quads[0];
    assert_eq!(q.transform, concordia_api::UI_IDENTITY);
    assert_eq!(q.paint, UiPaint::Solid(WHITE));
}

#[test]
fn hit_testing_follows_a_turned_box() {
    let turn = RenderTransform {
        angle: 90.0,
        ..RenderTransform::default()
    };
    let (t, a, _) = scene(turn);
    let layout = t.layout([400.0, 300.0]);
    let scene = UiScene::gather(&t.world);
    let hit = hit_test(&scene, &layout, [150.0, 80.0]).expect("the turned box is hit");
    assert_eq!(hit.node, a);
    assert!(
        hit_test(&scene, &layout, [110.0, 110.0]).is_none(),
        "the laid-out corner is empty once turned"
    );
}

#[test]
fn bad_transforms_and_modulates_name_their_field() {
    let node = UiNode {
        render: RenderTransform {
            angle: f32::INFINITY,
            ..RenderTransform::default()
        },
        ..UiNode::default()
    };
    assert!(node.check().unwrap_err().to_string().contains("render"));
    let node = UiNode {
        modulate: [1.0, 1.0, 1.0, -1.0],
        ..UiNode::default()
    };
    assert!(node.check().unwrap_err().to_string().contains("modulate"));
}
