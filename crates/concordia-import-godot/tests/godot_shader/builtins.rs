//! Each mapping: types, built-in variables, built-in functions, matrices, uniforms and outputs
//! become the Slang the material contract expects.

use concordia_import_godot::shader::translate::NoteKind;
use concordia_material_graph::ParamValue;

use crate::support::{fragment, notes_of, slang};

/// The Slang of a fragment body using `extra` declarations.
fn code(extra: &str, body: &str) -> String {
    slang(&fragment(extra, body)).0.code
}

/// Asserts each `(glsl, slang)` pair: `ROUGHNESS = <glsl>;` lowers to `<slang>`.
fn expect(extra: &str, pairs: &[(&str, &str)]) {
    for (glsl, want) in pairs {
        let c = code(extra, &format!("ROUGHNESS = {glsl};"));
        assert!(c.contains(want), "`{glsl}` should lower to `{want}`:\n{c}");
    }
}

#[test]
fn types_and_constructors() {
    let c = code(
        "",
        "vec2 a = vec2(1.0);\nivec3 b = ivec3(1, 2, 3);\nbvec4 t = bvec4(true);\nuvec2 u = uvec2(1u);\n\
         mat3 m = mat3(1.0);\nmat4 n = mat4(m);\nfloat f[2] = float[2](1.0, 2.0);\nROUGHNESS = a.x;",
    );
    for want in [
        "float2 a = float2(1.0);",
        "int3 b = int3(1, 2, 3);",
        "bool4 t = bool4(true);",
        "uint2 u = uint2(1u);",
        "float3x3 m = gd_diag3(1.0);",
        "float4x4 n = float4x4(",
        "float f[2] = {1.0, 2.0};",
    ] {
        assert!(c.contains(want), "{want}:\n{c}");
    }
}

#[test]
fn built_in_functions() {
    expect(
        "",
        &[
            ("mix(0.2, 0.8, 0.5)", "lerp(0.2, 0.8, 0.5)"),
            ("fract(1.5)", "frac(1.5)"),
            ("mod(5.0, 3.0)", "gd_mod(5.0, 3.0)"),
            ("atan(1.0, 2.0)", "atan2(1.0, 2.0)"),
            ("inversesqrt(4.0)", "rsqrt(4.0)"),
            ("dFdx(UV.x)", "ddx("),
            ("fwidth(UV.x)", "fwidth("),
            ("sign(-1.0)", "(float)sign((-1.0))"),
            ("radians(90.0)", "radians(90.0)"),
            ("length(vec2(1.0))", "length(float2(1.0))"),
            ("smoothstep(0.0, 1.0, 0.5)", "smoothstep(0.0, 1.0, 0.5)"),
            ("roundEven(1.5)", "round(1.5)"),
        ],
    );
    let c = code(
        "",
        "bvec2 b = lessThan(UV, vec2(0.5));\nROUGHNESS = float(any(b));",
    );
    assert!(c.contains("<"), "{c}");
    let c = code(
        "",
        "vec3 v = mix(vec3(0.0), vec3(1.0), bvec3(true));\nROUGHNESS = v.x;",
    );
    assert!(c.contains("select("), "{c}");
}

#[test]
fn built_in_variables() {
    let c = code(
        "",
        "ROUGHNESS = TIME + UV.x + UV2.y + VIEW.z + float(FRONT_FACING) + CAMERA_POSITION_WORLD.x + PI;",
    );
    for want in [
        "gd_cx.i.time",
        "gd_cx.i.uv0",
        "gd_cx.i.uv1",
        "gd_cx.i.view",
        "gd_cx.i.camera",
    ] {
        assert!(c.contains(want), "{want}:\n{c}");
    }
    let (s, notes) = slang(&fragment(
        "",
        "ALBEDO = (INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;",
    ));
    assert!(s.code.contains("mul("), "{}", s.code);
    assert!(s.code.contains("gd_cx.i.inv_view_matrix"), "{}", s.code);
    assert!(
        notes_of(&notes, NoteKind::Approximated, "INV_VIEW_MATRIX").is_empty(),
        "{notes:#?}"
    );
}

