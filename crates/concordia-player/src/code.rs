//! The native code linked into a player (M19 19.5, ADR-0400 D2). The stock player links none; a
//! game with native modules or plugins ships its own, whose generated `main` lists them here.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_evolve_api::Plugin;
use concordia_package::{CodeIndex, PackedCode};
use concordia_script::{LinkedModule, linked_module};
use concordia_script_guest::Module;
use concordia_scripting::{LinkedNative, PackagedScripts};

use crate::PlayerError;

/// Makes a linked plugin (`export_plugin!`'s `plugin`).
pub type MakePlugin = fn() -> Box<dyn Plugin>;

/// The native modules and plugins linked into this player.
#[derive(Clone, Default)]
pub struct GameCode {
    modules: BTreeMap<String, Arc<dyn LinkedModule>>,
    plugins: BTreeMap<String, MakePlugin>,
}

impl std::fmt::Debug for GameCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameCode")
            .field("modules", &self.modules.keys().collect::<Vec<_>>())
            .field("plugins", &self.plugins.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl GameCode {
    /// No native code: the stock player.
    pub fn new() -> Self {
        Self::default()
    }

    /// Links gameplay module `M` as the `[[scripts.module]]` whose `path` is `path`.
    #[must_use]
    pub fn module<M: Module>(mut self, path: impl Into<String>) -> Self {
        self.modules.insert(path.into(), linked_module::<M>());
        self
    }

    /// Links the plugin `id`.
    #[must_use]
    pub fn plugin(mut self, id: impl Into<String>, make: MakePlugin) -> Self {
        self.plugins.insert(id.into(), make);
        self
    }

    /// Each module's description (JSON) by path: what the packager fingerprints.
    pub fn descriptions(&self) -> Result<BTreeMap<String, String>, PlayerError> {
        self.modules
            .iter()
            .map(|(path, module)| {
                let json = module
                    .describe()
                    .and_then(|d| serde_json::to_string(&d).map_err(|e| e.to_string()))
                    .map_err(|e| PlayerError::Code(format!("{path}: {e}")))?;
                Ok((path.clone(), json))
            })
            .collect()
    }

    /// Errors, naming what is missing, unless this player links everything `index` needs.
    pub(crate) fn check(&self, index: &CodeIndex) -> Result<(), PlayerError> {
        let modules = index
            .native
            .keys()
            .filter(|p| !self.modules.contains_key(*p));
        let plugins = index
            .plugins
            .iter()
            .filter(|p| !self.plugins.contains_key(*p));
        let missing: Vec<&str> = modules.chain(plugins).map(String::as_str).collect();
        match missing.is_empty() {
            true => Ok(()),
            false => Err(PlayerError::Code(format!(
                "this player wasn't built with the game's native code ({}); use the player \
                 packaged with the game",
                missing.join(", ")
            ))),
        }
    }

    /// The package's gameplay modules: `packed`'s precompiled ones and the linked native ones.
    pub(crate) fn scripts(&self, packed: &PackedCode) -> PackagedScripts {
        let native = packed
            .index
            .native
            .iter()
            .filter_map(|(path, fingerprint)| {
                let module = Arc::clone(self.modules.get(path)?);
                let fingerprint = fingerprint.clone();
                Some((
                    path.clone(),
                    LinkedNative {
                        module,
                        fingerprint,
                    },
                ))
            });
        PackagedScripts {
            wasm: packed.scripts.clone(),
            native: native.collect(),
        }
    }

    /// The linked plugins the package ships.
    pub(crate) fn plugins<'a>(
        &'a self,
        index: &'a CodeIndex,
    ) -> impl Iterator<Item = (&'a str, MakePlugin)> {
        let shipped = |id: &&String| index.plugins.contains(*id);
        let linked = self.plugins.iter();
        linked
            .filter(move |(id, _)| shipped(id))
            .map(|(id, make)| (id.as_str(), *make))
    }
}
