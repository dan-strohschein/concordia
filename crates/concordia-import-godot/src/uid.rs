//! `uid://` references and their resolution through `.uid` files, `.import` files and headers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::import_file::ImportFile;
use crate::res_path::ResPath;
use crate::text::{ParseError, ParseErrorKind, Span, parse_document};
use crate::typed;

/// A Godot resource uid (the text after `uid://`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uid(String);

/// Where a resolved reference's path came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedBy {
    /// The uid is known; its file wins over the written path.
    Uid,
    /// There is no uid; the written path is used.
    Path,
    /// The uid is unknown to the index; the written path is used, as Godot does.
    UnknownUid,
}

/// The file a reference resolves to, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// The file.
    pub path: ResPath,
    /// How it was found.
    pub by: ResolvedBy,
}

/// Which kind of file declared a uid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UidSource {
    /// A `<file>.uid` sidecar (Godot 4.4+, scripts and shaders).
    UidFile,
    /// The `[remap] uid=` of a `<file>.import`.
    ImportFile,
    /// The `uid=` of a tscn or tres header.
    ResourceHeader,
}

/// A uid → file map for one project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UidIndex {
    entries: BTreeMap<Uid, (ResPath, UidSource)>,
}

/// One file a project scan could not use.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanIssue {
    /// The file.
    pub file: PathBuf,
    /// What went wrong.
    pub problem: ScanProblem,
}

/// What went wrong with one file during a scan.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ScanProblem {
    /// It could not be read.
    #[error("unreadable: {0}")]
    Io(String),
    /// It did not parse.
    #[error("{0}")]
    Parse(ParseError),
    /// Its uid is already claimed by another file, which keeps it.
    #[error("uid {uid} is already used by {kept}")]
    DuplicateUid {
        /// The uid.
        uid: Uid,
        /// The file that keeps it.
        kept: ResPath,
    },
}

/// The index from a project scan, and the files it could not use.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScanReport {
    /// The uids found.
    pub index: UidIndex,
    /// Files skipped, with why.
    pub issues: Vec<ScanIssue>,
}

impl Uid {
    /// Parses `uid://...`; Godot's `uid://<invalid>` placeholder is `None`.
    pub fn parse(text: &str) -> Result<Option<Self>, ParseErrorKind> {
        let invalid = || ParseErrorKind::InvalidUid(text.to_owned());
        let id = text.strip_prefix("uid://").ok_or_else(invalid)?;
        if id == "<invalid>" {
            return Ok(None);
        }
        let valid = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        if valid {
            Ok(Some(Self(id.to_owned())))
        } else {
            Err(invalid())
        }
    }

    /// The uid a binary resource stores as a number (`ResourceUID::id_to_text`'s base-34
    /// digits, most significant first); a negative number is Godot's invalid id.
    #[must_use]
    pub fn from_id(id: i64) -> Option<Self> {
        const DIGITS: &[u8; 34] = b"abcdefghijklmnopqrstuvwxy012345678";
        let mut n = u64::try_from(id).ok()?;
        let mut out = Vec::new();
        loop {
            out.push(DIGITS[(n % 34) as usize]);
            n /= 34;
            if n == 0 {
                break;
            }
        }
        out.reverse();
        Some(Self(String::from_utf8(out).ok()?))
    }

    /// The full text, `uid://...`.
    #[must_use]
    pub fn to_text(&self) -> String {
        format!("uid://{}", self.0)
    }
}

impl std::fmt::Display for Uid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "uid://{}", self.0)
    }
}

/// Parses a `.uid` sidecar file: one `uid://...` line.
pub fn parse_uid_file(src: &str) -> Result<Uid, ParseError> {
    let start = src.len() - src.trim_start().len();
    let text = src.trim();
    let span = Span::new(start, start + text.len());
    let invalid = || ParseError::new(ParseErrorKind::InvalidUid(text.to_owned()), span);
    Uid::parse(text)
        .map_err(|kind| ParseError::new(kind, span))?
        .ok_or_else(invalid)
}

impl UidIndex {
    /// An empty index.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Scans the project at `root` for `.uid` files, `.import` files and tscn/tres headers.
    pub fn scan(root: &Path) -> std::io::Result<ScanReport> {
        if !root.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{} is not a directory", root.display()),
            ));
        }
        Ok(Self::scan_files(root, &project_files(root).files))
    }

    /// Reads the uids `files` (under `root`, as [`project_files`] lists them) declare.
    #[must_use]
    pub(crate) fn scan_files(root: &Path, files: &[PathBuf]) -> ScanReport {
        let mut report = ScanReport::default();
        for file in files {
            report.add(root, file);
        }
        report
    }

    /// Records that `uid` names `path`; an existing entry is kept and returned as an error.
    pub fn insert(&mut self, uid: Uid, path: ResPath, source: UidSource) -> Result<(), ResPath> {
        match self.entries.get(&uid) {
            Some((kept, _)) => Err(kept.clone()),
            None => {
                self.entries.insert(uid, (path, source));
                Ok(())
            }
        }
    }

    /// The file `uid` names.
    #[must_use]
    pub fn get(&self, uid: &Uid) -> Option<&ResPath> {
        self.entries.get(uid).map(|(p, _)| p)
    }

    /// Which kind of file declared `uid`.
    #[must_use]
    pub fn source(&self, uid: &Uid) -> Option<UidSource> {
        self.entries.get(uid).map(|(_, s)| *s)
    }

    /// How many uids are known.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no uid is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Resolves a reference written as `uid` plus `path`: a known uid wins over the path.
    #[must_use]
    pub fn resolve(&self, uid: Option<&Uid>, path: &ResPath) -> Resolution {
        let (path, by) = match uid.map(|u| self.get(u)) {
            Some(Some(found)) => (found.clone(), ResolvedBy::Uid),
            Some(None) => (path.clone(), ResolvedBy::UnknownUid),
            None => (path.clone(), ResolvedBy::Path),
        };
        Resolution { path, by }
    }
}

