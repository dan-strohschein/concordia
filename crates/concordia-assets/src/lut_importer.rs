//! `.cube` → `LutData` (M16 16.3a): a 3D colour LUT as derived data, RGBA16F texels ready to
//! upload as a 3D texture.

use crate::cube::parse_cube;
use crate::error::AssetError;
use crate::importer::{Artifact, AssetKind, ImportInput, ImportOutput, Importer, encode};

/// The `.cube` 3D LUT importer.
#[derive(Debug, Clone, Copy, Default)]
pub struct LutImporter;

impl Importer for LutImporter {
    fn name(&self) -> &'static str {
        "lut"
    }

    fn version(&self) -> u32 {
        1
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<crate::lut::LutData as concordia_reflect::Reflect>::type_info()]
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["cube"]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::Value::Object(Default::default())
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        };
        let text = std::str::from_utf8(input.bytes).map_err(|e| fail(e.to_string()))?;
        let lut = parse_cube(text).map_err(|e| fail(e.to_string()))?;
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::Lut,
                bytes: encode(&lut)?,
            },
        );
        Ok(output)
    }
}
