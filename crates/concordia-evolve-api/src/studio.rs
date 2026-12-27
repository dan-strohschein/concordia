//! What loaded plugins offer Agent Studio (M6 6.5b, D5, ADR-0073). The plugin hosts record each
//! offer in the engine's [`PluginOffers`]; Studio reads them, so the hosts link no Studio code
//! (M19 19.1a).

use std::collections::BTreeMap;

use crate::desc::{PluginDesc, StudioFile};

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

impl PluginOffer {
    /// The offer of the plugin `desc` describes: its role and skill files and its tools.
    pub fn from_desc(desc: &PluginDesc) -> Self {
        let files = |list: &[StudioFile]| {
            list.iter()
                .map(|f| (f.name.clone(), f.contents.clone()))
                .collect()
        };
        Self {
            id: desc.id.to_string(),
            roles: files(&desc.studio_roles),
            skills: files(&desc.studio_skills),
            tools: desc
                .methods
                .iter()
                .map(|m| m.name.replace('.', "_"))
                .collect(),
        }
    }
}

/// The loaded plugins' offers by plugin id (an engine state the plugin hosts keep).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginOffers(BTreeMap<String, PluginOffer>);

impl PluginOffers {
    /// Records `offer`, replacing the plugin's earlier one.
    pub fn insert(&mut self, offer: PluginOffer) {
        self.0.insert(offer.id.clone(), offer);
    }

    /// Withdraws plugin `id`'s offer (it was disabled).
    pub fn remove(&mut self, id: &str) {
        self.0.remove(id);
    }

    /// Every offer, by plugin id.
    pub fn iter(&self) -> impl Iterator<Item = &PluginOffer> {
        self.0.values()
    }
}
