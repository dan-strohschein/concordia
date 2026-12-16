//! Malformed input never panics: random token soups, truncations and mutations of the corpus
//! all come back as a translation (usually a refusal with a line).

use proptest::prelude::*;

use crate::support::{fixtures, run};

/// Words the soup is made of: the language's keywords, built-ins, punctuation and literals.
const WORDS: &[&str] = &[
    "shader_type",
    "spatial",
    "render_mode",
    "unshaded",
    "uniform",
    "instance",
    "global",
    "varying",
    "const",
    "struct",
    "void",
    "float",
    "vec2",
    "vec3",
    "vec4",
    "mat3",
    "mat4",
    "int",
    "bool",
    "sampler2D",
    "fragment",
    "vertex",
    "light",
    "if",
    "else",
    "for",
    "while",
    "do",
    "switch",
    "case",
    "default",
    "return",
    "discard",
    "break",
    "continue",
    "ALBEDO",
    "VERTEX",
    "UV",
    "TIME",
    "MODEL_MATRIX",
    "texture",
    "mix",
    "x",
    "y",
    "a",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ";",
    ",",
    ".",
    "=",
    "+=",
    "*",
    "/",
    "+",
    "-",
    "?",
    ":",
    "<",
    "==",
    "&&",
    "!",
    "++",
    "1.0",
    "2",
    "0u",
    "true",
    ":",
    "source_color",
    "hint_range",
    "#define",
    "#if",
    "#endif",
    "#include",
    "\"res://x\"",
    "\n",
];

fn soup() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(WORDS), 0..120).prop_map(|w| w.join(" "))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn token_soup_never_panics(code in soup()) {
        let _ = run(&code);
    }

    #[test]
    fn arbitrary_text_never_panics(code in "\\PC{0,300}") {
        let _ = run(&code);
    }

    #[test]
    fn mutated_fixtures_never_panic(pick in 0usize..13, at in 0usize..2000, len in 0usize..40, word in prop::sample::select(WORDS)) {
        let all = fixtures();
        let code = &all[pick % all.len()].1;
        let at = code.char_indices().map(|(i, _)| i).nth(at % code.chars().count().max(1)).unwrap_or(0);
        let end = code[at..].char_indices().map(|(i, _)| at + i).nth(len).unwrap_or(code.len());
        let mutated = format!("{}{word}{}", &code[..at], &code[end..]);
        let _ = run(&mutated);
        let _ = run(&code[..at]);
    }
}

#[test]
fn deep_nesting_and_huge_expansions_are_refused_not_overflowed() {
    let deep = format!(
        "shader_type spatial;\nvoid fragment() {{ ROUGHNESS = {}1.0{}; }}",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    let _ = run(&deep);
    let blocks = format!(
        "shader_type spatial;\nvoid fragment() {{ {} }}",
        "{".repeat(5000) + &"}".repeat(5000)
    );
    let _ = run(&blocks);
    let chain = format!(
        "shader_type spatial;\nvoid fragment() {{ ROUGHNESS = 1.0{}; }}",
        " + 1.0".repeat(50_000)
    );
    let _ = run(&chain);
    let mut bomb = String::from("shader_type spatial;\n#define A0 1.0\n");
    for i in 1..40 {
        bomb.push_str(&format!("#define A{i} A{} + A{}\n", i - 1, i - 1));
    }
    bomb.push_str("void fragment() { ROUGHNESS = A39; }\n");
    let _ = run(&bomb);
    let recursive = "shader_type spatial;\n#include \"res://self.gdshaderinc\"\n";
    let _ = concordia_import_godot::shader::translate::translate(
        recursive,
        "res://t.gdshader",
        &|_| Some("#include \"res://self.gdshaderinc\"\n".to_owned()),
        &Default::default(),
    );
}
