//! A Metal mesh function's output size (M21 21.102): Metal refuses a mesh pipeline whose
//! `metal::mesh<V, P, NV, NP, _>` outputs exceed [`METAL_MAX_MESH_BYTES`], counted as
//! `NV · sizeof(V) + NP · sizeof(P)` in MSL's struct layout (indices aren't counted; measured on
//! an Apple M3 Pro: 128 vertices of a 272-byte `V` and no `P` was refused as 34816 bytes).

use crate::error::ShaderError;

/// The most output a Metal mesh function may declare, in bytes.
pub const METAL_MAX_MESH_BYTES: usize = 32768;

/// The output bytes of the mesh function declared in `msl` (Slang's MSL for one mesh entry).
pub fn metal_mesh_bytes(msl: &str) -> Result<usize, ShaderError> {
    let bad = |why: String| ShaderError::Reflection(format!("metal mesh size: {why}"));
    let start = msl
        .find("metal::mesh<")
        .ok_or_else(|| bad("no metal::mesh<...> parameter".into()))?;
    let args = &msl[start + "metal::mesh<".len()..];
    let args = &args[..args
        .find('>')
        .ok_or_else(|| bad("unclosed metal::mesh<".into()))?];
    let parts: Vec<&str> = args.split(',').map(str::trim).collect();
    let [vertex, primitive, nv, np, ..] = parts.as_slice() else {
        return Err(bad(format!("metal::mesh<{args}> has under four arguments")));
    };
    let vertices = count(nv).ok_or_else(|| bad(format!("vertex count {nv}")))?;
    let primitives = count(np).ok_or_else(|| bad(format!("primitive count {np}")))?;
    let primitive_bytes = match *primitive {
        "void" => 0,
        p => struct_size(msl, p).map_err(bad)?,
    };
    Ok(vertices * struct_size(msl, vertex).map_err(bad)? + primitives * primitive_bytes)
}

/// A count spelled `128` or `int(128)`.
fn count(s: &str) -> Option<usize> {
    s.trim_start_matches("int(")
        .trim_end_matches(')')
        .trim()
        .parse()
        .ok()
}

/// `name`'s size in MSL: fields at their alignment, the whole rounded to the largest.
fn struct_size(msl: &str, name: &str) -> Result<usize, String> {
    let head = format!("struct {name}\n");
    let body = msl
        .find(&head)
        .or_else(|| msl.find(&format!("struct {name} ")))
        .map(|at| &msl[at..])
        .and_then(|s| Some(&s[s.find('{')? + 1..s.find("};")?]))
        .ok_or_else(|| format!("struct {name} isn't in the MSL"))?;
    let (mut size, mut align) = (0usize, 1usize);
    for field in body.split(';').map(str::trim).filter(|f| !f.is_empty()) {
        let (bytes, a) = field_size(field)?;
        size = size.next_multiple_of(a) + bytes;
        align = align.max(a);
    }
    Ok(size.next_multiple_of(align))
}

/// A field's (size, alignment): a scalar or vector of 1 to 4, optionally an array.
fn field_size(field: &str) -> Result<(usize, usize), String> {
    // Without its interpolation (`[[flat]]`, `[[centroid_perspective]]`).
    let field = match field.strip_prefix("[[").and_then(|f| f.split_once("]]")) {
        Some((_, rest)) => rest.trim(),
        None => field,
    };
    let ty = field.split_whitespace().next().unwrap_or_default();
    let (scalar, n) = match ty.find(|c: char| c.is_ascii_digit()) {
        Some(i) => (&ty[..i], ty[i..].parse::<usize>().ok()),
        None => (ty, Some(1)),
    };
    let width = match scalar {
        "float" | "int" | "uint" => 4,
        "half" | "short" | "ushort" => 2,
        "bool" | "char" | "uchar" => 1,
        _ => return Err(format!("field {field:?} isn't a scalar or vector")),
    };
    let n = n
        .filter(|n| (1..=4).contains(n))
        .ok_or_else(|| format!("field {field:?} has a vector width other than 1 to 4"))?;
    let lanes = if n == 3 { 4 } else { n };
    let element = width * lanes;
    let name = field.split_whitespace().nth(1).unwrap_or_default();
    let array = match name.split_once('[') {
        Some((_, rest)) => rest
            .trim_end_matches(']')
            .parse::<usize>()
            .map_err(|_| format!("field {field:?} has an unreadable array length"))?,
        None => 1,
    };
    Ok((element * array, element))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MSL: &str = "struct V_0\n{\n    float4 position_0 [[position]];\n    float3 world_0 [[user(WORLD)]];\n    [[flat]] uint a_0 [[user(A)]];\n    float4 c_0 [[user(C)]];\n    [[flat]] uint2 ids_0 [[user(IDS)]];\n};\n\nstruct P_0\n{\n    [[flat]] uint id_0 [[user(ID)]];\n};\n";

    /// `float3` takes 16 bytes and a lone `uint` before a `float4` pads to 16.
    #[test]
    fn fields_take_msl_alignment() {
        let msl = format!(
            "{MSL}[[mesh]] void m(metal::mesh<V_0, void, int(128), int(64), metal::topology::triangle> o)"
        );
        // 16 + 16 + 4 (pad 12) + 16 + 8 = 72, rounded to 80.
        assert_eq!(metal_mesh_bytes(&msl).unwrap(), 128 * 80);
    }

    #[test]
    fn primitive_data_counts() {
        let msl = format!(
            "{MSL}[[mesh]] void m(metal::mesh<V_0, P_0, 3, 1, metal::topology::triangle> o)"
        );
        assert_eq!(metal_mesh_bytes(&msl).unwrap(), 3 * 80 + 4);
    }

    #[test]
    fn a_module_without_a_mesh_function_is_an_error() {
        assert!(metal_mesh_bytes(MSL).is_err());
    }
}
