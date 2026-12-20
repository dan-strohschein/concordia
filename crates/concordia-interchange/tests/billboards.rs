//! Sprites and 3D text on import (since 1.23; M21 21.19, ADR-0444): `IxBillboard` and `IxText3d`
//! lower to `Billboard` and `TextRender`, sizes clamped, long text cut, a missing image reported.

mod common;

use std::path::Path;

use common::*;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::{Billboard, Facing, HorizontalAlign, TextRender};
use serde_json::json;

const DEST: &str = "imported/level1";
const SCENE: &str = "imported/level1/scenes/godot-level.scene.ron";

fn with(name: &str, component: IxComponent) -> IxNode {
    let mut n = node(name, None);
    n.components.push(component);
    n
}

fn lowered(nodes: Vec<IxNode>) -> ImportPlan {
    let mut d = doc();
    d.scenes.push(scene("godot:level", nodes));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    plan
}

/// The `kind` component of the entity named `name`, as JSON.
fn component(plan: &ImportPlan, name: &str, kind: &str) -> serde_json::Value {
    let s = concordia_scene::read_scene(text(plan, SCENE), &registry()).unwrap();
    let e = s
        .entities
        .iter()
        .find(|e| e.components["Name"].to_json().unwrap() == json!(name))
        .unwrap_or_else(|| panic!("no entity named {name}"));
    e.components[kind].to_json().unwrap()
}

#[test]
fn billboards_lower_with_their_drawing_state() {
    let sprite = IxBillboard {
        texture: Some(id("godot:res://missing.png")),
        region: Some([0.0, 0.5, 0.5, 0.5]),
        size: [2.0, -1.0],
        pivot: [0.0, 0.0],
        draw: IxSpriteDraw {
            facing: IxFacing::AxisY,
            depth_test: false,
            color: [1.0, 0.5, 0.25, 1.0],
            ..IxSpriteDraw::default()
        },
        filter: Default::default(),
    };
    let plan = lowered(vec![with("Marker", IxComponent::Billboard(sprite))]);
    let b: Billboard = serde_json::from_value(component(&plan, "Marker", "Billboard")).unwrap();
    assert_eq!(b.facing, Facing::AxisY);
    assert!(!b.depth_test);
    assert_eq!(b.tint, [1.0, 0.5, 0.25, 1.0]);
    assert_eq!(b.region, Some([0.0, 0.5, 0.5, 0.5]));
    assert_eq!(b.size[0], 2.0);
    assert!(
        b.size[1] > 0.0,
        "a negative height is clamped: {}",
        b.size[1]
    );
    assert!(b.texture.is_none(), "the image is not in the document");
    assert!(b.validate().is_ok());
    let reported = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "texture")
        .expect("the missing image is reported");
    assert_eq!(
        reported.severity,
        Severity::Approximated,
        "kept, drawn plain"
    );
}

#[test]
fn text_lowers_and_long_text_is_cut_on_a_character() {
    let long = "é".repeat(concordia_render_types::billboard::MAX_TEXT_BYTES);
    let plan = lowered(vec![
        with(
            "Label",
            IxComponent::Text3d(IxText3d {
                text: "Gate".into(),
                size: 0.25,
                resolution: 48.0,
                align: IxTextAlign::Right,
                draw: IxSpriteDraw {
                    facing: IxFacing::Camera,
                    ..IxSpriteDraw::default()
                },
                outline: Some(concordia_interchange::IxTextOutline {
                    width: 3.0,
                    color: [0.0, 0.0, 0.0, 1.0],
                }),
            }),
        ),
        with(
            "Long",
            IxComponent::Text3d(IxText3d {
                text: long,
                size: 0.16,
                resolution: 32.0,
                align: IxTextAlign::Center,
                draw: IxSpriteDraw::default(),
                outline: None,
            }),
        ),
    ]);
    let t: TextRender = serde_json::from_value(component(&plan, "Label", "TextRender")).unwrap();
    assert_eq!(t.text, "Gate");
    let outline = t.outline.expect("the outline lowers");
    assert_eq!((outline.width, outline.color), (3.0, [0.0, 0.0, 0.0, 1.0]));
    assert_eq!(t.size, 0.25);
    assert_eq!(t.resolution, 48.0);
    assert_eq!(t.align, HorizontalAlign::Right);
    assert_eq!(t.facing, Facing::Camera);
    let cut: TextRender = serde_json::from_value(component(&plan, "Long", "TextRender")).unwrap();
    assert!(cut.text.len() <= concordia_render_types::billboard::MAX_TEXT_BYTES);
    assert!(cut.text.chars().all(|c| c == 'é'));
    assert!(cut.validate().is_ok());
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "text" && e.severity == Severity::Approximated)
    );
}
