//! Godot's rim curve (M21 21.103, ADR-0538): a `StandardMaterial3D` rim imports as a rim term
//! that matches Godot 4.6.3's, measured on a white Burley sphere (rim 1, tint 0.5, specular 0.5)
//! under a white directional light of energy 1, head-on and turned 45° aside, at known N·V. The
//! rim is the difference rim on − rim off; it must fit within 2% of its peak.

use concordia_assets::{LightDiffuse, LightModel, LightSpecular, Rim, Slab};
use concordia_core::math::Vec3;
use concordia_interchange::*;
use concordia_material::{LightSample, NoLightInputs, custom_light};

use crate::support::*;

/// N·V at each sample (centre → silhouette).
const NOV: [f32; 27] = [
    1.0000, 0.9992, 0.9970, 0.9934, 0.9883, 0.9818, 0.9738, 0.9643, 0.9532, 0.9405, 0.9261, 0.9099,
    0.8918, 0.8718, 0.8497, 0.8252, 0.7982, 0.7685, 0.7357, 0.6993, 0.6588, 0.6133, 0.5617, 0.5020,
    0.4310, 0.3416, 0.2117,
];

/// Godot's linear output with the rim on and off: (roughness, light 45° aside, on, off).
type Curve = (f32, bool, [f32; 27], [f32; 27]);

const MEASURED: [Curve; 4] = [
    (
        0.2,
        false,
        [
            7.1406, 2.2891, 1.2031, 1.0459, 1.0068, 0.9897, 0.9775, 0.9663, 0.9541, 0.9409, 0.9263,
            0.9102, 0.8921, 0.8716, 0.8496, 0.8252, 0.7979, 0.7681, 0.7349, 0.6982, 0.6572, 0.6108,
            0.5596, 0.5049, 0.4658, 0.5620, 1.9238,
        ],
        [
            7.1406, 2.2891, 1.2031, 1.0459, 1.0068, 0.9897, 0.9775, 0.9663, 0.9541, 0.9409, 0.9263,
            0.9102, 0.8921, 0.8716, 0.8496, 0.8252, 0.7979, 0.7681, 0.7349, 0.6982, 0.6567, 0.6104,
            0.5571, 0.4949, 0.4197, 0.3245, 0.1882,
        ],
    ),
    (
        0.8,
        false,
        [
            1.0244, 1.0234, 1.0215, 1.0176, 1.0117, 1.0039, 0.9951, 0.9849, 0.9731, 0.9595, 0.9453,
            0.9302, 0.9141, 0.8984, 0.8838, 0.8711, 0.8623, 0.8599, 0.8672, 0.8892, 0.9331, 1.0088,
            1.1348, 1.3340, 1.6562, 2.1953, 3.2422,
        ],
        [
            1.0244, 1.0234, 1.0215, 1.0176, 1.0117, 1.0039, 0.9951, 0.9844, 0.9722, 0.9585, 0.9429,
            0.9258, 0.9067, 0.8857, 0.8628, 0.8379, 0.8110, 0.7817, 0.7510, 0.7183, 0.6841, 0.6499,
            0.6167, 0.5864, 0.5625, 0.5493, 0.5347,
        ],
    ),
    (
        0.2,
        true,
        [
            0.7090, 0.7354, 0.7612, 0.7866, 0.8125, 0.8418, 0.8857, 1.0020, 1.6641, 6.5156, 3.5742,
            1.2764, 1.0225, 0.9854, 0.9829, 0.9868, 0.9922, 0.9966, 0.9990, 0.9985, 0.9946, 0.9868,
            0.9736, 0.9580, 0.9556, 1.0830, 2.4531,
        ],
        [
            0.7090, 0.7354, 0.7612, 0.7866, 0.8125, 0.8418, 0.8857, 1.0020, 1.6641, 6.5156, 3.5742,
            1.2764, 1.0225, 0.9854, 0.9829, 0.9868, 0.9922, 0.9966, 0.9990, 0.9985, 0.9946, 0.9863,
            0.9717, 0.9478, 0.9097, 0.8452, 0.7188,
        ],
    ),
    (
        0.8,
        true,
        [
            0.7251, 0.7520, 0.7778, 0.8032, 0.8271, 0.8506, 0.8726, 0.8936, 0.9136, 0.9321, 0.9502,
            0.9673, 0.9844, 1.0020, 1.0205, 1.0410, 1.0664, 1.0986, 1.1416, 1.1992, 1.2803, 1.3955,
            1.5625, 1.8096, 2.1895, 2.8203, 4.0742,
        ],
        [
            0.7251, 0.7520, 0.7778, 0.8032, 0.8271, 0.8501, 0.8726, 0.8931, 0.9126, 0.9312, 0.9478,
            0.9634, 0.9771, 0.9893, 0.9995, 1.0078, 1.0156, 1.0205, 1.0254, 1.0283, 1.0312, 1.0361,
            1.0449, 1.0615, 1.0967, 1.1738, 1.3652,
        ],
    ),
];

