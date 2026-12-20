//! Texture slots' UV sets and transforms, and triplanar projection (M5 5.0): canonical text that
//! omits the defaults, so materials written before them don't change.

use concordia_assets::{
    Material, MaterialError, MaterialNode, NormalBlend, ProjectionSpace, SURFACE, Slab, TextureUv,
    Triplanar, UvSet, read_material, write_material,
};

const UV_MATERIAL: &str = r#"(
    nodes: {
        "rock": Slab((
            base_color_uv: (set: Uv1, offset: (0.25, 0.5), rotation: 0.5, scale: (2.0, 3.0)),
            normal_uv: (scale: (4.0, 4.0)),
            occlusion_uv: (set: Uv1),
            metallic_roughness_uv: (offset: (0.1, 0.0)),
            emissive_uv: (rotation: 1.0),
            triplanar: Some((space: Object, scale: 0.5, sharpness: 4.0, normal_blend: Reoriented)),
        )),
        "moss": Slab(()),
        "mixed": Horizontal(a: "rock", b: "moss", mix: 0.5, mix_texture: None, mix_uv: (set: Uv1, scale: (8.0, 8.0))),
    },
    root: "mixed",
)"#;

fn slab(material: &Material, name: &str) -> Slab {
    match &material.nodes[name] {
        MaterialNode::Slab(s) => s.clone(),
        other => panic!("{name} is not a slab: {other:?}"),
    }
}

#[test]
fn texture_slots_round_trip_their_uv_set_and_transform_canonically() {
    let material = read_material(UV_MATERIAL).unwrap();
    let rock = slab(&material, "rock");
    assert_eq!(
        rock.base_color_uv,
        TextureUv {
            set: UvSet::Uv1,
            offset: [0.25, 0.5],
            rotation: 0.5,
            scale: [2.0, 3.0],
            filter: Default::default(),
        }
    );
    assert_eq!(rock.normal_uv.scale, [4.0, 4.0]);
    assert_eq!(rock.normal_uv.set, UvSet::Uv0, "unwritten fields default");
    assert_eq!(rock.occlusion_uv.set, UvSet::Uv1);
    assert_eq!(rock.metallic_roughness_uv.offset, [0.1, 0.0]);
    assert_eq!(rock.emissive_uv.rotation, 1.0);
    assert_eq!(
        rock.triplanar,
        Some(Triplanar {
            space: ProjectionSpace::Object,
            scale: 0.5,
            sharpness: 4.0,
            normal_blend: NormalBlend::Reoriented,
        })
    );
    let MaterialNode::Horizontal { mix_uv, .. } = &material.nodes["mixed"] else {
        panic!("mixed is horizontal");
    };
    assert_eq!(mix_uv.set, UvSet::Uv1);
    assert_eq!(mix_uv.scale, [8.0, 8.0]);

    let text = write_material(&material).unwrap();
    insta::assert_snapshot!("uv_material_canonical", text);
    let again = read_material(&text).unwrap();
    assert_eq!(again, material);
    assert_eq!(write_material(&again).unwrap(), text, "a fixed point");
    assert!(
        !text.contains("rotation: 0.0") && !text.contains("set: Uv0"),
        "a slot writes only the fields that differ from the default:\n{text}"
    );
}

#[test]
fn default_uv_settings_are_omitted_so_existing_materials_are_unchanged() {
    // Canonical text since M21 21.12, which left default render state (`double_sided: false`) out.
    let existing = r#"Material(
    alpha_mode: Opaque,
    nodes: {
        "a": Slab((
            base_color: (0.8, 0.8, 0.8, 1.0),
            base_color_texture: None,
            emissive: (0.0, 0.0, 0.0),
            emissive_strength: 1.0,
            emissive_texture: None,
            fuzz: None,
            haze: None,
            metallic: 0.0,
            metallic_roughness_texture: None,
            normal_scale: 1.0,
            normal_texture: None,
            occlusion_strength: 1.0,
            occlusion_texture: None,
            roughness: 0.5,
            specular: 0.5,
            subsurface: None,
            thin_film: None,
            transmittance: (0.0, 0.0, 0.0),
        )),
        "b": Slab((
            base_color: (0.8, 0.8, 0.8, 1.0),
            base_color_texture: None,
            emissive: (0.0, 0.0, 0.0),
            emissive_strength: 1.0,
            emissive_texture: None,
            fuzz: None,
            haze: None,
            metallic: 0.0,
            metallic_roughness_texture: None,
            normal_scale: 1.0,
            normal_texture: None,
            occlusion_strength: 1.0,
            occlusion_texture: None,
            roughness: 0.5,
            specular: 0.5,
            subsurface: None,
            thin_film: None,
            transmittance: (0.0, 0.0, 0.0),
        )),
        "m": Horizontal(
            a: "a",
            b: "b",
            mix: 0.5,
            mix_texture: None,
        ),
    },
    root: "m",
    unlit: false,
)
"#;
    let material = read_material(existing).unwrap();
    let a = slab(&material, "a");
    for uv in [
        a.base_color_uv,
        a.metallic_roughness_uv,
        a.normal_uv,
        a.occlusion_uv,
        a.emissive_uv,
    ] {
        assert_eq!(uv, TextureUv::default());
    }
    assert_eq!(a.triplanar, None);
    assert_eq!(
        TextureUv::default(),
        TextureUv {
            set: UvSet::Uv0,
            offset: [0.0, 0.0],
            rotation: 0.0,
            scale: [1.0, 1.0],
            filter: Default::default(),
        },
        "set 0 and the identity"
    );
    assert_eq!(
        write_material(&material).unwrap(),
        existing,
        "the file is written back unchanged"
    );
    let default = Material::from_slab(Slab::default());
    let text = write_material(&default).unwrap();
    assert!(
        !text.contains("_uv") && !text.contains("triplanar"),
        "{text}"
    );
    assert_eq!(
        slab(&read_material(&text).unwrap(), SURFACE),
        Slab::default()
    );
}

