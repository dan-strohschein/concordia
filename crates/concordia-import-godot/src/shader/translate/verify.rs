//! Verification: a translated module goes through the Slang material's own checks (its header,
//! drives, entry points, the vertex stage's rules and imports) and binds to its stand-in exactly
//! as an imported material will, so a translation that would fail to import never leaves here.
//! A stand-in that doesn't bind is replaced by constants; anything else leaves the shader
//! untranslated with the problems.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{Material, MaterialNode, Slab, SlangMaterial, read_slang_module};

use super::module::SLAB;
use super::notes::Unsupported;
use super::stand_in::{self, Nearest};
use super::{Outcome, SlangShader};

/// The name problems are reported against.
const FILE: &str = "translated.slang";

/// Checks a built translation.
pub fn verify(outcome: Outcome) -> Result<Outcome, Unsupported> {
    let Outcome::Slang(mut shader) = outcome else {
        return Ok(outcome);
    };
    if let Err(first) = check(&shader) {
        let (graph, stand_in) =
            stand_in::constants(&shader.header.drives, &Nearest::default(), &first);
        shader.graph = graph;
        shader.stand_in = stand_in;
        check(&shader).map_err(|e| {
            Unsupported::new(
                Default::default(),
                "translation",
                format!("the translated Slang fails its material checks: {e}"),
            )
        })?;
    }
    Ok(Outcome::Slang(shader))
}

/// Problems with the module or its stand-in, joined.
fn check(shader: &SlangShader) -> Result<(), String> {
    let module = read_slang_module(Path::new(FILE), &shader.code).map_err(|p| p.to_string())?;
    let mut material = Material {
        nodes: BTreeMap::from([(SLAB.to_owned(), MaterialNode::Slab(Slab::default()))]),
        root: SLAB.to_owned(),
        ..Material::default()
    };
    let problems = module.check(&material.shader_targets());
    if !problems.is_empty() {
        let text: Vec<String> = problems.iter().map(ToString::to_string).collect();
        return Err(text.join("; "));
    }
    material.shader = Some(shader.graph.clone());
    material.slang = Some(SlangMaterial {
        file: FILE.to_owned(),
        parameters: BTreeMap::new(),
        stand_in: shader.stand_in.clone(),
        module: Some(module),
    });
    material.validate().map_err(|e| e.to_string())
}