/// The node's and the camera's matrices, the viewport and view space are the shader context's,
/// exactly: read with no note.
#[test]
fn matrices_and_view_space_are_the_context_s() {
    for (glsl, want) in [
        ("MODEL_MATRIX[0].x", "gd_cx.i.model"),
        ("MODEL_NORMAL_MATRIX[0].x", "gd_cx.i.model_normal"),
        ("NODE_POSITION_WORLD.x", "gd_cx.i.model[3].xyz"),
        ("NODE_POSITION_VIEW.z", "gd_cx.i.view_matrix"),
        ("VIEW_MATRIX[3].z", "gd_cx.i.view_matrix"),
        ("INV_VIEW_MATRIX[3].z", "gd_cx.i.inv_view_matrix"),
        (
            "CAMERA_DIRECTION_WORLD.z",
            "-gd_cx.i.inv_view_matrix[2].xyz",
        ),
        ("PROJECTION_MATRIX[1].y", "gd_cx.i.projection"),
        ("INV_PROJECTION_MATRIX[1].y", "gd_cx.i.inv_projection"),
        ("VIEWPORT_SIZE.x", "gd_cx.i.viewport"),
        (
            "VERTEX.z",
            "mul(float4(gd_cx.i.world, 1.0), gd_cx.i.view_matrix).xyz",
        ),
        (
            "VIEW.z",
            "mul(float4(gd_cx.i.view, 0.0), gd_cx.i.view_matrix).xyz",
        ),
    ] {
        let (s, notes) = slang(&fragment("", &format!("ROUGHNESS = {glsl};")));
        assert!(s.code.contains(want), "`{glsl}` → `{want}`:\n{}", s.code);
        assert!(
            notes
                .iter()
                .all(|n| n.kind != NoteKind::Approximated && n.kind != NoteKind::NeedsAgent),
            "{glsl}: {notes:#?}"
        );
    }
    let (s, _) = slang(&fragment("", "ROUGHNESS = NORMAL.z;"));
    assert!(
        s.code
            .contains("normalize(mul(float4(gd_cx.i.normal, 0.0), gd_cx.i.view_matrix).xyz)"),
        "{}",
        s.code
    );
    let (s, notes) = slang(
        "shader_type spatial;\nvarying vec3 p;\nvoid vertex() {\np = (MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;\n}\n\
         void fragment() {\nALBEDO = p;\n}\n",
    );
    assert!(
        s.code.contains("mul(gd_cx.i.model, gd_cx.i.view_matrix)"),
        "{}",
        s.code
    );
    assert!(
        notes.iter().all(|n| n.feature != "MODELVIEW_MATRIX"),
        "{notes:#?}"
    );
}

/// A model-space `VERTEX` change is turned and scaled into the world by the node's matrix.
#[test]
fn a_model_space_vertex_change_goes_through_the_model_matrix() {
    let (s, _) = slang(
        "shader_type spatial;\nvoid vertex() {\nVERTEX.y += 1.0;\n}\nvoid fragment() {\nALBEDO = vec3(1.0);\n}\n",
    );
    assert!(
        s.code
            .contains("mul(float4(gd_v.VERTEX - cx.i.object, 0.0), cx.i.model).xyz"),
        "{}",
        s.code
    );
}

/// `COLOR` is the mesh's vertex colour (Unreal's VertexColor): read with no note, followed by the
/// stand-in, and a `vertex()` write reaches `fragment()`.
#[test]
fn color_is_the_vertex_colour() {
    let (s, notes) = slang(&fragment("", "ALBEDO = COLOR.rgb;"));
    assert!(s.code.contains("gd_v.COLOR = gd_cx.i.color;"), "{}", s.code);
    assert!(
        notes.iter().all(|n| n.feature != "COLOR"),
        "no note: {notes:#?}"
    );
    assert!(
        s.graph.nodes.values().any(|n| n.op == "input.vertex_color"),
        "{:?}",
        s.graph
    );
    assert!(
        matches!(
            s.stand_in,
            concordia_material_graph::StandIn::Matches { .. }
        ),
        "{:?}",
        s.stand_in
    );
    let (s, notes) = slang(
        "shader_type spatial;\nvoid vertex() {\nCOLOR = vec4(1.0, 0.0, 0.0, 1.0);\n}\n\
         void fragment() {\nALBEDO = COLOR.rgb;\n}\n",
    );
    assert!(
        s.code.contains("gd_vertex(cx, p, gd_v, gd_vy);"),
        "{}",
        s.code
    );
    assert!(
        notes.iter().all(|n| n.feature != "COLOR"),
        "no note: {notes:#?}"
    );
    assert!(
        matches!(
            s.stand_in,
            concordia_material_graph::StandIn::Approximate { .. }
        ),
        "a vertex() write isn't followed on the CPU: {:?}",
        s.stand_in
    );
}