/// A scene with a white rimmed `StandardMaterial3D` at roughness 0.2 and 0.8.
fn project() -> Project {
    let p = Project::new();
    p.cube_glb("models/crate.glb");
    let mut scene = String::from("[gd_scene format=3]\n\n");
    scene.push_str(
        "[ext_resource type=\"PackedScene\" path=\"res://models/crate.glb\" id=\"1\"]\n\n",
    );
    for (id, r) in [("rim_02", 0.2), ("rim_08", 0.8)] {
        scene.push_str(&format!(
            "[sub_resource type=\"StandardMaterial3D\" id=\"{id}\"]\nroughness = {r}\n\
             rim_enabled = true\nrim = 1.0\nrim_tint = 0.5\n\n"
        ));
    }
    scene.push_str("[node name=\"Level\" type=\"Node3D\"]\n\n");
    for id in ["rim_02", "rim_08"] {
        scene.push_str(&format!(
            "[node name=\"{id}\" parent=\".\" instance=ExtResource(\"1\")]\n\n\
             [node name=\"mesh\" parent=\"{id}\" index=\"0\"]\n\
             material_override = SubResource(\"{id}\")\n\n"
        ));
    }
    p.write("scenes/level.tscn", &scene);
    p
}

/// The imported material's PBR inputs.
fn pbr<'d>(doc: &'d IxDocument, id: &str) -> &'d IxPbr {
    let want = format!("godot:res://scenes/level.tscn::{id}");
    let m = doc
        .materials
        .iter()
        .find(|m| m.id.as_str() == want)
        .unwrap_or_else(|| panic!("no material {want}"));
    m.model.as_ref().expect("PBR inputs")
}

/// A white slab at `roughness` lit by `model`.
fn slab(roughness: f32, model: LightModel) -> Slab {
    Slab {
        base_color: [1.0; 4],
        roughness,
        specular: 0.5,
        metallic: 0.0,
        light: Some(model),
        ..Slab::default()
    }
}

/// The engine's response at each sample: the sphere's +x equator seen along +z, lit head-on or
/// 45° toward +x by a light whose Lambert diffuse is N·L (colour π).
fn response(slab: &Slab, side: bool) -> Vec<f32> {
    let l = match side {
        true => Vec3::new(1.0, 0.0, 1.0),
        false => Vec3::Z,
    };
    let light = LightSample {
        direction: l,
        color: Vec3::splat(std::f32::consts::PI),
        attenuation: 1.0,
        directional: true,
    };
    let model = slab.light.clone().expect("a light model");
    NOV.iter()
        .map(|&nov| {
            let n = Vec3::new((1.0 - nov * nov).max(0.0).sqrt(), 0.0, nov);
            custom_light(slab, &model, (n, Vec3::Z), &light, &NoLightInputs).x
        })
        .collect()
}

/// The largest |a − b| over the samples, as a percentage of `peak`.
fn worst(a: &[f32], b: &[f32], peak: f32) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
        / peak
        * 100.0
}

