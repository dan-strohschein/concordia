//! Texture coordinates per slot (M5 5.0): `KHR_texture_transform` order, the UV set, triplanar
//! projection and its normal blends, and how the rows carry them to the GPU. Expected values are
//! worked by hand from the glTF extension's matrices and Golus's triplanar article.

use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;

use concordia_assets::{
    AlphaMode, AssetRef, Material, MaterialNode, NormalBlend, ProjectionSpace, Slab, TextureUv,
    Triplanar, UvSet,
};
use concordia_core::math::{Vec2, Vec3, Vec4};
use concordia_material::rows::{
    CLOSURE_ROWS, NO_UV, TRIPLANAR_OBJECT, TRIPLANAR_ON, TRIPLANAR_RNM, material_rows,
};
use concordia_material::uv::{
    UvPoint, sample_slot, transform_uv, triplanar_coords, triplanar_normal, triplanar_weights,
};
use concordia_material::{MaterialProgram, TextureSlot};

fn near(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-5
}

fn near3(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-5
}

fn point() -> UvPoint {
    UvPoint {
        uv0: Vec2::new(0.1, 0.2),
        uv1: Vec2::new(0.7, 0.8),
        world: Vec3::new(1.0, 2.0, 3.0),
        world_normal: Vec3::Y,
        object: Vec3::new(-1.0, 0.5, 0.25),
        object_normal: Vec3::X,
        color: Vec4::ONE,
    }
}

#[test]
fn khr_texture_transform_scales_then_rotates_then_offsets() {
    let t = TextureUv {
        set: UvSet::Uv0,
        offset: [0.5, 0.25],
        rotation: FRAC_PI_2,
        scale: [2.0, 3.0],
        filter: Default::default(),
    };
    // S(1, 0) = (2, 0); R(π/2) = [[0, 1], [-1, 0]] → (0, -2); + offset.
    assert!(near(
        transform_uv(&t, Vec2::new(1.0, 0.0)),
        Vec2::new(0.5, -1.75)
    ));
    // S(0, 1) = (0, 3); R → (3, 0); + offset.
    assert!(near(
        transform_uv(&t, Vec2::new(0.0, 1.0)),
        Vec2::new(3.5, 0.25)
    ));
    assert_eq!(
        transform_uv(&TextureUv::default(), Vec2::new(0.3, 0.9)),
        Vec2::new(0.3, 0.9),
        "the default is the identity"
    );
}

#[test]
fn a_slot_reads_its_own_uv_set() {
    let p = point();
    let read = |uv: TextureUv| sample_slot(&p, &uv, None, &|uv| [uv.x, uv.y, 0.0, 1.0]);
    assert_eq!(read(TextureUv::default()), [0.1, 0.2, 0.0, 1.0]);
    let uv1 = TextureUv {
        set: UvSet::Uv1,
        ..TextureUv::default()
    };
    assert_eq!(read(uv1), [0.7, 0.8, 0.0, 1.0]);
    let shifted = TextureUv {
        set: UvSet::Uv1,
        offset: [1.0, 0.0],
        ..TextureUv::default()
    };
    let got = read(shifted);
    assert!((got[0] - 1.7).abs() < 1e-6 && (got[1] - 0.8).abs() < 1e-6);
}

#[test]
fn triplanar_weights_sum_to_one_and_sharpen() {
    assert!(near3(triplanar_weights(Vec3::X, 1.0), Vec3::X));
    assert!(
        near3(triplanar_weights(-Vec3::Z, 4.0), Vec3::Z),
        "signs don't matter"
    );
    let tilted = Vec3::new(0.8, -0.6, 0.0);
    assert!(near3(
        triplanar_weights(tilted, 1.0),
        Vec3::new(0.8 / 1.4, 0.6 / 1.4, 0.0)
    ));
    assert!(near3(
        triplanar_weights(tilted, 2.0),
        Vec3::new(0.64, 0.36, 0.0)
    ));
    assert!(near3(
        triplanar_weights(Vec3::new(1.0, 1.0, 1.0), 0.0),
        Vec3::splat(1.0 / 3.0)
    ));
    assert!(
        near3(triplanar_weights(Vec3::ZERO, 1.0), Vec3::splat(1.0 / 3.0)),
        "no normal: an even blend, never NaN"
    );
}

#[test]
fn triplanar_coordinates_project_along_each_axis() {
    let [x, y, z] = triplanar_coords(Vec3::new(1.0, 2.0, 3.0), 2.0);
    assert_eq!(x, Vec2::new(6.0, 4.0), "X reads (z, y)");
    assert_eq!(y, Vec2::new(2.0, 6.0), "Y reads (x, z)");
    assert_eq!(z, Vec2::new(2.0, 4.0), "Z reads (x, y)");
}

