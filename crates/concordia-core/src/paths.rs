//! Paths written the same on every platform: `/` separators in text, no `\\?\` prefixes, and the
//! one check that a relative path stays below its root.

use std::path::{Component, Path, PathBuf};

/// `path` as text with `/` separators (how project files name each other).
pub fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Whether joining `path` to a root could leave it: absolute, rooted (`/x` is not absolute on
/// Windows), with a drive or share, or climbing with `..`.
pub fn leaves_root(path: &Path) -> bool {
    path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

/// [`std::fs::canonicalize`] without Windows' `\\?\` prefix on drive paths, which other tools
/// (Cargo manifests, Git, shells) can't read.
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(without_verbatim_drive)
}

#[cfg(windows)]
fn without_verbatim_drive(path: PathBuf) -> PathBuf {
    use std::path::Prefix;
    /// Win32's path length limit without the prefix.
    const MAX_PATH: usize = 260;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return path;
    };
    let short = path.as_os_str().len() < MAX_PATH;
    match prefix.kind() {
        Prefix::VerbatimDisk(drive) if short => {
            let mut plain = PathBuf::from(format!("{}:\\", char::from(drive)));
            plain.extend(path.components().skip(2));
            plain
        }
        _ => path,
    }
}

#[cfg(not(windows))]
fn without_verbatim_drive(path: PathBuf) -> PathBuf {
    path
}