#[test]
fn rim_matches_godots_measured_curve() {
    let doc = project().read();
    let mut residuals = Vec::new();
    for (roughness, side, on, off) in MEASURED {
        let id = if roughness < 0.5 { "rim_02" } else { "rim_08" };
        let p = pbr(&doc, id);
        assert_eq!(p.roughness, roughness);
        let r = p.rim.as_ref().expect("a rim");
        let rim = Rim {
            strength: r.strength,
            power: r.power,
            tint: r.tint,
        };
        let model = LightModel {
            diffuse: LightDiffuse::None,
            specular: LightSpecular::None,
            rim: Some(rim),
        };
        let got = response(&slab(roughness, model), side);
        let want: Vec<f32> = on.iter().zip(off).map(|(a, b)| a - b).collect();
        let peak = want.iter().copied().fold(0.0, f32::max);
        let e = worst(&got, &want, peak);
        residuals.push((roughness, side, e));
        assert!(
            e <= 2.0,
            "roughness {roughness}, side {side}: {e:.2}% of peak {peak}\n got {got:.4?}\nwant {want:.4?}"
        );
    }
    println!("rim residuals (roughness, 45° aside, % of peak): {residuals:.2?}");
    let rim = &doc.report.entries;
    assert!(
        rim.iter()
            .all(|e| e.source_ref.property_path != "rim" || e.severity == Severity::Info),
        "a fitted rim is no longer Approximated"
    );
}

/// The rim-off base: Godot's Burley diffuse and GGX (M21 21.110, ADR-0545). A StandardMaterial3D
/// imports Burley diffuse, which matches Godot's measured rim-off curves within 6.5% at every
/// sample past the highlight (head-on and 45° aside, roughness 0.2 and 0.8); the standard slab
/// it replaced was up to 59% darker at grazing angles.
#[test]
fn burley_diffuse_matches_godots_rim_off_curves() {
    let doc = project().read();
    let plan = project().lower(&doc);
    for id in ["rim_02", "rim_08"] {
        assert_eq!(pbr(&doc, id).diffuse, IxDiffuse::Burley, "{id}");
    }
    let materials: Vec<concordia_assets::Material> = plan
        .files
        .iter()
        .filter(|f| f.path.ends_with(".material.ron"))
        .filter_map(|f| match &f.content {
            concordia_interchange::lower::PlannedContent::Text(t) => {
                concordia_assets::read_material(t).ok()
            }
            _ => None,
        })
        .collect();
    let lowered = materials
        .iter()
        .flat_map(|m| m.nodes.values())
        .filter_map(|n| match n {
            concordia_assets::MaterialNode::Slab(s) => s.light.as_ref(),
            _ => None,
        })
        .filter(|l| l.diffuse == LightDiffuse::Burley)
        .count();
    assert!(lowered >= 2, "both materials lower to Burley ({lowered})");
    let model = |diffuse| LightModel {
        diffuse,
        specular: LightSpecular::Ggx,
        rim: None,
    };
    for (roughness, side, _, off) in MEASURED {
        let gap = |diffuse| -> Vec<f32> {
            let got = response(&slab(roughness, model(diffuse)), side);
            got.iter()
                .zip(off)
                .map(|(g, w)| (g / w - 1.0) * 100.0)
                .collect()
        };
        let (before, after) = (gap(LightDiffuse::Standard), gap(LightDiffuse::Burley));
        // Past the highlight: the samples where the diffuse is most of the light.
        let highlight = |i: usize| match (roughness < 0.5, side) {
            (true, false) => i < 4,
            (true, true) => (7..14).contains(&i),
            _ => false,
        };
        let worst = |g: &[f32]| {
            (0..27)
                .filter(|&i| !highlight(i))
                .map(|i| g[i].abs())
                .fold(0.0, f32::max)
        };
        println!(
            "roughness {roughness}, 45° aside {side}: engine / Godot − 1 (%), standard → Burley\n \
             {before:.1?}\n {after:.1?}\n worst past the highlight {:.1}% → {:.1}%",
            worst(&before),
            worst(&after)
        );
        assert!(
            worst(&after) <= 6.5,
            "roughness {roughness}, side {side}: {:.2}%",
            worst(&after)
        );
    }
}
