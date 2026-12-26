//! Custom lighting on the CPU oracle (M21 21.16, ADR-0441 6): each preset's per-light response,
//! the light function from a shader graph, what a custom-lit slab may sit beside, and the light
//! words the GPU reads.

use std::f32::consts::PI;

use concordia_assets::{
    AssetRef, LightDiffuse, LightModel, LightSpecular, Material, Rim, Slab, read_material,
};
use concordia_core::math::Vec3;
use concordia_material::rows::{FEATURE_LIGHT, LIGHT_RIM, light_words};
use concordia_material::{
    LightInputs, LightSample, MaterialProgram, NoLightInputs, custom_light, toon_bands,
    toon_highlight,
};
use concordia_material_graph::{ShaderIn, ShaderLight};

const EPS: f32 = 1e-5;

fn slab(model: LightModel) -> Slab {
    Slab {
        base_color: [0.8, 0.5, 0.25, 1.0],
        light: Some(model),
        ..Slab::default()
    }
}

fn model(diffuse: LightDiffuse, specular: LightSpecular, rim: Option<Rim>) -> LightModel {
    LightModel {
        diffuse,
        specular,
        rim,
    }
}

/// A light from `l` of colour 2 × (1, 0.5, 0.25) at attenuation 0.75.
fn light(l: Vec3) -> LightSample {
    LightSample {
        direction: l.normalize(),
        color: Vec3::new(2.0, 1.0, 0.5),
        attenuation: 0.75,
        directional: true,
    }
}

fn close(a: Vec3, b: Vec3, what: &str) {
    assert!((a - b).abs().max_element() <= EPS, "{what}: {a} vs {b}");
}

/// The slab's base RGB.
fn base(s: &Slab) -> Vec3 {
    Vec3::new(s.base_color[0], s.base_color[1], s.base_color[2])
}

/// An unlit-past-the-terminator check needs a direction 30° past it.
fn behind() -> Vec3 {
    Vec3::new(
        (120f32).to_radians().sin(),
        0.0,
        (120f32).to_radians().cos(),
    )
}

fn diffuse_only(diffuse: LightDiffuse, l: Vec3, inputs: &dyn LightInputs) -> Vec3 {
    let s = slab(model(diffuse, LightSpecular::None, None));
    let m = s.light.clone().unwrap();
    custom_light(&s, &m, (Vec3::Z, Vec3::Z), &light(l), inputs)
}

#[test]
fn lambert_is_n_dot_l_times_colour_and_attenuation_over_pi() {
    let l = Vec3::new(0.6, 0.0, 0.8);
    let s = slab(LightModel::default());
    let got = diffuse_only(LightDiffuse::Lambert, l, &NoLightInputs);
    let want = Vec3::new(2.0, 1.0, 0.5) * 0.8 * 0.75 / PI * base(&s);
    close(got, want, "lambert");
}

#[test]
fn attenuation_past_one_is_kept_not_clamped() {
    // A point light's inverse square passes 1 close up; the light model sees it whole.
    let s = slab(model(LightDiffuse::Lambert, LightSpecular::None, None));
    let m = s.light.clone().unwrap();
    let mut near = light(Vec3::Z);
    near.attenuation = 4.0;
    let got = custom_light(&s, &m, (Vec3::Z, Vec3::Z), &near, &NoLightInputs);
    close(
        got,
        Vec3::new(2.0, 1.0, 0.5) * 4.0 / PI * base(&s),
        "atten 4",
    );
}

#[test]
fn wrap_lights_past_the_terminator() {
    let wrap = LightDiffuse::Wrap { wrap: 0.75 };
    let past = diffuse_only(wrap.clone(), behind(), &NoLightInputs);
    // N·L = cos 120° = -0.5: (−0.5 + 0.75) / 1.75 of the light.
    let want = Vec3::new(2.0, 1.0, 0.5) * (0.25 / 1.75) * 0.75 / PI
        * base(&slab(model(wrap.clone(), LightSpecular::None, None)));
    close(past, want, "wrapped");
    let lambert = diffuse_only(LightDiffuse::Lambert, behind(), &NoLightInputs);
    close(lambert, Vec3::ZERO, "lambert is dark there");
    // Fully facing, wrap is Lambert.
    close(
        diffuse_only(wrap, Vec3::Z, &NoLightInputs),
        diffuse_only(LightDiffuse::Lambert, Vec3::Z, &NoLightInputs),
        "facing",
    );
}

