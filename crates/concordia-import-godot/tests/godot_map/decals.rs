//! Decals (M21 21.18): a `Decal` node maps to an interchange `Decal` naming a material made of
//! its textures, which lowers in the Decal domain.

use concordia_assets::MaterialDomain;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

use crate::support::*;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://textures/splat.png" id="1_splat"]
[ext_resource type="Texture2D" path="res://textures/splat_orm.png" id="2_orm"]

[node name="Level" type="Node3D"]

[node name="Splat" type="Decal" parent="."]
size = Vector3(4, 1, 2)
texture_albedo = ExtResource("1_splat")
texture_orm = ExtResource("2_orm")
albedo_mix = 0.5
modulate = Color(1, 1, 1, 0.5)
normal_fade = 0.25
upper_fade = 0.1
distance_fade_enabled = true
distance_fade_begin = 30.0
distance_fade_length = 5.0
cull_mask = 1

[node name="Plain" type="Decal" parent="."]
"#;

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(1, 1, image::Rgba([200, 100, 50, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn project() -> Project {
    let p = Project::new();
    p.bytes("textures/splat.png", &png());
    p.bytes("textures/splat_orm.png", &png());
    p.write("scenes/level.tscn", SCENE);
    p
}

fn decal(n: &IxNode) -> &IxDecal {
    match component(n, "Decal") {
        IxComponent::Decal(d) => d,
        other => panic!("{other:?}"),
    }
}

#[test]
fn decal_node_maps_to_a_decal_and_its_texture_material() {
    let p = project();
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let splat = decal(node(level, "Splat"));
    assert_eq!(splat.size, [4.0, 1.0, 2.0]);
    assert_eq!(splat.albedo_mix, 0.5);
    assert_eq!(splat.modulate, [1.0, 1.0, 1.0, 0.5]);
    assert_eq!(splat.normal_fade, 0.25);
    assert_eq!(splat.upper_fade, 0.1);
    assert_eq!(splat.lower_fade, 0.3);
    assert_eq!(splat.distance_fade, Some([30.0, 5.0]));
    assert_eq!(splat.cull_mask, Some(1));
    for name in ["Splat", "Plain"] {
        let n = node(level, name);
        let unknown: Vec<_> = n
            .components
            .iter()
            .filter(|c| c.kind() == "Unknown")
            .collect();
        assert!(
            unknown.is_empty(),
            "{name} maps everything it carries: {unknown:?}"
        );
    }
    let plain = decal(node(level, "Plain"));
    assert_eq!(plain.size, [2.0; 3]);
    assert_eq!(plain.distance_fade, None);
    assert_eq!(plain.cull_mask, None, "all layers is the default");

    let id = splat.material.as_ref().expect("a material");
    let m = doc
        .materials
        .iter()
        .find(|m| &m.id == id)
        .expect("its material");
    let pbr = m.model.as_ref().unwrap();
    assert!(pbr.base_color_texture.is_some());
    assert_eq!(pbr.metallic_roughness_texture, pbr.occlusion_texture);
    assert!(pbr.metallic_roughness_texture.is_some());
    assert!(pbr.normal_texture.is_none() && pbr.emissive_texture.is_none());
    assert_eq!(pbr.emissive, [0.0; 3]);

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let written = plan
        .files
        .iter()
        .filter(|f| f.origin.as_deref() == Some(id.as_str()))
        .find_map(|f| match &f.content {
            lower::PlannedContent::Text(t) => Some(concordia_assets::read_material(t).unwrap()),
            _ => None,
        })
        .expect("the decal material is written");
    assert_eq!(written.domain, MaterialDomain::Decal);
    written.validate().unwrap();
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "cull_mask" && e.severity == Severity::Approximated),
        "the cull mask is reported"
    );
}

/// Godot reads decal textures against a transparent border, filtered as the project's
/// `rendering/textures/decals/filter` says (M21 21.123): every decal has filtered edges; linear
/// settings (default 3) keep the engine's linear filter, so its sides fade over half a texel;
/// the nearest ones (0, 2, 4) read nearest, so they stay hard.
#[test]
fn decal_textures_follow_the_projects_decal_filter() {
    for (setting, want) in [
        (None, IxTextureFilter::Default),
        (Some(0), IxTextureFilter::Nearest),
        (Some(1), IxTextureFilter::Linear),
        (Some(2), IxTextureFilter::Nearest),
        (Some(3), IxTextureFilter::Default),
        (Some(4), IxTextureFilter::Nearest),
        (Some(5), IxTextureFilter::Default),
    ] {
        let p = project();
        if let Some(f) = setting {
            p.write(
                "project.godot",
                &format!(
                    "config_version=5\n\n[application]\n\nconfig/name=\"Fixture\"\n\n\
                     [rendering]\n\ntextures/decals/filter={f}\n"
                ),
            );
        }
        let doc = p.read();
        let level = scene(&doc, "scenes/level.tscn");
        let splat = decal(node(level, "Splat"));
        assert!(
            splat.filtered_edges,
            "{setting:?}: Godot's decals filter their edges"
        );
        let id = splat.material.as_ref().unwrap();
        let m = doc.materials.iter().find(|m| &m.id == id).unwrap();
        let pbr = m.model.as_ref().unwrap();
        for slot in [&pbr.base_color_texture, &pbr.metallic_roughness_texture] {
            assert_eq!(slot.as_ref().unwrap().filter, want, "{setting:?}");
        }
    }
}
