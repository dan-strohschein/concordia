//! The import report (`import-report.ron`): every feature that did not map exactly, with a
//! stable key, in canonical order. Agents read it as a work list.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::version::CURRENT_VERSION;

/// What happened to one source feature.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum Severity {
    /// Mapped; worth knowing.
    Info,
    /// Mapped approximately (a conversion with a scale or a nearest equivalent).
    Approximated,
    /// Not imported; kept in provenance.
    Dropped,
    /// Needs an agent (translation, a custom shader, a later mapping).
    NeedsAgent,
    /// The import could not continue for this object.
    Blocked,
}

/// What kind of source feature an entry is about.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum ReportCategory {
    /// The document itself (versions, unknown fields).
    Document,
    /// A copied asset.
    Asset,
    /// A texture.
    Texture,
    /// A material.
    Material,
    /// A scene or its hierarchy.
    Scene,
    /// A prefab, instance or override.
    Prefab,
    /// A node's own properties.
    Node,
    /// A component.
    Component,
    /// A light.
    Light,
    /// A camera.
    Camera,
    /// Physics.
    Physics,
    /// Animation.
    Animation,
    /// Terrain.
    Terrain,
    /// A script.
    Script,
    /// A behaviour trace.
    Trace,
    /// Navigation (since 1.2).
    Navigation,
    /// In-game UI (since 1.2).
    Ui,
    /// Audio (since 1.2).
    Audio,
    /// Particle effects (since 1.2).
    Effects,
    /// Fog, sky and post-processing (since 1.2).
    Environment,
    /// Data documents (since 1.2).
    Data,
}

/// Where in the source a feature is.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, Reflect,
)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    /// The source file (or document) it is in.
    pub file: String,
    /// The object's source id.
    pub object: String,
    /// The property, if the entry is about one.
    pub property_path: String,
}

/// A tool call an agent can make about an entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AgentHint {
    /// The MCP tool, e.g. "translate_inspect".
    pub tool: String,
    /// Its arguments.
    pub args: serde_json::Value,
}

/// One report entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ReportEntry {
    /// Stable key: a hash of the category, source ref and feature (the same across runs).
    pub key: String,
    /// What happened.
    pub severity: Severity,
    /// What kind of feature.
    pub category: ReportCategory,
    /// Where it is.
    pub source_ref: SourceRef,
    /// The feature, e.g. "Unknown:GPUParticles3D" or "uv_transform".
    pub feature: String,
    /// What happened, for people.
    pub message: String,
    /// What was used instead, if anything.
    #[serde(default)]
    pub fallback_applied: Option<String>,
    /// A tool call that helps.
    #[serde(default)]
    pub agent_hint: Option<AgentHint>,
}

impl ReportEntry {
    /// An entry with its key computed.
    pub fn new(
        severity: Severity,
        category: ReportCategory,
        source_ref: SourceRef,
        feature: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let feature = feature.into();
        Self {
            key: entry_key(category, &source_ref, &feature),
            severity,
            category,
            source_ref,
            feature,
            message: message.into(),
            fallback_applied: None,
            agent_hint: None,
        }
    }

    /// With what was used instead.
    pub fn with_fallback(mut self, fallback: impl Into<String>) -> Self {
        self.fallback_applied = Some(fallback.into());
        self
    }

    /// With a tool call that helps.
    pub fn with_hint(mut self, tool: &str, args: serde_json::Value) -> Self {
        self.agent_hint = Some(AgentHint {
            tool: tool.to_owned(),
            args,
        });
        self
    }

    fn order(&self) -> impl Ord + '_ {
        (
            &self.source_ref,
            self.category,
            &self.feature,
            self.severity,
            &self.message,
            &self.key,
        )
    }
}

/// The stable key of an entry: the first 16 hex digits of BLAKE3 over its category, source ref
/// and feature, each length-prefixed.
pub fn entry_key(category: ReportCategory, source_ref: &SourceRef, feature: &str) -> String {
    let category = format!("{category:?}");
    let parts: [&[u8]; 6] = [
        b"concordia-import-report-key-v1",
        category.as_bytes(),
        source_ref.file.as_bytes(),
        source_ref.object.as_bytes(),
        source_ref.property_path.as_bytes(),
        feature.as_bytes(),
    ];
    concordia_core::ddc::DdcKey::of(&parts).to_string()[..16].to_owned()
}

/// Entry counts by severity.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ReportSummary {
    /// `Info` entries.
    pub info: u32,
    /// `Approximated` entries.
    pub approximated: u32,
    /// `Dropped` entries.
    pub dropped: u32,
    /// `NeedsAgent` entries.
    pub needs_agent: u32,
    /// `Blocked` entries.
    pub blocked: u32,
}

/// The import report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImportReport {
    /// The interchange version it was made with.
    pub schema_version: String,
    /// The format importer, e.g. "godot".
    pub importer: String,
    /// The source project or file.
    pub source: String,
    /// Counts by severity.
    pub summary: ReportSummary,
    /// Entries in canonical order.
    pub entries: Vec<ReportEntry>,
}

impl Default for ImportReport {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_VERSION.to_owned(),
            importer: String::new(),
            source: String::new(),
            summary: ReportSummary::default(),
            entries: Vec::new(),
        }
    }
}

impl ImportReport {
    /// Adds an entry (call [`ImportReport::finish`] before writing).
    pub fn push(&mut self, entry: ReportEntry) {
        self.entries.push(entry);
    }

    /// Recomputes keys, sorts entries canonically, removes exact duplicates and counts them.
    pub fn finish(&mut self) {
        for e in &mut self.entries {
            e.key = entry_key(e.category, &e.source_ref, &e.feature);
        }
        self.entries.sort_by(|a, b| a.order().cmp(&b.order()));
        self.entries.dedup();
        self.summary = ReportSummary::default();
        for e in &self.entries {
            let count = match e.severity {
                Severity::Info => &mut self.summary.info,
                Severity::Approximated => &mut self.summary.approximated,
                Severity::Dropped => &mut self.summary.dropped,
                Severity::NeedsAgent => &mut self.summary.needs_agent,
                Severity::Blocked => &mut self.summary.blocked,
            };
            *count += 1;
        }
    }

    /// Entries about source object `object`.
    pub fn about<'a>(&'a self, object: &'a str) -> impl Iterator<Item = &'a ReportEntry> {
        self.entries
            .iter()
            .filter(move |e| e.source_ref.object == object)
    }

    /// The report as canonical RON.
    pub fn to_ron(&self) -> Result<String, crate::IxError> {
        concordia_scene::write_document(self).map_err(|e| crate::IxError::Write(e.to_string()))
    }
}
