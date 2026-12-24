//! `.animgraph.ron` → `AnimGraph`: animation graphs as canonical text, read and validated by
//! `read_animgraph` (M2 phase 2.4.3).

use crate::anim_graph::read_animgraph;
use crate::error::AssetError;
use crate::importer::{Artifact, AssetKind, ImportInput, ImportOutput, Importer, encode};

/// The animation graph importer.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnimGraphImporter;

impl Importer for AnimGraphImporter {
    fn name(&self) -> &'static str {
        "animgraph"
    }

    /// 4: graphs gained `layout` (M20 20.10); 3: one-shots gained `reference` (M5 5.5); 2:
    /// `.animgraph.ron` version 2 (ADR-0281). Cached older imports re-import.
    fn version(&self) -> u32 {
        5
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<crate::anim_graph::AnimGraph as concordia_reflect::Reflect>::type_info()]
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["animgraph.ron"]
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
        let graph = read_animgraph(text).map_err(|e| fail(e.to_string()))?;
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::AnimGraph,
                bytes: encode(&graph)?,
            },
        );
        Ok(output)
    }
}
