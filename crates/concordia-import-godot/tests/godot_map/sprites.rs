//! `Sprite3D` → `Billboard` and `Label3D` → `Text3d` (M21 21.19, ADR-0444): Godot's sizing
//! (pixels × `pixel_size`), facing, colour, regions and frames, depth test and blending map;
//! what can't (flips, other axes, fonts) is reported; both lower to components. The outline maps
//! since M21 21.40.

use concordia_interchange::*;
use concordia_render_types::{Billboard, Facing, HorizontalAlign, TextRender};

use crate::support::*;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://art/sheet.png" id="1_sheet"]

[node name="Root" type="Node3D"]

[node name="Plain" type="Sprite3D" parent="."]
texture = ExtResource("1_sheet")

[node name="Facing" type="Sprite3D" parent="."]
texture = ExtResource("1_sheet")
pixel_size = 0.02
billboard = 1
centered = false
offset = Vector2(4, 2)
modulate = Color(1, 0.5, 0, 0.5)
shaded = true
double_sided = false
no_depth_test = true
fixed_size = true
cast_shadow = 0
alpha_cut = 1
alpha_scissor_threshold = 0.25

[node name="Frames" type="Sprite3D" parent="."]
texture = ExtResource("1_sheet")
billboard = 2
region_enabled = true
region_rect = Rect2(16, 0, 48, 32)
hframes = 2
vframes = 2
frame = 3
flip_h = true
axis = 0
texture_filter = 2

[node name="Empty" type="Sprite3D" parent="."]
texture_filter = 0

[node name="Name" type="Label3D" parent="."]
text = "Hello"
font_size = 48
pixel_size = 0.01
modulate = Color(0, 1, 0, 1)
billboard = 2
no_depth_test = true
horizontal_alignment = 0
outline_size = 4
outline_modulate = Color(1, 0, 0, 1)

[node name="Quiet" type="Label3D" parent="."]
text = "low"
uppercase = true
outline_size = 0
horizontal_alignment = 2
alpha_cut = 3
"#;

/// A 64 × 32 picture.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(64, 32, image::Rgba([255, 255, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn project() -> Project {
    let p = Project::new();
    p.bytes("art/sheet.png", &png());
    p.write("scenes/sprites.tscn", SCENE);
    p
}

fn billboard(n: &IxNode) -> &IxBillboard {
    match component(n, "Billboard") {
        IxComponent::Billboard(b) => b,
        _ => unreachable!(),
    }
}

fn text(n: &IxNode) -> &IxText3d {
    match component(n, "Text3d") {
        IxComponent::Text3d(t) => t,
        _ => unreachable!(),
    }
}

fn reported(doc: &IxDocument, object: &str, feature: &str) -> Option<Severity> {
    entries(&doc.report.entries, object)
        .into_iter()
        .find(|e| e.feature == feature)
        .map(|e| e.severity)
}

#[test]
fn a_plain_sprite_is_its_texture_at_godots_defaults() {
    let doc = project().read();
    let s = scene(&doc, "scenes/sprites.tscn");
    let b = billboard(node(s, "Plain"));
    assert!(
        b.texture
            .as_ref()
            .is_some_and(|t| t.as_str().ends_with("art/sheet.png"))
    );
    assert!(
        doc.assets
            .iter()
            .any(|a| a.id == *b.texture.as_ref().unwrap())
    );
    assert!(
        close(b.size[0], 0.64) && close(b.size[1], 0.32),
        "{:?}",
        b.size
    );
    assert_eq!(b.pivot, [0.5, 0.5]);
    assert_eq!(b.region, None);
    let d = &b.draw;
    assert_eq!(d.facing, IxFacing::Fixed, "BILLBOARD_DISABLED");
    assert_eq!(d.color, [1.0; 4]);
    assert_eq!(d.alpha, IxAlphaMode::Blend);
    assert!(!d.shaded && d.double_sided && d.depth_test && d.cast_shadows);
}

#[test]
fn sprite_drawing_state_maps() {
    let doc = project().read();
    let s = scene(&doc, "scenes/sprites.tscn");
    let b = billboard(node(s, "Facing"));
    let d = &b.draw;
    assert_eq!(d.facing, IxFacing::Camera);
    assert_eq!(b.pivot, [0.0, 0.0], "centered off: the bottom left corner");
    assert!(
        close(d.offset[0], 0.08) && close(d.offset[1], 0.04),
        "{:?}",
        d.offset
    );
    assert!(close(b.size[0], 1.28) && close(b.size[1], 0.64));
    assert!((d.color[0] - 1.0).abs() < 1e-6 && d.color[2] == 0.0 && d.color[3] == 0.5);
    assert!(
        (d.color[1] - 0.214).abs() < 1e-3,
        "sRGB 0.5 → linear: {}",
        d.color[1]
    );
    assert!(d.shaded && !d.double_sided && !d.depth_test && d.fixed_size && !d.cast_shadows);
    assert_eq!(d.alpha, IxAlphaMode::Mask { cutoff: 0.25 });
}

