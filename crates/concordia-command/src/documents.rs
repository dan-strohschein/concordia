//! Where document ops read and write text files (M4 4.10c, J17): the project folder, or memory.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use concordia_core::ddc::{Ddc, DdcKey};

/// Text files by project-relative path (`/`-separated, inside the project).
pub trait Documents: Send + Sync + std::fmt::Debug {
    /// The file's text (`None`: absent).
    fn read(&self, path: &str) -> Result<Option<String>, String>;
    /// Writes the file (`None`: deletes it), creating folders as needed.
    fn write(&self, path: &str, text: Option<&str>) -> Result<(), String>;
    /// The file's bytes (`None`: absent).
    fn read_bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        Err(format!("{path}: this document store holds text only"))
    }
    /// Writes the file's bytes (`None`: deletes it), creating folders as needed.
    fn write_bytes(&self, path: &str, _bytes: Option<&[u8]>) -> Result<(), String> {
        Err(format!("{path}: this document store holds text only"))
    }
    /// Keeps `bytes` in the blob store and returns their hash (`bytes_hash`).
    fn put_blob(&self, _bytes: &[u8]) -> Result<String, String> {
        Err("this document store has no blob store".into())
    }
    /// The bytes stored under `key`, if any.
    fn get_blob(&self, _key: &str) -> Result<Option<Vec<u8>>, String> {
        Err("this document store has no blob store".into())
    }
}

/// The content hash file ops and blobs use: the DDC key of the bytes, as hex.
pub fn bytes_hash(bytes: &[u8]) -> String {
    DdcKey::of(&[bytes]).to_string()
}

fn ddc_key(key: &str) -> Result<DdcKey, String> {
    key.parse()
        .map_err(|e: concordia_core::ddc::DdcError| e.to_string())
}

/// BLAKE3 of `text`, as hex (how conflicts name texts).
pub fn text_hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// Checks a document path: relative, `/`-separated, no `..`, not empty.
pub fn check_document_path(path: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("document path {path:?} {why}"));
    if path.is_empty() {
        return bad("is empty");
    }
    if path.contains('\\') {
        return bad("must use `/`");
    }
    for c in Path::new(path).components() {
        if !matches!(c, Component::Normal(_)) {
            return bad("must stay inside the project (relative, no `..`)");
        }
    }
    Ok(())
}

/// Documents in a project folder.
#[derive(Debug, Clone)]
pub struct ProjectDocuments {
    root: PathBuf,
}

impl ProjectDocuments {
    /// Documents under `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn file(&self, path: &str) -> Result<PathBuf, String> {
        check_document_path(path)?;
        Ok(self.root.join(path))
    }
}

impl Documents for ProjectDocuments {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        let file = self.file(path)?;
        match std::fs::read_to_string(&file) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{path}: {e}")),
        }
    }

    fn write(&self, path: &str, text: Option<&str>) -> Result<(), String> {
        let file = self.file(path)?;
        let io = |e: std::io::Error| format!("{path}: {e}");
        match text {
            Some(text) => {
                if let Some(dir) = file.parent() {
                    std::fs::create_dir_all(dir).map_err(io)?;
                }
                std::fs::write(&file, text).map_err(io)
            }
            None => remove(&file).map_err(io),
        }
    }

    fn read_bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let file = self.file(path)?;
        match std::fs::read(&file) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{path}: {e}")),
        }
    }

    fn write_bytes(&self, path: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        let file = self.file(path)?;
        let io = |e: std::io::Error| format!("{path}: {e}");
        match bytes {
            Some(bytes) => {
                if let Some(dir) = file.parent() {
                    std::fs::create_dir_all(dir).map_err(io)?;
                }
                std::fs::write(&file, bytes).map_err(io)
            }
            None => remove(&file).map_err(io),
        }
    }

    fn put_blob(&self, bytes: &[u8]) -> Result<String, String> {
        let key = bytes_hash(bytes);
        self.blobs()
            .put(&ddc_key(&key)?, bytes)
            .map_err(|e| e.to_string())?;
        Ok(key)
    }

    fn get_blob(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        self.blobs().get(&ddc_key(key)?).map_err(|e| e.to_string())
    }
}

impl ProjectDocuments {
    /// Blobs live in the project's DDC (binary data stays in `.concordia/ddc`).
    fn blobs(&self) -> Ddc {
        Ddc::new(self.root.join(".concordia/ddc"))
    }
}

/// Removes a file; absent is fine.
fn remove(file: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Documents in memory (tests, tools).
#[derive(Debug, Default)]
pub struct MemoryDocuments {
    files: Mutex<BTreeMap<String, String>>,
    binary: Mutex<BTreeMap<String, Vec<u8>>>,
    blobs: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Documents for MemoryDocuments {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        check_document_path(path)?;
        Ok(self
            .files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(path)
            .cloned())
    }

    fn write(&self, path: &str, text: Option<&str>) -> Result<(), String> {
        check_document_path(path)?;
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        match text {
            Some(text) => files.insert(path.to_owned(), text.to_owned()),
            None => files.remove(path),
        };
        Ok(())
    }

    fn read_bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        check_document_path(path)?;
        Ok(locked(&self.binary).get(path).cloned())
    }

    fn write_bytes(&self, path: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        check_document_path(path)?;
        let mut files = locked(&self.binary);
        match bytes {
            Some(bytes) => files.insert(path.to_owned(), bytes.to_vec()),
            None => files.remove(path),
        };
        Ok(())
    }

    fn put_blob(&self, bytes: &[u8]) -> Result<String, String> {
        let key = bytes_hash(bytes);
        locked(&self.blobs).insert(key.clone(), bytes.to_vec());
        Ok(key)
    }

    fn get_blob(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        ddc_key(key)?;
        Ok(locked(&self.blobs).get(key).cloned())
    }
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
