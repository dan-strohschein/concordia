//! Blend modes and render state in `.material.ron` (M21 21.12): text written before them reads
//! unchanged (`double_sided` included), the new values round-trip canonically, defaults stay out of
//! the text, and bad values are refused naming the field.

use concordia_assets::{
    AlphaMode, DepthWrite, FaceCull, Material, MaterialError, read_material, write_material,
};

/// Layered text as written before M21 (`double_sided` spelled out).
fn old_text(double_sided: bool) -> String {
    format!(
        "(\n    nodes: {{\n        \"surface\": Slab((\n            base_color: (0.5, 0.5, 0.5, 1.0),\n        )),\n    }},\n    root: \"surface\",\n    alpha_mode: Blend,\n    double_sided: {double_sided},\n    unlit: false,\n)\n"
    )
}

#[test]
fn text_with_double_sided_still_reads() {
    let both = read_material(&old_text(true)).unwrap();
    assert_eq!(both.cull, FaceCull::Disabled);
    assert_eq!(both.alpha_mode, AlphaMode::Blend);
    let one = read_material(&old_text(false)).unwrap();
    assert_eq!(one.cull, FaceCull::Back);
    assert!(one.depth_test);
    assert_eq!(one.depth_write, DepthWrite::Auto);
}

#[test]
fn rewritten_old_text_drops_only_the_default_state() {
    let text = write_material(&read_material(&old_text(false)).unwrap()).unwrap();
    assert!(!text.contains("double_sided"), "{text}");
    assert!(!text.contains("cull") && !text.contains("depth_"), "{text}");
    let two_sided = write_material(&read_material(&old_text(true)).unwrap()).unwrap();
    assert!(two_sided.contains("cull: Disabled"), "{two_sided}");
}

#[test]
fn new_modes_and_state_round_trip_canonically() {
    for alpha_mode in [AlphaMode::Additive, AlphaMode::Premultiplied] {
        for cull in [FaceCull::Front, FaceCull::Disabled] {
            for depth_write in [DepthWrite::On, DepthWrite::Off] {
                let material = Material {
                    alpha_mode,
                    cull,
                    depth_test: false,
                    depth_write,
                    ..Material::default()
                };
                let text = write_material(&material).unwrap();
                assert_eq!(read_material(&text).unwrap(), material, "{text}");
                assert_eq!(
                    write_material(&read_material(&text).unwrap()).unwrap(),
                    text
                );
            }
        }
    }
    let text = write_material(&Material {
        alpha_mode: AlphaMode::Additive,
        ..Material::default()
    })
    .unwrap();
    assert!(text.contains("alpha_mode: Additive"), "{text}");
}

#[test]
fn bad_values_are_refused_with_the_field() {
    let bad_cull = old_text(false).replace("double_sided: false", "cull: Sideways");
    let e = read_material(&bad_cull).unwrap_err().to_string();
    assert!(e.contains("Sideways") || e.contains("cull"), "{e}");
    let bad_write = old_text(false).replace("double_sided: false", "depth_write: Sometimes");
    let e = read_material(&bad_write).unwrap_err().to_string();
    assert!(e.contains("Sometimes") || e.contains("depth_write"), "{e}");
    let bad_mode = old_text(false).replace("alpha_mode: Blend", "alpha_mode: Subtract");
    let e = read_material(&bad_mode).unwrap_err().to_string();
    assert!(e.contains("Subtract") || e.contains("alpha_mode"), "{e}");
    let both = old_text(true).replace("unlit: false", "cull: Front, unlit: false");
    let e = read_material(&both).unwrap_err().to_string();
    assert!(e.contains("double_sided") && e.contains("cull"), "{e}");
    let not_bool = old_text(false).replace("double_sided: false", "double_sided: 3");
    assert!(read_material(&not_bool).is_err());
}

#[test]
fn a_mask_cutoff_outside_zero_to_one_is_refused() {
    for cutoff in [-0.1, 1.5, f32::NAN] {
        let m = Material {
            alpha_mode: AlphaMode::Mask { cutoff },
            ..Material::default()
        };
        let e = m.validate().unwrap_err();
        assert!(matches!(e, MaterialError::Cutoff(_)), "{e}");
        assert_eq!(e.field(), Some("alpha_mode.cutoff"));
        assert_eq!(e.node(), None);
    }
}

#[test]
fn depth_writes_follow_the_mode_unless_set() {
    let with = |alpha_mode, depth_write| Material {
        alpha_mode,
        depth_write,
        ..Material::default()
    };
    assert!(with(AlphaMode::Opaque, DepthWrite::Auto).writes_depth());
    assert!(with(AlphaMode::Mask { cutoff: 0.5 }, DepthWrite::Auto).writes_depth());
    for mode in [
        AlphaMode::Blend,
        AlphaMode::Additive,
        AlphaMode::Premultiplied,
        AlphaMode::Modulate,
    ] {
        assert!(!with(mode, DepthWrite::Auto).writes_depth(), "{mode:?}");
        assert!(with(mode, DepthWrite::On).writes_depth(), "{mode:?}");
        assert!(mode.is_translucent());
    }
    assert!(!with(AlphaMode::Opaque, DepthWrite::Off).writes_depth());
    assert!(!AlphaMode::Additive.casts_shadow());
    assert!(AlphaMode::Premultiplied.casts_shadow());
    assert!(!AlphaMode::Premultiplied.scales_by_alpha());
    assert!(!AlphaMode::Modulate.casts_shadow());
    assert!(!AlphaMode::Modulate.scales_by_alpha());
}
