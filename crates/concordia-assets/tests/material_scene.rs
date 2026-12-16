//! Scene reads (M21 21.15): only translucent materials (Blend, Additive, Premultiplied, Modulate)
//! may read SceneColor or SceneDepth, as in Unreal; an opaque or masked reader, graph or Slang,
//! is refused at its alpha mode.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{
    AlphaMode, Material, MaterialError, SlangMaterial, read_material, read_slang_module,
};
use concordia_material_graph::StandIn;

/// A blended material whose graph drives the emissive colour from `op` (its x and y for the
/// two-wide screen positions); tests set the mode to check.
fn reading(op: &str) -> Material {
    let two_wide = matches!(op, "scene.screen_uv" | "scene.pixel_position");
    let (out, pin) = match two_wide {
        true => (
            r#""s": (op: "vector.split", inputs: {"v": Link("r", "out")}),
               "out": (op: "vector.combine", inputs: {"x": Link("s", "x"), "y": Link("s", "y")}),"#,
            "xyz",
        ),
        false => (
            r#""out": (op: "math.add", inputs: {"a": Link("r", "out"), "b": Value(Float(0.0))}),"#,
            "out",
        ),
    };
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab(()) }},
    root: "surface",
    alpha_mode: Blend,
    shader: (
        nodes: {{ "r": (op: "{op}"), {out} }},
        drives: {{ "surface.emissive": Link("out", "{pin}") }},
    ),
)"#
    ))
    .expect("a blended reader")
}

trait WithAlpha {
    fn with_alpha(self, mode: AlphaMode) -> Self;
}

impl WithAlpha for Material {
    fn with_alpha(mut self, mode: AlphaMode) -> Self {
        self.alpha_mode = mode;
        self
    }
}

const TRANSLUCENT: [AlphaMode; 4] = [
    AlphaMode::Blend,
    AlphaMode::Additive,
    AlphaMode::Premultiplied,
    AlphaMode::Modulate,
];

const OPAQUE: [AlphaMode; 2] = [AlphaMode::Opaque, AlphaMode::Mask { cutoff: 0.5 }];

#[test]
fn opaque_and_masked_readers_are_refused_at_their_alpha_mode() {
    for (op, read) in [
        ("scene.color", "SceneColor"),
        ("scene.depth", "SceneDepth"),
        ("scene.depth_fade", "SceneDepth"),
    ] {
        for mode in OPAQUE {
            let e = reading(op)
                .with_alpha(mode)
                .validate()
                .expect_err("refused");
            assert!(
                matches!(&e, MaterialError::SceneRead { reads, .. } if reads == read),
                "{op} {mode:?}: {e}"
            );
            assert_eq!(e.field(), Some("alpha_mode"), "{e}");
            assert!(e.to_string().contains("translucent"), "{e}");
        }
        for mode in TRANSLUCENT {
            reading(op)
                .with_alpha(mode)
                .validate()
                .unwrap_or_else(|e| panic!("{op} {mode:?}: {e}"));
        }
    }
}

/// The pixel's place on the screen and its own depth read nothing behind: any mode may use them.
#[test]
fn screen_position_and_pixel_depth_need_no_translucency() {
    for op in [
        "scene.screen_uv",
        "scene.pixel_position",
        "scene.pixel_depth",
    ] {
        for mode in OPAQUE.into_iter().chain(TRANSLUCENT) {
            reading(op)
                .with_alpha(mode)
                .validate()
                .unwrap_or_else(|e| panic!("{op} {mode:?}: {e}"));
        }
    }
}

/// Hand-written Slang reading `scene_color` counts as a reader too.
#[test]
fn a_slang_reader_is_refused_unless_translucent() {
    let code = "/* concordia:material\n(\n    drives: [\"surface.emissive\"],\n)\n*/\n\
                void material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)\n\
                {\n    o.surface_emissive = cx.d.scene_color(sg_screen_uv(cx.i));\n}\n";
    let module = read_slang_module(Path::new("refract.slang"), code).expect("parses");
    let stand_in = read_material(
        r#"(
    nodes: { "surface": Slab(()) },
    root: "surface",
    shader: (nodes: {}, drives: { "surface.emissive": Value(Vec3((0.0, 0.0, 0.0))) }),
)"#,
    )
    .unwrap();
    let material = |mode| Material {
        slang: Some(SlangMaterial {
            file: "refract.slang".to_owned(),
            parameters: BTreeMap::new(),
            stand_in: StandIn::Approximate {
                reason: "the scene isn't on the CPU".to_owned(),
            },
            module: Some(module.clone()),
        }),
        alpha_mode: mode,
        ..stand_in.clone()
    };
    let e = material(AlphaMode::Opaque).validate().expect_err("refused");
    assert!(
        matches!(&e, MaterialError::SceneRead { reads, .. } if reads == "SceneColor"),
        "{e}"
    );
    material(AlphaMode::Blend)
        .validate()
        .expect("a blended reader");
}