#[test]
fn matrices_keep_godot_s_column_convention() {
    let c = code(
        "uniform mat3 m;",
        "vec3 a = m * vec3(1.0, 0.0, 0.0);\nvec3 b = vec3(1.0) * m;\nmat3 c = m * m;\nROUGHNESS = a.x + b.x + c[0][1];",
    );
    assert!(
        c.contains("mul(float3(1.0, 0.0, 0.0), "),
        "M*v is mul(v, M):\n{c}"
    );
    assert!(
        c.contains("mul(float3x3(gd_p.m_c0, gd_p.m_c1, gd_p.m_c2), float3(1.0))"),
        "v*M is mul(M, v) (the matrix read first):\n{c}"
    );
    assert!(c.contains("[0][1]"), "indexing carries over:\n{c}");
}

#[test]
fn uniforms_become_parameters_with_their_hints() {
    let (s, _) = slang(&fragment(
        "uniform vec3 tint : source_color = vec3(1.0, 0.5, 0.0);\n\
         uniform float amount : hint_range(0.0, 2.0) = 0.5;\nuniform int count = 3;\n\
         uniform bool on = true;\nuniform sampler2D tex : source_color, repeat_disable;",
        "ALBEDO = tint * amount * float(count) * (on ? 1.0 : 0.0) * texture(tex, UV).rgb;",
    ));
    let p = &s.header.parameters;
    let ParamValue::Color(tint) = p["tint"].default else {
        panic!("{:?}", p["tint"])
    };
    assert!(
        (tint[1] - 0.214).abs() < 0.01,
        "source_color is linearized: {tint:?}"
    );
    assert_eq!((p["amount"].min, p["amount"].max), (Some(0.0), Some(2.0)));
    assert_eq!(p["count"].default, ParamValue::Float(3.0));
    assert_eq!(p["on"].default, ParamValue::Float(1.0));
    assert!(matches!(p["tex"].default, ParamValue::Texture(_)));
    assert!(s.code.contains("gd_p.tint.xyz"), "{}", s.code);
    assert!(
        s.code.contains("saturate("),
        "repeat_disable clamps:\n{}",
        s.code
    );
    assert!(s.code.contains("sample(gd_p.tex"), "{}", s.code);
}

#[test]
fn outputs_drive_the_slab() {
    let (s, _) = slang(&fragment(
        "",
        "ALBEDO = vec3(0.5);\nALPHA = 0.5;\nMETALLIC = 1.0;\nROUGHNESS = 0.2;\nSPECULAR = 0.3;\n\
         AO = 0.9;\nEMISSION = vec3(1.0);\nNORMAL_MAP = vec3(0.5, 0.5, 1.0);",
    ));
    for drive in [
        "base.base_color",
        "base.metallic",
        "base.roughness",
        "base.specular",
        "base.occlusion",
        "base.emissive",
        "base.normal",
    ] {
        assert!(
            s.header.drives.iter().any(|d| d == drive),
            "{drive}: {:?}",
            s.header.drives
        );
    }
    assert!(
        s.code.contains("float4(gd_f.ALBEDO, gd_f.ALPHA)"),
        "{}",
        s.code
    );
}

#[test]
fn vertex_displacement_becomes_a_world_position_offset() {
    let (s, notes) = slang(
        "shader_type spatial;\nvoid vertex() {\nVERTEX.y += sin(TIME) * 0.2;\n}\n\
         void fragment() {\nALBEDO = vec3(1.0);\n}\n",
    );
    assert!(
        s.header
            .drives
            .iter()
            .any(|d| d == "vertex.world_position_offset"),
        "{:?}",
        s.header.drives
    );
    assert!(s.code.contains("float3 material_vertex"), "{}", s.code);
    // M21 21.84: bounded in the mesh's units, scaled per instance: Info.
    assert!(
        !notes_of(&notes, NoteKind::Info, "VERTEX").is_empty(),
        "{notes:#?}"
    );
    // Sampling in vertex() keeps the surface where it is (the vertex stage can't sample).
    let (s, notes) = slang(
        "shader_type spatial;\nuniform sampler2D h;\nvoid vertex() {\nVERTEX.y += texture(h, UV).r;\n}\n\
         void fragment() {\nALBEDO = vec3(1.0);\n}\n",
    );
    assert!(
        !s.header
            .drives
            .iter()
            .any(|d| d == "vertex.world_position_offset"),
        "{:?}",
        s.header.drives
    );
    assert!(
        notes.iter().any(|n| n.kind == NoteKind::NeedsAgent),
        "{notes:#?}"
    );
}

