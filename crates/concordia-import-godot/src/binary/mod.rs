//! Godot 4's binary resource format (`.res`, magic `RSRC`) read into the same `TextDocument`
//! a `.tres` parses to, so `ResourceDocument` and every consumer of it read both alike
//! (M21 21.54).
//!
//! Layout (learned from Godot's MIT-licensed `core/io/resource_format_binary.cpp`): the magic;
//! a header (endianness, real size, engine version, format version, the main type, the import
//! metadata offset, flags, the uid, the script class, reserved words); the string table; the
//! external resources (type, path, uid); the internal resources (`local://id` and an offset);
//! then at each offset the resource's type and its properties as binary variants. The main
//! resource is the last internal one.

mod reader;
mod variant;

use reader::Reader;
use variant::Decoder;

use crate::text::{
    GodotVariant, ParseError, ParseErrorKind, Property, Section, Span, Tag, TextDocument,
};
use crate::uid::Uid;

/// The magic of an uncompressed binary resource.
const MAGIC: &[u8; 4] = b"RSRC";
/// The magic of a compressed one (`FileAccessCompressed` blocks).
const MAGIC_COMPRESSED: &[u8; 4] = b"RSCC";
/// The newest format version read (6: Godot 4.3+, `PackedVector4Array`).
const FORMAT_VERSION: u32 = 6;
/// Sub-resource ids are strings (`local://id`) rather than indexes.
const FLAG_NAMED_SCENE_IDS: u32 = 1;
/// The header and external resources carry uids.
const FLAG_UIDS: u32 = 2;
/// `real_t` values are 64-bit.
const FLAG_REAL_T_IS_DOUBLE: u32 = 4;
/// The header names the resource's script class.
const FLAG_HAS_SCRIPT_CLASS: u32 = 8;
/// Reserved 32-bit words after the header.
const RESERVED_FIELDS: usize = 11;
/// The text format number the document claims (binary has no text format of its own).
const TEXT_FORMAT: i64 = 3;

/// Why a binary resource could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BinaryError(String);

impl BinaryError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl From<BinaryError> for ParseError {
    fn from(e: BinaryError) -> Self {
        ParseError::new(ParseErrorKind::Binary(e.0), Span::default())
    }
}

/// Whether `bytes` start like a binary resource (compressed or not).
#[must_use]
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC) || bytes.starts_with(MAGIC_COMPRESSED)
}

/// Reads a binary resource into the sections a `.tres` holds: `[gd_resource]`, its
/// `[ext_resource]`s, `[sub_resource]`s and `[resource]`.
pub fn parse_binary(bytes: &[u8]) -> Result<TextDocument, ParseError> {
    if bytes.starts_with(MAGIC_COMPRESSED) {
        return Err(BinaryError::new("compressed (RSCC) binary resources are not read").into());
    }
    if !bytes.starts_with(MAGIC) {
        return Err(BinaryError::new("not a binary resource (no RSRC magic)").into());
    }
    let mut r = Reader::new(bytes);
    r.take(MAGIC.len())?;
    let header = read_header(&mut r)?;
    let mut tables = read_tables(&mut r, &header)?;
    let resources = read_resources(&mut r, &mut tables)?;
    Ok(document(&header, &tables, resources))
}

/// The header fields the document keeps.
struct Header {
    format: u32,
    type_name: String,
    uid: Option<Uid>,
    script_class: Option<String>,
    named_ids: bool,
    uids: bool,
}

