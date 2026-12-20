//! The material state a Godot shader's `render_mode` names (read by `crate::shader`) and
//! `BaseMaterial3D`'s blend, cull and depth properties set (M21 21.12), and the fog and shadow
//! receiving flags (M21 21.48).

use concordia_assets::{DepthWrite, FaceCull};
use concordia_interchange::{IxAlphaMode, IxDiffuse, IxPbr, Severity};

/// What a render mode does to the material, or why it can't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applied {
    /// Set on the material (or already its default).
    Mapped,
    /// Not a blend, cull, depth or shading mode this maps; the shader's translation handles it.
    Other,
    /// A blend the engine has no mode for (subtract): left as the transparency says.
    Unsupported,
}

/// Applies one render mode name to `pbr`.
pub(crate) fn apply(mode: &str, pbr: &mut IxPbr) -> Applied {
    match mode {
        "blend_mix" | "cull_back" => {}
        "blend_add" => pbr.alpha_mode = IxAlphaMode::Additive,
        "blend_premul_alpha" => pbr.alpha_mode = IxAlphaMode::Premultiplied,
        "blend_mul" => pbr.alpha_mode = IxAlphaMode::Modulate,
        "blend_sub" => return Applied::Unsupported,
        "cull_front" => pbr.cull = Some(FaceCull::Front),
        "cull_disabled" => pbr.double_sided = true,
        "depth_draw_opaque" => pbr.depth_write = DepthWrite::Auto,
        "depth_draw_always" => pbr.depth_write = DepthWrite::On,
        "depth_draw_never" => pbr.depth_write = DepthWrite::Off,
        "depth_prepass_alpha" => pbr.depth_write = DepthWrite::Prepass,
        "depth_test_disabled" => pbr.depth_test = false,
        "unshaded" => pbr.unlit = true,
        "fog_disabled" => pbr.fog = false,
        "shadows_disabled" => pbr.receive_shadows = false,
        "specular_disabled" => pbr.specular = 0.0,
        "diffuse_lambert" => pbr.diffuse = IxDiffuse::Lambert,
        "ambient_light_disabled" => pbr.ambient = false,
        _ => return Applied::Other,
    }
    Applied::Mapped
}

/// `BaseMaterial3D.blend_mode`'s render mode (mix is the default: none).
pub(crate) fn blend_mode(value: i64) -> Option<&'static str> {
    match value {
        1 => Some("blend_add"),
        2 => Some("blend_sub"),
        3 => Some("blend_mul"),
        4 => Some("blend_premul_alpha"),
        _ => None,
    }
}

/// `BaseMaterial3D.specular_mode`'s render mode (Schlick-GGX is the default: none).
pub(crate) fn specular_mode(value: i64) -> Option<&'static str> {
    match value {
        1 => Some("specular_toon"),
        2 => Some("specular_disabled"),
        _ => None,
    }
}

/// `BaseMaterial3D.diffuse_mode`'s render mode (Burley is the default: none).
pub(crate) fn diffuse_mode(value: i64) -> Option<&'static str> {
    match value {
        1 => Some("diffuse_lambert"),
        2 => Some("diffuse_lambert_wrap"),
        3 => Some("diffuse_toon"),
        _ => None,
    }
}

/// `BaseMaterial3D.cull_mode`'s render mode (back is the default: none).
pub(crate) fn cull_mode(value: i64) -> Option<&'static str> {
    match value {
        1 => Some("cull_front"),
        2 => Some("cull_disabled"),
        _ => None,
    }
}

/// `BaseMaterial3D.depth_draw_mode`'s render mode (opaque only is the default: none).
pub(crate) fn depth_draw_mode(value: i64) -> Option<&'static str> {
    match value {
        1 => Some("depth_draw_always"),
        2 => Some("depth_draw_never"),
        _ => None,
    }
}

