//! Binary fixture assets from `concordia-gen`'s procedural providers (`mesh`, `texture`, `sfx`),
//! shared by the generated samples: the Godot sample (M5 5.3) and the synthetic Unreal bundle
//! (M5 5.10). They call the same `generate` that `gen.run` calls, without a Concordia project.

use std::path::Path;

use concordia_gen::{GenContext, ProviderRegistry};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One asset to generate: where it goes, the provider, the request and the seed.
#[derive(Debug, Clone, PartialEq)]
pub struct GenAsset {
    /// Path relative to the output folder.
    pub path: String,
    /// The provider (`mesh`, `texture` or `sfx`).
    pub provider: &'static str,
    /// The provider's request.
    pub request: Value,
    /// The seed.
    pub seed: u64,
}

/// One generated file: where it is and what made it (its licence provenance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GeneratedFile {
    /// Path relative to the output folder.
    pub path: String,
    /// What made it (a generator script, or `concordia-gen <provider> <request>`).
    pub source: String,
}

/// Generates `assets` under `dir`; one entry per file, in the order given.
pub fn write_provider_assets(
    dir: &Path,
    assets: &[GenAsset],
) -> Result<Vec<GeneratedFile>, String> {
    let registry = ProviderRegistry::procedural();
    let mut out = Vec::with_capacity(assets.len());
    for asset in assets {
        let provider = registry
            .get(asset.provider)
            .ok_or_else(|| format!("no concordia-gen provider {}", asset.provider))?;
        let made = provider
            .generate(&asset.request, asset.seed, &GenContext::new(dir))
            .map_err(|e| format!("{}: {e}", asset.path))?;
        write_file(dir, &asset.path, &made.bytes)?;
        out.push(GeneratedFile {
            source: format!("concordia-gen {} {}", asset.provider, asset.request),
            path: asset.path.clone(),
        });
    }
    Ok(out)
}

/// Writes `bytes` to `dir/relative`, creating its folder.
pub fn write_file(dir: &Path, relative: &str, bytes: &[u8]) -> Result<(), String> {
    if relative.is_empty() || Path::new(relative).is_absolute() {
        return Err(format!("{relative:?} is not a relative path"));
    }
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("{relative}: {e}"))
}
