//! What a package links, from `cargo metadata`, and the toolchain that builds it.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use super::collect::{Component, Text};
use crate::error::{PackageError, io};

/// One package of the tree.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Package {
    id: String,
    pub(super) name: String,
    pub(super) version: String,
    pub(super) license: Option<String>,
    pub(super) license_file: Option<PathBuf>,
    pub(super) repository: Option<String>,
    /// The registry or repository it came from (none: a path dependency).
    pub(super) source: Option<String>,
    manifest_path: PathBuf,
}

impl Package {
    /// The folder of its sources.
    pub(super) fn dir(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(Path::new("."))
    }

    /// `name version`.
    pub(super) fn label(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dep>,
}

#[derive(Deserialize)]
struct Dep {
    pkg: String,
    dep_kinds: Vec<DepKind>,
}

#[derive(Deserialize)]
struct DepKind {
    /// `dev`, `build`, or none for a normal dependency.
    kind: Option<String>,
}

/// Every package `package` reaches through normal dependencies on `target`, itself included,
/// sorted by name and version.
pub(super) fn closure(
    manifest: &Path,
    package: &str,
    target: &str,
) -> Result<Vec<Package>, PackageError> {
    let args = ["metadata", "--format-version", "1", "--locked"];
    let mut command = tool("CARGO", "cargo", manifest);
    command
        .args(args)
        .args(["--filter-platform", target, "--manifest-path"])
        .arg(manifest);
    let metadata: Metadata = serde_json::from_slice(&output(command)?)
        .map_err(|e| PackageError::Notices(format!("cargo metadata: {e}")))?;
    reach(metadata, package)
}

/// The normal-dependency closure of the path package named `root`.
fn reach(metadata: Metadata, root: &str) -> Result<Vec<Package>, PackageError> {
    let mut packages: BTreeMap<String, Package> = metadata
        .packages
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let nodes: BTreeMap<&str, &Node> = metadata
        .resolve
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n))
        .collect();
    let start = packages
        .values()
        .find(|p| p.name == root && p.source.is_none())
        .ok_or_else(|| PackageError::Notices(format!("the workspace has no package {root:?}")))?
        .id
        .clone();
    let (mut stack, mut seen) = (vec![start], BTreeSet::new());
    while let Some(id) = stack.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(node) = nodes.get(id.as_str()) else {
            continue;
        };
        stack.extend(
            node.deps
                .iter()
                .filter(|d| d.dep_kinds.iter().any(|k| k.kind.is_none()))
                .map(|d| d.pkg.clone()),
        );
    }
    let mut reached: Vec<Package> = seen.iter().filter_map(|id| packages.remove(id)).collect();
    reached.sort_by(|a, b| (&a.name, &a.version, &a.id).cmp(&(&b.name, &b.version, &b.id)));
    Ok(reached)
}

/// The Rust toolchain a workspace builds with.
#[derive(Debug)]
pub(super) struct Toolchain {
    host: String,
    release: String,
    sysroot: PathBuf,
}

impl Toolchain {
    /// The toolchain `rustc` runs as in `manifest`'s folder.
    pub(super) fn of(manifest: &Path) -> Result<Self, PackageError> {
        let rustc = |args: &[&str]| {
            let mut command = tool("RUSTC", "rustc", manifest);
            command.args(args);
            output(command).map(|out| String::from_utf8_lossy(&out).into_owned())
        };
        let version = rustc(&["-vV"])?;
        let field = |name: &str| {
            version
                .lines()
                .find_map(|l| l.strip_prefix(name))
                .map(|v| v.trim().to_owned())
                .ok_or_else(|| PackageError::Notices(format!("rustc -vV has no {name:?} line")))
        };
        Ok(Self {
            host: field("host:")?,
            release: field("release:")?,
            sysroot: PathBuf::from(rustc(&["--print", "sysroot"])?.trim()),
        })
    }

    /// The host target triple.
    pub(super) fn host(&self) -> &str {
        &self.host
    }

    /// The standard library every Rust program links, with the copyright page `rustc` ships.
    pub(super) fn standard_library(&self) -> Result<Component, PackageError> {
        let path = self.sysroot.join("share/doc/rust/COPYRIGHT-library.html");
        let html = std::fs::read_to_string(&path).map_err(|e| {
            PackageError::Notices(format!(
                "the Rust standard library has no licence text: {}: {e}",
                path.display()
            ))
        })?;
        Ok(Component {
            name: "Rust standard library".into(),
            version: self.release.clone(),
            license: "MIT OR Apache-2.0, and its dependencies' licences".into(),
            url: Some("https://www.rust-lang.org".into()),
            texts: vec![Text::new("COPYRIGHT-library", &html_text(&html))],
        })
    }
}

/// `html` as plain text: tags dropped, character references decoded, blank runs collapsed.
pub(super) fn html_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);
        rest = rest[at..].split_once('>').map_or("", |(_, after)| after);
    }
    text.push_str(rest);
    let mut out = String::with_capacity(text.len());
    let mut blank = true;
    for line in decode(&text).lines().map(str::trim_end) {
        if !(line.is_empty() && blank) {
            out.push_str(line);
            out.push('\n');
        }
        blank = line.is_empty();
    }
    out
}

/// `text` with its HTML character references decoded (unknown ones are kept).
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let reference = rest.find(';').filter(|end| *end <= 8);
        match reference.and_then(|end| Some((end, character(&rest[1..end])?))) {
            Some((end, c)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn character(reference: &str) -> Option<char> {
    match reference {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = reference.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

/// The program `var` names (cargo sets it for what it runs), else `name`, run in `manifest`'s
/// folder so its toolchain file applies.
fn tool(var: &str, name: &str, manifest: &Path) -> Command {
    let program = std::env::var_os(var).unwrap_or_else(|| OsString::from(name));
    let mut command = Command::new(program);
    if let Some(dir) = manifest.parent().filter(|d| !d.as_os_str().is_empty()) {
        command.current_dir(dir);
    }
    command
}

/// `command`'s standard output; a failure carries its standard error.
fn output(mut command: Command) -> Result<Vec<u8>, PackageError> {
    let program = PathBuf::from(command.get_program());
    let out = command.output().map_err(|e| io(&program, e))?;
    match out.status.success() {
        true => Ok(out.stdout),
        false => Err(PackageError::Notices(format!(
            "{} failed: {}",
            program.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
    }
}
