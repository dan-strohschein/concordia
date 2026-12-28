//! The private gate's two folders, read from `CONCORDIA_PORT_SRC` and `CONCORDIA_PORT_PROJECT`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::PortGateError;

/// The Godot project of the reference port.
pub const SRC_VAR: &str = "CONCORDIA_PORT_SRC";
/// The port project (a Concordia project, its own private repository).
pub const PROJECT_VAR: &str = "CONCORDIA_PORT_PROJECT";
/// The gate's expectations, relative to the port project.
pub const MANIFEST: &str = "port/gate.ron";

/// The reference port's Godot project and the port project, both checked to exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortEnv {
    src: PathBuf,
    project: PathBuf,
}

impl PortEnv {
    /// Reads both variables from the process environment.
    pub fn from_env() -> Result<Self, PortGateError> {
        Self::from_lookup(|name| std::env::var_os(name))
    }

    /// Both folders from the process environment, for a gate that reads no `port/gate.ron`.
    pub fn folders_from_env() -> Result<Self, PortGateError> {
        Self::folders(|name| std::env::var_os(name))
    }

    /// Reads both variables through `lookup`, and requires the gate's expectations.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<OsString>) -> Result<Self, PortGateError> {
        let port = Self::folders(lookup)?;
        require(PROJECT_VAR, &port.project, MANIFEST)?;
        Ok(port)
    }

    /// The two folders `lookup` names; unset or empty variables fail together, with the fix.
    fn folders(lookup: impl Fn(&str) -> Option<OsString>) -> Result<Self, PortGateError> {
        let read = |name: &str| lookup(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let (src, project) = (read(SRC_VAR), read(PROJECT_VAR));
        let (Some(src), Some(project)) = (src.clone(), project.clone()) else {
            let unset = [(SRC_VAR, src), (PROJECT_VAR, project)]
                .into_iter()
                .filter(|(_, v)| v.is_none())
                .map(|(name, _)| name)
                .collect();
            return Err(PortGateError::Unset { vars: unset });
        };
        require(SRC_VAR, &src, "project.godot")?;
        require(PROJECT_VAR, &project, "concordia.toml")?;
        Ok(Self { src, project })
    }

    /// The Godot project.
    pub fn src(&self) -> &Path {
        &self.src
    }

    /// The port project.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// `port/gate.ron` in the port project.
    pub fn manifest(&self) -> PathBuf {
        self.project.join(MANIFEST)
    }
}

/// `file` must exist under the folder `var` names.
fn require(var: &'static str, root: &Path, file: &'static str) -> Result<(), PortGateError> {
    if root.join(file).is_file() {
        return Ok(());
    }
    Err(PortGateError::Missing {
        var,
        path: root.to_path_buf(),
        file,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn lookup(vars: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> {
        let vars: BTreeMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.as_os_str().to_owned()))
            .collect();
        move |name| vars.get(name).cloned()
    }

    fn port(dir: &Path) -> (PathBuf, PathBuf) {
        let (src, project) = (dir.join("src"), dir.join("project"));
        std::fs::create_dir_all(src.clone()).unwrap();
        std::fs::create_dir_all(project.join("port")).unwrap();
        std::fs::write(src.join("project.godot"), "config_version=5\n").unwrap();
        std::fs::write(project.join("concordia.toml"), "").unwrap();
        std::fs::write(project.join(MANIFEST), "").unwrap();
        (src, project)
    }

    #[test]
    fn both_unset_variables_are_named_with_the_fix() {
        let err = PortEnv::from_lookup(|_| None).unwrap_err();
        assert_eq!(
            err,
            PortGateError::Unset {
                vars: vec![SRC_VAR, PROJECT_VAR]
            }
        );
        let text = err.to_string();
        for needle in [SRC_VAR, PROJECT_VAR, "just gate-port M5", "never skips"] {
            assert!(text.contains(needle), "{needle:?} missing from {text}");
        }
    }

    #[test]
    fn an_empty_variable_counts_as_unset() {
        let dir = tempfile::tempdir().unwrap();
        let (src, _) = port(dir.path());
        let err = PortEnv::from_lookup(lookup(&[(SRC_VAR, &src), (PROJECT_VAR, Path::new(""))]))
            .unwrap_err();
        assert_eq!(
            err,
            PortGateError::Unset {
                vars: vec![PROJECT_VAR]
            }
        );
    }

    #[test]
    fn a_gate_without_expectations_needs_only_the_folders() {
        let dir = tempfile::tempdir().unwrap();
        let (src, project) = port(dir.path());
        std::fs::remove_file(project.join(MANIFEST)).unwrap();
        let env = PortEnv::folders(lookup(&[(SRC_VAR, &src), (PROJECT_VAR, &project)])).unwrap();
        assert_eq!(env.project(), project);
    }

    #[test]
    fn folders_without_their_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (src, project) = port(dir.path());
        std::fs::remove_file(project.join(MANIFEST)).unwrap();
        let err =
            PortEnv::from_lookup(lookup(&[(SRC_VAR, &src), (PROJECT_VAR, &project)])).unwrap_err();
        assert!(
            matches!(
                err,
                PortGateError::Missing {
                    var: PROJECT_VAR,
                    file: MANIFEST,
                    ..
                }
            ),
            "{err}"
        );
        let err = PortEnv::from_lookup(lookup(&[(SRC_VAR, &project), (PROJECT_VAR, &project)]))
            .unwrap_err();
        assert!(
            matches!(
                err,
                PortGateError::Missing {
                    var: SRC_VAR,
                    file: "project.godot",
                    ..
                }
            ),
            "{err}"
        );
    }

    #[test]
    fn a_complete_port_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let (src, project) = port(dir.path());
        let env =
            PortEnv::from_lookup(lookup(&[(SRC_VAR, &src), (PROJECT_VAR, &project)])).unwrap();
        assert_eq!(
            (env.src(), env.project()),
            (src.as_path(), project.as_path())
        );
        assert_eq!(env.manifest(), project.join(MANIFEST));
    }
}
