//! Godot shaders translated to Slang materials (M21 21.14b): every translated fixture shader
//! compiles with `slangc` through the import harness, draws what its code says (a flat colour, a
//! gradient, a sway over time, a pulse), and where its stand-in is declared `Matches` the GPU
//! Slang matches it within the tolerance. A translated `instance uniform` draws each instance's
//! `MaterialParams` value (M21 21.10). Captures go to `target/m21/21.14b/` (untracked) with
//! `CONCORDIA_SCREENSHOTS=1`.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::renderer;
use common::slang::{centre, import_compiler, oracle, plane_scene, render, screenshot};
use concordia_assets::{
    AlphaMode, LightModel, Material, MaterialNode, MaterialParams, MeshRenderer, ParamValue, Slab,
    SlangMaterial, read_slang_module,
};
use concordia_core::math::{Quat, Vec3};
use concordia_import_godot::shader::translate::{
    AlphaUse, Nearest, Outcome, SlangShader, translate,
};
use concordia_material_graph::{SlangCompile, emit_slang};

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../concordia-import-godot/tests/fixtures/shaders"
);
const STEP: &str = "21.14b";

/// A fixture shader translated.
fn translated(name: &str) -> SlangShader {
    let code =
        std::fs::read_to_string(Path::new(FIXTURES).join(format!("{name}.gdshader"))).unwrap();
    let t = translate(
        &code,
        &format!("res://{name}.gdshader"),
        &|_| None,
        &Nearest::default(),
    );
    match t.outcome {
        Outcome::Slang(s) => *s,
        other => panic!("{name}: {other:?}"),
    }
}

/// The fixtures that translate (the canvas one is refused).
fn names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(FIXTURES)
        .unwrap()
        .filter_map(|e| {
            let path = e.ok()?.path();
            let shader = path.extension()? == "gdshader";
            shader.then(|| Some(path.file_stem()?.to_str()?.to_owned()))?
        })
        .filter(|n| n != "canvas")
        .collect();
    names.sort();
    names
}

/// The material an import makes of `shader` (its slab, custom-lit by a translated `light()` as
/// interchange makes it, alpha use and Slang), unlit when `unlit`.
fn material(name: &str, shader: &SlangShader, unlit: bool) -> Material {
    let file = format!("materials/{name}.slang");
    let module = read_slang_module(Path::new(&file), &shader.code).unwrap();
    let slab = Slab {
        light: LightModel::by_function(shader.graph.drives.keys().map(String::as_str)),
        ..Slab::default()
    };
    let m = Material {
        nodes: BTreeMap::from([("base".to_owned(), MaterialNode::Slab(slab))]),
        root: "base".to_owned(),
        shader: Some(shader.graph.clone()),
        slang: Some(SlangMaterial {
            file,
            parameters: BTreeMap::new(),
            stand_in: shader.stand_in.clone(),
            module: Some(module),
        }),
        alpha_mode: match shader.alpha {
            AlphaUse::Opaque => AlphaMode::Opaque,
            AlphaUse::Blend => AlphaMode::Blend,
            AlphaUse::Mask => AlphaMode::Mask { cutoff: 0.5 },
        },
        unlit,
        ..Material::default()
    };
    m.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
    m
}

#[test]
fn every_translated_fixture_compiles_with_slangc() {
    let compiler = import_compiler(Box::new(concordia_testkit::shaders::shader_compiler()));
    for name in names() {
        let m = material(&name, &translated(&name), false);
        let program = m.shader_program().unwrap().unwrap();
        let vertex = program.vertex_drive().is_some();
        if let Err(problems) = compiler.compile(&emit_slang(&program), vertex) {
            let shown: Vec<String> = problems.iter().map(ToString::to_string).collect();
            panic!(
                "{name} fails slangc:\n{}\n--- code ---\n{}",
                shown.join("\n"),
                translated(&name).code
            );
        }
    }
}

