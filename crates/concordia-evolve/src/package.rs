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

    fn write(dir: &Path, rel: &str, bytes: &[u8]) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    const MANIFEST: &[u8] = b"[plugin]\nid = \"acme.p\"\nversion = \"1.2.3\"\nconcordia = \"*\"\nevolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"P.\"\n";

    /// Files written in reverse order come out sorted, with fixed metadata, and the package hash
    /// is the content hash of the same tree.
    #[test]
    fn entries_are_sorted_fixed_and_hashed_like_the_content() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "z.txt", b"zz");
        write(dir.path(), "m/inner.txt", b"");
        write(dir.path(), "evolve.toml", MANIFEST);
        write(dir.path(), "a.txt", b"a");
        write(dir.path(), "target/x", b"built");
        let package = package_plugin(dir.path()).unwrap();
        assert_eq!(package.name, "acme.p-1.2.3");
        assert_eq!(
            package.files,
            ["a.txt", "evolve.toml", "m/inner.txt", "z.txt"]
        );
        assert_eq!(package.hash, crate::content_hash(dir.path()).unwrap());
        let mut archive = tar::Archive::new(&package.bytes[..]);
        let mut seen = Vec::new();
        for entry in archive.entries().unwrap() {
            let entry = entry.unwrap();
            let h = entry.header();
            assert_eq!(h.mode().unwrap(), 0o644);
            assert_eq!(
                (h.uid().unwrap(), h.gid().unwrap(), h.mtime().unwrap()),
                (0, 0, 0)
            );
            assert_eq!(h.entry_type(), tar::EntryType::Regular);
            assert!(h.as_ustar().is_some(), "ustar headers");
            assert_eq!(h.username().unwrap(), Some(""));
            seen.push((
                entry.path().unwrap().to_string_lossy().into_owned(),
                entry.size(),
            ));
        }
        assert_eq!(
            seen,
            [
                ("acme.p-1.2.3/a.txt".to_owned(), 1),
                ("acme.p-1.2.3/evolve.toml".to_owned(), MANIFEST.len() as u64),
                ("acme.p-1.2.3/m/inner.txt".to_owned(), 0),
                ("acme.p-1.2.3/z.txt".to_owned(), 2),
            ]
        );
        assert_eq!(package_plugin(dir.path()).unwrap().bytes, package.bytes);
        assert_eq!(
            default_package_path(dir.path(), &package),
            dir.path().join("target/package/acme.p-1.2.3.tar")
        );
    }

    #[test]
    fn a_folder_without_evolve_toml_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.txt", b"a");
        assert!(matches!(
            package_plugin(dir.path()),
            Err(PackageError::Manifest(_))
        ));
    }
}
