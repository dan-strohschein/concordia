//! The licence report's types (ADR-0125): where content probably came from, the evidence and the
//! questions to check. No type here holds an outcome: the report informs and never decides.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The licence report layout version (`license-report.ron`).
pub const LICENSE_REPORT_VERSION: &str = "1.0";

/// How strongly a piece of evidence points at its origin.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum Confidence {
    /// A direct statement (an engine reference, a user's declaration).
    High,
    /// A file or match that usually means this origin (a licence file, a cache match).
    Medium,
    /// A naming or layout hint.
    Low,
}

/// What a piece of evidence is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum EvidenceKind {
    /// A line of `<project>/import/licenses.toml` (never checked).
    UserDeclaration,
    /// A reference to engine content.
    EngineReference,
    /// A match in a local store cache (opt-in, read-only).
    CacheMatch,
    /// A licence file beside the content.
    LicenseFile,
    /// A tag or metadata value the source editor recorded.
    AssetTag,
    /// A path that matches a known sample or template layout.
    PathPattern,
    /// A plugin's own description file.
    PluginConfig,
    /// A project setting naming credits or licences.
    ProjectSetting,
    /// The name of the folder the content is in.
    FolderName,
}

/// Where content probably came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect)]
pub enum LicenseOrigin {
    /// The user stated it in `import/licenses.toml`.
    UserDeclared {
        /// The licence as the user wrote it.
        license: String,
    },
    /// Fab or the legacy Unreal Marketplace.
    FabOrMarketplace {
        /// What suggested it (a tag, a cache pack).
        hint: String,
    },
    /// An Epic sample, template or starter pack.
    EpicSampleOrStarter,
    /// Unreal Engine's own content (`/Engine`).
    UnrealEngineContent,
    /// A Godot addon folder.
    GodotAddon {
        /// The folder name under `addons/`.
        name: String,
        /// Its licence file, if it has one.
        license_file: Option<String>,
    },
    /// A Godot plugin described like an Asset Library download (`plugin.cfg`).
    GodotAssetLibrary {
        /// `plugin.cfg` name.
        name: String,
        /// `plugin.cfg` author.
        author: Option<String>,
        /// `plugin.cfg` version.
        version: Option<String>,
    },
    /// No evidence, or evidence that names no origin.
    Unknown,
}

impl LicenseOrigin {
    /// The origin family: the key of its questions in the implications table.
    #[must_use]
    pub fn family(&self) -> &'static str {
        match self {
            Self::UserDeclared { .. } => "user_declared",
            Self::FabOrMarketplace { .. } => "fab_or_marketplace",
            Self::EpicSampleOrStarter => "epic_sample_or_starter",
            Self::UnrealEngineContent => "unreal_engine_content",
            Self::GodotAddon { .. } => "godot_addon",
            Self::GodotAssetLibrary { .. } => "godot_asset_library",
            Self::Unknown => "unknown",
        }
    }

    /// Every family, in table order.
    pub const FAMILIES: [&'static str; 7] = [
        "user_declared",
        "fab_or_marketplace",
        "epic_sample_or_starter",
        "unreal_engine_content",
        "godot_addon",
        "godot_asset_library",
        "unknown",
    ];
}

/// One fact about where content came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    /// What it is.
    pub kind: EvidenceKind,
    /// What was found, for people (paths are source-relative).
    pub detail: String,
    /// How strongly it points at `suggests`.
    pub confidence: Confidence,
    /// The origin it points at.
    pub suggests: LicenseOrigin,
}

/// Evidence a source format found about one subject.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LicenseFinding {
    /// The content: an interchange id (`godot:res://...`, `unreal:/Game/...`); a folder ends with `/`.
    pub subject: String,
    /// The fact.
    pub evidence: Evidence,
}

/// What a format may read for licence evidence. Built only by the import module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LicenseScan {
    /// The local store cache to compare against; set only when the user opted in.
    pub fab_cache: Option<std::path::PathBuf>,
}

/// One subject of the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct LicenseEntry {
    /// Stable key (the import report's key scheme).
    pub key: String,
    /// The content: an interchange id, a folder (ends with `/`) or a declared path.
    pub asset: String,
    /// The shown origin: the user's declaration, else the strongest evidence's.
    pub origin: LicenseOrigin,
    /// Every fact found, strongest first.
    pub evidence: Vec<Evidence>,
    /// Families in the implications table whose questions apply.
    pub implications: Vec<String>,
}

/// Entries counted by shown origin family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct OriginCount {
    /// The family.
    pub origin: String,
    /// Its entries.
    pub entries: u32,
}

/// Counts for a summary line.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct LicenseSummary {
    /// Every entry.
    pub entries: u32,
    /// Entries by origin family, in table order (families with none left out).
    pub origins: Vec<OriginCount>,
}

/// `license-report.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct LicenseReport {
    /// The layout version ([`LICENSE_REPORT_VERSION`]).
    pub schema_version: String,
    /// The source format, e.g. "godot".
    pub importer: String,
    /// The source, as the import report names it.
    pub source: String,
    /// What the report is (it says it is not legal advice).
    pub notice: String,
    /// Counts.
    pub summary: LicenseSummary,
    /// Entries sorted by asset.
    pub entries: Vec<LicenseEntry>,
}

impl LicenseReport {
    /// The report as canonical RON.
    pub fn to_ron(&self) -> Result<String, crate::IxError> {
        concordia_scene::write_document(self).map_err(|e| crate::IxError::Write(e.to_string()))
    }
}
