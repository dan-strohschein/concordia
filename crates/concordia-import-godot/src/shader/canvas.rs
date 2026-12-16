//! A canvas item's `TEXTURE` (M21 21.59): Godot's built-in sampler of the item's own texture
//! becomes the UI material's `ui_texture` parameter (Unreal: a texture parameter the widget's
//! brush sets), renamed in the tokens and declared as a uniform after parsing, so the
//! translator samples it like any other.

use super::ast::{Hint, Shader, Type, Uniform, UniformScope};
use super::error::At;
use super::lexer::{Tok, Token};

/// The parameter a canvas item's `TEXTURE` reads (the UI module's `ui_texture`).
pub const CANVAS_TEXTURE: &str = concordia_ui::UI_TEXTURE;

/// Whether the tokens declare `shader_type canvas_item`.
pub(crate) fn is_canvas(tokens: &[Token]) -> bool {
    tokens
        .windows(2)
        .any(|w| w[0].ident() == Some("shader_type") && w[1].ident() == Some("canvas_item"))
}

/// Renames every `TEXTURE` to [`CANVAS_TEXTURE`]; whether there was one.
pub(crate) fn rename_texture(tokens: &mut [Token]) -> bool {
    let mut found = false;
    for t in tokens.iter_mut().filter(|t| t.ident() == Some("TEXTURE")) {
        t.tok = Tok::Ident(CANVAS_TEXTURE.to_owned());
        found = true;
    }
    found
}

/// Declares [`CANVAS_TEXTURE`] (a colour texture, white until set, like a `ColorRect`'s) unless
/// the shader declares it itself.
pub(crate) fn declare_texture(shader: &mut Shader) {
    if shader.uniforms.iter().any(|u| u.name == CANVAS_TEXTURE) {
        return;
    }
    let at = shader
        .shader_type
        .as_ref()
        .map_or_else(At::default, |(_, at)| *at);
    let hint = |name: &str| Hint {
        name: name.to_owned(),
        args: Vec::new(),
    };
    shader.uniforms.push(Uniform {
        name: CANVAS_TEXTURE.to_owned(),
        ty: Type::named("sampler2D"),
        scope: UniformScope::Material,
        hints: vec![hint("source_color"), hint("hint_default_white")],
        default: None,
        at,
    });
}
