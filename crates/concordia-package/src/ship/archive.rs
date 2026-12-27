//! A bundle's archive: `.tar.gz` on Linux, zip elsewhere. Entries are sorted and carry fixed
//! times, owners and modes, so equal bundles make equal archives.

use std::fs::File;
use std::io::{BufReader, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};

use concordia_save::Os;
use flate2::{Compression, GzBuilder};

use super::plan::Plan;
use super::zip::ZipWriter;
use crate::error::{PackageError, io};

/// Every entry's time: 1980-01-01, the oldest a zip holds.
const TIME: u64 = 315_532_800;

const EXECUTABLE: u32 = 0o755;
const PLAIN: u32 = 0o644;

/// The gzip header's "unknown" operating system.
const GZIP_NO_OS: u8 = 255;

/// A file to archive.
struct Entry {
    /// Its name in the archive, `/`-separated.
    name: String,
    path: PathBuf,
    mode: u32,
}

/// Archives the bundle `plan` describes, in the folder `out`, to `archive`.
pub(super) fn write(os: Os, out: &Path, plan: &Plan, archive: &Path) -> Result<(), PackageError> {
    let entries = entries(out, plan)?;
    let file = BufWriter::new(File::create(archive).map_err(|e| io(archive, e))?);
    match os {
        Os::Linux => tar_gz(file, &entries),
        Os::MacOs | Os::Windows => zip(file, &entries),
    }
}

/// The bundle's files, sorted by name.
fn entries(out: &Path, plan: &Plan) -> Result<Vec<Entry>, PackageError> {
    let mut entries = Vec::new();
    let mut stack = vec![plan.root.clone()];
    while let Some(rel) = stack.pop() {
        let dir = out.join(&rel);
        for entry in std::fs::read_dir(&dir).map_err(|e| io(&dir, e))? {
            let entry = entry.map_err(|e| io(&dir, e))?;
            let rel = rel.join(entry.file_name());
            if entry.file_type().map_err(|e| io(&dir, e))?.is_dir() {
                stack.push(rel);
                continue;
            }
            let name = rel
                .to_str()
                .ok_or_else(|| io(&entry.path(), "the name is not UTF-8"))?
                .replace('\\', "/");
            entries.push(Entry {
                name,
                path: entry.path(),
                mode: match rel == plan.executable {
                    true => EXECUTABLE,
                    false => PLAIN,
                },
            });
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

/// Opens `entry` with its size.
fn open(entry: &Entry) -> Result<(BufReader<File>, u64), PackageError> {
    let file = File::open(&entry.path).map_err(|e| io(&entry.path, e))?;
    let size = file.metadata().map_err(|e| io(&entry.path, e))?.len();
    Ok((BufReader::new(file), size))
}

fn tar_gz(file: impl Write, entries: &[Entry]) -> Result<(), PackageError> {
    let gzip = GzBuilder::new()
        .mtime(0)
        .operating_system(GZIP_NO_OS)
        .write(file, Compression::new(6));
    let mut tar = tar::Builder::new(gzip);
    for entry in entries {
        let (content, size) = open(entry)?;
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(size);
        header.set_mode(entry.mode);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(TIME);
        tar.append_data(&mut header, &entry.name, content)
            .map_err(|e| io(&entry.path, e))?;
    }
    let finish = || tar.into_inner()?.finish()?.flush();
    finish().map_err(archive_error)
}

fn zip(file: impl Write + Seek, entries: &[Entry]) -> Result<(), PackageError> {
    let mut zip = ZipWriter::new(file);
    for entry in entries {
        let (mut content, size) = open(entry)?;
        zip.add(&entry.name, entry.mode, size, &mut content)
            .map_err(|e| io(&entry.path, e))?;
    }
    zip.finish().map(|_| ()).map_err(archive_error)
}

fn archive_error(e: impl std::fmt::Display) -> PackageError {
    PackageError::Bundle(format!("writing the archive: {e}"))
}