fn read_header(r: &mut Reader<'_>) -> Result<Header, BinaryError> {
    if r.u32()? != 0 {
        return Err(BinaryError::new("big-endian binary resources are not read"));
    }
    r.u32()?; // use_real64: superseded by the flag below.
    let major = r.u32()?;
    r.u32()?; // minor
    let format = r.u32()?;
    if major > 4 || format > FORMAT_VERSION {
        return Err(BinaryError::new(format!(
            "format {format} (Godot {major}) is newer than the {FORMAT_VERSION} read"
        )));
    }
    let type_name = r.string()?;
    r.u64()?; // import metadata offset: only imported resources have it; not needed here.
    let flags = r.u32()?;
    r.real64 = flags & FLAG_REAL_T_IS_DOUBLE != 0;
    let uids = flags & FLAG_UIDS != 0;
    let uid_raw = r.i64()?;
    let script_class = match flags & FLAG_HAS_SCRIPT_CLASS != 0 {
        true => Some(r.string()?).filter(|s| !s.is_empty()),
        false => None,
    };
    for _ in 0..RESERVED_FIELDS {
        r.u32()?;
    }
    Ok(Header {
        format,
        type_name,
        uid: uids.then(|| Uid::from_id(uid_raw)).flatten(),
        script_class,
        named_ids: flags & FLAG_NAMED_SCENE_IDS != 0,
        uids,
    })
}

/// An external resource: another file.
struct External {
    type_name: String,
    path: String,
    uid: Option<Uid>,
}

/// An internal resource: its id and where its data starts.
struct Internal {
    id: String,
    offset: u64,
}

/// The string table and the resource tables variants refer into.
pub(super) struct Tables {
    format: u32,
    named_ids: bool,
    strings: Vec<String>,
    externals: Vec<External>,
    internals: Vec<Internal>,
}

impl Tables {
    /// A name: an index into the string table, or (top bit set) an inline string.
    fn name(&self, r: &mut Reader<'_>) -> Result<String, BinaryError> {
        let id = r.u32()?;
        if id & 0x8000_0000 != 0 {
            return r.string_of((id & 0x7FFF_FFFF) as usize);
        }
        self.strings.get(id as usize).cloned().ok_or_else(|| {
            BinaryError::new(format!(
                "string {id} is not in the {}-entry table",
                self.strings.len()
            ))
        })
    }

    /// The sub-resource id an internal reference names.
    fn internal_ref(&self, index: u32) -> Result<String, BinaryError> {
        let found = match self.named_ids {
            true => self.internals.get(index as usize).map(|i| i.id.clone()),
            false => {
                Some(index.to_string()).filter(|id| self.internals.iter().any(|i| &i.id == id))
            }
        };
        found.ok_or_else(|| BinaryError::new(format!("internal resource {index} is not declared")))
    }

    /// The ext-resource id an external index names.
    fn external_ref(&self, index: usize) -> Result<String, BinaryError> {
        match index < self.externals.len() {
            true => Ok(external_id(index)),
            false => Err(BinaryError::new(format!(
                "external resource {index} is not declared ({} are)",
                self.externals.len()
            ))),
        }
    }

    /// Declares an external resource named inline (old files); returns its id.
    fn add_external(&mut self, type_name: String, path: String, uid: Option<Uid>) -> String {
        self.externals.push(External {
            type_name,
            path,
            uid,
        });
        external_id(self.externals.len() - 1)
    }
}

/// The `ExtResource` id of the `index`th external resource.
fn external_id(index: usize) -> String {
    (index + 1).to_string()
}

fn read_tables(r: &mut Reader<'_>, header: &Header) -> Result<Tables, BinaryError> {
    let strings = (0..r.count(4)?)
        .map(|_| r.string())
        .collect::<Result<_, _>>()?;
    let mut externals = Vec::new();
    for _ in 0..r.count(8)? {
        let type_name = r.string()?;
        let path = r.string()?;
        let uid = match header.uids {
            true => Uid::from_id(r.i64()?),
            false => None,
        };
        externals.push(External {
            type_name,
            path,
            uid,
        });
    }
    let mut internals = Vec::new();
    for index in 0..r.count(12)? {
        let path = r.string()?;
        let offset = r.u64()?;
        internals.push(Internal {
            id: internal_id(&path, index),
            offset,
        });
    }
    Ok(Tables {
        format: header.format,
        named_ids: header.named_ids,
        strings,
        externals,
        internals,
    })
}

