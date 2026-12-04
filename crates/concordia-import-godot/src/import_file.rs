//! `.import` sidecars: `[remap]`, `[deps]` and `[params]`.

use crate::res_path::ResPath;
use crate::text::{
    GodotVariant, ParseError, ParseErrorKind, Property, PropertyList, parse_document,
};
use crate::typed;
use crate::uid::Uid;

/// The `[remap]` section: what the importer produced.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Remap {
    /// `importer=`, e.g. `scene`, `texture`, `keep`, `skip`.
    pub importer: Option<String>,
    /// `importer_version=`.
    pub importer_version: Option<i64>,
    /// `type=`: the imported resource type.
    pub resource_type: Option<String>,
    /// `uid=`: the source file's uid.
    pub uid: Option<Uid>,
    /// `path=`: the imported file.
    pub path: Option<ResPath>,
    /// `path.<suffix>=`: per-platform imported files, e.g. (`s3tc`, ...).
    pub platform_paths: Vec<(String, ResPath)>,
    /// `metadata=`.
    pub metadata: Option<GodotVariant>,
    /// `valid=`: false when the import failed.
    pub valid: Option<bool>,
    /// Keys this model does not name, kept verbatim.
    pub extra: Vec<Property>,
}

/// The `[deps]` section: the source and the imported files.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Deps {
    /// `source_file=`.
    pub source_file: Option<ResPath>,
    /// `dest_files=`.
    pub dest_files: Vec<ResPath>,
    /// Keys this model does not name, kept verbatim.
    pub extra: Vec<Property>,
}

/// A parsed `.import` file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportFile {
    /// `[remap]`.
    pub remap: Remap,
    /// `[deps]`.
    pub deps: Deps,
    /// `[params]`: the importer's settings, in source order.
    pub params: Vec<Property>,
}

impl ImportFile {
    /// Parses an `.import` file.
    pub fn parse(src: &str) -> Result<Self, ParseError> {
        let doc = parse_document(src)?;
        if let Some(stray) = doc.preamble.first() {
            return Err(ParseError::new(
                ParseErrorKind::UnexpectedSection(String::new()),
                stray.span,
            ));
        }
        let mut file = Self::default();
        for section in &doc.sections {
            match section.tag.name.as_str() {
                "remap" => file.remap = Remap::read(&section.properties)?,
                "deps" => file.deps = Deps::read(&section.properties)?,
                "params" => file.params.extend(section.properties.iter().cloned()),
                other => {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedSection(other.to_owned()),
                        section.tag.span,
                    ));
                }
            }
        }
        Ok(file)
    }
}

const REMAP_KEYS: &[&str] = &[
    "importer",
    "importer_version",
    "type",
    "uid",
    "path",
    "metadata",
    "valid",
];

impl Remap {
    fn read(props: &[Property]) -> Result<Self, ParseError> {
        let platform_paths = props
            .iter()
            .filter_map(|p| p.key.strip_prefix("path.").map(|suffix| (suffix, p)))
            .map(|(suffix, p)| platform_path(suffix, p))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            importer: typed::string(props, "importer")?,
            importer_version: typed::int(props, "importer_version")?,
            resource_type: typed::string(props, "type")?,
            uid: typed::uid(props, "uid")?,
            path: typed::res_path(props, "path")?,
            platform_paths,
            metadata: props.value("metadata").cloned(),
            valid: typed::boolean(props, "valid")?,
            extra: typed::extra(props, REMAP_KEYS)
                .into_iter()
                .filter(|p| !p.key.starts_with("path."))
                .collect(),
        })
    }
}

fn platform_path(suffix: &str, p: &Property) -> Result<(String, ResPath), ParseError> {
    let text = p
        .value
        .as_str()
        .ok_or_else(|| typed::wrong_type(p, "a res:// path"))?;
    let path = ResPath::new(text).map_err(|kind| ParseError::new(kind, p.span))?;
    Ok((suffix.to_owned(), path))
}

impl Deps {
    fn read(props: &[Property]) -> Result<Self, ParseError> {
        Ok(Self {
            source_file: typed::res_path(props, "source_file")?,
            dest_files: dest_files(props)?,
            extra: typed::extra(props, &["source_file", "dest_files"]),
        })
    }
}

fn dest_files(props: &[Property]) -> Result<Vec<ResPath>, ParseError> {
    let Some(p) = props.entry("dest_files") else {
        return Ok(Vec::new());
    };
    let not_paths = || typed::wrong_type(p, "an array of res:// paths");
    let texts: Vec<&str> = match &p.value {
        GodotVariant::PackedStringArray(items) => items.iter().map(String::as_str).collect(),
        other => other
            .as_array()
            .ok_or_else(not_paths)?
            .iter()
            .map(|v| v.as_str().ok_or_else(not_paths))
            .collect::<Result<_, _>>()?,
    };
    texts
        .into_iter()
        .map(|t| ResPath::new(t).map_err(|kind| ParseError::new(kind, p.span)))
        .collect()
}
