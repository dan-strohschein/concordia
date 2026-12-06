//! Roles and skills that plugins ship (M6 6.5b, decision D5, ADR-0073): they join the team only
//! when the admin lists them in `team.toml` (`[plugins."<id>"] roles = [...]`), sync as
//! `plugin-<id>-<name>`, and name their engine tools explicitly.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::StudioError;
use crate::role::{RoleFile, RoleId};
use crate::scope::ToolCatalog;
use crate::team::Team;

/// `[plugins."<id>"]` in `team.toml`: the plugin's roles and skills the admin enables.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginStudio {
    /// Role names the plugin ships.
    #[serde(default)]
    pub roles: Vec<String>,
    /// Skill names the plugin ships.
    #[serde(default)]
    pub skills: Vec<String>,
}

/// What a loaded plugin offers Studio: its role and skill files by name, and its engine tools.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginOffer {
    /// The plugin id, e.g. `acme.hello`.
    pub id: String,
    /// Role files (Markdown with frontmatter) by name.
    pub roles: BTreeMap<String, String>,
    /// Skill files (`SKILL.md` text) by name.
    pub skills: BTreeMap<String, String>,
    /// The MCP tool names of its methods.
    pub tools: Vec<String>,
}

/// The synced name of plugin `id`'s role or skill `name`: `plugin-<id>-<name>`, with the id's
/// dots as dashes (role ids are kebab-case).
pub fn plugin_name(id: &str, name: &str) -> String {
    format!("plugin-{}-{name}", id.replace('.', "-"))
}

/// The plugin roles and skills `team` lists, from `offers`.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    /// Role files renamed `plugin-<id>-<role>`, with the catalog each resolves against.
    pub(crate) roles: Vec<(RoleFile, ToolCatalog)>,
    /// Skills by synced name.
    pub(crate) skills: BTreeMap<String, String>,
}

/// The roles and skills `team` lists for plugins that `offers` has (a listed plugin that isn't
/// loaded contributes nothing); a listed name the plugin doesn't ship is an error.
pub(crate) fn listed(
    team: &Team,
    offers: &[PluginOffer],
    catalog: &ToolCatalog,
) -> Result<Listed, StudioError> {
    let mut out = Listed::default();
    for (id, wanted) in &team.plugins {
        let Some(offer) = offers.iter().find(|o| &o.id == id) else {
            continue;
        };
        for name in &wanted.skills {
            let text = pick(&offer.skills, id, "skill", name)?;
            out.skills.insert(plugin_name(id, name), text.clone());
        }
        let tools = ToolCatalog::from_names(
            catalog
                .names()
                .chain(offer.tools.iter().map(String::as_str)),
        );
        for name in &wanted.roles {
            let text = pick(&offer.roles, id, "role", name)?;
            out.roles
                .push((role(id, name, text, &tools)?, tools.clone()));
        }
    }
    Ok(out)
}

/// One shipped file, or an error naming what the plugin ships.
fn pick<'a>(
    files: &'a BTreeMap<String, String>,
    id: &str,
    what: &str,
    name: &str,
) -> Result<&'a String, StudioError> {
    files.get(name).ok_or_else(|| {
        let shipped: Vec<&str> = files.keys().map(String::as_str).collect();
        StudioError::invalid(format!(
            "studio/team.toml lists {what} {name:?} of plugin {id}, which ships only [{}]",
            shipped.join(", ")
        ))
    })
}

/// Parses a plugin role, renames it `plugin-<id>-<name>` and checks that it names its tools
/// explicitly (no patterns, so it can never pick up other tools later).
fn role(id: &str, name: &str, text: &str, tools: &ToolCatalog) -> Result<RoleFile, StudioError> {
    let stem = plugin_name(id, name);
    let file = format!("plugin {id} role {name}");
    let mut role = RoleFile::parse(text).map_err(|e| e.in_file(&file))?;
    role.spec.role = RoleId::new(&stem).map_err(|e| e.in_file(&file))?;
    if let Some(pattern) = role
        .spec
        .mcp_tools
        .iter()
        .find(|t| t.contains(['*', '?', '[', '{']))
    {
        return Err(StudioError::invalid(format!(
            "{file}: mcp_tools {pattern:?} is a pattern; plugin roles name every tool explicitly"
        )));
    }
    role.validate(&stem, tools)?;
    Ok(role)
}