/// `local://id` → `id`; an old `path::n` → `n`; else the index.
fn internal_id(path: &str, index: usize) -> String {
    if let Some(id) = path.strip_prefix("local://") {
        return id.to_owned();
    }
    match path.rsplit_once("::") {
        Some((_, n)) if !n.is_empty() => n.to_owned(),
        _ => index.to_string(),
    }
}

/// One internal resource: its type and properties.
struct Resource {
    id: String,
    type_name: String,
    properties: Vec<Property>,
}

fn read_resources(r: &mut Reader<'_>, tables: &mut Tables) -> Result<Vec<Resource>, BinaryError> {
    if tables.internals.is_empty() {
        return Err(BinaryError::new("the file holds no resource"));
    }
    let starts: Vec<(String, u64)> = tables
        .internals
        .iter()
        .map(|i| (i.id.clone(), i.offset))
        .collect();
    let mut out = Vec::with_capacity(starts.len());
    for (id, offset) in starts {
        r.seek(offset)?;
        let type_name = r.string()?;
        let properties = read_properties(r, tables)
            .map_err(|e| BinaryError::new(format!("{type_name} {id:?}: {}", e.0)))?;
        out.push(Resource {
            id,
            type_name,
            properties,
        });
    }
    Ok(out)
}

fn read_properties(r: &mut Reader<'_>, tables: &mut Tables) -> Result<Vec<Property>, BinaryError> {
    let n = r.count(8)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let key = tables.name(r)?;
        if key.is_empty() {
            return Err(BinaryError::new("a property has no name"));
        }
        let value = Decoder::new(tables)
            .variant(r)
            .map_err(|e| BinaryError::new(format!("property {key:?}: {}", e.0)))?;
        if !is_unset_script(&key, &value) {
            out.push(property(&key, value));
        }
    }
    Ok(out)
}

/// `script = null`: the binary saver writes it, the text saver doesn't; both mean no script.
fn is_unset_script(key: &str, value: &GodotVariant) -> bool {
    key == "script" && *value == GodotVariant::Nil
}

/// The document a `.tres` of the same resource parses to.
fn document(header: &Header, tables: &Tables, mut resources: Vec<Resource>) -> TextDocument {
    let main = resources.pop();
    let mut sections = vec![section(
        "gd_resource",
        header_attributes(header),
        Vec::new(),
    )];
    for (index, e) in tables.externals.iter().enumerate() {
        let mut attrs = vec![property("type", string(&e.type_name))];
        if let Some(uid) = &e.uid {
            attrs.push(property("uid", string(&uid.to_text())));
        }
        attrs.push(property("path", string(&e.path)));
        attrs.push(property("id", string(&external_id(index))));
        sections.push(section("ext_resource", attrs, Vec::new()));
    }
    for res in resources {
        let attrs = vec![
            property("type", string(&res.type_name)),
            property("id", string(&res.id)),
        ];
        sections.push(section("sub_resource", attrs, res.properties));
    }
    if let Some(main) = main {
        sections.push(section("resource", Vec::new(), main.properties));
    }
    TextDocument {
        preamble: Vec::new(),
        sections,
    }
}

fn header_attributes(header: &Header) -> Vec<Property> {
    let mut attrs = vec![property("type", string(&header.type_name))];
    if let Some(class) = &header.script_class {
        attrs.push(property("script_class", string(class)));
    }
    attrs.push(property("format", GodotVariant::Int(TEXT_FORMAT)));
    if let Some(uid) = &header.uid {
        attrs.push(property("uid", string(&uid.to_text())));
    }
    attrs
}

fn string(s: &str) -> GodotVariant {
    GodotVariant::String(s.to_owned())
}

fn property(key: &str, value: GodotVariant) -> Property {
    Property {
        key: key.to_owned(),
        value,
        span: Span::default(),
    }
}

fn section(name: &str, attributes: Vec<Property>, properties: Vec<Property>) -> Section {
    Section {
        tag: Tag {
            name: name.to_owned(),
            attributes,
            span: Span::default(),
        },
        properties,
        span: Span::default(),
    }
}
