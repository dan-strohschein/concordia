//! `<project>/import/licenses.toml`: licences the user states they hold, shown as `UserDeclared`
//! and never checked, plus where the local store cache is (read only on opt-in).

use std::path::Path;

use serde::Deserialize;

use crate::error::IxError;

/// The declarations file, relative to the project.
pub const DECLARATIONS_PATH: &str = "import/licenses.toml";

/// One declaration: content under `path` comes with `license`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LicenseDeclaration {
    /// A file or a folder (ending with `/`): `res://addons/x/`, `/Game/Pack/`, or an interchange id.
    pub path: String,
    /// The licence as the user states it, e.g. "MIT" or "Fab Standard License".
    pub license: String,
    /// Anything else the user wants shown (where it was bought, an order number).
    #[serde(default)]
    pub note: Option<String>,
}

/// The parsed file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LicenseDeclarations {
    /// The local Fab/Vault cache folder; read only when an import opts in.
    #[serde(default)]
    pub fab_cache: Option<String>,
    /// The declarations, in file order.
    #[serde(default)]
    pub declare: Vec<LicenseDeclaration>,
}

impl LicenseDeclarations {
    /// Parses and checks the file's text.
    pub fn parse(text: &str) -> Result<Self, IxError> {
        let parsed: Self = toml::from_str(text).map_err(|e| invalid(e.message().to_owned()))?;
        for (i, d) in parsed.declare.iter().enumerate() {
            if d.path.trim().is_empty() || d.license.trim().is_empty() {
                return Err(invalid(format!(
                    "declare[{i}] needs a non-empty path and license"
                )));
            }
        }
        if parsed
            .fab_cache
            .as_deref()
            .is_some_and(|c| c.trim().is_empty())
        {
            return Err(invalid("fab_cache is empty".into()));
        }
        Ok(parsed)
    }

    /// Reads `<project>/import/licenses.toml`; none when the file doesn't exist.
    pub fn load(project: &Path) -> Result<Self, IxError> {
        let path = project.join(DECLARATIONS_PATH);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(IxError::Source {
                path: DECLARATIONS_PATH.into(),
                reason: e.to_string(),
            }),
        }
    }
}

fn invalid(problem: String) -> IxError {
    IxError::Invalid {
        at: DECLARATIONS_PATH.into(),
        problem,
    }
}
