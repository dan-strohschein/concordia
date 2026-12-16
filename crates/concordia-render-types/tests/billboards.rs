//! Billboard and 3D text placement and derived materials (M21 21.19, ADR-0444).

use std::sync::Arc;

use concordia_assets::{AlphaMode, FaceCull, Material, MaterialNode, Slab, TextureData};
use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_render_types::generated::{SpriteLook, SpriteMaterial, is_generated};
use concordia_render_types::sprite::{
    GlyphPage, GlyphQuad, Placement, SpriteItem, SpriteKind, SpriteView, Sprites, TextGlyphs,
    TextLayout, facing_rotation, sprite_matrix,
};
use concordia_render_types::{Billboard, Facing, HorizontalAlign, TextRender};

const EPS: f32 = 1e-5;

fn entity() -> EntityId {
    DeterministicIdGen::new(7).next_id().expect("an id")
}

/// A perspective camera at `eye` looking at `target`.
fn view(eye: Vec3, target: Vec3) -> SpriteView {
    let back = (eye - target).normalize();
    let right = Vec3::Y.cross(back).normalize();
    let up = back.cross(right);
    SpriteView {
        camera: Mat4::from_cols(
            right.extend(0.0),
            up.extend(0.0),
            back.extend(0.0),
            eye.extend(1.0),
        ),
        perspective: true,
    }
}

