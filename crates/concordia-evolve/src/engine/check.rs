//! `plugin.check`'s engine-side part: 6.6a's project checks, the tool-size warning (D5) over the
//! loaded plugins' methods, and the missing plugins of the open scene.

use std::collections::{BTreeMap, BTreeSet};

use concordia_api::{ApiError, Engine, WorldSel};
use concordia_evolve_api::MethodDecl;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::state::{PluginsHandle, project_error};
use crate::{
    CheckedPlugin, PluginCheck, PluginId, Problem, ProblemKind, Severity, check_project_with,
};

/// A tool definition over this many tokens draws a warning (decision D5).
pub const TOOL_TOKEN_BUDGET: usize = 2_000;

/// One problem and how to fix it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginProblem {
    /// "error" or "warning".
    pub severity: String,
    /// What it is about: project, manifest, schema, license, capability, lock, resolution, tool_size.
    pub kind: String,
    /// The plugin, unless it concerns the project.
    pub plugin: Option<String>,
    /// What is wrong.
    pub message: String,
    /// What to do.
    pub suggestion: String,
}

/// A plugin the open scene uses but this engine hasn't loaded: its components are kept opaque.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MissingPlugin {
    /// The plugin id.
    pub plugin: String,
    /// Its component names in the scene.
    pub components: Vec<String>,
    /// How many entities hold one of them.
    pub entities: u32,
}

/// `plugin.check` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginCheckResult {
    /// True when there is no error (warnings and missing plugins allowed).
    pub ok: bool,
    /// Problems, sorted by plugin, then severity and kind.
    pub problems: Vec<PluginProblem>,
    /// Plugins whose components the open scene keeps opaque, by id.
    pub missing: Vec<MissingPlugin>,
}

/// Runs every check (only `only`'s, when given).
pub(crate) fn run(engine: &Engine, only: Option<&PluginId>) -> Result<PluginCheckResult, ApiError> {
    let handle = PluginsHandle::of(engine)?;
    let plugins = handle.lock();
    let sizes = ToolSize {
        methods: plugins
            .loaded
            .iter()
            .map(|(id, l)| (id.clone(), l.plugin.desc().methods.clone()))
            .collect(),
    };
    let problems = check_project_with(&plugins.root, only, &[&sizes], &plugins.first_party)
        .map_err(project_error)?;
    let loaded: BTreeSet<&PluginId> = plugins.loaded.keys().collect();
    let missing = missing_plugins(engine, &loaded)
        .into_iter()
        .filter(|m| only.is_none_or(|o| o.as_str() == m.plugin))
        .collect();
    Ok(PluginCheckResult {
        ok: problems.iter().all(|p| p.severity != Severity::Error),
        problems: problems.into_iter().map(problem).collect(),
        missing,
    })
}

fn problem(p: Problem) -> PluginProblem {
    let name = |v: Value| v.as_str().unwrap_or_default().to_owned();
    PluginProblem {
        severity: name(json!(p.severity)),
        kind: name(json!(p.kind)),
        plugin: p.plugin.map(|id| id.to_string()),
        message: p.message,
        suggestion: p.suggestion,
    }
}

/// Opaque components in the open scene's edit world whose plugin is not `loaded`.
pub(crate) fn missing_plugins(engine: &Engine, loaded: &BTreeSet<&PluginId>) -> Vec<MissingPlugin> {
    let Ok(world) = engine.world(WorldSel::edit) else {
        return Vec::new();
    };
    let Some(table) = world.resource::<concordia_terra::OpaqueTable>() else {
        return Vec::new();
    };
    let options = engine.scene_read_options();
    let mut found: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
    for (entity, name, _) in table.iter() {
        let Some(plugin) = options.plugin_of(name).filter(|p| !loaded.contains(p)) else {
            continue;
        };
        let (components, entities) = found.entry(plugin.to_string()).or_default();
        components.insert(name.to_owned());
        entities.insert(entity.to_string());
    }
    found
        .into_iter()
        .map(|(plugin, (components, entities))| MissingPlugin {
            plugin,
            components: components.into_iter().collect(),
            entities: u32::try_from(entities.len()).unwrap_or(u32::MAX),
        })
        .collect()
}

/// D5's warning: a plugin method whose MCP tool definition is over [`TOOL_TOKEN_BUDGET`].
struct ToolSize {
    methods: BTreeMap<PluginId, Vec<MethodDecl>>,
}

