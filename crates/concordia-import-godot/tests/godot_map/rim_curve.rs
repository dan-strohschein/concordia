//! Godot's rim curve (M21 21.103, 21.119, ADR-0538): a `StandardMaterial3D` rim imports as a rim
//! term that matches Godot 4.6.3's, measured on a white Burley sphere (rim 1, tint 0.5, specular
//! 0.5) under a white directional light of energy 1, head-on and turned 45° aside, at known N·V,
//! seen as a parallel view (the camera 1000 units away; 21.103's camera 3 units away skewed every
//! curve). The rim is the difference rim on − rim off.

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

/// The measured roughnesses.
const ROUGHNESS: [f32; 7] = [0.05, 0.2, 0.35, 0.5, 0.65, 0.8, 1.0];

/// Godot's linear output with the rim on and off: (roughness, light 45° aside, on, off).
type Curve = (f32, bool, [f32; 27], [f32; 27]);

const MEASURED: [Curve; 14] = [
    (
        0.05,
        false,
        [
            215.75, 1.0234, 0.9985, 0.9937, 0.9883, 0.9814, 0.9736, 0.9639, 0.9531, 0.9404, 0.9258,
            0.9097, 0.8916, 0.8716, 0.8491, 0.8247, 0.7979, 0.7676, 0.7344, 0.6978, 0.6558, 0.6089,
            0.5542, 0.4895, 0.4111, 0.3140, 0.2502,
        ],
        [
            215.75, 1.0234, 0.9985, 0.9937, 0.9883, 0.9814, 0.9736, 0.9639, 0.9531, 0.9404, 0.9258,
            0.9097, 0.8916, 0.8716, 0.8491, 0.8247, 0.7979, 0.7676, 0.7344, 0.6978, 0.6558, 0.6089,
            0.5542, 0.4895, 0.4104, 0.3083, 0.1630,
        ],
    ),
    (
        0.2,
        false,
        [
            7.1562, 2.5703, 1.2754, 1.0664, 1.0146, 0.9932, 0.9795, 0.9673, 0.9551, 0.9414, 0.9268,
            0.9102, 0.8921, 0.8721, 0.8496, 0.8252, 0.7979, 0.7681, 0.7354, 0.6987, 0.6577, 0.6118,
            0.5596, 0.4990, 0.4280, 0.3481, 0.3513,
        ],
        [
            7.1562, 2.5703, 1.2754, 1.0664, 1.0146, 0.9932, 0.9795, 0.9673, 0.9551, 0.9414, 0.9268,
            0.9102, 0.8921, 0.8721, 0.8496, 0.8252, 0.7979, 0.7681, 0.7354, 0.6987, 0.6577, 0.6118,
            0.5596, 0.4988, 0.4255, 0.3328, 0.1985,
        ],
    ),
    (
        0.35,
        false,
        [
            1.6650, 1.5459, 1.3408, 1.1855, 1.0938, 1.0410, 1.0088, 0.9858, 0.9673, 0.9497, 0.9326,
            0.9146, 0.8950, 0.8740, 0.8516, 0.8267, 0.7993, 0.7695, 0.7368, 0.7002, 0.6602, 0.6157,
            0.5659, 0.5107, 0.4507, 0.4001, 0.5073,
        ],
        [
            1.6650, 1.5459, 1.3408, 1.1855, 1.0938, 1.0410, 1.0088, 0.9858, 0.9673, 0.9497, 0.9326,
            0.9146, 0.8950, 0.8740, 0.8516, 0.8267, 0.7993, 0.7695, 0.7368, 0.7002, 0.6602, 0.6157,
            0.5654, 0.5083, 0.4417, 0.3589, 0.2382,
        ],
    ),
    (
        0.5,
        false,
        [
            1.1602, 1.1523, 1.1318, 1.1055, 1.0771, 1.0498, 1.0254, 1.0029, 0.9824, 0.9629, 0.9434,
            0.9229, 0.9023, 0.8799, 0.8564, 0.8306, 0.8027, 0.7725, 0.7397, 0.7036, 0.6646, 0.6221,
            0.5767, 0.5308, 0.4934, 0.4985, 0.7568,
        ],
        [
            1.1602, 1.1523, 1.1318, 1.1055, 1.0771, 1.0498, 1.0254, 1.0029, 0.9824, 0.9629, 0.9434,
            0.9229, 0.9023, 0.8799, 0.8564, 0.8306, 0.8027, 0.7725, 0.7397, 0.7036, 0.6641, 0.6206,
            0.5723, 0.5190, 0.4585, 0.3865, 0.2822,
        ],
    ),
    (
        0.65,
        false,
        [
            1.0566, 1.0547, 1.0508, 1.0439, 1.0342, 1.0234, 1.0107, 0.9971, 0.9819, 0.9653, 0.9473,
            0.9282, 0.9077, 0.8857, 0.8613, 0.8354, 0.8076, 0.7778, 0.7456, 0.7114, 0.6763, 0.6421,
            0.6118, 0.5942, 0.6108, 0.7202, 1.1670,
        ],
        [
            1.0566, 1.0547, 1.0508, 1.0439, 1.0342, 1.0234, 1.0107, 0.9971, 0.9819, 0.9653, 0.9473,
            0.9282, 0.9077, 0.8853, 0.8613, 0.8354, 0.8076, 0.7769, 0.7437, 0.7080, 0.6689, 0.6265,
            0.5806, 0.5308, 0.4768, 0.4160, 0.3306,
        ],
    ),
    (
        0.8,
        false,
        [
            1.0244, 1.0234, 1.0215, 1.0176, 1.0117, 1.0039, 0.9956, 0.9854, 0.9731, 0.9595, 0.9443,
            0.9277, 0.9097, 0.8906, 0.8706, 0.8496, 0.8291, 0.8096, 0.7920, 0.7798, 0.7749, 0.7837,
            0.8145, 0.8818, 1.0146, 1.2754, 1.8584,
        ],
        [
            1.0244, 1.0234, 1.0215, 1.0176, 1.0117, 1.0039, 0.9956, 0.9854, 0.9731, 0.9590, 0.9438,
            0.9263, 0.9072, 0.8862, 0.8633, 0.8379, 0.8101, 0.7803, 0.7476, 0.7119, 0.6738, 0.6328,
            0.5894, 0.5435, 0.4961, 0.4473, 0.3833,
        ],
    ),
    (
        1.0,
        false,
        [
            4.1523, 4.1484, 4.1484, 4.1445, 4.1406, 4.1328, 4.1250, 4.1133, 4.1055, 4.0898, 4.0781,
            4.0586, 4.0430, 4.0234, 4.0000, 3.9766, 3.9512, 3.9219, 3.8906, 3.8555, 3.8184, 3.7812,
            3.7402, 3.7012, 3.6621, 3.6309, 3.5996,
        ],
        [
            1.0107, 1.0098, 1.0078, 1.0039, 0.9990, 0.9927, 0.9844, 0.9751, 0.9639, 0.9512, 0.9365,
            0.9204, 0.9023, 0.8823, 0.8604, 0.8359, 0.8096, 0.7803, 0.7490, 0.7148, 0.6782, 0.6396,
            0.5996, 0.5596, 0.5220, 0.4907, 0.4597,
        ],
    ),
    (
        0.05,
        true,
        [
            0.7080, 0.7339, 0.7593, 0.7832, 0.8062, 0.8281, 0.8491, 0.8691, 0.8887, 0.9204,
            36.9375, 0.9810, 0.9521, 0.9629, 0.9736, 0.9824, 0.9902, 0.9951, 0.9985, 0.9985,
            0.9956, 0.9883, 0.9751, 0.9541, 0.9199, 0.8647, 0.8218,
        ],
        [
            0.7080, 0.7339, 0.7593, 0.7832, 0.8062, 0.8281, 0.8491, 0.8691, 0.8887, 0.9204,
            36.9375, 0.9810, 0.9521, 0.9629, 0.9736, 0.9824, 0.9902, 0.9951, 0.9985, 0.9985,
            0.9956, 0.9883, 0.9751, 0.9541, 0.9189, 0.8594, 0.7344,
        ],
    ),
    (
        0.2,
        true,
        [
            0.7090, 0.7354, 0.7612, 0.7861, 0.8110, 0.8374, 0.8701, 0.9258, 1.0996, 2.1406, 7.3398,
            3.1035, 1.2695, 1.0361, 0.9976, 0.9927, 0.9946, 0.9980, 1.0000, 1.0000, 0.9976, 0.9912,
            0.9800, 0.9624, 0.9360, 0.9033, 0.9526,
        ],
        [
            0.7090, 0.7354, 0.7612, 0.7861, 0.8110, 0.8374, 0.8701, 0.9258, 1.0996, 2.1406, 7.3398,
            3.1035, 1.2695, 1.0361, 0.9976, 0.9927, 0.9946, 0.9980, 1.0000, 1.0000, 0.9976, 0.9912,
            0.9795, 0.9619, 0.9336, 0.8882, 0.7998,
        ],
    ),
    (
        0.35,
        true,
        [
            0.7144, 0.7432, 0.7720, 0.8022, 0.8364, 0.8789, 0.9395, 1.0371, 1.2041, 1.4463, 1.6309,
            1.5566, 1.3350, 1.1650, 1.0771, 1.0381, 1.0215, 1.0137, 1.0107, 1.0068, 1.0029, 0.9966,
            0.9868, 0.9731, 0.9585, 0.9595, 1.1357,
        ],
        [
            0.7144, 0.7432, 0.7720, 0.8022, 0.8364, 0.8789, 0.9395, 1.0371, 1.2041, 1.4463, 1.6309,
            1.5566, 1.3350, 1.1650, 1.0771, 1.0381, 1.0215, 1.0137, 1.0107, 1.0068, 1.0029, 0.9966,
            0.9863, 0.9712, 0.9497, 0.9180, 0.8667,
        ],
    ),
    (
        0.5,
        true,
        [
            0.7241, 0.7544, 0.7856, 0.8179, 0.8525, 0.8901, 0.9316, 0.9761, 1.0215, 1.0625, 1.0908,
            1.1035, 1.0986, 1.0850, 1.0684, 1.0527, 1.0420, 1.0332, 1.0264, 1.0205, 1.0146, 1.0078,
            1.0000, 0.9956, 1.0029, 1.0615, 1.4102,
        ],
        [
            0.7241, 0.7544, 0.7856, 0.8179, 0.8525, 0.8901, 0.9316, 0.9761, 1.0215, 1.0625, 1.0908,
            1.1035, 1.0986, 1.0850, 1.0684, 1.0527, 1.0420, 1.0332, 1.0264, 1.0205, 1.0137, 1.0059,
            0.9961, 0.9834, 0.9678, 0.9502, 0.9355,
        ],
    ),
    (
        0.65,
        true,
        [
            0.7280, 0.7568, 0.7856, 0.8135, 0.8408, 0.8677, 0.8936, 0.9185, 0.9414, 0.9624, 0.9810,
            0.9961, 1.0088, 1.0176, 1.0244, 1.0283, 1.0312, 1.0322, 1.0312, 1.0303, 1.0293, 1.0303,
            1.0381, 1.0605, 1.1221, 1.2881, 1.8428,
        ],
        [
            0.7280, 0.7568, 0.7856, 0.8135, 0.8408, 0.8677, 0.8936, 0.9185, 0.9414, 0.9624, 0.9810,
            0.9961, 1.0088, 1.0176, 1.0244, 1.0283, 1.0303, 1.0312, 1.0293, 1.0264, 1.0215, 1.0146,
            1.0068, 0.9971, 0.9878, 0.9839, 1.0059,
        ],
    ),
    (
        0.8,
        true,
        [
            0.7251, 0.7520, 0.7778, 0.8027, 0.8267, 0.8496, 0.8716, 0.8926, 0.9121, 0.9307, 0.9482,
            0.9644, 0.9790, 0.9932, 1.0068, 1.0195, 1.0332, 1.0488, 1.0674, 1.0898, 1.1221, 1.1689,
            1.2383, 1.3467, 1.5254, 1.8447, 2.5508,
        ],
        [
            0.7251, 0.7520, 0.7778, 0.8027, 0.8267, 0.8496, 0.8716, 0.8926, 0.9121, 0.9307, 0.9473,
            0.9629, 0.9766, 0.9888, 0.9995, 1.0078, 1.0146, 1.0195, 1.0225, 1.0225, 1.0215, 1.0176,
            1.0127, 1.0078, 1.0059, 1.0166, 1.0762,
        ],
    ),
    (
        1.0,
        true,
        [
            3.8594, 3.8848, 3.9102, 3.9336, 3.9570, 3.9785, 4.0000, 4.0195, 4.0391, 4.0547, 4.0703,
            4.0859, 4.1016, 4.1133, 4.1250, 4.1328, 4.1406, 4.1484, 4.1523, 4.1562, 4.1562, 4.1562,
            4.1562, 4.1562, 4.1641, 4.1953, 4.3086,
        ],
        [
            0.7192, 0.7446, 0.7695, 0.7935, 0.8164, 0.8384, 0.8594, 0.8794, 0.8979, 0.9155, 0.9321,
            0.9473, 0.9614, 0.9741, 0.9849, 0.9946, 1.0020, 1.0078, 1.0127, 1.0146, 1.0156, 1.0156,
            1.0146, 1.0156, 1.0254, 1.0566, 1.1680,
        ],
    ),
];

