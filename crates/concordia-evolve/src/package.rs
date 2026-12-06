//! `concordia plugin package` (M6 6.6b): a reproducible archive of a plugin's content.
//!
//! The archive is an uncompressed ustar file written with the `tar` crate in
//! `HeaderMode::Deterministic`: the files [`content_hash`](crate::content_hash) covers, in its
//! sorted order, under one `<id>-<version>/` folder, with fixed metadata (mode 0644, uid and gid
//! 0, no owner names, mtime 0), so the same content always gives the same bytes. Its hash is the
//! content hash `concordia plugin approve` records, computed from the same bytes it archives.

use std::path::{Path, PathBuf};

use crate::hash::{ContentHasher, content_files, read_content_file};
use crate::{ContentHash, HashError, ProjectError, read_manifest};

/// Why a plugin could not be packaged.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    /// The folder has no readable `evolve.toml`.
    #[error(transparent)]
    Manifest(#[from] ProjectError),
    /// Collecting or reading its files failed (symlinks and non-UTF-8 names are refused).
    #[error(transparent)]
    Hash(#[from] HashError),
    /// Writing an archive entry failed (e.g. a path the format can't hold).
    #[error("archiving {path}: {source}")]
    Archive {
        /// The plugin-relative path.
        path: String,
        /// The `tar` error.
        source: std::io::Error,
    },
}

/// A packaged plugin.
#[derive(Debug, Clone)]
pub struct Package {
    /// `<id>-<version>`: the archive's top folder, and its default file stem.
    pub name: String,
    /// The archive.
    pub bytes: Vec<u8>,
    /// The content hash of what it holds (what `approve` records).
    pub hash: ContentHash,
    /// The plugin-relative paths it holds, sorted.
    pub files: Vec<String>,
}

/// Packages the plugin in `dir` (skipping `target/` and `.git/`, as the content hash does).
pub fn package_plugin(dir: &Path) -> Result<Package, PackageError> {
    let manifest = read_manifest(dir)?;
    let name = format!("{}-{}", manifest.plugin.id, manifest.plugin.version);
    let files = content_files(dir)?;
    let mut hasher = ContentHasher::new();
    let mut archive = tar::Builder::new(Vec::new());
    archive.mode(tar::HeaderMode::Deterministic);
    for rel in &files {
        let content = read_content_file(dir, rel)?;
        hasher.add(rel, &content);
        append_entry(&mut archive, &format!("{name}/{rel}"), &content).map_err(|source| {
            PackageError::Archive {
                path: rel.clone(),
                source,
            }
        })?;
    }
    let bytes = archive
        .into_inner()
        .map_err(|source| PackageError::Archive {
            path: name.clone(),
            source,
        })?;
    Ok(Package {
        name,
        bytes,
        hash: hasher.finish(),
        files,
    })
}

/// Is `out` somewhere the content hash covers in `dir` (so writing it would change the content)?
pub fn inside_content(dir: &Path, out: &Path) -> bool {
    let Ok(rel) = out.strip_prefix(dir) else {
        return false;
    };
    let mut parts: Vec<_> = rel.components().collect();
    parts.pop();
    !parts.iter().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|s| crate::hash::EXCLUDED_DIRS.contains(&s))
    })
}

/// Where the archive goes by default: `<dir>/target/package/<name>.tar` (outside the content).
pub fn default_package_path(dir: &Path, package: &Package) -> PathBuf {
    dir.join("target")
        .join("package")
        .join(format!("{}.tar", package.name))
}

/// Appends one regular file with fixed metadata.
fn append_entry(
    archive: &mut tar::Builder<Vec<u8>>,
    path: &str,
    content: &[u8],
) -> std::io::Result<()> {
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(content.len() as u64);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    archive.append_data(&mut header, path, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_the_hash_covers_count_as_inside() {
        let dir = Path::new("/p/plugin");
        assert!(inside_content(dir, Path::new("/p/plugin/a.tar")));
        assert!(inside_content(dir, Path::new("/p/plugin/sub/a.tar")));
        assert!(!inside_content(
            dir,
            Path::new("/p/plugin/target/package/a.tar")
        ));
        assert!(!inside_content(dir, Path::new("/p/plugin/sub/.git/a.tar")));
        assert!(!inside_content(dir, Path::new("/p/other/a.tar")));
    }
}