impl PluginCheck for ToolSize {
    fn check(&self, plugin: CheckedPlugin<'_>) -> Vec<Problem> {
        let Some(methods) = self.methods.get(plugin.id) else {
            return Vec::new();
        };
        methods
            .iter()
            .filter_map(|m| {
                let tokens = tool_tokens(m);
                (tokens > TOOL_TOKEN_BUDGET).then(|| Problem {
                    severity: Severity::Warning,
                    kind: ProblemKind::ToolSize,
                    plugin: Some(plugin.id.clone()),
                    message: format!(
                        "tool {} is about {tokens} tokens, over the {TOOL_TOKEN_BUDGET}-token budget",
                        m.name.replace('.', "_")
                    ),
                    suggestion: "shorten its description or split its params schema".to_owned(),
                })
            })
            .collect()
    }
}

/// A method's MCP tool definition size in tokens, estimated as its JSON length / 4.
pub fn tool_tokens(method: &MethodDecl) -> usize {
    let tool = json!({
        "name": method.name.replace('.', "_"),
        "description": method.desc.description,
        "inputSchema": method.desc.params_schema,
        "outputSchema": method.desc.result_schema,
    });
    tool.to_string().len().div_ceil(4)
}

#[cfg(test)]
mod tests {
    use concordia_evolve_api::MethodDesc;

    use super::*;
    use crate::PluginManifest;

    const MANIFEST: &str = "[plugin]\nid = \"acme.big\"\nversion = \"1.0.0\"\nconcordia = \"*\"\nevolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"Big.\"\n";

    fn method(description: &str) -> MethodDecl {
        MethodDecl {
            name: "big.call".into(),
            desc: MethodDesc::new("call", description),
        }
    }

    /// A method whose tool definition is exactly `tokens` × 4 bytes long, plus `extra` bytes.
    fn sized(tokens: usize, extra: usize) -> MethodDecl {
        let base = method("").tool_json_len();
        method(&"a".repeat(tokens * 4 - base + extra))
    }

    trait Len {
        fn tool_json_len(&self) -> usize;
    }

    impl Len for MethodDecl {
        fn tool_json_len(&self) -> usize {
            json!({
                "name": self.name.replace('.', "_"),
                "description": self.desc.description,
                "inputSchema": self.desc.params_schema,
                "outputSchema": self.desc.result_schema,
            })
            .to_string()
            .len()
        }
    }

    fn warnings(method: MethodDecl) -> Vec<Problem> {
        let manifest = PluginManifest::parse(MANIFEST).unwrap();
        let id = manifest.plugin.id.clone();
        let sizes = ToolSize {
            methods: [(id.clone(), vec![method])].into(),
        };
        let plugin = CheckedPlugin {
            id: &id,
            dir: std::path::Path::new("plugins/big"),
            manifest: &manifest,
        };
        sizes.check(plugin)
    }

    #[test]
    fn tool_tokens_round_the_json_length_up_to_whole_tokens() {
        assert_eq!(tool_tokens(&sized(100, 0)), 100);
        assert_eq!(tool_tokens(&sized(100, 1)), 101, "a started token counts");
        assert_eq!(tool_tokens(&sized(100, 3)), 101);
    }

    #[test]
    fn tool_size_warns_only_over_the_budget() {
        assert!(
            warnings(sized(TOOL_TOKEN_BUDGET, 0)).is_empty(),
            "at the budget: fine"
        );
        let over = warnings(sized(TOOL_TOKEN_BUDGET, 1));
        assert_eq!(over.len(), 1, "{over:?}");
        assert_eq!(over[0].severity, Severity::Warning);
        assert_eq!(over[0].kind, ProblemKind::ToolSize);
        assert!(over[0].message.contains("big_call"), "{}", over[0].message);
        assert!(
            over[0].message.contains("2001 tokens"),
            "{}",
            over[0].message
        );
    }

    #[test]
    fn tool_size_ignores_plugins_it_has_no_methods_for() {
        let manifest = PluginManifest::parse(MANIFEST).unwrap();
        let other = PluginId::new("acme.other").unwrap();
        let sizes = ToolSize {
            methods: [(other, vec![sized(TOOL_TOKEN_BUDGET, 9)])].into(),
        };
        let plugin = CheckedPlugin {
            id: &manifest.plugin.id,
            dir: std::path::Path::new("plugins/big"),
            manifest: &manifest,
        };
        assert!(sizes.check(plugin).is_empty());
    }
}