#[test]
fn regions_and_frames_pick_the_shown_part() {
    let doc = project().read();
    let s = scene(&doc, "scenes/sprites.tscn");
    let b = billboard(node(s, "Frames"));
    assert_eq!(b.draw.facing, IxFacing::AxisY);
    // Frame 3 of 2 × 2 inside (16, 0, 48, 32): the bottom right 24 × 16 cell at (40, 16).
    let r = b.region.expect("a region");
    let want = [40.0 / 64.0, 16.0 / 32.0, 24.0 / 64.0, 16.0 / 32.0];
    assert!(
        r.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
        "{r:?}"
    );
    assert!(close(b.size[0], 0.24) && close(b.size[1], 0.16));
    assert_eq!(reported(&doc, "Frames", "flip_h"), Some(Severity::Dropped));
    assert_eq!(
        reported(&doc, "Frames", "axis"),
        Some(Severity::Approximated)
    );
}

#[test]
fn a_sprite_without_a_texture_draws_nothing_and_says_so() {
    let doc = project().read();
    let s = scene(&doc, "scenes/sprites.tscn");
    assert!(!kinds(node(s, "Empty")).contains(&"Billboard"));
    assert_eq!(
        reported(&doc, "Empty", "sprite_texture"),
        Some(Severity::Info)
    );
}

#[test]
fn labels_map_to_3d_text() {
    let doc = project().read();
    let s = scene(&doc, "scenes/sprites.tscn");
    let t = text(node(s, "Name"));
    assert_eq!(t.text, "Hello");
    assert!(close(t.size, 0.48), "font_size × pixel_size: {}", t.size);
    assert_eq!(t.resolution, 48.0);
    assert_eq!(t.align, IxTextAlign::Left);
    let d = &t.draw;
    assert_eq!(d.facing, IxFacing::AxisY);
    assert!(
        !d.depth_test && !d.cast_shadows,
        "Label3D casts no shadow by default"
    );
    assert_eq!(d.color, [0.0, 1.0, 0.0, 1.0]);
    // M21 21.40: `outline_size` 4 reaches 2 px out, in `outline_modulate`.
    let outline = t.outline.expect("the outline maps");
    assert_eq!((outline.width, outline.color), (2.0, [1.0, 0.0, 0.0, 1.0]));
    assert_eq!(reported(&doc, "Name", "outline"), None);
    // M21 21.74: the table lists outline_modulate, so it isn't left over as unread.
    assert!(
        node(s, "Name")
            .components
            .iter()
            .all(|c| !matches!(c, IxComponent::Unknown { .. })),
        "{:?}",
        node(s, "Name").components
    );

    let q = text(node(s, "Quiet"));
    assert_eq!(q.text, "LOW");
    assert!(close(q.size, 0.16), "Godot's defaults: 32 × 0.005");
    assert_eq!(q.align, IxTextAlign::Right);
    assert_eq!(q.draw.alpha, IxAlphaMode::Mask { cutoff: 0.5 });
    assert_eq!(q.outline, None, "outline_size 0 draws none");
    assert_eq!(
        reported(&doc, "Quiet", "alpha_cut"),
        Some(Severity::Approximated)
    );
}

#[test]
fn sprites_and_labels_lower_to_components() {
    let p = project();
    let doc = p.read();
    let plan = p.lower(&doc);
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("sprites.scene.ron"))
        .expect("the scene");
    let lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    let scene = concordia_scene::read_scene(text, &registry()).expect("it loads");
    let component = |name: &str, kind: &str| -> Option<serde_json::Value> {
        let e = scene
            .entities
            .iter()
            .find(|e| e.components["Name"].to_json().ok() == Some(serde_json::json!(name)))
            .unwrap_or_else(|| panic!("no {name}"));
        e.components.get(kind).map(|c| c.to_json().expect("json"))
    };
    let facing: Billboard =
        serde_json::from_value(component("Facing", "Billboard").expect("a billboard")).unwrap();
    assert_eq!(facing.facing, Facing::Camera);
    assert!(facing.texture.is_some() && !facing.depth_test && facing.fixed_size);
    assert!((facing.size[0] - 1.28).abs() < 1e-6);
    assert!(component("Empty", "Billboard").is_none());
    let hello: TextRender =
        serde_json::from_value(component("Name", "TextRender").expect("text")).unwrap();
    assert_eq!(hello.text, "Hello");
    assert_eq!(hello.align, HorizontalAlign::Left);
    assert!((hello.size - 0.48).abs() < 1e-6);
}

/// M21 21.76, 21.81: a nearest `texture_filter` draws the billboard nearest (Unreal's texture
/// Filter); without mipmaps (0) it is Info, even on a sprite whose image a script sets later;
/// nearest with mipmaps and the default say nothing.
#[test]
fn a_nearest_texture_filter_draws_nearest() {
    let doc = project().read();
    let s = scene(&doc, "scenes/sprites.tscn");
    assert_eq!(
        billboard(node(s, "Frames")).filter,
        IxTextureFilter::Nearest
    );
    assert_eq!(billboard(node(s, "Plain")).filter, IxTextureFilter::Default);
    assert_eq!(reported(&doc, "Frames", "texture_filter"), None);
    let e = entries(&doc.report.entries, "Empty")
        .into_iter()
        .find(|e| e.feature == "texture_filter")
        .expect("the missing mipmaps are reported");
    assert_eq!(e.severity, Severity::Info);
    assert!(e.message.contains("mipmaps"), "{e:#?}");
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.message.contains("(texture_filter)")),
        "no leftover entry names it"
    );
    assert_eq!(reported(&doc, "Plain", "texture_filter"), None);
}