#[test]
fn toon_bands_step_and_soften() {
    // Hard bands: three steps of a third.
    assert_eq!(toon_bands(0.0, 3, 0.0), 0.0);
    assert!((toon_bands(0.2, 3, 0.0) - 1.0 / 3.0).abs() < EPS);
    assert!((toon_bands(0.5, 3, 0.0) - 2.0 / 3.0).abs() < EPS);
    assert!((toon_bands(0.9, 3, 0.0) - 1.0).abs() < EPS);
    assert!((toon_bands(5.0, 3, 0.0) - 1.0).abs() < EPS, "clamped to 1");
    assert_eq!(toon_bands(-1.0, 3, 0.0), 0.0);
    assert_eq!(toon_bands(f32::NAN, 3, 0.5), 0.0);
    // Soft edges rise over `smoothness` of a band after each edge.
    let mid = toon_bands(1.0 / 3.0 + 0.05, 3, 0.3);
    assert!(mid > 1.0 / 3.0 && mid < 2.0 / 3.0, "{mid}");
    // Flat within a band, then constant regardless of N·L.
    assert_eq!(toon_bands(0.4, 3, 0.0), toon_bands(0.6, 3, 0.0));
    let flat = diffuse_only(
        LightDiffuse::Toon {
            bands: 2,
            smoothness: 0.0,
        },
        Vec3::new(0.3, 0.0, 1.0),
        &NoLightInputs,
    );
    let s = slab(LightModel::default());
    close(
        flat,
        Vec3::new(2.0, 1.0, 0.5) / PI * base(&s),
        "the top band",
    );
}

#[test]
fn toon_highlight_is_a_hard_spot() {
    assert_eq!(toon_highlight(0.95, 0.1, 0.0), 1.0);
    assert_eq!(toon_highlight(0.85, 0.1, 0.0), 0.0);
    let soft = toon_highlight(0.9, 0.1, 0.5);
    assert!((soft - 0.5).abs() < EPS, "{soft}");
    // A white metal's highlight is the light's colour × attenuation inside, nothing outside.
    let s = Slab {
        base_color: [1.0; 4],
        metallic: 1.0,
        light: Some(model(
            LightDiffuse::None,
            LightSpecular::Toon {
                size: 0.2,
                smoothness: 0.0,
            },
            None,
        )),
        ..Slab::default()
    };
    let m = s.light.clone().unwrap();
    let inside = custom_light(&s, &m, (Vec3::Z, Vec3::Z), &light(Vec3::Z), &NoLightInputs);
    close(inside, Vec3::new(2.0, 1.0, 0.5) * 0.75, "inside");
    // 79° off the normal: N·H = cos 39.5° ≈ 0.77, under the 0.8 edge.
    let wide = Vec3::new(1.0, 0.0, 0.2);
    let outside = custom_light(&s, &m, (Vec3::Z, Vec3::Z), &light(wide), &NoLightInputs);
    close(outside, Vec3::ZERO, "outside");
}

