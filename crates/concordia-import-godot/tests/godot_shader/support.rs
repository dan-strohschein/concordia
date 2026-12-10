//! Shared helpers: the fixture shaders and translating code with no includes.

use std::path::Path;

use concordia_import_godot::shader::translate::{
    Nearest, Note, NoteKind, Outcome, SlangShader, Translation, translate,
};

/// The fixture shaders' folder.
pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/shaders");

/// A fixture shader's code.
pub fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(format!("{name}.gdshader"))).unwrap()
}

/// Every fixture shader, by name, in order.
pub fn fixtures() -> Vec<(String, String)> {
    let mut names: Vec<String> = std::fs::read_dir(FIXTURES)
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            (p.extension()? == "gdshader").then(|| p.file_stem()?.to_str().map(str::to_owned))?
        })
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| (n.clone(), fixture(&n)))
        .collect()
}

/// `code` translated (includes come from `FIXTURES`).
pub fn run(code: &str) -> Translation {
    let load = |path: &str| {
        let name = path.trim_start_matches("res://");
        std::fs::read_to_string(Path::new(FIXTURES).join(name)).ok()
    };
    translate(code, "res://test.gdshader", &load, &Nearest::default())
}

/// `code`'s Slang, panicking with the outcome when it isn't translated.
pub fn slang(code: &str) -> (SlangShader, Vec<Note>) {
    let t = run(code);
    match t.outcome {
        Outcome::Slang(s) => (*s, t.notes),
        other => panic!("not translated: {other:?}\nnotes: {:#?}", t.notes),
    }
}

/// A shader with `body` as its `fragment()`, plus `extra` declarations.
pub fn fragment(extra: &str, body: &str) -> String {
    format!("shader_type spatial;\n{extra}\nvoid fragment() {{\n{body}\n}}\n")
}

/// The notes of `kind` about `feature`.
pub fn notes_of<'n>(notes: &'n [Note], kind: NoteKind, feature: &str) -> Vec<&'n Note> {
    notes
        .iter()
        .filter(|n| n.kind == kind && n.feature == feature)
        .collect()
}