#[test]
fn triplanar_sampling_blends_the_projections_in_the_chosen_space() {
    let p = point();
    let sample = |uv: Vec2| [uv.x, uv.y, 1.0, 1.0];
    let world = Triplanar {
        scale: 0.5,
        ..Triplanar::default()
    };
    // World normal +Y: only the Y projection, (x, z) × 0.5.
    let got = sample_slot(&p, &TextureUv::default(), Some(&world), &sample);
    assert_eq!(got, [0.5, 1.5, 1.0, 1.0]);
    // Object normal +X: only the X projection, (z, y), then the slot's transform.
    let object = Triplanar {
        space: ProjectionSpace::Object,
        ..Triplanar::default()
    };
    let doubled = TextureUv {
        set: UvSet::Uv1,
        scale: [2.0, 2.0],
        ..TextureUv::default()
    };
    let got = sample_slot(&p, &doubled, Some(&object), &sample);
    assert_eq!(
        got,
        [0.5, 1.0, 1.0, 1.0],
        "the set is ignored, the transform kept"
    );
    // An even blend of the three.
    let even = UvPoint {
        world_normal: Vec3::ONE,
        ..p
    };
    let got = sample_slot(
        &even,
        &TextureUv::default(),
        Some(&Triplanar::default()),
        &|_| [3.0, 0.0, 0.0, 1.0],
    );
    assert!((got[0] - 3.0).abs() < 1e-5 && (got[3] - 1.0).abs() < 1e-6);
}

#[test]
fn flat_triplanar_normal_maps_leave_the_surface_normal() {
    let flat = [Vec3::Z; 3];
    for n in [
        Vec3::X,
        -Vec3::Y,
        Vec3::new(0.3, -0.5, 0.81).normalize(),
        Vec3::new(-0.7, 0.1, -0.7).normalize(),
    ] {
        for blend in [NormalBlend::Whiteout, NormalBlend::Reoriented] {
            let w = triplanar_weights(n, 1.0);
            let got = triplanar_normal(n, flat, w, blend);
            assert!(near3(got, n), "{blend:?} at {n}: {got}");
        }
    }
}

/// The two blends differ on a tilted surface (Golus 2017), worked by hand: n = (0, 0.6, 0.8)
/// with the Z projection only and a map tilted toward +u, (0.6, 0, 0.8).
#[test]
fn whiteout_and_reoriented_blends_give_their_own_normals() {
    let n = Vec3::new(0.0, 0.6, 0.8);
    let maps = [Vec3::Z, Vec3::Z, Vec3::new(0.6, 0.0, 0.8)];
    // Whiteout: (t.xy + n.xy, |t.z| n.z) = (0.6, 0.6, 0.64), normalized.
    let got = triplanar_normal(n, maps, Vec3::Z, NormalBlend::Whiteout);
    assert!(
        near3(got, Vec3::new(0.6, 0.6, 0.64).normalize()),
        "whiteout: {got}"
    );
    // RNM: b = (0, 0.6, 1.8), d = (-0.6, 0, 0.8); b (b · d) / b.z - d = (0.6, 0.48, 0.64).
    let got = triplanar_normal(n, maps, Vec3::Z, NormalBlend::Reoriented);
    assert!(near3(got, Vec3::new(0.6, 0.48, 0.64)), "reoriented: {got}");
}

/// Whiteout takes the map's |z|: a map pointing into the surface still faces out along the axis.
#[test]
fn whiteout_uses_the_maps_absolute_z() {
    let maps = [Vec3::NEG_Z, Vec3::Z, Vec3::Z];
    let got = triplanar_normal(Vec3::X, maps, Vec3::X, NormalBlend::Whiteout);
    assert!(near3(got, Vec3::X), "{got}");
}

#[test]
fn triplanar_normal_maps_tilt_along_their_projection() {
    // Up-facing: the Y projection reads (x, z), so a map tilted toward +u tilts the normal to +x
    // and one tilted toward +v tilts it to +z.
    let t = Vec3::new(0.6, 0.0, 0.8);
    let v = Vec3::new(0.0, 0.6, 0.8);
    for blend in [NormalBlend::Whiteout, NormalBlend::Reoriented] {
        let w = Vec3::Y;
        let got = triplanar_normal(Vec3::Y, [Vec3::Z, t, Vec3::Z], w, blend);
        assert!(near3(got, Vec3::new(0.6, 0.8, 0.0)), "{blend:?}: {got}");
        let got = triplanar_normal(Vec3::Y, [Vec3::Z, v, Vec3::Z], w, blend);
        assert!(near3(got, Vec3::new(0.0, 0.8, 0.6)), "{blend:?}: {got}");
        // A downward face still faces out.
        let got = triplanar_normal(-Vec3::Y, [Vec3::Z, t, Vec3::Z], w, blend);
        assert!(got.dot(-Vec3::Y) > 0.7, "{blend:?}: {got}");
        assert!((got.length() - 1.0).abs() < 1e-5);
    }
}