/// M21 21.65: every VisualShader fixture graph, generated and translated, compiles with `slangc`.
#[test]
fn every_visual_shader_fixture_compiles_with_slangc() {
    let compiler = import_compiler(Box::new(concordia_testkit::shaders::shader_compiler()));
    let dir = Path::new(FIXTURES).join("../visual");
    for name in ["basic", "math", "stages", "unknown"] {
        let text = std::fs::read_to_string(dir.join(format!("{name}.tres"))).unwrap();
        let doc = concordia_import_godot::document::ResourceDocument::parse(&text).unwrap();
        let main = doc.resource.as_ref().unwrap();
        let code = concordia_import_godot::shader::visual::generate(&doc, &main.properties)
            .unwrap()
            .code;
        let shader =
            match translate(&code, "res://visual.tres", &|_| None, &Nearest::default()).outcome {
                Outcome::Slang(s) => *s,
                other => panic!("{name}: {other:?}\n{code}"),
            };
        let m = material(name, &shader, false);
        let program = m.shader_program().unwrap().unwrap();
        let vertex = program.vertex_drive().is_some();
        if let Err(problems) = compiler.compile(&emit_slang(&program), vertex) {
            let shown: Vec<String> = problems.iter().map(ToString::to_string).collect();
            panic!(
                "{name} fails slangc:\n{}\n--- code ---\n{}",
                shown.join("\n"),
                shader.code
            );
        }
    }
}

#[test]
fn translated_shaders_draw_what_their_code_says() {
    let Some(mut r) = renderer() else { return };
    let draw = |r: &mut concordia_render::Renderer, name: &str, unlit: bool, time: f64| {
        let image = render(
            r,
            plane_scene(material(name, &translated(name), unlit), time),
        );
        screenshot(STEP, &format!("{name}_t{time}"), &image);
        image
    };
    // A flat colour: reddish orange.
    let c = centre(&draw(&mut r, "flat_color", true, 0.0));
    assert!(
        c[0] > 150 && c[0] > c[1] + 60 && c[1] >= c[2],
        "flat colour {c:?}"
    );
    // The gradient: blue at one end, yellow at the other.
    let g = draw(&mut r, "gradient", true, 0.0);
    let (w, h) = (g.width, g.height);
    let d = h / 12;
    let ends = [
        common::pixel(&g, w / 2, h / 2 - d),
        common::pixel(&g, w / 2, h / 2 + d),
        common::pixel(&g, w / 2 - d, h / 2),
        common::pixel(&g, w / 2 + d, h / 2),
    ];
    let blue = ends.iter().any(|p| p[2] > p[0] + 40);
    let yellow = ends.iter().any(|p| p[0] > p[2] + 40 && p[1] > p[2] + 40);
    assert!(blue && yellow, "gradient ends {ends:?}");
    // The sway moves the surface over time.
    let early = draw(&mut r, "wind_sway", true, 0.0);
    let later = draw(&mut r, "wind_sway", true, 0.8);
    let moved = common::differing(&early, &later, 8);
    assert!(moved > 200, "the sway moves the blades ({moved} px)");
    // The pulse's emission changes over time.
    let dim = centre(&draw(&mut r, "pulse", true, -std::f64::consts::FRAC_PI_6));
    let bright = centre(&draw(&mut r, "pulse", true, std::f64::consts::FRAC_PI_6));
    assert!(
        bright[1] > dim[1] + 20,
        "the pulse brightens: {dim:?} → {bright:?}"
    );
}

#[test]
fn the_gpu_matches_the_stand_in_where_declared() {
    let Some(mut r) = renderer() else { return };
    let mut compared = Vec::new();
    for name in names() {
        let shader = translated(&name);
        for unlit in [true, false] {
            let m = material(&name, &shader, unlit);
            match oracle(&mut r, &m, &[0.0, 0.7], STEP) {
                Ok(off) => {
                    assert!(
                        off < 20,
                        "{name} (unlit {unlit}): {off} px beyond the tolerance"
                    );
                    compared.push(name.clone());
                }
                Err(reason) => eprintln!("{name}: approximate stand-in: {reason}"),
            }
        }
    }
    compared.dedup();
    eprintln!("compared: {compared:?}");
    for expected in ["flat_color", "glow_add", "gradient", "pulse"] {
        assert!(
            compared.iter().any(|c| c == expected),
            "{expected} is compared"
        );
    }
}