fn placement(facing: Facing) -> Placement {
    Placement {
        facing,
        fixed_size: false,
        pivot: [0.5, 0.5],
        offset: [0.0, 0.0],
    }
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

#[test]
fn camera_facing_quads_face_the_camera() {
    let eye = Vec3::new(3.0, 4.0, 5.0);
    let v = view(eye, Vec3::ZERO);
    let at = Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
    let m = sprite_matrix(&at, [2.0, 1.0], &placement(Facing::Camera), &v);
    let normal = m.transform_vector3(Vec3::Z).normalize();
    let camera_back = v.camera.transform_vector3(Vec3::Z).normalize();
    assert!(close(normal, camera_back), "{normal} vs {camera_back}");
    // The quad's up is the camera's up, and its size is the requested one.
    let up = m.transform_vector3(Vec3::Y);
    assert!((up.length() - 1.0).abs() < EPS);
    assert!((m.transform_vector3(Vec3::X).length() - 2.0).abs() < EPS);
    assert!(close(
        up.normalize(),
        v.camera.transform_vector3(Vec3::Y).normalize()
    ));
}

#[test]
fn axis_y_quads_stay_upright_and_turn_toward_the_camera() {
    let eye = Vec3::new(4.0, 6.0, 0.0);
    let v = view(eye, Vec3::ZERO);
    let m = sprite_matrix(&Mat4::IDENTITY, [1.0, 1.0], &placement(Facing::AxisY), &v);
    assert!(close(m.transform_vector3(Vec3::Y), Vec3::Y));
    let normal = m.transform_vector3(Vec3::Z);
    assert!(
        close(normal, Vec3::X),
        "faces +X toward the camera: {normal}"
    );
}

#[test]
fn axis_y_falls_back_to_the_entity_when_looking_straight_down() {
    let own = Quat::from_rotation_y(0.7);
    let down = view(Vec3::new(0.0, 10.0, 0.0), Vec3::ZERO);
    let down = SpriteView {
        camera: Mat4::from_rotation_translation(
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            Vec3::new(0.0, 10.0, 0.0),
        ),
        ..down
    };
    let turn = facing_rotation(Facing::AxisY, own, &down.camera);
    assert!(turn.angle_between(own) < 1e-4);
}

#[test]
fn fixed_quads_keep_the_entity_rotation_and_scale() {
    let own = Quat::from_rotation_z(0.5);
    let at = Mat4::from_scale_rotation_translation(Vec3::new(2.0, 3.0, 1.0), own, Vec3::ONE);
    let v = view(Vec3::new(0.0, 0.0, 9.0), Vec3::ZERO);
    let m = sprite_matrix(&at, [1.0, 1.0], &placement(Facing::Fixed), &v);
    let (scale, turn, position) = m.to_scale_rotation_translation();
    assert!(turn.angle_between(own) < 1e-4);
    assert!(close(scale, Vec3::new(2.0, 3.0, 1.0)));
    assert!(close(position, Vec3::ONE));
}

#[test]
fn pivot_and_offset_move_the_quad_in_its_plane() {
    let v = view(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
    let p = Placement {
        pivot: [0.0, 0.0],
        offset: [0.25, 0.5],
        ..placement(Facing::Fixed)
    };
    let m = sprite_matrix(&Mat4::IDENTITY, [2.0, 4.0], &p, &v);
    // The quad's bottom-left corner sits on the origin moved by the offset.
    let corner = m.transform_point3(Vec3::new(-0.5, -0.5, 0.0));
    assert!(close(corner, Vec3::new(0.25, 0.5, 0.0)), "{corner}");
}

#[test]
fn fixed_size_scales_with_depth_in_perspective_only() {
    let p = Placement {
        fixed_size: true,
        ..placement(Facing::Camera)
    };
    let near = view(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO);
    let far = view(Vec3::new(0.0, 0.0, 8.0), Vec3::ZERO);
    let width = |v: &SpriteView| {
        sprite_matrix(&Mat4::IDENTITY, [1.0, 1.0], &p, v)
            .transform_vector3(Vec3::X)
            .length()
    };
    assert!((width(&near) - 2.0).abs() < 1e-4);
    assert!((width(&far) - 8.0).abs() < 1e-4);
    let ortho = SpriteView {
        perspective: false,
        ..far
    };
    assert!((width(&ortho) - 1.0).abs() < 1e-4);
}

#[test]
fn invalid_components_are_refused_with_the_field() {
    let bad = Billboard {
        size: [-1.0, 1.0],
        ..Billboard::default()
    };
    assert!(bad.validate().unwrap_err().contains("size"));
    let bad = Billboard {
        tint: [f32::NAN, 1.0, 1.0, 1.0],
        ..Billboard::default()
    };
    assert!(bad.validate().is_err());
    let bad = Billboard {
        region: Some([0.5, 0.5, 0.75, 0.25]),
        ..Billboard::default()
    };
    assert!(bad.validate().unwrap_err().contains("region"));
    let long = TextRender {
        text: "x".repeat(concordia_render_types::billboard::MAX_TEXT_BYTES + 1),
        ..TextRender::default()
    };
    assert!(long.validate().is_err());
    assert!(Billboard::default().validate().is_ok());
    assert!(TextRender::default().validate().is_ok());

    let item = SpriteItem {
        entity: entity(),
        world: Mat4::IDENTITY,
        kind: SpriteKind::Billboard(Billboard {
            size: [0.0, 1.0],
            ..Billboard::default()
        }),
    };
    let mut sprites = Sprites::default();
    let v = view(Vec3::Z, Vec3::ZERO);
    assert!(sprites.add(&item, &v, None).is_err());
    assert!(sprites.draws.is_empty());
}

fn look() -> SpriteLook {
    SpriteLook {
        texture: None,
        uv: None,
        tint: [0.5, 0.25, 1.0, 0.5],
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        double_sided: true,
        depth_test: false,
    }
}

#[test]
fn a_sprite_material_without_a_base_is_the_billboard_state() {
    let m = SpriteMaterial {
        base: None,
        look: look(),
    }
    .apply(None);
    assert_eq!(m.alpha_mode, AlphaMode::Blend);
    assert!(m.unlit);
    assert!(!m.depth_test);
    assert_eq!(m.cull, FaceCull::from_double_sided(true));
    let slab = m.nodes.values().find_map(|n| match n {
        MaterialNode::Slab(s) => Some(s),
        _ => None,
    });
    assert_eq!(slab.expect("a slab").base_color, [0.5, 0.25, 1.0, 0.5]);
}

#[test]
fn a_given_material_keeps_its_state_and_is_tinted() {
    let base = Material {
        alpha_mode: AlphaMode::Opaque,
        unlit: false,
        ..Material::from_slab(Slab {
            base_color: [1.0, 1.0, 0.5, 1.0],
            ..Slab::default()
        })
    };
    let m = SpriteMaterial {
        base: Some("builtin:material/default".parse().expect("a reference")),
        look: look(),
    }
    .apply(Some(base.clone()));
    assert_eq!(m.alpha_mode, AlphaMode::Opaque);
    assert!(!m.unlit);
    assert!(!m.depth_test, "the billboard can turn the depth test off");
    let slab = m.nodes.values().find_map(|n| match n {
        MaterialNode::Slab(s) => Some(s),
        _ => None,
    });
    assert_eq!(slab.expect("a slab").base_color, [0.5, 0.25, 0.5, 0.5]);
}

#[test]
fn equal_looks_share_one_generated_material() {
    let a = SpriteMaterial {
        base: None,
        look: look(),
    };
    let mut b = a.clone();
    assert_eq!(a.reference(), b.reference());
    assert!(is_generated(&a.reference()));
    b.look.tint[0] = 0.75;
    assert_ne!(a.reference(), b.reference());
}

/// A layout with fixed glyphs: two 10 × 20 px glyphs side by side on page 0, one on page 1.
struct FakeLayout;

impl TextLayout for FakeLayout {
    fn layout(&self, text: &str, _: f32, _: HorizontalAlign, _: f32) -> Result<TextGlyphs, String> {
        if text.is_empty() {
            return Err("empty".into());
        }
        let page = |page| GlyphPage {
            page,
            generation: 1,
            texture: Arc::new(TextureData {
                width: 1,
                height: 1,
                format: concordia_assets::TextureFormat::Rgba8Linear,
                mips: vec![vec![255; 4]],
            }),
        };
        Ok(TextGlyphs {
            glyphs: vec![
                GlyphQuad {
                    rect: [0.0, 0.0, 10.0, 20.0],
                    uv: [0.0, 0.0, 0.5, 0.5],
                    page: 0,
                },
                GlyphQuad {
                    rect: [10.0, 0.0, 10.0, 20.0],
                    uv: [0.5, 0.0, 1.0, 0.5],
                    page: 0,
                },
                GlyphQuad {
                    rect: [20.0, 0.0, 10.0, 20.0],
                    uv: [0.0, 0.0, 1.0, 1.0],
                    page: 1,
                },
            ],
            pages: vec![page(0), page(1)],
            width: 30.0,
            height: 20.0,
        })
    }
}

fn text_draws(align: HorizontalAlign) -> Sprites {
    let item = SpriteItem {
        entity: entity(),
        world: Mat4::IDENTITY,
        kind: SpriteKind::Text(TextRender {
            text: "abc".into(),
            size: 1.0,
            resolution: 10.0,
            align,
            facing: Facing::Fixed,
            ..TextRender::default()
        }),
    };
    let mut sprites = Sprites::default();
    let v = view(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
    sprites.add(&item, &v, Some(&FakeLayout)).expect("text");
    sprites
}

fn mesh_x_range(sprites: &Sprites) -> (f32, f32) {
    let mut range = (f32::MAX, f32::MIN);
    for draw in &sprites.draws {
        let mut source = concordia_render_types::generated::GeneratedSource {
            generated: &sprites.generated,
            inner: &mut concordia_assets::Builtin,
        };
        let mesh = concordia_assets::AssetSource::mesh(&mut source, &draw.mesh).expect("a mesh");
        for p in &mesh.positions {
            range = (range.0.min(p[0]), range.1.max(p[0]));
        }
    }
    range
}

#[test]
fn text_draws_one_glyph_mesh_per_page_in_world_units() {
    let sprites = text_draws(HorizontalAlign::Center);
    assert_eq!(sprites.draws.len(), 2, "one draw per page");
    // size 1 at resolution 10: a 30 px line is 3 units wide, centred.
    let (lo, hi) = mesh_x_range(&sprites);
    assert!(
        (lo + 1.5).abs() < EPS && (hi - 1.5).abs() < EPS,
        "{lo}..{hi}"
    );
    let mut source = concordia_render_types::generated::GeneratedSource {
        generated: &sprites.generated,
        inner: &mut concordia_assets::Builtin,
    };
    let page0 =
        concordia_assets::AssetSource::mesh(&mut source, &sprites.draws[0].mesh).expect("a mesh");
    assert_eq!(page0.positions.len(), 8, "two glyphs on page 0");
    let ys: Vec<f32> = page0.positions.iter().map(|p| p[1]).collect();
    assert!(
        ys.iter().all(|y| (y.abs() - 1.0).abs() < EPS),
        "centred vertically: {ys:?}"
    );
    let material = concordia_assets::AssetSource::material(&mut source, &sprites.draws[0].material)
        .expect("a material");
    assert!(material.unlit);
}

#[test]
fn text_alignment_anchors_the_line() {
    let (lo, hi) = mesh_x_range(&text_draws(HorizontalAlign::Left));
    assert!(lo.abs() < EPS && (hi - 3.0).abs() < EPS, "{lo}..{hi}");
    let (lo, hi) = mesh_x_range(&text_draws(HorizontalAlign::Right));
    assert!((lo + 3.0).abs() < EPS && hi.abs() < EPS, "{lo}..{hi}");
}

#[test]
fn text_without_a_layout_is_refused() {
    let item = SpriteItem {
        entity: entity(),
        world: Mat4::IDENTITY,
        kind: SpriteKind::Text(TextRender {
            text: "hi".into(),
            ..TextRender::default()
        }),
    };
    let mut sprites = Sprites::default();
    let err = sprites
        .add(&item, &view(Vec3::Z, Vec3::ZERO), None)
        .unwrap_err();
    assert!(err.contains("layout"), "{err}");
}

#[test]
fn an_outlined_text_draws_its_outline_layer_behind_the_fill() {
    let item = SpriteItem {
        entity: entity(),
        world: Mat4::IDENTITY,
        kind: SpriteKind::Text(TextRender {
            text: "abc".into(),
            size: 1.0,
            resolution: 10.0,
            facing: Facing::Fixed,
            outline: Some(concordia_render_types::TextOutline3d {
                width: 2.0,
                color: [0.0, 0.0, 0.0, 1.0],
            }),
            ..TextRender::default()
        }),
    };
    let mut sprites = Sprites::default();
    let v = view(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
    sprites.add(&item, &v, Some(&FakeLayout)).expect("text");
    assert_eq!(sprites.draws.len(), 4, "outline then fill, per page");
    let mut source = concordia_render_types::generated::GeneratedSource {
        generated: &sprites.generated,
        inner: &mut concordia_assets::Builtin,
    };
    let z = |source: &mut concordia_render_types::generated::GeneratedSource<'_>, i: usize| {
        let mesh = concordia_assets::AssetSource::mesh(source, &sprites.draws[i].mesh).unwrap();
        mesh.positions[0][2]
    };
    let (outline, fill) = (z(&mut source, 0), z(&mut source, 2));
    assert!(
        outline < fill,
        "the outline sits just behind: {outline} vs {fill}"
    );
    let colour = |source: &mut concordia_render_types::generated::GeneratedSource<'_>, i: usize| {
        let m =
            concordia_assets::AssetSource::material(source, &sprites.draws[i].material).unwrap();
        match m.node(&m.root) {
            Some(MaterialNode::Slab(s)) => s.base_color,
            _ => panic!("a slab"),
        }
    };
    assert_eq!(colour(&mut source, 0), [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(colour(&mut source, 2), [1.0; 4]);
    let bad = TextRender {
        outline: Some(concordia_render_types::TextOutline3d {
            width: f32::NAN,
            color: [0.0; 4],
        }),
        ..TextRender::default()
    };
    assert!(bad.validate().is_err());
}