fn tex(n: u8) -> Option<AssetRef> {
    Some(
        format!("asset:0193a1c2-7e40-7000-8000-0000000000{n:02}")
            .parse()
            .unwrap(),
    )
}

fn uv_material() -> Material {
    let scaled = TextureUv {
        set: UvSet::Uv1,
        offset: [0.25, 0.5],
        rotation: FRAC_PI_2,
        scale: [2.0, 3.0],
        filter: Default::default(),
    };
    let rock = Slab {
        base_color_texture: tex(1),
        base_color_uv: scaled,
        normal_texture: tex(2),
        occlusion_texture: tex(3),
        occlusion_uv: scaled,
        emissive_texture: tex(4),
        emissive_uv: TextureUv {
            rotation: 1.0,
            ..TextureUv::default()
        },
        triplanar: Some(Triplanar {
            space: ProjectionSpace::Object,
            scale: 0.5,
            sharpness: 4.0,
            normal_blend: NormalBlend::Reoriented,
        }),
        ..Slab::default()
    };
    Material {
        nodes: BTreeMap::from([
            ("rock".to_owned(), MaterialNode::Slab(rock)),
            ("moss".to_owned(), MaterialNode::Slab(Slab::default())),
            (
                "mixed".to_owned(),
                MaterialNode::Horizontal {
                    a: "rock".into(),
                    b: "moss".into(),
                    mix: 0.5,
                    mix_texture: tex(5),
                    mix_uv: scaled,
                },
            ),
        ]),
        root: "mixed".into(),
        alpha_mode: AlphaMode::Opaque,
        ..Material::default()
    }
}

#[test]
fn rows_carry_each_slots_uv_entry_and_the_triplanar_settings() {
    let material = uv_material();
    let program = MaterialProgram::compile(&material).unwrap();
    let rows = material_rows(&material, &program, &|_| Some(7)).unwrap();
    let f = |b: u32| f32::from_bits(b);
    let ops = rows[0][1] as usize;
    let mix_entry = rows[1 + 2][3];
    let rock = &rows[1 + ops..1 + ops + CLOSURE_ROWS];
    let moss = &rows[1 + ops + CLOSURE_ROWS..1 + ops + 2 * CLOSURE_ROWS];
    let [base, mr, normal, occlusion] = rock[8];
    assert_eq!(
        (mr, normal),
        (NO_UV, NO_UV),
        "default slots read uv0 untransformed"
    );
    assert_eq!(base, occlusion, "identical settings share one entry");
    assert_eq!(base, mix_entry, "the mix texture's too");
    let emissive = rock[9][0];
    assert_ne!(emissive, NO_UV);
    assert_eq!(rock[9][1], TRIPLANAR_ON | TRIPLANAR_OBJECT | TRIPLANAR_RNM);
    assert_eq!((f(rock[9][2]), f(rock[9][3])), (0.5, 4.0));
    assert_eq!(moss[8], [NO_UV; 4]);
    assert_eq!(moss[9], [NO_UV, 0, 0, 0]);

    // The entry: [m00, m01, m02, set], [m10, m11, m12, 0] with uv' = M (u, v, 1).
    let e = base as usize;
    assert_eq!(rows.len(), e + 4, "two entries after the closures");
    let m = [rows[e], rows[e + 1]];
    assert_eq!(m[0][3], 1, "set 1");
    let apply = |u: f32, v: f32| {
        Vec2::new(
            f(m[0][0]) * u + f(m[0][1]) * v + f(m[0][2]),
            f(m[1][0]) * u + f(m[1][1]) * v + f(m[1][2]),
        )
    };
    assert!(near(apply(1.0, 0.0), Vec2::new(0.25, -1.5)));
    assert!(near(apply(0.0, 1.0), Vec2::new(3.25, 0.5)));

    // Entries are two rows apart: the emissive one follows, set 0, rotated by one radian.
    let e = emissive as usize;
    assert_eq!(e, base as usize + 2, "each entry takes two rows");
    assert_eq!(rows[e][3], 0, "set 0");
    let want = concordia_material::uv::uv_matrix(&TextureUv {
        rotation: 1.0,
        ..TextureUv::default()
    });
    for (r, row) in want.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            assert!((f(rows[e + r][c]) - value).abs() < 1e-6, "emissive m{r}{c}");
        }
    }
}

