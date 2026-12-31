//! A game's code in the pack (M19 19.5): each WASM module precompiled for the player's engine
//! configuration, and an index of the native code the player must have linked in.

use std::collections::{BTreeMap, BTreeSet};

use concordia_evolve::PluginId;
use concordia_script_wasm::PrecompiledWasm;
use serde::{Deserialize, Serialize};

use crate::error::PackageError;
use crate::pack::PackSet;

/// Where precompiled `[[scripts.module]]`s live in a pack, by their manifest path.
pub const SCRIPT_PREFIX: &str = "script/";
/// Where precompiled plugins live in a pack, by id.
pub const PLUGIN_PREFIX: &str = "plugin/";
/// The entry listing the native code a player must link ([`CodeIndex`]).
pub const CODE_INDEX: &str = "code.index";

/// The native code a package needs from its player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeIndex {
    /// Native modules by their `[[scripts.module]] path`, with their fingerprints.
    pub native: BTreeMap<String, String>,
    /// Native plugins' ids.
    pub plugins: BTreeSet<String>,
}

/// A package's code, ready for the player's script and plugin hosts.
#[derive(Debug, Clone, Default)]
pub struct PackedCode {
    /// What the player must link.
    pub index: CodeIndex,
    /// Precompiled gameplay modules by manifest path.
    pub scripts: BTreeMap<String, PrecompiledWasm>,
    /// Precompiled plugins by id.
    pub plugins: BTreeMap<PluginId, PrecompiledWasm>,
}

impl PackedCode {
    /// Reads `set`'s code (none in a package without any).
    pub fn read(set: &PackSet) -> Result<Self, PackageError> {
        let mut code = Self::default();
        if let Some(bytes) = set.get(CODE_INDEX)? {
            code.index = serde_json::from_slice(&bytes)
                .map_err(|e| PackageError::Code(format!("{CODE_INDEX}: {e}")))?;
        }
        for name in set.names() {
            if let Some(path) = name.strip_prefix(SCRIPT_PREFIX) {
                let module = precompiled(set, &name)?;
                code.scripts.insert(path.to_owned(), module);
            } else if let Some(id) = name.strip_prefix(PLUGIN_PREFIX) {
                let id =
                    PluginId::new(id).map_err(|e| PackageError::Code(format!("{name}: {e}")))?;
                code.plugins.insert(id, precompiled(set, &name)?);
            }
        }
        Ok(code)
    }
}

/// The precompiled module in entry `name`.
fn precompiled(set: &PackSet, name: &str) -> Result<PrecompiledWasm, PackageError> {
    let bytes = set
        .get(name)?
        .ok_or_else(|| PackageError::Code(format!("{name} vanished while reading")))?;
    // SAFETY: only `CodeContributor` (`cook::code`) writes these entries, from `WasmBackend::precompile`, and
    // `PackSet::get` checked the bytes against their BLAKE3 hash. The pack is trusted like the
    // player binary beside it.
    unsafe { PrecompiledWasm::from_trusted(&bytes) }
        .map_err(|e| PackageError::Code(format!("{name}: {e}")))
}
