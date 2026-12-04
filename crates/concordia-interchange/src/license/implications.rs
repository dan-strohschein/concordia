//! The implications table (`data/license-implications.ron`): neutral questions and links per
//! origin family. It holds questions and links only, never an outcome.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::IxError;

/// The table's text, built into the engine.
pub const IMPLICATIONS_RON: &str = include_str!("../../data/license-implications.ron");

/// A public page that helps answer a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImplicationLink {
    /// The page's title.
    pub title: String,
    /// Its `https://` address.
    pub url: String,
}

/// The questions of one origin family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Implication {
    /// Questions to check, each ending with `?`.
    pub questions: Vec<String>,
    /// Pages that help answer them.
    pub links: Vec<ImplicationLink>,
    /// Says the report is not legal advice, and why the family was named.
    pub notice: String,
}

/// The whole table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Implications {
    /// The report's notice (not legal advice).
    pub notice: String,
    /// Questions by origin family.
    pub families: BTreeMap<String, Implication>,
}

impl Implications {
    /// Parses and checks a table.
    pub fn parse(text: &str) -> Result<Self, IxError> {
        let table: Self = concordia_scene::read_document(text).map_err(|e| IxError::Invalid {
            at: "license-implications.ron".into(),
            problem: e.to_string(),
        })?;
        table.check()?;
        Ok(table)
    }

    /// The built-in table.
    pub fn standard() -> Result<&'static Self, IxError> {
        static TABLE: OnceLock<Result<Implications, IxError>> = OnceLock::new();
        TABLE
            .get_or_init(|| Self::parse(IMPLICATIONS_RON))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The family's questions.
    #[must_use]
    pub fn family(&self, family: &str) -> Option<&Implication> {
        self.families.get(family)
    }

    fn check(&self) -> Result<(), IxError> {
        let bad = |family: &str, problem: String| IxError::Invalid {
            at: format!("license-implications.ron families.{family}"),
            problem,
        };
        if !self.notice.contains("not legal advice") {
            return Err(bad("notice", "must say it is not legal advice".into()));
        }
        for family in crate::license::LicenseOrigin::FAMILIES {
            if !self.families.contains_key(family) {
                return Err(bad(family, "is missing".into()));
            }
        }
        for (family, entry) in &self.families {
            entry.check().map_err(|p| bad(family, p))?;
        }
        Ok(())
    }
}

impl Implication {
    fn check(&self) -> Result<(), String> {
        if !self.notice.starts_with("Not legal advice") {
            return Err("its notice must start with \"Not legal advice\"".into());
        }
        if self.questions.is_empty() {
            return Err("has no questions".into());
        }
        if let Some(q) = self.questions.iter().find(|q| !q.trim_end().ends_with('?')) {
            return Err(format!("{q:?} is not a question"));
        }
        if let Some(l) = self
            .links
            .iter()
            .find(|l| !l.url.starts_with("https://") || l.title.trim().is_empty())
        {
            return Err(format!(
                "link {:?} needs a title and an https:// url",
                l.url
            ));
        }
        Ok(())
    }
}
