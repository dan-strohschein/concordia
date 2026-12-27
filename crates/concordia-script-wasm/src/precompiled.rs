//! Components compiled ahead of time for a packaged game (M19 19.5): the packager precompiles
//! each module with [`WasmBackend::portable`], and the player loads the result without compiling.
//!
//! An artifact names the engine configuration it was compiled for, so one from another engine is
//! an error that says so. Wasmtime also checks the artifact's own header (its version, target,
//! settings and the CPU features it needs) before using it.

use std::sync::Arc;

use concordia_script::ScriptError;
use target_lexicon::Triple;
use wasmtime::component::Component;

use crate::{WASMTIME_VERSION, WasmBackend, WasmConfig, WasmModule};

/// Starts every artifact; the last byte is the format's version.
const MAGIC: &[u8; 8] = b"CNCWASM\x01";

/// The length of a BLAKE3 hash.
const HASH_LEN: usize = 32;

/// The engine configuration an artifact needs: the Wasmtime version, the target and the settings
/// that change the code.
fn configuration(config: &WasmConfig) -> String {
    format!(
        "wasmtime {WASMTIME_VERSION}, {}, fuel {}, NaN canonicalization {}",
        Triple::host(),
        on(config.fuel.is_some()),
        on(config.nan_canonicalization)
    )
}

fn on(setting: bool) -> &'static str {
    if setting { "on" } else { "off" }
}

/// One precompiled component whose bytes are vouched for.
#[derive(Clone)]
pub struct PrecompiledWasm {
    /// BLAKE3 of the WASM it was compiled from, as hex.
    hash: String,
    configuration: String,
    code: Arc<[u8]>,
}

impl std::fmt::Debug for PrecompiledWasm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrecompiledWasm")
            .field("hash", &self.hash)
            .field("configuration", &self.configuration)
            .field("bytes", &self.code.len())
            .finish()
    }
}

impl PrecompiledWasm {
    /// Reads an artifact [`WasmBackend::precompile`] wrote.
    ///
    /// # Safety
    /// `bytes` must be exactly what `precompile` returned: it holds machine code, which loading
    /// runs without a sandbox around its loader. A packaged game's pack qualifies: the packager
    /// wrote it, every read is checked against its BLAKE3 hash, and it is trusted like the
    /// player binary it ships beside.
    pub unsafe fn from_trusted(bytes: &[u8]) -> Result<Self, ScriptError> {
        let bad = || ScriptError::Load("not a precompiled WASM module".into());
        let rest = bytes.strip_prefix(MAGIC).ok_or_else(bad)?;
        let (hash, rest) = rest.split_at_checked(HASH_LEN).ok_or_else(bad)?;
        let (length, rest) = rest.split_first_chunk::<4>().ok_or_else(bad)?;
        let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|_| bad())?;
        let (configuration, code) = rest.split_at_checked(length).ok_or_else(bad)?;
        let hash: [u8; HASH_LEN] = hash.try_into().map_err(|_| bad())?;
        Ok(Self {
            hash: blake3::Hash::from_bytes(hash).to_hex().to_string(),
            configuration: std::str::from_utf8(configuration)
                .map_err(|_| bad())?
                .to_owned(),
            code: code.into(),
        })
    }

    /// BLAKE3 (hex) of the WASM it was compiled from: the module's fingerprint, as unpackaged.
    pub fn wasm_hash(&self) -> &str {
        &self.hash
    }

    /// The engine configuration it was compiled for.
    pub fn configuration(&self) -> &str {
        &self.configuration
    }
}

impl WasmBackend {
    /// A backend whose code runs on any machine of this platform: it targets the baseline CPU,
    /// not this one's extra features. For [`WasmBackend::precompile`].
    pub fn portable(config: WasmConfig) -> Result<Self, ScriptError> {
        Self::for_target(config, Some(&Triple::host().to_string()))
    }

    /// Compiles `wasm` (through the DDC, when there is one) into the artifact
    /// [`PrecompiledWasm::from_trusted`] reads.
    pub fn precompile(&self, wasm: &[u8]) -> Result<Vec<u8>, ScriptError> {
        let (component, _) = self.component(wasm)?;
        let code = component
            .serialize()
            .map_err(|e| ScriptError::Load(format!("precompile: {e}")))?;
        let configuration = configuration(self.config());
        let length = u32::try_from(configuration.len())
            .map_err(|_| ScriptError::Load("precompile: the configuration is too long".into()))?;
        let mut out =
            Vec::with_capacity(MAGIC.len() + HASH_LEN + 4 + configuration.len() + code.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(blake3::hash(wasm).as_bytes());
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(configuration.as_bytes());
        out.extend_from_slice(&code);
        Ok(out)
    }

    /// Loads a precompiled gameplay module; nothing is compiled.
    pub fn load_precompiled(
        &self,
        module: &PrecompiledWasm,
    ) -> Result<Arc<WasmModule>, ScriptError> {
        let component = self.precompiled_component(module)?;
        self.link_gameplay(&component, true)
    }

    /// The component in `module`, or an error naming both engine configurations when it was
    /// compiled for another.
    pub(crate) fn precompiled_component(
        &self,
        module: &PrecompiledWasm,
    ) -> Result<Component, ScriptError> {
        let ours = configuration(self.config());
        if module.configuration != ours {
            return Err(ScriptError::Load(format!(
                "precompiled for another engine configuration ({}); this one is {ours}: package \
                 the game again with this engine",
                module.configuration
            )));
        }
        // SAFETY: `PrecompiledWasm`'s only constructor requires the bytes `precompile` wrote. The
        // configuration matches, and Wasmtime checks the artifact's header before using it.
        unsafe { Component::deserialize(self.engine(), &module.code) }.map_err(|e| {
            ScriptError::Load(format!(
                "the precompiled module doesn't fit this machine: {e:#}"
            ))
        })
    }
}