#[test]
fn varyings_structs_and_functions() {
    let (s, _) = slang(
        "shader_type spatial;\nstruct P { float a; vec2 b; };\nvarying float h;\n\
         float twice(float x) { return x * 2.0; }\nvoid vertex() { h = VERTEX.y; }\n\
         void fragment() {\nP p;\np.a = twice(h);\nALBEDO = vec3(p.a);\n}\n",
    );
    for want in [
        "struct P",
        "gd_vy.h",
        "float twice<D : IShaderData>(ShaderCx<D> gd_cx, MaterialParams gd_p, inout GdVarying gd_vy, float x)",
        "twice(gd_cx, gd_p, gd_vy, gd_vy.h)",
    ] {
        assert!(s.code.contains(want), "{want}:\n{}", s.code);
    }
}

#[test]
fn reserved_names_are_renamed() {
    let c = code(
        "",
        "float sample = 1.0;\nfloat gd_x = 2.0;\nROUGHNESS = sample + gd_x;",
    );
    assert!(c.contains("sample_gd") && c.contains("gd_x_gd"), "{c}");
}

/// No note of `kinds` among `notes`.
fn quiet(notes: &[concordia_import_godot::shader::translate::Note], kinds: &[NoteKind]) -> bool {
    notes.iter().all(|n| !kinds.contains(&n.kind))
}

/// Screen positions (M21 21.15): `SCREEN_UV` and `FRAGCOORD` (top-left pixel, device depth, 1/w)
/// are the shader context's, exactly, and the projections carry Godot's Vulkan y-flip;
/// `POINT_COORD` has no sprites to read.
#[test]
fn screen_positions_map_exactly() {
    for (glsl, want) in [
        ("SCREEN_UV.x", "sg_screen_uv(gd_cx.i)"),
        ("FRAGCOORD.z", "gd_fragcoord(gd_cx.i)"),
        (
            "PROJECTION_MATRIX[2].z",
            "gd_projection(gd_cx.i.projection)",
        ),
        (
            "INV_PROJECTION_MATRIX[2].z",
            "gd_inv_projection(gd_cx.i.inv_projection)",
        ),
    ] {
        let (s, notes) = slang(&fragment("", &format!("ROUGHNESS = {glsl};")));
        assert!(s.code.contains(want), "`{glsl}` → `{want}`:\n{}", s.code);
        let helper = want.split('(').next().unwrap();
        if helper.starts_with("gd_") {
            assert!(
                s.code.contains(&format!(" {helper}(")),
                "{helper} defined:\n{}",
                s.code
            );
        }
        assert!(
            quiet(&notes, &[NoteKind::Approximated, NoteKind::NeedsAgent]),
            "{glsl}: {notes:#?}"
        );
    }
    let (_, notes) = slang(&fragment("", "ROUGHNESS = POINT_COORD.x;"));
    assert!(
        !notes_of(&notes, NoteKind::Dropped, "POINT_COORD").is_empty(),
        "{notes:#?}"
    );
}

/// `hint_screen_texture` reads the scene colour behind the surface at the given point (refraction
/// offsets included), and the surface is drawn transparent, as Godot draws a screen reader.
#[test]
fn the_screen_texture_reads_the_scene_colour() {
    let (s, notes) = slang(&fragment(
        "uniform sampler2D screen : hint_screen_texture, filter_linear_mipmap;",
        "ALBEDO = texture(screen, SCREEN_UV + vec2(0.01, 0.0)).rgb;",
    ));
    assert!(s.code.contains("float4(gd_cx.d.scene_color("), "{}", s.code);
    assert!(s.code.contains("float2(0.01, 0.0)"), "{}", s.code);
    assert_eq!(
        s.alpha,
        concordia_import_godot::shader::translate::AlphaUse::Blend
    );
    assert!(
        quiet(&notes, &[NoteKind::Approximated, NoteKind::NeedsAgent]),
        "{notes:#?}"
    );
}