#[test]
fn rim_brightens_the_silhouette_not_the_face() {
    let rim = Rim::default();
    let s = slab(model(LightDiffuse::None, LightSpecular::None, Some(rim)));
    let m = s.light.clone().unwrap();
    let l = Vec3::new(0.0, 0.6, 0.8);
    let face = custom_light(&s, &m, (Vec3::Z, Vec3::Z), &light(l), &NoLightInputs);
    close(face, Vec3::ZERO, "head-on");
    let v = Vec3::new(0.8, 0.0, 0.6);
    let edge = custom_light(&s, &m, (Vec3::Z, v), &light(l), &NoLightInputs);
    let tint = Vec3::ONE.lerp(base(&s), rim.tint);
    let want =
        tint * Vec3::new(2.0, 1.0, 0.5) * (rim.strength * 0.4f32.powf(rim.power) * 0.75 / PI);
    close(
        edge,
        want,
        "rim at N·V 0.6, not scaled by N·L 0.8 (M21 21.103)",
    );
    // Unlit from behind: no rim.
    let back = custom_light(&s, &m, (Vec3::Z, v), &light(-l), &NoLightInputs);
    close(back, Vec3::ZERO, "unlit side");
}

/// A ramp that is its own u in red and 1 − u in blue.
struct Ramp;

impl LightInputs for Ramp {
    fn ramp(&self, _: &AssetRef, u: f32) -> Vec3 {
        Vec3::new(u, 0.5, 1.0 - u)
    }
    fn function(&self, _: &ShaderLight) -> [Vec3; 2] {
        [Vec3::ZERO; 2]
    }
}

#[test]
fn ramp_reads_the_texture_at_the_lit_amount() {
    let texture: AssetRef = "asset:0193a1c2-7e40-7000-8000-0000000000aa"
        .parse()
        .unwrap();
    let l = Vec3::new(0.6, 0.0, 0.8);
    let got = diffuse_only(LightDiffuse::Ramp { texture }, l, &Ramp);
    let x = 0.8 * 0.75;
    let s = slab(LightModel::default());
    close(
        got,
        Vec3::new(2.0, 1.0, 0.5) * Vec3::new(x, 0.5, 1.0 - x) / PI * base(&s),
        "ramp",
    );
}

/// A material whose light function is half-Lambert: (N·L × 0.5 + 0.5)² × colour × atten / π.
fn half_lambert() -> Material {
    read_material(
        r#"(
    nodes: { "s": Slab((base_color: (0.8, 0.5, 0.25, 1.0), light: Some((diffuse: Function, specular: None)))) },
    root: "s",
    shader: (
        nodes: {
            "n": (op: "light.normal"),
            "l": (op: "light.direction"),
            "c": (op: "light.color"),
            "a": (op: "light.attenuation"),
            "nl": (op: "vector.dot", inputs: {"a": Link("n", "out"), "b": Link("l", "out")}),
            "half": (op: "math.mul", inputs: {"a": Link("nl", "out"), "b": Value(Float(0.5))}),
            "lifted": (op: "math.add", inputs: {"a": Link("half", "out"), "b": Value(Float(0.5))}),
            "sq": (op: "math.mul", inputs: {"a": Link("lifted", "out"), "b": Link("lifted", "out")}),
            "lit": (op: "math.mul", inputs: {"a": Link("sq", "out"), "b": Link("a", "out")}),
            "rad": (op: "math.mul", inputs: {"a": Link("c", "out"), "b": Link("lit", "out")}),
            "out": (op: "math.mul", inputs: {"a": Link("rad", "out"), "b": Value(Float(0.31830987))}),
        },
        drives: { "light.diffuse": Link("out", "out") },
    ),
)"#,
    )
    .unwrap()
}

#[test]
fn a_graph_light_function_lights_the_slab() {
    let m = half_lambert();
    let program = MaterialProgram::compile(&m).unwrap();
    assert!(program.custom_lit());
    let input = ShaderIn::default();
    let sample = |_: usize, _: [f32; 2]| [1.0; 4];
    let ramp = |_: &AssetRef, _: f32| Vec3::ONE;
    let inputs = program.light_inputs(&input, &sample, &ramp);
    for l in [Vec3::Z, Vec3::new(0.6, 0.0, 0.8), behind()] {
        let got = program
            .eval_light(Vec3::Z, Vec3::Z, &light(l), &inputs)
            .color;
        let nl = l.normalize().z;
        let want = Vec3::new(2.0, 1.0, 0.5) * (0.5 * nl + 0.5).powi(2) * 0.75 / PI
            * Vec3::new(0.8, 0.5, 0.25);
        close(got, want, &format!("half Lambert from {l}"));
    }
}

