//! Godot's shading language (M21 21.14b): a reader (`lexer`, `preprocess`, `parser` into `ast`)
//! and the translation of spatial shaders into Slang materials (`translate`).

pub mod ast;
mod canvas;
mod error;
mod lexer;
mod parser;
mod preprocess;
pub mod translate;
pub mod visual;

pub use canvas::CANVAS_TEXTURE;
pub use error::{At, ShaderProblem};
pub use preprocess::{Source, preprocess, resolve_include};

use lexer::{Tok, lex_line, strip_comments};

/// Reads a shader: preprocessed and parsed (`load` reads includes by `res://` path). On failure,
/// the files read so far and the problem.
pub fn read(
    code: &str,
    file: &str,
    load: &dyn Fn(&str) -> Option<String>,
) -> Result<(Source, ast::Shader), (Source, ShaderProblem)> {
    let mut source = preprocess(code, file, load).map_err(|p| {
        let source = Source {
            files: vec![file.to_owned()],
            tokens: Vec::new(),
        };
        (source, p)
    })?;
    let texture = canvas::is_canvas(&source.tokens) && canvas::rename_texture(&mut source.tokens);
    match parser::parse(&source.tokens) {
        Ok(mut shader) => {
            if texture {
                canvas::declare_texture(&mut shader);
            }
            Ok((source, shader))
        }
        Err(p) => Err((source, p)),
    }
}

/// Every name the shader's `render_mode` statements list, in order (read from its tokens, so it
/// works on code that doesn't parse; includes aren't followed).
pub fn render_modes(code: &str) -> Vec<String> {
    let code = strip_comments(code);
    let tokens: Vec<_> = code
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .enumerate()
        .flat_map(|(n, line)| lex_line(line, 0, n as u32 + 1).unwrap_or_default())
        .collect();
    let mut modes = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].ident() == Some("render_mode") {
            i += 1;
            while let Some(t) = tokens.get(i).filter(|t| !t.is(";")) {
                if let Tok::Ident(name) = &t.tok {
                    modes.push(name.clone());
                }
                i += 1;
            }
        }
        i += 1;
    }
    modes
}