/// The material id for `roughness`.
fn id_of(roughness: f32) -> String {
    format!("rim_{:03}", (roughness * 100.0).round() as u32)
}

/// A scene with a white rimmed `StandardMaterial3D` at each measured roughness.
fn project() -> Project {
    let p = Project::new();
    p.cube_glb("models/crate.glb");
    let mut scene = String::from("[gd_scene format=3]\n\n");
    scene.push_str(
        "[ext_resource type=\"PackedScene\" path=\"res://models/crate.glb\" id=\"1\"]\n\n",
    );
    for r in ROUGHNESS {
        scene.push_str(&format!(
            "[sub_resource type=\"StandardMaterial3D\" id=\"{}\"]\nroughness = {r}\n\
             rim_enabled = true\nrim = 1.0\nrim_tint = 0.5\n\n",
            id_of(r)
        ));
    }
    scene.push_str("[node name=\"Level\" type=\"Node3D\"]\n\n");
    for r in ROUGHNESS {
        let id = id_of(r);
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
        let p = pbr(&doc, &id_of(roughness));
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
        println!(
            "roughness {roughness}, 45° aside {side}: {e:.2}% of peak {peak:.4}\n got  {got:.4?}\n want {want:.4?}"
        );
        residuals.push((roughness, side, e));
        // Godot's halves (steps of 0.0005–0.001 near 1) bound the smallest rims' fit.
        assert!(
            e <= 3.5,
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

/// The rim-off base: Godot's Burley diffuse and GGX (M21 21.110, 21.119, ADR-0545). A
/// StandardMaterial3D imports Burley diffuse with the paper's F90 = 0.5 + 2r(L·H)², which matches
/// Godot's measured rim-off curves within 0.35% at every sample, head-on and 45° aside, roughness
/// 0.05 to 1, leaving out below roughness 0.5 the samples where the highlight is more than 2% of
/// the light; the standard slab it replaced was up to 59% darker at grazing angles.
#[test]
fn burley_diffuse_matches_godots_rim_off_curves() {
    let doc = project().read();
    let plan = project().lower(&doc);
    for r in ROUGHNESS {
        assert_eq!(pbr(&doc, &id_of(r)).diffuse, IxDiffuse::Burley, "{r}");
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
    assert!(
        lowered >= ROUGHNESS.len(),
        "every material lowers to Burley ({lowered})"
    );
    let model = |diffuse, specular| LightModel {
        diffuse,
        specular,
        rim: None,
    };
    let mut worst_of = Vec::new();
    for (roughness, side, _, off) in MEASURED {
        let gap = |diffuse| -> Vec<f32> {
            let got = response(&slab(roughness, model(diffuse, LightSpecular::Ggx)), side);
            got.iter()
                .zip(off)
                .map(|(g, w)| (g / w - 1.0) * 100.0)
                .collect()
        };
        let (before, after) = (gap(LightDiffuse::Standard), gap(LightDiffuse::Burley));
        // Below roughness 0.5, leave out the highlight: where the engine's GGX is more than 2%
        // of Godot's light.
        let highlight = response(
            &slab(roughness, model(LightDiffuse::None, LightSpecular::Ggx)),
            side,
        );
        let kept: Vec<usize> = (0..27)
            .filter(|&i| roughness >= 0.5 || highlight[i] <= 0.02 * off[i])
            .collect();
        let worst = |g: &[f32]| kept.iter().map(|&i| g[i].abs()).fold(0.0, f32::max);
        println!(
            "roughness {roughness}, 45° aside {side}: engine / Godot − 1 (%), standard → Burley \
             (samples kept {kept:?})\n {before:.2?}\n {after:.2?}\n worst {:.2}% → {:.2}%",
            worst(&before),
            worst(&after)
        );
        worst_of.push((roughness, side, worst(&after)));
    }
    println!("Burley worst (roughness, 45° aside, %): {worst_of:.2?}");
    for (roughness, side, w) in worst_of {
        assert!(w <= 0.5, "roughness {roughness}, side {side}: {w:.2}%");
    }
}
