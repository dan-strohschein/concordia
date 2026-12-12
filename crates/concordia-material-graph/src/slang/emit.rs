//! A Slang material's generated module: the same layout `emit_slang` writes for a graph
//! (`SHADER_DRIVES`, `shader_run`, `SHADER_WPO_BOUND`, `shader_wpo`), with the material's own code
//! pasted in under `#line` so the compiler's errors name its file and lines.

use std::fmt::Write;

use crate::emit::{header, slang_type, widen};
use crate::program::ShaderProgram;
use crate::stage::Stage;

use super::bind::SlangPart;

/// The function a Slang material defines to fill its pixel drives.
pub const PIXEL_FUNCTION: &str = "material_pixel";

/// The function a Slang material defines to offset its vertices (World Position Offset).
pub const VERTEX_FUNCTION: &str = "material_vertex";

/// The function a Slang material defines for its light drives (M21 21.16).
pub const LIGHT_FUNCTION: &str = "material_light";

/// The `MaterialDrives` field of drive `target` (`surface.base_color` → `surface_base_color`).
pub fn drive_field(target: &str) -> String {
    target.replace('.', "_")
}

/// The generated module of a program whose GPU code is `part`.
pub(crate) fn emit_material(program: &ShaderProgram, part: &SlangPart) -> String {
    let mut out = header(program, &format!("from the Slang material `{}`", part.file));
    params(&mut out, part);
    drives(&mut out, program);
    light_drives(&mut out, program);
    reader(&mut out, part);
    let _ = writeln!(out, "#line 1 \"{}\"", part.file.replace('"', "'"));
    out.push_str(&part.code);
    if !part.code.ends_with('\n') {
        out.push('\n');
    }
    let next = out.matches('\n').count() + 2;
    let _ = writeln!(out, "#line {next} \"shader_graph.slang\"\n");
    run(&mut out, program);
    if program.vertex_drive().is_some() {
        wpo(&mut out, program);
    }
    if program.lights() {
        light(&mut out, program);
    }
    out
}

/// `MaterialParams`: one field per parameter, in name order.
fn params(out: &mut String, part: &SlangPart) {
    out.push_str("// The material's parameters (its header's), read from its rows.\n");
    out.push_str("struct MaterialParams\n{\n");
    for p in &part.params {
        let _ = writeln!(out, "    {} {};", p.value.slang_type(), p.name);
    }
    out.push_str("};\n\n");
}

/// `MaterialDrives`: one field per pixel drive, at its target's width.
fn drives(out: &mut String, program: &ShaderProgram) {
    out.push_str("// The pixel drives the material declares, as `<node>_<field>`.\n");
    out.push_str("struct MaterialDrives\n{\n");
    for d in pixel_drives(program) {
        let _ = writeln!(
            out,
            "    {} {};",
            slang_type(d.width),
            drive_field(&d.target)
        );
    }
    out.push_str("};\n\n");
}

/// `LightDrives`: the light drives the material declares (M21 21.16; none: no struct).
fn light_drives(out: &mut String, program: &ShaderProgram) {
    if !program.lights() {
        return;
    }
    out.push_str(
        "// The light drives the material declares, as `light_<field>`.\nstruct LightDrives\n{\n",
    );
    for d in program.light_drives().into_iter().flatten() {
        let _ = writeln!(
            out,
            "    float3 {};",
            drive_field(&program.drives()[d].target)
        );
    }
    out.push_str("};\n\n");
}

/// `material_params`: each parameter from its slot or its texture index.
fn reader(out: &mut String, part: &SlangPart) {
    out.push_str(
        "MaterialParams material_params<D : IShaderData>(ShaderCx<D> cx)\n{\n    MaterialParams p;\n",
    );
    for p in &part.params {
        let value = match p.value.slot() {
            Some(_) => format!("cx.d.slot({}){}", p.index, narrow(p.value.slang_type())),
            None => format!("{}u", p.index),
        };
        let _ = writeln!(out, "    p.{} = {value};", p.name);
    }
    out.push_str("    return p;\n}\n\n");
}

/// The swizzle reading a parameter's type from a `float4` slot.
fn narrow(ty: &str) -> &'static str {
    match ty {
        "float" => ".x",
        "float2" => ".xy",
        "float3" => ".xyz",
        _ => "",
    }
}

/// `shader_run`: the material's pixel function into named drives, then the drive array.
fn run(out: &mut String, program: &ShaderProgram) {
    out.push_str(
        "void shader_run<D : IShaderData>(ShaderCx<D> cx, out float4 drives[SHADER_DRIVE_SLOTS])\n{\n",
    );
    out.push_str("    MaterialDrives o = {};\n");
    if pixel_drives(program).next().is_some() {
        let _ = writeln!(out, "    {PIXEL_FUNCTION}(cx, material_params(cx), o);");
    }
    if program.drives().is_empty() {
        out.push_str("    drives[0] = float4(0.0);\n");
    }
    for (i, d) in program.drives().iter().enumerate() {
        let value = match Stage::of(&d.target) {
            Stage::Vertex | Stage::Light => "float4(0.0)".to_owned(),
            Stage::Pixel => widen(&format!("o.{}", drive_field(&d.target)), d.width, d.width),
        };
        let _ = writeln!(out, "    // {}\n    drives[{i}] = {value};", d.target);
    }
    out.push_str("}\n");
}

/// `shader_wpo`: the material's vertex function, clamped to the bound after the slots.
fn wpo(out: &mut String, program: &ShaderProgram) {
    let _ = writeln!(
        out,
        "\nstatic const uint SHADER_WPO_BOUND = {};\n",
        program.slots().len()
    );
    out.push_str("float3 shader_wpo<D : IShaderData>(ShaderCx<D> cx)\n{\n");
    let _ = writeln!(
        out,
        "    return sg_clamp_length({VERTEX_FUNCTION}(cx, material_params(cx)), cx.d.slot(SHADER_WPO_BOUND).x);"
    );
    out.push_str("}\n");
}

/// `shader_light`: the material's light function into its light drives (M21 21.16).
fn light(out: &mut String, program: &ShaderProgram) {
    out.push_str(crate::emit::LIGHT_HEAD);
    out.push_str("    LightDrives o = {};\n");
    let _ = writeln!(out, "    {LIGHT_FUNCTION}(cx, material_params(cx), li, o);");
    for (name, d) in ["diffuse", "specular"].iter().zip(program.light_drives()) {
        let value = d.map_or("float3(0.0)".to_owned(), |d| {
            format!("o.{}", drive_field(&program.drives()[d].target))
        });
        let _ = writeln!(out, "    {name} = {value};");
    }
    out.push_str("}\n");
}

/// The drives that run per pixel.
fn pixel_drives(program: &ShaderProgram) -> impl Iterator<Item = &crate::program::Drive> {
    program
        .drives()
        .iter()
        .filter(|d| Stage::of(&d.target) == Stage::Pixel)
}