/// `hint_depth_texture` reads the reverse-Z device depth, and Godot 4's linearisation idiom
/// (NDC from `SCREEN_UV` and the depth through `INV_PROJECTION_MATRIX`) goes through the y-flipped
/// projection, so it is exact with no note.
#[test]
fn the_depth_texture_and_its_linearisation_map_exactly() {
    let (s, notes) = slang(&fragment(
        "uniform sampler2D depth_tex : hint_depth_texture, filter_nearest;",
        "float depth = texture(depth_tex, SCREEN_UV).x;\n\
         vec3 ndc = vec3(SCREEN_UV * 2.0 - 1.0, depth);\n\
         vec4 view = INV_PROJECTION_MATRIX * vec4(ndc, 1.0);\n\
         view.xyz /= view.w;\n\
         float linear_depth = -view.z;\n\
         ALBEDO = vec3(fract(linear_depth));",
    ));
    for want in [
        "gd_cx.d.scene_depth(sg_screen_uv(gd_cx.i))",
        "gd_inv_projection(gd_cx.i.inv_projection)",
    ] {
        assert!(s.code.contains(want), "{want}:\n{}", s.code);
    }
    assert_eq!(
        s.alpha,
        concordia_import_godot::shader::translate::AlphaUse::Blend
    );
    assert!(
        quiet(&notes, &[NoteKind::Approximated, NoteKind::NeedsAgent]),
        "{notes:#?}"
    );
}

/// The other sampling functions: a level of detail above 0 is approximated (the copy has no mips);
/// `texelFetch` reads the texel's centre and `textureSize` is the viewport's.
#[test]
fn scene_sampling_functions_map_or_say_why_not() {
    let decl = "uniform sampler2D screen : hint_screen_texture;";
    let (_, notes) = slang(&fragment(
        decl,
        "ALBEDO = textureLod(screen, SCREEN_UV, 0.0).rgb;",
    ));
    assert!(
        quiet(&notes, &[NoteKind::Approximated, NoteKind::NeedsAgent]),
        "{notes:#?}"
    );
    let (_, notes) = slang(&fragment(
        decl,
        "ALBEDO = textureLod(screen, SCREEN_UV, 3.0).rgb;",
    ));
    let lod = notes_of(&notes, NoteKind::Approximated, "textureLod");
    assert!(lod.iter().any(|n| n.message.contains("mip")), "{notes:#?}");
    let (s, notes) = slang(&fragment(
        decl,
        "ALBEDO = texelFetch(screen, ivec2(FRAGCOORD.xy), 0).rgb * float(textureSize(screen, 0).x);",
    ));
    assert!(s.code.contains("+ 0.5) / gd_cx.i.viewport)"), "{}", s.code);
    assert!(s.code.contains("int2(gd_cx.i.viewport)"), "{}", s.code);
    assert!(
        quiet(&notes, &[NoteKind::Approximated, NoteKind::NeedsAgent]),
        "{notes:#?}"
    );
}

/// Godot 3's `SCREEN_TEXTURE` and `DEPTH_TEXTURE` (Godot 4 refuses them) read the same scene; the
/// depth's Godot 3 linearisation (forward Z) needs rewriting, so it needs an agent.
#[test]
fn godot_3_scene_samplers_map_with_notes() {
    let (s, notes) = slang(&fragment(
        "",
        "ALBEDO = texture(SCREEN_TEXTURE, SCREEN_UV).rgb;",
    ));
    assert!(s.code.contains("gd_cx.d.scene_color("), "{}", s.code);
    assert!(
        !notes_of(&notes, NoteKind::Approximated, "SCREEN_TEXTURE").is_empty(),
        "{notes:#?}"
    );
    let (s, notes) = slang(&fragment(
        "",
        "ALBEDO = vec3(texture(DEPTH_TEXTURE, SCREEN_UV).r);",
    ));
    assert!(s.code.contains("gd_cx.d.scene_depth("), "{}", s.code);
    let depth = notes_of(&notes, NoteKind::NeedsAgent, "DEPTH_TEXTURE");
    assert!(
        depth.iter().any(|n| n.message.contains("reverse-Z")),
        "{notes:#?}"
    );
}
