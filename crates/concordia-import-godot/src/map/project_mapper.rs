//! Project mappers: files no node owns (bus layouts, themes, data resources) mapped onto the
//! document after its scenes (M5 5.6).

use std::path::Path;

use concordia_interchange::IxDocument;

use super::view::MapContext;
use crate::instance::SceneLibrary;
use crate::project::ProjectSettings;

/// What a project mapper sees: the project's settings and every parsed file.
pub struct ProjectView<'a> {
    /// The project folder.
    pub root: &'a Path,
    /// `project.godot`.
    pub settings: &'a ProjectSettings,
    /// Every parsed scene and resource file, and the uids.
    pub library: &'a SceneLibrary,
    /// The mapping context scenes used (to follow references inside resource files).
    pub ctx: &'a MapContext<'a>,
}

/// Adds what project files express to the document (problems become report entries).
pub trait ProjectMapper: Send + Sync {
    /// A name for diagnostics.
    fn name(&self) -> &'static str;
    /// Maps the project's files into `doc` (its report is finished afterwards).
    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument);
}