#[test]
fn a_plain_slab_is_lit_as_before() {
    let m = Material::from_slab(Slab {
        base_color: [0.8, 0.5, 0.25, 1.0],
        roughness: 0.6,
        ..Slab::default()
    });
    let program = MaterialProgram::compile(&m).unwrap();
    assert!(!program.custom_lit());
    let l = Vec3::new(0.6, 0.0, 0.8);
    let v = Vec3::new(0.0, 0.6, 0.8);
    let sample = light(l);
    let got = program
        .eval_light(Vec3::Z, v, &sample, &NoLightInputs)
        .color;
    let want = program.eval(Vec3::Z, v, l).color * sample.color * sample.attenuation;
    close(got, want, "eval × colour × attenuation");
}

#[test]
fn a_custom_lit_slab_refuses_features_it_has_no_room_for() {
    let base = r#"(nodes: { "s": Slab((light: Some(()), FIELD)) }, root: "s")"#;
    for (field, name) in [
        ("haze: Some((roughness: 0.5, weight: 0.5))", "haze"),
        (
            "fuzz: Some((color: (1.0, 1.0, 1.0), roughness: 0.5))",
            "fuzz",
        ),
    ] {
        let err = read_material(&base.replace("FIELD", field))
            .and_then(|m| m.validate().map(|()| m))
            .unwrap_err();
        assert!(err.to_string().contains("light"), "{name}: {err}");
    }
    // A light function the shader doesn't drive is refused.
    let undriven = r#"(nodes: { "s": Slab((light: Some((diffuse: Function)))) }, root: "s")"#;
    let err = read_material(undriven)
        .and_then(|m| m.validate().map(|()| m))
        .unwrap_err();
    assert!(err.to_string().contains("light.diffuse"), "{err}");
    // Out-of-range presets are refused.
    let wide = r#"(nodes: { "s": Slab((light: Some((diffuse: Wrap(wrap: 2.0))))) }, root: "s")"#;
    assert!(
        read_material(wide)
            .and_then(|m| m.validate().map(|()| m))
            .is_err()
    );
}

#[test]
fn light_words_pack_the_model_for_the_gpu() {
    let m = model(
        LightDiffuse::Toon {
            bands: 3,
            smoothness: 0.25,
        },
        LightSpecular::Toon {
            size: 0.2,
            smoothness: 0.5,
        },
        Some(Rim::default()),
    );
    let w = light_words(&m, 7);
    assert_eq!(w[0], 2 | (1 << 4) | LIGHT_RIM);
    assert_eq!(f32::from_bits(w[2]), 3.0);
    assert_eq!(f32::from_bits(w[3]), 0.25);
    assert_eq!(w[4], 7);
    assert_eq!(f32::from_bits(w[5]), 0.2);
    assert_eq!(f32::from_bits(w[6]), 0.5);
    assert_eq!(f32::from_bits(w[7]), Rim::default().strength);
    assert_eq!(f32::from_bits(w[8]), Rim::default().power);
    assert_eq!(f32::from_bits(w[9]), Rim::default().tint);
    assert_eq!(w[10], 0);
    assert_eq!(FEATURE_LIGHT, 16);
}

