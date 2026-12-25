//! A check on Slang's MSL that Apple's compiler would refuse (M21 21.120): `[[stage_in]]` on a
//! pointer parameter. Slang emits one when a fragment entry has an `out` parameter (it keeps the
//! entry's body as a helper taking its inputs by pointer); Metal then fails with "type '... *' is
//! not valid for attribute 'stage_in'".

use crate::error::ShaderError;

const STAGE_IN: &str = "[[stage_in]]";

/// Fails when `msl` puts `[[stage_in]]` on a pointer parameter, naming each such parameter.
pub fn check_metal_stage_in(msl: &str) -> Result<(), ShaderError> {
    let bad: Vec<&str> = msl
        .match_indices(STAGE_IN)
        .map(|(at, _)| parameter_before(&msl[..at]))
        .filter(|p| p.contains('*'))
        .collect();
    match bad.is_empty() {
        true => Ok(()),
        false => Err(ShaderError::Reflection(format!(
            "metal stage_in on a pointer: {}",
            bad.join("; ")
        ))),
    }
}

/// The parameter text that ends `head`: back to the nearest `(` or `,`.
fn parameter_before(head: &str) -> &str {
    let start = head.rfind(['(', ',']).map_or(0, |i| i + 1);
    head[start..].trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_struct_taken_by_value_passes() {
        let msl = "[[fragment]] R f(pixelInput_0 _S1 [[stage_in]], float4 p [[position]])";
        check_metal_stage_in(msl).unwrap();
    }

    #[test]
    fn a_pointer_fails_and_is_named() {
        let msl = "void f_0(int a, const In_0 thread* i_3 [[stage_in]], float thread* d_0)";
        let err = check_metal_stage_in(msl).unwrap_err().to_string();
        assert!(err.contains("const In_0 thread* i_3"), "{err}");
    }

    #[test]
    fn msl_without_stage_in_passes() {
        check_metal_stage_in("kernel void k(uint3 id [[thread_position_in_grid]])").unwrap();
    }
}
