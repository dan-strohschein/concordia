//! `.vfx.ron` → `Effect`: the effect importer (M11 11.1b).
//!
//! An effect is imported only when it is valid against its modules ([`validate_with`]); the
//! artifact is the postcard-encoded [`Effect`] under [`AssetKind::VfxEffect`]. Registering it is
//! the `vfx` engine module's job (11.5).
//!
//! [`validate_with`]: crate::validate::validate_with
//! [`Effect`]: crate::Effect

use std::fmt;
use std::sync::Arc;

use concordia_assets::{
    Artifact, AssetError, AssetKind, ImportInput, ImportOutput, Importer, encode,
};

use crate::validate::{ModuleResolver, NoAssetModules, VfxDiagnostic, read_effect_with};

/// The effect importer: `*.vfx.ron`, version 1, no settings, one main `VfxEffect` artifact.
///
/// `asset:` modules resolve through the resolver it is built with ([`EffectImporter::default`]
/// resolves none). The import key covers the effect's text only, so a module asset that
/// changes doesn't re-import the effects using it yet.
#[derive(Clone)]
pub struct EffectImporter {
    modules: Arc<dyn ModuleResolver + Send + Sync>,
}

impl EffectImporter {
    /// An importer resolving `asset:` modules through `modules`.
    pub fn new(modules: Arc<dyn ModuleResolver + Send + Sync>) -> Self {
        Self { modules }
    }
}

impl Default for EffectImporter {
    fn default() -> Self {
        Self::new(Arc::new(NoAssetModules))
    }
}

impl fmt::Debug for EffectImporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EffectImporter").finish_non_exhaustive()
    }
}

impl Importer for EffectImporter {
    fn name(&self) -> &'static str {
        "vfx"
    }

    fn version(&self) -> u32 {
        1
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["vfx.ron"]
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
        let effect = read_effect_with(text, self.modules.as_ref())
            .map_err(|problems| fail(describe(&problems)))?;
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::VfxEffect,
                bytes: encode(&effect)?,
            },
        );
        Ok(output)
    }
}

/// One line per diagnostic: `path: message (suggestion)`.
fn describe(problems: &[VfxDiagnostic]) -> String {
    let lines: Vec<String> = problems
        .iter()
        .map(|p| {
            let at = if p.path.is_empty() { "/" } else { &p.path };
            match &p.suggestion {
                Some(fix) => format!("{at}: {} ({fix})", p.message),
                None => format!("{at}: {}", p.message),
            }
        })
        .collect();
    format!("{} problem(s):\n{}", problems.len(), lines.join("\n"))
}