#[test]
fn uv_transforms_and_triplanar_settings_are_validated() {
    let mut material = read_material(UV_MATERIAL).unwrap();
    let set = |m: &mut Material, f: &dyn Fn(&mut Slab)| {
        let MaterialNode::Slab(s) = m.nodes.get_mut("rock").unwrap() else {
            unreachable!()
        };
        f(s);
    };
    set(&mut material, &|s| s.base_color_uv.scale[1] = f32::INFINITY);
    let err = material.validate().unwrap_err();
    assert_eq!(err.field(), Some("rock.base_color_uv.scale[1]"), "{err}");
    set(&mut material, &|s| {
        s.base_color_uv.scale[1] = 1.0;
        s.normal_uv.rotation = f32::NAN;
    });
    assert_eq!(
        material.validate().unwrap_err().field(),
        Some("rock.normal_uv.rotation")
    );
    set(&mut material, &|s| {
        s.normal_uv.rotation = 0.0;
        s.triplanar.as_mut().unwrap().scale = 0.0;
    });
    assert!(matches!(
        material.validate(),
        Err(MaterialError::OutOfRange { ref field, .. }) if field == "rock.triplanar.scale"
    ));
    set(&mut material, &|s| {
        let t = s.triplanar.as_mut().unwrap();
        t.scale = 1.0;
        t.sharpness = 100.0;
    });
    assert_eq!(
        material.validate().unwrap_err().field(),
        Some("rock.triplanar.sharpness")
    );
    set(&mut material, &|s| {
        s.triplanar.as_mut().unwrap().sharpness = 1.0
    });
    set(&mut material, &|s| s.emissive_uv.scale[0] = f32::NAN);
    assert_eq!(
        material.validate().unwrap_err().field(),
        Some("rock.emissive_uv.scale[0]"),
        "the emissive slot is checked on its own"
    );
    set(&mut material, &|s| s.emissive_uv.scale[0] = 1.0);
    let MaterialNode::Horizontal { mix_uv, .. } = material.nodes.get_mut("mixed").unwrap() else {
        unreachable!()
    };
    mix_uv.offset[0] = f32::NAN;
    assert_eq!(
        material.validate().unwrap_err().field(),
        Some("mixed.mix_uv.offset[0]")
    );
}

#[test]
fn only_set_zero_with_the_identity_is_default() {
    assert!(TextureUv::default().is_default());
    for changed in [
        TextureUv {
            set: UvSet::Uv1,
            ..TextureUv::default()
        },
        TextureUv {
            offset: [0.0, 0.5],
            ..TextureUv::default()
        },
        TextureUv {
            rotation: 0.1,
            ..TextureUv::default()
        },
        TextureUv {
            scale: [1.0, 2.0],
            ..TextureUv::default()
        },
    ] {
        assert!(!changed.is_default(), "{changed:?}");
    }
}

/// A material whose slots read `uv1` in every way that does and doesn't count (M15 15.4b).
const READS_UV1: &str = r#"(
    nodes: {
        "painted": Slab((
            base_color_texture: Some("builtin:texture/white"),
            base_color_uv: (set: Uv1),
            metallic_roughness_texture: Some("builtin:texture/white"),
            normal_uv: (set: Uv1),
            occlusion_texture: Some("builtin:texture/white"),
        )),
        "projected": Slab((
            base_color_texture: Some("builtin:texture/white"),
            base_color_uv: (set: Uv1),
            triplanar: Some(()),
        )),
        "mixed": Horizontal(a: "painted", b: "projected", mix: 0.5, mix_texture: Some("builtin:texture/white"), mix_uv: (set: Uv1)),
    },
    root: "mixed",
)"#;

#[test]
fn slots_reading_a_set_need_a_texture_a_uv_and_a_reachable_node() {
    let mut material = read_material(READS_UV1).unwrap();
    let unused = Slab {
        base_color_texture: Some("builtin:texture/white".parse().unwrap()),
        base_color_uv: TextureUv {
            set: UvSet::Uv1,
            ..TextureUv::default()
        },
        ..slab(&material, "painted")
    };
    material
        .nodes
        .insert("unused".to_owned(), MaterialNode::Slab(unused));
    assert_eq!(
        material.slots_reading(UvSet::Uv1),
        ["mixed.mix_uv", "painted.base_color_uv"],
        "untextured, triplanar and unreachable slots read no UV set"
    );
    assert_eq!(
        material.slots_reading(UvSet::Uv0),
        ["painted.metallic_roughness_uv", "painted.occlusion_uv"],
        "each slot is paired with its own texture"
    );
    let untextured_mix = read_material(
        r#"(nodes: {"a": Slab(()), "b": Slab(()), "mix": Horizontal(a: "a", b: "b", mix: 0.5, mix_texture: None, mix_uv: (set: Uv1))}, root: "mix")"#,
    )
    .unwrap();
    assert!(
        untextured_mix.slots_reading(UvSet::Uv1).is_empty(),
        "a mix without a texture reads no set"
    );
    assert!(Material::default().slots_reading(UvSet::Uv1).is_empty());
}