#[test]
fn a_translated_instance_uniform_draws_each_instances_value() {
    let Some(mut r) = renderer() else { return };
    let m = material("instance_tint", &translated("instance_tint"), true);
    let mut s = plane_scene(m.clone(), 0.0);
    let tint = s.material("tint", m);
    let green = MaterialParams::with_values([(
        "team_color".to_owned(),
        ParamValue::Color([0.0, 1.0, 0.0, 1.0]),
    )]);
    for (x, params) in [(-0.9, Some(green)), (0.9, None)] {
        let id = s.entity(Vec3::new(x, 0.1, 0.0), Quat::IDENTITY, Vec3::splat(0.8));
        let renderer = MeshRenderer {
            mesh: "builtin:mesh/plane".parse().unwrap(),
            material: tint.clone(),
            cast_shadows: false,
            ..Default::default()
        };
        s.world.insert(id, renderer).unwrap();
        if let Some(p) = params {
            s.world.insert(id, p).unwrap();
        }
    }
    let image = render(&mut r, s);
    screenshot(STEP, "instance_tint_per_instance", &image);
    let (w, h) = (image.width, image.height);
    let left = common::pixel(&image, w / 2 - w / 5, h / 2);
    let right = common::pixel(&image, w / 2 + w / 5, h / 2);
    assert!(
        left[1] > left[0] + 60,
        "the overridden instance is green: {left:?}"
    );
    assert!(
        right[0] > right[1] + 60,
        "the other keeps the default red: {right:?}"
    );
}

