//! Verification: a translated module goes through the Slang material's own checks (its header,
//! drives, entry points, the vertex stage's rules and imports) and binds to its stand-in exactly
//! as an imported material will, so a translation that would fail to import never leaves here.
//! A stand-in that doesn't bind is replaced by constants; anything else leaves the shader
//! untranslated with the problems. Before checking, the stand-in is made to declare every
//! per-instance input the code reads, and the code is given their block rows (M21 21.10).

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{
    AlphaMode, LightModel, Material, MaterialNode, Slab, SlangMaterial, read_slang_module,
};

use super::lower::instance_row;
use super::module::{ROWS_BEGIN, ROWS_END, SLAB};
use super::notes::Unsupported;
use super::stand_in::{self, Nearest};
use super::{AlphaUse, Outcome, SlangShader};

/// The name problems are reported against.
const FILE: &str = "translated.slang";

/// Checks a built translation.
pub fn verify(outcome: Outcome) -> Result<Outcome, Unsupported> {
    let Outcome::Slang(mut shader) = outcome else {
        return Ok(outcome);
    };
    if let Err(first) = settle(&mut shader).and_then(|()| check(&shader)) {
        let (graph, stand_in) =
            stand_in::constants(&shader.header.drives, &Nearest::default(), &first);
        shader.graph = graph;
        shader.stand_in = stand_in;
        settle(&mut shader)
            .and_then(|()| check(&shader))
            .map_err(|e| {
                Unsupported::new(
                    Default::default(),
                    "translation",
                    format!("the translated Slang fails its material checks: {e}"),
                )
            })?;
    }
    Ok(Outcome::Slang(shader))
}

/// Anchors the per-instance inputs the code reads in the stand-in and writes their rows (the
/// program's, which the renderer allocates the block by) into the code.
fn settle(shader: &mut SlangShader) -> Result<(), String> {
    if shader.instance.is_empty() && !shader.instance_custom {
        return Ok(());
    }
    stand_in::anchor(&mut shader.graph, &shader.instance, shader.instance_custom);
    if shader.instance.is_empty() {
        return Ok(());
    }
    let program = slab_material(Some(shader.graph.clone()))
        .shader_program()
        .map_err(|e| e.to_string())?
        .ok_or("the stand-in compiled to nothing")?;
    let mut rows = String::new();
    for (name, _) in &shader.instance {
        let row = program
            .instance_param(name)
            .ok_or_else(|| format!("the stand-in doesn't declare per-instance {name:?}"))?
            .row;
        rows.push_str(&format!(
            "static const uint {} = {row}u;\n",
            instance_row(name)
        ));
    }
    let start = shader.code.find(ROWS_BEGIN).ok_or("no block-row section")? + ROWS_BEGIN.len();
    let end = start
        + shader.code[start..]
            .find(ROWS_END)
            .ok_or("no block-row section")?;
    shader.code.replace_range(start..end, &rows);
    Ok(())
}

/// A one-slab material with `shader` as its graph (custom-lit by it when it drives the light
/// targets, as interchange lowers it).
fn slab_material(shader: Option<concordia_material_graph::ShaderGraph>) -> Material {
    let targets = shader.iter().flat_map(|g| g.drives.keys());
    let slab = Slab {
        light: LightModel::by_function(targets.map(String::as_str)),
        ..Slab::default()
    };
    Material {
        nodes: BTreeMap::from([(SLAB.to_owned(), MaterialNode::Slab(slab))]),
        root: SLAB.to_owned(),
        shader,
        ..Material::default()
    }
}

/// The alpha mode an import gives a translation that uses alpha so (`shader_material::slab`).
fn alpha_mode(alpha: AlphaUse) -> AlphaMode {
    match alpha {
        AlphaUse::Opaque => AlphaMode::Opaque,
        AlphaUse::Blend => AlphaMode::Blend,
        AlphaUse::Mask => AlphaMode::Mask { cutoff: 0.5 },
    }
}

/// Problems with the module or its stand-in, joined.
fn check(shader: &SlangShader) -> Result<(), String> {
    material(shader).map(|_| ())
}

/// The one-slab material the translation becomes, checked as an import checks it.
pub(super) fn material(shader: &SlangShader) -> Result<Material, String> {
    let module = read_slang_module(Path::new(FILE), &shader.code).map_err(|p| p.to_string())?;
    let mut material = slab_material(Some(shader.graph.clone()));
    material.alpha_mode = alpha_mode(shader.alpha);
    material.domain = shader.domain;
    // Godot's 2D canvas reads and writes the tonemapped screen (M21 21.86).
    if shader.domain == concordia_assets::MaterialDomain::PostProcess {
        material.blendable_location = concordia_assets::BlendableLocation::AfterTonemapping;
    }
    let problems = module.check(&material.shader_targets());
    if !problems.is_empty() {
        let text: Vec<String> = problems.iter().map(ToString::to_string).collect();
        return Err(text.join("; "));
    }
    material.slang = Some(SlangMaterial {
        file: FILE.to_owned(),
        parameters: BTreeMap::new(),
        stand_in: shader.stand_in.clone(),
        module: Some(module),
    });
    material.validate().map_err(|e| e.to_string())?;
    Ok(material)
}