/// M21 21.100 fidelity: a rim on a standard surface (Godot's default diffuse) adds to the
/// surface's own diffuse and GGX lobe, so with the rim at 0 the custom-lit slab is the plain
/// slab exactly. Before, the rim made the surface plain Lambert, not reduced by the specular's
/// energy: at roughness 0.5, N·V = 0.6 and N·L = 1 its diffuse was brighter than the slab's own.
#[test]
fn a_rim_keeps_the_surfaces_own_diffuse() {
    let (n, v, l) = (Vec3::Z, Vec3::new(0.8, 0.0, 0.6), Vec3::Z);
    let plain = Slab {
        base_color: [0.8, 0.5, 0.25, 1.0],
        roughness: 0.5,
        ..Slab::default()
    };
    let lit = |diffuse: LightDiffuse, strength: f32| {
        let rim = Rim {
            strength,
            power: 5.0,
            tint: 0.2,
        };
        let s = Slab {
            light: Some(model(diffuse, LightSpecular::Ggx, Some(rim))),
            ..plain.clone()
        };
        let m = s.light.clone().unwrap();
        custom_light(&s, &m, (n, v), &light(l), &NoLightInputs)
    };
    let sample = light(l);
    let own = concordia_material::eval_slab(&plain, n, v, l) * sample.color * sample.attenuation;
    close(
        lit(LightDiffuse::Standard, 0.0),
        own,
        "the slab's own response",
    );
    let lambert = lit(LightDiffuse::Lambert, 0.0);
    assert!(lambert.x > own.x * 1.01, "Lambert {lambert} vs own {own}");
    // The rim adds the same term over either diffuse.
    let rim_term = lit(LightDiffuse::Standard, 0.7) - lit(LightDiffuse::Standard, 0.0);
    close(
        rim_term,
        lit(LightDiffuse::Lambert, 0.7) - lambert,
        "the rim term",
    );
    println!(
        "red: own {:.4}, Lambert (before) {:.4}, rim {:.4}",
        own.x, lambert.x, rim_term.x
    );
}

/// The standard diffuse's light word (kind 6, `material.slang`'s `LIGHT_STANDARD`).
#[test]
fn the_standard_diffuse_has_its_own_word() {
    let words = light_words(&model(LightDiffuse::Standard, LightSpecular::Ggx, None), 0);
    assert_eq!(words[0] & 15, 6);
}

/// M21 21.131 (ADR-0550): the BSDF a custom-lit slab takes ambient, GI and traced bounces
/// through gives Godot's Lambert and Burley their full diffuse, `base × (1 − metallic) × (1 −
/// transmittance) / π`; every other model, and a slab with none, keeps the energy share.
#[test]
fn godot_lambert_and_burley_take_their_full_diffuse_in_the_bsdf() {
    let n = Vec3::Z;
    let l = Vec3::new(0.6, 0.0, 0.8);
    let plain = Slab {
        base_color: [0.6, 0.5, 0.4, 1.0],
        metallic: 0.2,
        roughness: 0.8,
        transmittance: [0.1, 0.0, 0.0],
        ..Slab::default()
    };
    let with = |diffuse: LightDiffuse| Slab {
        light: Some(model(diffuse, LightSpecular::Ggx, None)),
        ..plain.clone()
    };
    let engine = concordia_material::eval_slab(&plain, n, n, l);
    let [a, b] = concordia_material::dfg::direct_albedo(1.0, 0.8);
    let f0 = Vec3::splat(0.04).lerp(base(&plain), 0.2);
    // E_spec with its multiple-scattering gain (M21 21.130).
    let e_spec = (f0 * a + Vec3::splat(b)) * concordia_material::dfg::multiscatter_gain(f0, [a, b]);
    let albedo = base(&plain) * 0.8 * (Vec3::ONE - Vec3::new(0.1, 0.0, 0.0)) / PI;
    let missing = albedo * e_spec * l.z;
    for diffuse in [LightDiffuse::Lambert, LightDiffuse::Burley] {
        let full = concordia_material::eval_slab(&with(diffuse.clone()), n, n, l);
        assert!(
            (full - engine - missing).abs().max_element() <= 1e-4,
            "{diffuse:?}: {full} vs engine {engine} + {missing}"
        );
    }
    for diffuse in [
        LightDiffuse::Standard,
        LightDiffuse::Wrap { wrap: 0.5 },
        LightDiffuse::None,
    ] {
        let kept = concordia_material::eval_slab(&with(diffuse.clone()), n, n, l);
        close(kept, engine, &format!("{diffuse:?} keeps the share"));
    }
}