/// M21 21.50 (gap 63): `CUSTOM0` reads the mesh's custom vertex stream (a script mesh's
/// `custom0`, Godot's `ARRAY_CUSTOM0`) through a varying, and zero on a mesh without one: green
/// (custom alpha 1) on the left tile, blue (zero) on the right.
#[test]
fn custom0_reads_the_mesh_s_custom_stream() {
    let Some(mut r) = renderer() else { return };
    let code = "shader_type spatial;\nrender_mode unshaded;\nvarying vec4 c;\n\
        void vertex() { c = CUSTOM0; }\n\
        void fragment() { ALBEDO = c.rgb + vec3(0.0, 0.0, 1.0 - c.a); }\n";
    let t = translate(
        code,
        "res://custom0.gdshader",
        &|_| None,
        &Nearest::default(),
    );
    let Outcome::Slang(shader) = t.outcome else {
        panic!("{:?}", t.outcome)
    };
    let mut s = common::Scene::new();
    let custom = s.material("custom", material("custom0", &shader, true));
    let mut mesh = common::grid(2);
    mesh.custom0 = vec![[0.0, 1.0, 0.0, 1.0]; mesh.positions.len()];
    let with = s.assets.insert_mesh("with", mesh);
    let without = s.assets.insert_mesh("without", common::grid(2));
    let face_up = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for (x, mesh) in [(-0.9, with), (0.9, without)] {
        let id = s.entity(Vec3::new(x, 0.0, 0.0), face_up, Vec3::splat(1.2));
        let renderer = MeshRenderer {
            mesh,
            material: custom.clone(),
            cast_shadows: false,
            ..Default::default()
        };
        s.world.insert(id, renderer).unwrap();
    }
    common::slang::at_time(&mut s, 0.0);
    common::slang::look(&mut s, Vec3::new(0.0, 4.0, 0.01));
    let image = render(&mut r, s);
    screenshot("21.50", "custom0", &image);
    let count = |left: bool, keep: fn([u8; 4]) -> bool| {
        (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .filter(|&(x, _)| (x < image.width / 2) == left)
            .filter(|&(x, y)| keep(common::pixel(&image, x, y)))
            .count()
    };
    let green: fn([u8; 4]) -> bool = |p| p[1] > 200 && p[0] < 40 && p[2] < 40;
    let blue: fn([u8; 4]) -> bool = |p| p[2] > 200 && p[0] < 40 && p[1] < 40;
    assert!(count(true, green) > 500, "the custom stream draws green");
    assert_eq!(count(true, blue), 0, "the stream is read everywhere");
    assert!(count(false, blue) > 500, "zero without a stream");
    assert_eq!(count(false, green), 0);
}

/// M21 21.56: `CUSTOM1`–`CUSTOM3` read the mesh's other custom streams (`custom1`–`custom3`,
/// Godot's `ARRAY_CUSTOM1`–`3`; Unreal's extra UV channels): red, green and blue each from its
/// own stream on the left tile (white); zero on the right, which has none (magenta, from the
/// missing `CUSTOM1.w`).
#[test]
fn custom1_to_3_read_the_mesh_s_other_custom_streams() {
    let Some(mut r) = renderer() else { return };
    let code = "shader_type spatial;\nrender_mode unshaded;\nvarying vec4 c;\n\
        void vertex() { c = vec4(CUSTOM1.x, CUSTOM2.y, CUSTOM3.z, CUSTOM1.w); }\n\
        void fragment() { ALBEDO = c.rgb + vec3(1.0 - c.a, 0.0, 1.0 - c.a); }\n";
    let shader = translated_code(code);
    let mut s = common::Scene::new();
    let custom = s.material("custom", material("customs", &shader, true));
    let mut mesh = common::grid(2);
    let n = mesh.positions.len();
    mesh.custom1 = vec![[1.0, 0.0, 0.0, 1.0]; n];
    mesh.custom2 = vec![[0.0, 1.0, 0.0, 0.0]; n];
    mesh.custom3 = vec![[0.0, 0.0, 1.0, 0.0]; n];
    let with = s.assets.insert_mesh("with", mesh);
    let without = s.assets.insert_mesh("without", common::grid(2));
    let face_up = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for (x, mesh) in [(-0.9, with), (0.9, without)] {
        let id = s.entity(Vec3::new(x, 0.0, 0.0), face_up, Vec3::splat(1.2));
        let renderer = MeshRenderer {
            mesh,
            material: custom.clone(),
            cast_shadows: false,
            ..Default::default()
        };
        s.world.insert(id, renderer).unwrap();
    }
    common::slang::at_time(&mut s, 0.0);
    common::slang::look(&mut s, Vec3::new(0.0, 4.0, 0.01));
    let image = render(&mut r, s);
    screenshot("21.56", "custom1_3", &image);
    let count = |left: bool, keep: fn([u8; 4]) -> bool| {
        (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .filter(|&(x, _)| (x < image.width / 2) == left)
            .filter(|&(x, y)| keep(common::pixel(&image, x, y)))
            .count()
    };
    let white: fn([u8; 4]) -> bool = |p| p[0] > 200 && p[1] > 200 && p[2] > 200;
    let magenta: fn([u8; 4]) -> bool = |p| p[0] > 200 && p[1] < 40 && p[2] > 200;
    assert!(
        count(true, white) > 500,
        "each stream lights its own channel"
    );
    assert_eq!(count(true, magenta), 0, "the streams are read everywhere");
    assert!(count(false, magenta) > 500, "zero without the streams");
    assert_eq!(count(false, white), 0);
}

/// A gdshader `code` translated (panicking when it isn't).
fn translated_code(code: &str) -> SlangShader {
    let t = translate(
        code,
        "res://inline.gdshader",
        &|_| None,
        &Nearest::default(),
    );
    match t.outcome {
        Outcome::Slang(s) => *s,
        other => panic!("{other:?}\nnotes: {:#?}", t.notes),
    }
}

/// M21 21.52: explicit levels and gradients (`textureLod`, `textureGrad`, texture arrays among
/// them, a level read in `vertex()`) and a replaced model-view matrix compile with `slangc`.
#[test]
fn explicit_levels_and_billboards_compile_with_slangc() {
    let compiler = import_compiler(Box::new(concordia_testkit::shaders::shader_compiler()));
    let shaders = [
        "shader_type spatial;\nuniform sampler2D tex;\nuniform sampler2DArray tiles;\n\
         void fragment() {\nALBEDO = textureLod(tex, UV, 2.0).rgb + textureGrad(tex, UV, vec2(0.01), vec2(0.02)).rgb\n\
         + textureProjLod(tex, vec3(UV, 2.0), 1.0).rgb + textureLod(tiles, vec3(UV, 1.0), 1.0).rgb\n\
         + textureGrad(tiles, vec3(UV, 0.0), vec2(0.01), vec2(0.01)).rgb;\n}\n",
        "shader_type spatial;\nuniform sampler2D height;\n\
         void vertex() {\nVERTEX.y += textureLod(height, UV, 0.0).r;\n}\n\
         void fragment() {\nALBEDO = vec3(1.0);\n}\n",
        BILLBOARD,
    ];
    for (k, code) in shaders.into_iter().enumerate() {
        let name = format!("levels{k}");
        let shader = translated_code(code);
        let m = material(&name, &shader, false);
        let program = m.shader_program().unwrap().unwrap();
        let vertex = program.vertex_drive().is_some();
        if let Err(problems) = compiler.compile(&emit_slang(&program), vertex) {
            let shown: Vec<String> = problems.iter().map(ToString::to_string).collect();
            panic!(
                "{name} fails slangc:\n{}\n--- code ---\n{}",
                shown.join("\n"),
                shader.code
            );
        }
    }
}

/// Godot's usual billboard: the model-view matrix rebuilt from the camera's axes at the node.
const BILLBOARD: &str = "shader_type spatial;\nrender_mode unshaded, cull_disabled;\n\
    void vertex() {\nMODELVIEW_MATRIX = VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], \
    INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);\n}\n\
    void fragment() {\nALBEDO = vec3(1.0, 0.0, 0.0);\n}\n";

/// M21 21.52: a quad edge-on to the camera covers almost nothing; billboarded by its translated
/// `MODELVIEW_MATRIX` it turns to face the camera and covers its full square.
#[test]
fn a_translated_billboard_faces_the_camera() {
    let Some(mut r) = renderer() else { return };
    let red: fn([u8; 4]) -> bool = |p| p[0] > 200 && p[1] < 40 && p[2] < 40;
    let mut covered = Vec::new();
    for (name, code) in [
        (
            "plain",
            BILLBOARD.replace("MODELVIEW_MATRIX = ", "mat4 unused = "),
        ),
        ("billboard", BILLBOARD.to_owned()),
    ] {
        let shader = translated_code(&code);
        let mut s = common::Scene::new();
        let m = s.material(name, material(name, &shader, true));
        let quad = s.assets.insert_mesh("quad", common::grid(2));
        // The quad's face (+Z) is edge-on to a camera looking straight down.
        let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(1.2));
        let renderer = MeshRenderer {
            mesh: quad,
            material: m,
            cast_shadows: false,
            ..Default::default()
        };
        s.world.insert(id, renderer).unwrap();
        common::slang::at_time(&mut s, 0.0);
        common::slang::look(&mut s, Vec3::new(0.0, 4.0, 0.01));
        let image = render(&mut r, s);
        screenshot("21.52", name, &image);
        let count = (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .filter(|&(x, y)| red(common::pixel(&image, x, y)))
            .count();
        covered.push(count);
    }
    assert!(
        covered[0] < 100,
        "edge-on, the plain quad is a sliver: {covered:?}"
    );
    assert!(
        covered[1] > 800,
        "the billboard faces the camera: {covered:?}"
    );
}

/// Godot's scale-keeping billboard (as the reference port's bars and particles): the camera's
/// axes times the node's scale, at the node.
const SCALED_BILLBOARD: &str = "shader_type spatial;\nrender_mode unshaded, cull_disabled;\n\
    void vertex() {\nMODELVIEW_MATRIX = VIEW_MATRIX * mat4(\
    INV_VIEW_MATRIX[0] * length(MODEL_MATRIX[0].xyz), INV_VIEW_MATRIX[1] * length(MODEL_MATRIX[1].xyz), \
    INV_VIEW_MATRIX[2] * length(MODEL_MATRIX[2].xyz), MODEL_MATRIX[3]);\n}\n\
    void fragment() {\nALBEDO = vec3(1.0, 0.0, 0.0);\n}\n";

/// The red pixels a quad of `material` scaled 7 (the reference port's largest hit capsule) covers,
/// seen from straight above, turned by `rotation`.
fn red_coverage(
    r: &mut concordia_render::Renderer,
    name: &str,
    material: Material,
    rotation: Quat,
) -> usize {
    let red: fn([u8; 4]) -> bool = |p| p[0] > 200 && p[1] < 40 && p[2] < 40;
    let mut s = common::Scene::new();
    let m = s.material(name, material);
    let quad = s.assets.insert_mesh("quad", common::grid(2));
    let id = s.entity(Vec3::ZERO, rotation, Vec3::splat(7.0));
    let renderer = MeshRenderer {
        mesh: quad,
        material: m,
        cast_shadows: false,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
    common::slang::at_time(&mut s, 0.0);
    common::slang::look(&mut s, Vec3::new(0.0, 24.0, 0.01));
    let image = render(r, s);
    screenshot("21.84", name, &image);
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| red(common::pixel(&image, x, y)))
        .count()
}

/// M21 21.84 fidelity: Godot draws a billboard at its full size, however large. A 7 m quad
/// edge-on to the camera turns its corners about 5 m; 21.52's 4 m world-unit bound clamped them,
/// shrinking the square, where the per-instance bound (twice the mesh's radius times the node's
/// scale, Unreal's per-component bounds) leaves the offset unclamped. The reference: the same
/// quad laid facing the camera with no billboard.
#[test]
fn a_large_billboard_draws_at_its_full_size() {
    let Some(mut r) = renderer() else { return };
    let flat = translated_code(&SCALED_BILLBOARD.replace("MODELVIEW_MATRIX = ", "mat4 unused = "));
    let facing = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let want = red_coverage(&mut r, "reference", material("flat", &flat, true), facing);
    let shader = translated_code(SCALED_BILLBOARD);
    let after = red_coverage(
        &mut r,
        "after",
        material("billboard", &shader, true),
        Quat::IDENTITY,
    );
    // Before: the 21.52 header, a 4 m bound in world units.
    let mut old = material("billboard_4m", &shader, true);
    let header = &mut old.slang.as_mut().unwrap().module.as_mut().unwrap().header;
    header.max_world_position_offset = Some(4.0);
    header.offset_scaling = Default::default();
    let before = red_coverage(&mut r, "before", old, Quat::IDENTITY);
    let gap = |n: usize| (n as f64 - want as f64).abs() / want as f64;
    eprintln!(
        "21.84 billboard coverage: reference {want}, before {before} (gap {:.1}%), after {after} (gap {:.1}%)",
        gap(before) * 100.0,
        gap(after) * 100.0
    );
    assert!(want > 1000, "the reference covers its square: {want}");
    assert!(
        gap(before) > 0.05,
        "the 4 m clamp shrank it: {before} vs {want}"
    );
    assert!(gap(after) < 0.02, "full size: {after} vs {want}");
}

/// M21 21.64: `textureSize` and `texelFetch` map to the texture's `GetDimensions` and `Load`, and
/// `FRONT_FACING` to the fragment's `SV_IsFrontFace`; none is a stand-in, and all compile.
#[test]
fn texel_reads_sizes_and_facing_map_and_compile_with_slangc() {
    let code = "shader_type spatial;\nrender_mode cull_disabled;\nuniform sampler2D tex;\n\
        void fragment() {\nivec2 size = textureSize(tex, 0);\n\
        vec3 texel = texelFetch(tex, ivec2(UV * vec2(size)), 0).rgb;\n\
        ALBEDO = FRONT_FACING ? texel : vec3(float(size.x));\n}\n";
    let t = translate(
        code,
        "res://inline.gdshader",
        &|_| None,
        &Nearest::default(),
    );
    let stand_ins: Vec<_> = t
        .notes
        .iter()
        .filter(|n| ["textureSize", "texelFetch", "FRONT_FACING"].contains(&n.feature.as_str()))
        .collect();
    assert!(stand_ins.is_empty(), "{stand_ins:#?}");
    let Outcome::Slang(shader) = t.outcome else {
        panic!("{:?}", t.outcome)
    };
    for want in [
        "gd_cx.d.texture_size(",
        "gd_cx.d.load(",
        "gd_cx.d.front_facing()",
    ] {
        assert!(shader.code.contains(want), "{want}:\n{}", shader.code);
    }
    let compiler = import_compiler(Box::new(concordia_testkit::shaders::shader_compiler()));
    let m = material("texel_reads", &shader, false);
    let program = m.shader_program().unwrap().unwrap();
    if let Err(problems) = compiler.compile(&emit_slang(&program), false) {
        let shown: Vec<String> = problems.iter().map(ToString::to_string).collect();
        panic!("fails slangc:\n{}\n{}", shown.join("\n"), shader.code);
    }
}

/// M21 21.64: a two-sided plane draws `FRONT_FACING`'s red from above and its blue from below.
#[test]
fn front_facing_reads_the_drawn_face() {
    let Some(mut r) = renderer() else { return };
    let shader = translated_code(
        "shader_type spatial;\nrender_mode unshaded, cull_disabled;\n\
         void fragment() {\nALBEDO = FRONT_FACING ? vec3(1.0, 0.0, 0.0) : vec3(0.0, 0.0, 1.0);\n}\n",
    );
    let two_sided = Material {
        cull: concordia_assets::FaceCull::Disabled,
        ..material("facing", &shader, true)
    };
    let image = render(&mut r, plane_scene(two_sided.clone(), 0.0));
    screenshot(STEP, "front_facing", &image);
    let c = centre(&image);
    assert!(
        i32::from(c[0]) > i32::from(c[2]) + 100,
        "the front draws red: {c:?}"
    );
    let mut below = common::Scene::new();
    let m = below.material("facing", two_sided);
    common::slang::put(&mut below, m, Vec3::ZERO, 1.5, false);
    common::slang::look(&mut below, Vec3::new(0.0, -4.0, 0.01));
    let image = render(&mut r, below);
    screenshot(STEP, "back_facing", &image);
    let c = centre(&image);
    assert!(
        i32::from(c[2]) > i32::from(c[0]) + 100,
        "the back draws blue: {c:?}"
    );
}

/// M21 21.66: written normals (fragment and vertex, with a normal map), light() reading varyings
/// and sampling textures (directly and through a function) compile with `slangc`.
const FIDELITY: [&str; 4] = [
    "shader_type spatial;\nuniform sampler2D bumps : hint_normal;\n\
     void fragment() {\nALBEDO = vec3(0.8);\nNORMAL = normalize(NORMAL + vec3(0.3, 0.0, 0.0));\n\
     NORMAL_MAP = texture(bumps, UV).rgb;\n}\n",
    "shader_type spatial;\n\
     void vertex() {\nVERTEX.y += sin(VERTEX.x) * 0.1;\nNORMAL = normalize(vec3(-cos(VERTEX.x) * 0.1, 1.0, 0.0));\n}\n\
     void fragment() {\nALBEDO = vec3(0.8);\n}\n",
    "shader_type spatial;\nvarying float glow;\nvarying vec3 gain;\n\
     void vertex() {\nglow = UV.x;\n}\n\
     void fragment() {\nALBEDO = vec3(0.8);\ngain = ALBEDO * 0.5;\n}\n\
     void light() {\nDIFFUSE_LIGHT += gain * glow * ATTENUATION * LIGHT_COLOR;\n}\n",
    "shader_type spatial;\nuniform sampler2D ramp;\n\
     float tone(float d) {\nreturn texture(ramp, vec2(d, 0.5)).r;\n}\n\
     void fragment() {\nALBEDO = vec3(tone(UV.x));\n}\n\
     void light() {\nfloat d = max(dot(NORMAL, LIGHT), 0.0);\n\
     DIFFUSE_LIGHT += (texture(ramp, vec2(d, 0.5)).rgb + tone(d)) * ATTENUATION * LIGHT_COLOR;\n}\n",
];

#[test]
fn written_normals_and_light_inputs_compile_with_slangc() {
    let compiler = import_compiler(Box::new(concordia_testkit::shaders::shader_compiler()));
    for (k, code) in FIDELITY.into_iter().enumerate() {
        let name = format!("fidelity{k}");
        let shader = translated_code(code);
        let m = material(&name, &shader, false);
        let program = m.shader_program().unwrap().unwrap();
        let vertex = program.vertex_drive().is_some();
        if let Err(problems) = compiler.compile(&emit_slang(&program), vertex) {
            let shown: Vec<String> = problems.iter().map(ToString::to_string).collect();
            panic!(
                "{name} fails slangc:\n{}\n--- code ---\n{}",
                shown.join("\n"),
                shader.code
            );
        }
    }
}

/// M21 21.66: a written NORMAL is lit as the engine reads it in the vertex tangent frame: the
/// mesh's own normal written back draws as if unwritten, a flipped one (in fragment() or in
/// vertex()) turns the surface from the light; light() reads a varying vertex() wrote.
#[test]
fn written_normals_and_light_varyings_draw() {
    let Some(mut r) = renderer() else { return };
    let mut draw = |name: &str, code: &str| {
        let mut scene = plane_scene(material(name, &translated_code(code), false), 0.0);
        scene.sun(Vec3::new(0.2, -1.0, 0.1), 10_000.0);
        let image = render(&mut r, scene);
        screenshot("21.66", name, &image);
        image
    };
    let frag = |body: &str| {
        format!("shader_type spatial;\nvoid fragment() {{\nALBEDO = vec3(0.8);\n{body}\n}}\n")
    };
    let plain = draw("plain", &frag(""));
    let same = draw("same", &frag("NORMAL = NORMAL;"));
    let off = common::slang::off_by(&plain, &same, 0.02);
    assert!(
        off < 50,
        "the mesh's normal written back draws alike ({off} px)"
    );
    let lum = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    let lit = lum(centre(&plain));
    let flipped = lum(centre(&draw("flipped", &frag("NORMAL = -NORMAL;"))));
    assert!(
        flipped + 60 < lit,
        "flipped in fragment(): {flipped} vs {lit}"
    );
    let vertex = "shader_type spatial;\nvoid vertex() {\nNORMAL = -NORMAL;\n}\n\
        void fragment() {\nALBEDO = vec3(0.8);\n}\n";
    let turned = lum(centre(&draw("vertex_flipped", vertex)));
    assert!(turned + 60 < lit, "flipped in vertex(): {turned} vs {lit}");
    let glow = |g: &str| {
        format!(
            "shader_type spatial;\nvarying float glow;\nvoid vertex() {{\nglow = {g};\n}}\n\
             void fragment() {{\nALBEDO = vec3(0.8);\n}}\n\
             void light() {{\nDIFFUSE_LIGHT += glow * ATTENUATION * LIGHT_COLOR;\n}}\n"
        )
    };
    let dark = lum(centre(&draw("glow0", &glow("0.0"))));
    let bright = lum(centre(&draw("glow1", &glow("1.0"))));
    assert!(
        bright > dark + 60,
        "light() reads the varying: {dark} → {bright}"
    );
}

/// M21 21.85: a texture light() samples at a varying UV is read at the level the pixel's
/// footprint picks, as Godot's per-pixel light() reads it. Its full-size level is white and every
/// smaller one black; the plane is ~5 texels a pixel, so Godot reads black (before 21.85 the
/// engine read the full-size white).
#[test]
fn light_samples_a_varying_uv_at_the_footprints_level() {
    let Some(mut r) = renderer() else { return };
    let side = 256u32;
    let mips: Vec<Vec<u8>> = (0..9)
        .map(|level| {
            let n = (side >> level) as usize;
            let v = if level == 0 { 255 } else { 0 };
            [v, v, v, 255].repeat(n * n)
        })
        .collect();
    let code = "shader_type spatial;\nuniform sampler2D lod_map;\nvarying vec2 surface_uv;\n\
        void vertex() {\nsurface_uv = UV;\n}\nvoid fragment() {\nALBEDO = vec3(0.8);\n}\n\
        void light() {\nDIFFUSE_LIGHT += texture(lod_map, surface_uv).rgb * ATTENUATION * \
        LIGHT_COLOR;\n}\n";
    let shader = translated_code(code);
    assert!(
        shader.code.contains("sample_grad"),
        "light() samples with the pixel's derivatives:\n{}",
        shader.code
    );
    let mut scene = plane_scene(material("lod", &shader, false), 0.0);
    let texture = concordia_assets::TextureData {
        width: side,
        height: side,
        format: concordia_assets::TextureFormat::Rgba8Linear,
        mips,
    };
    let map = scene.assets.insert_texture("lod_map", texture);
    // The plane's material ("slang"), now with the map bound.
    let mut m = material("lod", &shader, false);
    m.slang.as_mut().unwrap().parameters.insert(
        "lod_map".to_owned(),
        concordia_material_graph::ParamValue::Texture(map.to_string()),
    );
    scene.material("slang", m);
    scene.sun(Vec3::new(0.2, -1.0, 0.1), 10_000.0);
    let image = render(&mut r, scene);
    screenshot("21.85", "light_lod", &image);
    let c = centre(&image);
    println!("light() over a white-topped mip chain: centre {c:?} (Godot: black)");
    assert!(
        c[0] < 40,
        "light() reads a smaller level, not the full-size white: {c:?}"
    );
}