/// `code` with its `//` and `/* */` comments blanked.
pub(crate) fn without_comments(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    loop {
        let line = rest.find("//");
        let block = rest.find("/*");
        let (at, end) = match (line, block) {
            (Some(l), Some(b)) if b < l => (b, rest[b..].find("*/").map(|e| b + e + 2)),
            (Some(l), _) => (l, rest[l..].find('\n').map(|e| l + e)),
            (None, Some(b)) => (b, rest[b..].find("*/").map(|e| b + e + 2)),
            (None, None) => break,
        };
        out.push_str(&rest[..at]);
        out.push(' ');
        match end {
            Some(end) => rest = &rest[end..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Where `word` starts in `text` as a whole identifier.
pub(crate) fn find_word(text: &str, word: &str) -> Option<usize> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word).map(|(i, _)| i).find(|&i| {
        let before = text[..i].chars().next_back().is_none_or(|c| !ident(c));
        let after = text[i + word.len()..]
            .chars()
            .next()
            .is_none_or(|c| !ident(c));
        before && after
    })
}

/// Whether the shader translation reads render mode `mode` itself.
pub(crate) fn is_translated(mode: &str) -> bool {
    matches!(mode, "world_vertex_coords" | "skip_vertex_transform")
}

/// How a render mode nothing maps is reported: Godot's default specular model (Schlick-GGX, the
/// slab's own GGX) and `particle_trails` (a trail mesh's skinning; trails are drawn by Sparx's
/// ribbon renderer, and a particle system's own `trail_enabled` is reported on it) change
/// nothing; other lighting models are approximated by the slab's standard lighting; the rest
/// are dropped.
pub(crate) fn unkept(mode: &str) -> (Severity, String) {
    let lighting = ["diffuse_", "specular_", "vertex_lighting"];
    match mode {
        "specular_schlick_ggx" => (
            Severity::Info,
            "render_mode specular_schlick_ggx is Godot's default specular model, the slab's own \
             GGX"
            .to_owned(),
        ),
        "particle_trails" => (
            Severity::Info,
            "render_mode particle_trails only bends a mesh along a particle trail; the engine \
             draws trails with Sparx's ribbon renderer, and a particle system's trail_enabled \
             is reported on it"
                .to_owned(),
        ),
        _ if lighting.iter().any(|p| mode.starts_with(p)) => (
            Severity::Approximated,
            format!("render_mode {mode} isn't kept"),
        ),
        _ => (Severity::Dropped, format!("render_mode {mode} isn't kept")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::shader::render_modes;

    #[test]
    fn modes_are_listed_past_comments() {
        let code = "shader_type spatial;\n// render_mode blend_sub;\n/* render_mode cull_front; */\n\
                    render_mode blend_add, cull_disabled ,unshaded;\nvoid fragment() {}";
        assert_eq!(
            render_modes(code),
            ["blend_add", "cull_disabled", "unshaded"]
        );
    }

    #[test]
    fn identifiers_containing_the_keyword_are_not_statements() {
        assert!(render_modes("uniform float my_render_mode_x; void f() {}").is_empty());
    }

    #[test]
    fn modes_set_the_state() {
        let mut pbr = IxPbr::default();
        for mode in [
            "blend_add",
            "cull_front",
            "depth_draw_never",
            "depth_test_disabled",
        ] {
            assert_eq!(apply(mode, &mut pbr), Applied::Mapped, "{mode}");
        }
        assert_eq!(pbr.alpha_mode, IxAlphaMode::Additive);
        assert_eq!(pbr.cull, Some(FaceCull::Front));
        assert_eq!(pbr.depth_write, DepthWrite::Off);
        assert!(!pbr.depth_test);
        assert_eq!(apply("blend_premul_alpha", &mut pbr), Applied::Mapped);
        assert_eq!(pbr.alpha_mode, IxAlphaMode::Premultiplied);
        assert_eq!(apply("blend_sub", &mut pbr), Applied::Unsupported);
        assert_eq!(apply("blend_mul", &mut pbr), Applied::Mapped);
        assert_eq!(pbr.alpha_mode, IxAlphaMode::Modulate);
        assert_eq!(apply("specular_toon", &mut pbr), Applied::Other);
        assert_eq!(apply("depth_prepass_alpha", &mut pbr), Applied::Mapped);
        assert_eq!(pbr.depth_write, DepthWrite::Prepass, "M21 21.50");
    }

    /// M21 21.48: fog and shadow receiving are kept; the alpha depth pre-pass isn't yet.
    #[test]
    fn fog_and_shadow_modes_set_the_flags() {
        let mut pbr = IxPbr::default();
        assert!(pbr.fog && pbr.receive_shadows);
        assert_eq!(apply("fog_disabled", &mut pbr), Applied::Mapped);
        assert_eq!(apply("shadows_disabled", &mut pbr), Applied::Mapped);
        assert!(!pbr.fog && !pbr.receive_shadows);
        assert_eq!(apply("depth_prepass_alpha", &mut pbr), Applied::Mapped);
    }

    /// M21 21.85: Lambert diffuse and ambient off are kept, as are `BaseMaterial3D`'s modes.
    #[test]
    fn lambert_and_ambient_modes_are_kept() {
        let mut pbr = IxPbr::default();
        assert!(pbr.ambient && pbr.diffuse == IxDiffuse::Standard);
        assert_eq!(apply("diffuse_lambert", &mut pbr), Applied::Mapped);
        assert_eq!(apply("ambient_light_disabled", &mut pbr), Applied::Mapped);
        assert!(!pbr.ambient && pbr.diffuse == IxDiffuse::Lambert);
        assert_eq!(diffuse_mode(0), None);
        assert_eq!(diffuse_mode(1), Some("diffuse_lambert"));
        assert_eq!(apply("diffuse_toon", &mut pbr), Applied::Other);
    }

    /// M21 21.74: Godot's default specular model and the trail-skinning flag change nothing.
    #[test]
    fn unkept_modes_are_judged_by_what_they_change() {
        assert_eq!(unkept("specular_schlick_ggx").0, Severity::Info);
        let (severity, why) = unkept("particle_trails");
        assert_eq!(severity, Severity::Info);
        assert!(why.contains("ribbon renderer"), "{why}");
        assert_eq!(unkept("specular_toon").0, Severity::Approximated);
        assert_eq!(unkept("diffuse_toon").0, Severity::Approximated);
        let (severity, why) = unkept("alpha_to_coverage");
        assert_eq!(severity, Severity::Dropped);
        assert_eq!(why, "render_mode alpha_to_coverage isn't kept");
    }
}
