//! Refuses SPIR-V that declares a capability the Vulkan device never enables (8- and 16-bit
//! types and storage), so it fails at compile time on every device, not only under validation.

use std::path::Path;

use crate::ShaderError;

/// `OpCapability`'s opcode.
const OP_CAPABILITY: u32 = 17;

/// Capabilities `concordia-rhi-vulkan` doesn't enable, with their SPIR-V names.
const UNENABLED: [(u32, &str); 7] = [
    (9, "Float16"),
    (22, "Int16"),
    (39, "Int8"),
    (4433, "StorageBuffer16BitAccess"),
    (4434, "UniformAndStorageBuffer16BitAccess"),
    (4435, "StoragePushConstant16"),
    (4436, "StorageInputOutput16"),
];

/// Errors on the first capability in `words` the device doesn't enable, naming it and `path`.
pub(crate) fn refuse_unenabled(words: &[u32], path: &Path) -> Result<(), ShaderError> {
    let mut i = 5;
    while i < words.len() {
        let (count, op) = ((words[i] >> 16) as usize, words[i] & 0xffff);
        if op == OP_CAPABILITY
            && let Some(&(_, name)) = words
                .get(i + 1)
                .and_then(|c| UNENABLED.iter().find(|(id, _)| id == c))
        {
            return Err(ShaderError::Capability {
                path: path.to_path_buf(),
                capability: name.into(),
            });
        }
        i += count.max(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(caps: &[u32]) -> Vec<u32> {
        let mut w = vec![0x0723_0203, 0x0001_0500, 0, 1, 0];
        w.extend(caps.iter().flat_map(|c| [(2 << 16) | OP_CAPABILITY, *c]));
        w
    }

    #[test]
    fn a_16_bit_capability_is_refused_by_name_and_shader() {
        let err = refuse_unenabled(&module(&[1, 22]), Path::new("tonemap.slang")).unwrap_err();
        assert_eq!(
            err,
            ShaderError::Capability {
                path: "tonemap.slang".into(),
                capability: "Int16".into()
            }
        );
        assert!(err.to_string().contains("Int16"), "{err}");
    }

    #[test]
    fn enabled_capabilities_pass() {
        // Shader, Int64.
        assert_eq!(
            refuse_unenabled(&module(&[1, 11]), Path::new("a.slang")),
            Ok(())
        );
    }
}
