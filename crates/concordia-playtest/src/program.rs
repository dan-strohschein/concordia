//! Which `concordia` program clients run.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::PlaytestError;

/// Names the `concordia` program to use, looked at first.
pub const PROGRAM_ENV: &str = "CONCORDIA_BIN";
/// The command-line program's name.
const PROGRAM: &str = "concordia";

/// Where the `concordia` program is found.
#[derive(Debug, Clone, Default)]
pub struct Program {
    builds: Vec<PathBuf>,
}

impl Program {
    /// Looks at `$CONCORDIA_BIN`, this program and the folder it is in, then takes the newest one
    /// in `builds` (an engine checkout's build folders).
    pub fn with_builds(builds: Vec<PathBuf>) -> Self {
        Self { builds }
    }

    /// The program, or where it was looked for.
    pub fn find(&self) -> Result<PathBuf, PlaytestError> {
        let named = std::env::var_os(PROGRAM_ENV).map(PathBuf::from);
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| in_folder(exe.parent()?));
        self.pick(named, beside)
    }

    fn pick(
        &self,
        named: Option<PathBuf>,
        beside: Option<PathBuf>,
    ) -> Result<PathBuf, PlaytestError> {
        let first = named.iter().chain(&beside).find(|p| p.is_file()).cloned();
        let built = self.builds.iter().filter_map(|dir| in_folder(dir));
        first
            .or_else(|| built.filter(|p| p.is_file()).max_by_key(|p| modified(p)))
            .ok_or_else(|| self.missing(named, beside))
    }

    fn missing(&self, named: Option<PathBuf>, beside: Option<PathBuf>) -> PlaytestError {
        let builds = self.builds.iter().filter_map(|dir| in_folder(dir));
        let looked: Vec<String> = named
            .into_iter()
            .chain(beside)
            .chain(builds)
            .map(|p| p.display().to_string())
            .collect();
        PlaytestError::NoProgram {
            looked: looked.join(", "),
        }
    }
}

fn in_folder(dir: &Path) -> Option<PathBuf> {
    let name = format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    (!dir.as_os_str().is_empty()).then(|| dir.join(name))
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(dir: &Path, folder: &str, age_secs: u64) -> PathBuf {
        let path = in_folder(&dir.join(folder)).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        let time = SystemTime::now() - std::time::Duration::from_secs(age_secs);
        file.set_modified(time).unwrap();
        path
    }

    #[test]
    fn the_named_program_then_the_one_beside_then_the_newest_build() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let (named, beside) = (program(dir, "named", 0), program(dir, "beside", 0));
        let (old, new) = (program(dir, "release", 90), program(dir, "debug", 5));
        let folders = [&old, &new].map(|p| p.parent().unwrap().to_path_buf());
        let find = Program::with_builds(folders.to_vec());
        let picked =
            |n: Option<&PathBuf>, b: Option<&PathBuf>| find.pick(n.cloned(), b.cloned()).unwrap();
        assert_eq!(picked(Some(&named), Some(&beside)), named);
        assert_eq!(picked(None, Some(&beside)), beside);
        assert_eq!(picked(None, None), new);
        assert_eq!(
            picked(None, Some(&dir.join("gone"))),
            new,
            "a missing one is passed over"
        );
    }

    #[test]
    fn without_one_the_error_says_where_it_looked_and_how_to_build_it() {
        let find = Program::with_builds(vec!["/nowhere/release".into()]);
        let e = find.pick(None, None).unwrap_err().to_string();
        assert!(
            e.contains("/nowhere/release") && e.contains("cargo build"),
            "{e}"
        );
    }
}