/// A project's files, and the folders left out as Godot leaves them out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFiles {
    /// Every file kept, sorted.
    pub files: Vec<PathBuf>,
    /// Folders skipped with their contents, sorted.
    pub skipped: Vec<(PathBuf, SkippedFolder)>,
}

/// Why a folder under the project root is not part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkippedFolder {
    /// It holds a `.gdignore`, which Godot's editor skips.
    GdIgnore,
    /// It holds its own `project.godot`: another project (a vendored checkout's test project).
    NestedProject,
}

impl SkippedFolder {
    /// Why `dir` is skipped, if it is (the project root never is).
    fn of(dir: &Path) -> Option<Self> {
        if dir.join(".gdignore").is_file() {
            Some(Self::GdIgnore)
        } else if dir.join("project.godot").is_file() {
            Some(Self::NestedProject)
        } else {
            None
        }
    }
}

/// Every visible file under `root`, sorted. Hidden folders such as `.godot` are skipped, and
/// so are folders with a `.gdignore` or their own `project.godot` (listed in `skipped`).
#[must_use]
pub fn project_files(root: &Path) -> ProjectFiles {
    let skipped = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = std::sync::Arc::clone(&skipped);
    let files = ignore::WalkBuilder::new(root)
        .hidden(true)
        .ignore(false)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .parents(false)
        .sort_by_file_path(Path::cmp)
        .filter_entry(move |e| {
            let is_dir = e.depth() > 0 && e.file_type().is_some_and(|t| t.is_dir());
            match is_dir.then(|| SkippedFolder::of(e.path())).flatten() {
                Some(why) => {
                    if let Ok(mut list) = record.lock() {
                        list.push((e.path().to_path_buf(), why));
                    }
                    false
                }
                None => true,
            }
        })
        .build()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(ignore::DirEntry::into_path)
        .collect();
    let skipped = skipped.lock().map(|l| l.clone()).unwrap_or_default();
    ProjectFiles { files, skipped }
}

/// Which declaration a file holds, and the file the uid names.
fn classify(root: &Path, file: &Path) -> Option<(UidSource, ResPath)> {
    let path = ResPath::from_fs(root, file)?;
    let name = path.relative();
    if name.ends_with(".uid") {
        Some((UidSource::UidFile, path.strip_suffix(".uid")?))
    } else if name.ends_with(".import") {
        Some((UidSource::ImportFile, path.strip_suffix(".import")?))
    } else if name.ends_with(".tscn") || name.ends_with(".tres") || name.ends_with(".res") {
        Some((UidSource::ResourceHeader, path))
    } else {
        None
    }
}

/// The uid one file declares, if any.
fn declared_uid(source: UidSource, bytes: &[u8]) -> Result<Option<Uid>, ParseError> {
    if source == UidSource::ResourceHeader && crate::binary::is_binary(bytes) {
        return header_uid(&crate::binary::parse_binary(bytes)?);
    }
    let src = std::str::from_utf8(bytes).map_err(|e| {
        ParseError::new(
            ParseErrorKind::Binary(format!("not UTF-8 text: {e}")),
            Span::default(),
        )
    })?;
    match source {
        UidSource::UidFile => parse_uid_file(src).map(Some),
        UidSource::ImportFile => ImportFile::parse(src).map(|f| f.remap.uid),
        UidSource::ResourceHeader => header_uid(&parse_document(src)?),
    }
}

/// The `uid=` of a document's header section.
fn header_uid(doc: &crate::text::TextDocument) -> Result<Option<Uid>, ParseError> {
    match doc.sections.first() {
        Some(header) => typed::uid(&header.tag.attributes, "uid"),
        None => Ok(None),
    }
}

impl ScanReport {
    /// Reads one file's uid into the index, or records why it could not.
    fn add(&mut self, root: &Path, file: &Path) {
        let Some((source, path)) = classify(root, file) else {
            return;
        };
        let issue = |problem| ScanIssue {
            file: file.to_path_buf(),
            problem,
        };
        let uid = std::fs::read(file)
            .map_err(|e| ScanProblem::Io(e.to_string()))
            .and_then(|bytes| declared_uid(source, &bytes).map_err(ScanProblem::Parse));
        match uid {
            Ok(Some(uid)) => {
                if let Err(kept) = self.index.insert(uid.clone(), path, source) {
                    self.issues
                        .push(issue(ScanProblem::DuplicateUid { uid, kept }));
                }
            }
            Ok(None) => {}
            Err(problem) => self.issues.push(issue(problem)),
        }
    }
}
