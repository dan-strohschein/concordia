//! `.vfx.ron` → `Effect`: the effect importer (M11 11.1b).
//!
//! An effect is imported only when it is valid against its modules ([`validate_with`]); the
//! artifact is the postcard-encoded [`Effect`] under [`AssetKind::VfxEffect`]. Registering it is
//! the `vfx` engine module's job (11.5).
//!
//! [`validate_with`]: crate::validate::validate_with
//! [`Effect`]: crate::Effect

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, decode, encode,
};

use crate::format::{Effect, ParamValue};
use crate::module::ModuleDescriptor;
use crate::module_import::ProjectModule;
use crate::validate::{
    ModuleResolver, NoAssetModules, VfxDiagnostic, read_effect, read_effect_with,
};

/// The effect importer: `*.vfx.ron`, version 4 (M21 21.94 added the rate's `jitter` to the
/// artifact), no settings, one main `VfxEffect` artifact.
///
/// Its dependencies ([`effect_assets`]) are the imported assets the effect names, so editing a
/// project module (or its `.slang`), a texture or a curve re-imports the effects using it.
/// `asset:` modules resolve from their imported artifacts, then through the resolver it is
/// built with ([`EffectImporter::default`] has none).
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
        4
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<crate::format::Effect as concordia_reflect::Reflect>::type_info()]
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["vfx.ron"]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::Value::Object(Default::default())
    }

    fn dependencies(&self, _path: &Path, bytes: &[u8]) -> Vec<AssetRef> {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| read_effect(text).ok())
            .map(|effect| effect_assets(&effect))
            .unwrap_or_default()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        };
        let text = std::str::from_utf8(input.bytes).map_err(|e| fail(e.to_string()))?;
        let modules = Imported {
            artifacts: input.dependencies,
            fallback: self.modules.as_ref(),
        };
        let effect =
            read_effect_with(text, &modules).map_err(|problems| fail(describe(&problems)))?;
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

/// Builds scripts' effects (M21 21.50): a description is read and checked as an effect file
/// with the built-in modules, and encoded as the importer encodes one.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptEffectBuilder;

impl concordia_assets::EffectBuilder for ScriptEffectBuilder {
    fn build(&self, description: &str) -> Result<Vec<u8>, String> {
        let effect = read_effect(description).map_err(|problems| describe(&problems))?;
        encode(&effect).map_err(|e| e.to_string())
    }
}

/// The imported assets an effect names: `asset:` modules, and `asset:` textures and curves in
/// module arguments, each once, in first-use order.
pub fn effect_assets(effect: &Effect) -> Vec<AssetRef> {
    let mut out: Vec<AssetRef> = Vec::new();
    let mut add = |text: &str| {
        if let Ok(reference @ AssetRef::Asset { .. }) = text.parse::<AssetRef>()
            && !out.contains(&reference)
        {
            out.push(reference);
        }
    };
    for emitter in effect.emitters.values() {
        for used in emitter.spawn_stack.iter().chain(&emitter.update_stack) {
            add(&used.module);
            for arg in used.args.values() {
                if let ParamValue::Texture(t) | ParamValue::Curve(t) = arg {
                    add(t);
                }
            }
        }
    }
    out
}

/// `asset:` modules from the import's dependency artifacts, else from `fallback`.
struct Imported<'a> {
    artifacts: &'a BTreeMap<AssetRef, Artifact>,
    fallback: &'a (dyn ModuleResolver + Send + Sync),
}

impl ModuleResolver for Imported<'_> {
    fn resolve_asset(&self, reference: &str) -> Result<Option<ModuleDescriptor>, String> {
        let found = reference
            .parse::<AssetRef>()
            .ok()
            .and_then(|r| self.artifacts.get(&r));
        match found {
            Some(a) if a.kind == AssetKind::VfxModule => decode::<ProjectModule>(&a.bytes)
                .map(|m| Some(m.descriptor))
                .map_err(|e| e.to_string()),
            Some(a) => Err(format!("{reference} is a {:?}, not a VFX module", a.kind)),
            None => self.fallback.resolve_asset(reference),
        }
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
