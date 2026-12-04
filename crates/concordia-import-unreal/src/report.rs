//! The format's own report entries (merged into the import report by lowering).

use concordia_interchange::{ReportCategory, ReportEntry, Severity, SourceRef};

/// Where an entry points: a bundle file, an object and a property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct At {
    /// Bundle-relative file.
    pub file: String,
    /// Source id of the object.
    pub object: String,
    /// The property, if any.
    pub property: String,
}

impl At {
    /// An object in a file.
    pub fn new(file: &str, object: &str) -> Self {
        Self {
            file: file.to_owned(),
            object: object.to_owned(),
            property: String::new(),
        }
    }

    /// The same object, at `property`.
    pub fn with(&self, property: &str) -> Self {
        let property = match self.property.is_empty() {
            true => property.to_owned(),
            false => format!("{}.{property}", self.property),
        };
        Self {
            property,
            ..self.clone()
        }
    }

    fn source(&self) -> SourceRef {
        SourceRef {
            file: self.file.clone(),
            object: self.object.clone(),
            property_path: self.property.clone(),
        }
    }
}

/// Collected entries.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub entries: Vec<ReportEntry>,
}

impl Report {
    /// Adds an entry.
    pub fn add(
        &mut self,
        severity: Severity,
        category: ReportCategory,
        at: &At,
        feature: &str,
        message: impl Into<String>,
    ) {
        self.entries.push(ReportEntry::new(
            severity,
            category,
            at.source(),
            feature,
            message,
        ));
    }

    /// Adds an entry with what was used instead.
    pub fn fallback(
        &mut self,
        severity: Severity,
        category: ReportCategory,
        at: &At,
        feature: &str,
        message: impl Into<String>,
        fallback: &str,
    ) {
        self.entries.push(
            ReportEntry::new(severity, category, at.source(), feature, message)
                .with_fallback(fallback),
        );
    }
}