#[test]
fn textured_with_gives_each_slot_its_uv_settings() {
    let material = uv_material();
    let program = MaterialProgram::compile(&material).unwrap();
    let seen = std::cell::RefCell::new(Vec::new());
    let _ = program.textured_with(&|slot: &TextureSlot| {
        seen.borrow_mut().push((
            slot.texture.clone(),
            slot.uv.set,
            slot.triplanar.map(|t| t.space),
        ));
        None
    });
    let seen = seen.into_inner();
    assert!(seen.contains(&(tex(1).unwrap(), UvSet::Uv1, Some(ProjectionSpace::Object))));
    assert!(seen.contains(&(tex(4).unwrap(), UvSet::Uv0, Some(ProjectionSpace::Object))));
    assert!(
        seen.contains(&(tex(5).unwrap(), UvSet::Uv1, None)),
        "a mix texture is never projected: {seen:?}"
    );
}

/// Each slot the CPU reference reads (base, metallic-roughness, emissive; normal and occlusion are
/// the GPU's) hands its texture its own settings, all different here.
#[test]
fn textured_with_gives_every_slot_its_own_uv() {
    let uv = |set: UvSet, offset: f32| TextureUv {
        set,
        offset: [offset, 0.0],
        ..TextureUv::default()
    };
    let slab = Slab {
        base_color_texture: tex(1),
        base_color_uv: uv(UvSet::Uv0, 0.1),
        metallic_roughness_texture: tex(2),
        metallic_roughness_uv: uv(UvSet::Uv1, 0.2),
        normal_texture: tex(3),
        normal_uv: uv(UvSet::Uv0, 0.3),
        occlusion_texture: tex(4),
        occlusion_uv: uv(UvSet::Uv1, 0.4),
        emissive_texture: tex(5),
        emissive_uv: uv(UvSet::Uv0, 0.5),
        ..Slab::default()
    };
    let program = MaterialProgram::compile(&Material::from_slab(slab.clone())).unwrap();
    let seen = std::cell::RefCell::new(Vec::new());
    let _ = program.textured_with(&|slot: &TextureSlot| {
        seen.borrow_mut().push((slot.texture.clone(), slot.uv));
        None
    });
    let seen = seen.into_inner();
    for (texture, want) in [
        (tex(1), slab.base_color_uv),
        (tex(2), slab.metallic_roughness_uv),
        (tex(5), slab.emissive_uv),
    ] {
        let texture = texture.unwrap();
        let got: Vec<_> = seen.iter().filter(|(t, _)| *t == texture).collect();
        assert_eq!(got.len(), 1, "{texture} read once: {seen:?}");
        assert_eq!(got[0].1, want, "{texture}");
    }
    assert_eq!(
        seen.len(),
        3,
        "normal and occlusion maps aren't read: {seen:?}"
    );
}

/// M21 21.81: a nearest slot flags its texture index (`TEXTURE_NEAREST`) and shares the UV entry
/// of the same transform filtered by default; the CPU sampler reads its nearest texel.
#[test]
fn a_nearest_slot_flags_its_texture_and_reads_its_nearest_texel() {
    use concordia_assets::TextureFilter;
    use concordia_material::SceneTexture;
    use concordia_material::rows::{NO_TEXTURE, TEXTURE_NEAREST};
    let nearest = TextureUv {
        filter: TextureFilter::Nearest,
        ..TextureUv::default()
    };
    let map: concordia_assets::AssetRef = "builtin:texture/white".parse().unwrap();
    let material = Material::from_slab(Slab {
        base_color_texture: Some(map.clone()),
        base_color_uv: nearest,
        normal_texture: Some(map),
        ..Slab::default()
    });
    let program = MaterialProgram::compile(&material).unwrap();
    let rows = material_rows(&material, &program, &|_| Some(7)).unwrap();
    let ops = rows[0][1] as usize;
    let slab = &rows[1 + ops..1 + ops + CLOSURE_ROWS];
    assert_eq!(
        slab[7][0],
        7 | TEXTURE_NEAREST,
        "the base colour reads nearest"
    );
    assert_eq!(slab[7][2], 7, "the normal map filters");
    assert_eq!(slab[7][1], NO_TEXTURE, "no texture stays unflagged");
    assert_eq!(slab[8][0], NO_UV, "the filter needs no UV entry");

    let texture = SceneTexture {
        width: 2,
        height: 1,
        texels: vec![[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]],
    };
    let at = Vec2::new(0.45, 0.5);
    assert_eq!(
        texture.sample_filtered(at, TextureFilter::Nearest),
        [1.0, 0.0, 0.0, 1.0]
    );
    assert!(texture.sample_filtered(at, TextureFilter::Default)[1] > 0.3);
    assert_eq!(texture.nearest(Vec2::new(1.55, 0.5)), [0.0, 1.0, 0.0, 1.0]);
}
