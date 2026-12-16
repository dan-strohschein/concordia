//! Source formats: each reads a source project into a document. Formats register with the
//! import module, so new ones (Godot 5.4, Unreal 5.11) plug in without editing callers.

use std::path::Path;

use crate::error::IxError;
use crate::license::{LicenseFinding, LicenseScan};
use crate::model::IxDocument;

/// A source format, e.g. `godot` or `unreal`.
pub trait IxFormat: Send + Sync {
    /// The name used by `import.*` and `concordia import <format>`.
    fn name(&self) -> &'static str;
    /// One line on what it reads.
    fn describe(&self) -> &'static str;
    /// Reads the project at `source` into a document (its own report included).
    fn read(&self, source: &Path) -> Result<IxDocument, IxError>;
    /// Reads `source` with the project's `[import.<name>]` settings (M21 21.42); a format that
    /// takes none refuses any.
    fn read_with(
        &self,
        source: &Path,
        settings: Option<&serde_json::Value>,
    ) -> Result<IxDocument, IxError> {
        match settings {
            None => self.read(source),
            Some(_) => Err(IxError::Option {
                option: "settings",
                problem: format!(
                    "the {0} format takes no [import.{0}] settings in concordia.toml",
                    self.name()
                ),
            }),
        }
    }
    /// Licence evidence in the project at `source` (none by default). Reads only; `scan` says
    /// which optional local caches the user opted into.
    fn license_evidence(
        &self,
        _source: &Path,
        _scan: &LicenseScan,
    ) -> Result<Vec<LicenseFinding>, IxError> {
        Ok(Vec::new())
    }
}

/// An interchange document itself: `interchange.json` or `interchange.ron` in a folder.
#[derive(Debug, Clone, Copy, Default)]
pub struct InterchangeFormat;

impl IxFormat for InterchangeFormat {
    fn name(&self) -> &'static str {
        "interchange"
    }

    fn describe(&self) -> &'static str {
        "an interchange v1 document: interchange.json or interchange.ron in the source folder"
    }

    fn read(&self, source: &Path) -> Result<IxDocument, IxError> {
        let read = |name: &str| -> Result<Option<String>, IxError> {
            let path = source.join(name);
            match std::fs::read_to_string(&path) {
                Ok(text) => Ok(Some(text)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(IxError::Source {
                    path: path.display().to_string(),
                    reason: e.to_string(),
                }),
            }
        };
        let loaded = match (read("interchange.json")?, read("interchange.ron")?) {
            (Some(json), _) => crate::load::from_json(&json)?,
            (None, Some(ron)) => crate::load::from_ron(&ron)?,
            (None, None) => {
                return Err(IxError::Source {
                    path: source.display().to_string(),
                    reason: "has neither interchange.json nor interchange.ron".into(),
                });
            }
        };
        Ok(loaded.document)
    }
}
