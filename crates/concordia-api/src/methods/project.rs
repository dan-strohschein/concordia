//! `project.info` (ADR-0382): the open project's name and root, for the editor's title and agents.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::error::ApiError;
use crate::method::{CallCtx, Method, MethodInfo};

/// Name the open project and its root folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ProjectInfo;

/// `project.info` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ProjectInfoResult {
    /// `[project] name` from `concordia.toml`, else the folder's name.
    pub name: String,
    /// The project's root folder.
    pub root: String,
}

impl Method for ProjectInfo {
    const NAME: &'static str = "project.info";
    const MUTATES: bool = false;
    type Params = super::Empty;
    type Result = ProjectInfoResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: super::Empty,
    ) -> Result<ProjectInfoResult, ApiError> {
        let root = &engine.config.project;
        let folder = || {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.display().to_string())
        };
        let name = engine
            .config
            .project_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(folder);
        Ok(ProjectInfoResult {
            name,
            root: root.display().to_string(),
        })
    }
}

pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![MethodInfo::of::<ProjectInfo>()]
}
