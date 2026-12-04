//! The `unreal` import format: an `.ixbundle` folder → an interchange document.

use std::path::Path;
use std::sync::Arc;

use concordia_import_model::OutlineReader;
use concordia_interchange::{IxDocument, IxError, IxFormat};

use crate::bundle::Bundle;

/// Reads Unreal bundles for `import.*` and `concordia import unreal`.
#[derive(Clone)]
pub struct UnrealFormat {
    outlines: Vec<Arc<dyn OutlineReader>>,
}

impl std::fmt::Debug for UnrealFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnrealFormat")
            .field("outlines", &self.outlines.len())
            .finish()
    }
}

impl UnrealFormat {
    /// The format; `outlines` read the bundle's GLBs (mesh and material sub-asset names).
    pub fn new(outlines: Vec<Arc<dyn OutlineReader>>) -> Self {
        Self { outlines }
    }

    /// Maps an opened bundle.
    pub fn map(&self, bundle: &Bundle) -> Result<IxDocument, IxError> {
        let _ = (bundle, &self.outlines);
        Err(IxError::Invalid {
            at: "unreal".into(),
            problem: "not implemented".into(),
        })
    }
}

impl IxFormat for UnrealFormat {
    fn name(&self) -> &'static str {
        "unreal"
    }

    fn describe(&self) -> &'static str {
        "an Unreal Engine bundle (.ixbundle) written by the ConcordiaExporter plugin"
    }

    fn read(&self, source: &Path) -> Result<IxDocument, IxError> {
        let bundle = Bundle::open(source)?;
        self.map(&bundle)
    }
}
