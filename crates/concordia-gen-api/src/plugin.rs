//! Opt-in content plugins: providers run as their own programs (e.g. a local image model),
//! listed in `[[gen.plugin]]` and never loaded otherwise. Credentials stay in the plugin's own
//! environment.

use std::ffi::OsString;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::config::PluginConfig;
use crate::error::GenError;
use crate::process::{run, tail};
use crate::provider::{ContentProvider, GenContext, GenKind, Generated};

/// A listed plugin.
#[derive(Debug, Clone)]
pub struct PluginProvider {
    config: PluginConfig,
    owner: Option<String>,
    /// The folder it runs in (`None`: the engine's own).
    dir: Option<PathBuf>,
}

impl PluginProvider {
    /// A provider for `config` (a `[[gen.plugin]]` entry).
    pub fn new(config: PluginConfig) -> Self {
        Self {
            config,
            owner: None,
            dir: None,
        }
    }

    /// The same provider, run for Evolve plugin `plugin` (a process module); errors name it.
    #[must_use]
    pub fn owned_by(mut self, plugin: &str) -> Self {
        self.owner = Some(plugin.to_owned());
        self
    }

    /// The same provider, run in folder `dir` (a process module's plugin folder).
    #[must_use]
    pub fn in_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dir = Some(dir.into());
        self
    }

    /// Who runs, for error messages: `plugin <id>`, or `plugin <owner> (gen provider <id>)`.
    fn label(&self) -> String {
        match &self.owner {
            Some(owner) => format!("plugin {owner} (gen provider {})", self.config.id),
            None => format!("plugin {}", self.config.id),
        }
    }
}

impl ContentProvider for PluginProvider {
    fn id(&self) -> &str {
        &self.config.id
    }
    fn kind(&self) -> GenKind {
        self.config.kind
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> Vec<&str> {
        self.config.extensions.iter().map(String::as_str).collect()
    }
    fn request_schema(&self) -> Value {
        json!({"type": "object", "description": "Defined by the plugin."})
    }
    fn procedural(&self) -> bool {
        false
    }

    fn generate(
        &self,
        request: &Value,
        seed: u64,
        ctx: &GenContext<'_>,
    ) -> Result<Generated, GenError> {
        // Absolute, because the program may run in another folder.
        let dir = std::path::absolute(ctx.project.join(".concordia/gen"))
            .map_err(|e| GenError::Output(e.to_string()))?;
        std::fs::create_dir_all(&dir).map_err(|e| GenError::Output(e.to_string()))?;
        let out = dir.join(format!(
            "plugin-{}-{}.out",
            self.config.id,
            std::process::id()
        ));
        let job = json!({"request": request, "seed": seed, "out": out});
        let command: Vec<OsString> = self.config.command.iter().map(OsString::from).collect();
        let done = run(
            &command,
            self.dir.as_deref(),
            job.to_string().as_bytes(),
            self.config.timeout(),
        );
        let read = std::fs::read(&out);
        let _ = std::fs::remove_file(&out);
        let done = done.map_err(|e| match e {
            GenError::Output(m) => GenError::Output(format!("{}: {m}", self.label())),
            other => other,
        })?;
        if done.code != Some(0) {
            let code = done
                .code
                .map_or_else(|| "a signal".to_owned(), |c| c.to_string());
            return Err(GenError::Output(format!(
                "{} exited with {code}: {}",
                self.label(),
                tail(&done.stderr, 20)
            )));
        }
        let bytes =
            read.map_err(|e| GenError::Output(format!("{} wrote no file: {e}", self.label())))?;
        let reply: Value = serde_json::from_str(done.stdout.trim()).unwrap_or(Value::Null);
        Ok(Generated {
            bytes,
            info: reply.get("info").cloned().unwrap_or(Value::Null),
            settings: None,
            inputs: Vec::new(),
        })
    }
}
