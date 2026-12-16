//! The tscn/tres model: header, external and sub-resources, nodes, connections, `[resource]`.

use std::collections::HashSet;

use crate::res_path::ResPath;
use crate::text::{
    Format, GodotVariant, ParseError, ParseErrorKind, Property, PropertyList, ResourceRef, Section,
    Span, TextDocument, TypeSpec, parse_document,
};
use crate::typed;
use crate::uid::Uid;

/// Whether a file is a scene (`[gd_scene]`, tscn) or a resource (`[gd_resource]`, tres).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentKind {
    /// A `.tscn` packed scene.
    Scene,
    /// A `.tres` resource.
    Resource,
}

/// The `[gd_scene ...]` or `[gd_resource ...]` header.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// Scene or resource.
    pub kind: DocumentKind,
    /// `format=`.
    pub format: Format,
    /// `uid=`, if the file has one.
    pub uid: Option<Uid>,
    /// `load_steps=` (written by Godot before 4.6).
    pub load_steps: Option<u32>,
    /// `type=` of a resource file.
    pub resource_type: Option<String>,
    /// `script_class=`: the global class name of the resource's script.
    pub script_class: Option<String>,
    /// Attributes this model does not name, kept verbatim.
    pub extra: Vec<Property>,
    /// The header tag.
    pub span: Span,
}

/// An `[ext_resource]`: a file this one depends on.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtResource {
    /// `id=`, used by `ExtResource("id")`.
    pub id: String,
    /// `type=`.
    pub type_name: String,
    /// `uid=`, which wins over a stale `path`.
    pub uid: Option<Uid>,
    /// `path=`.
    pub path: ResPath,
    /// Attributes this model does not name, kept verbatim.
    pub extra: Vec<Property>,
    /// The section.
    pub span: Span,
}

/// A `[sub_resource]`: a resource embedded in this file.
#[derive(Debug, Clone, PartialEq)]
pub struct SubResource {
    /// `id=`, used by `SubResource("id")`.
    pub id: String,
    /// `type=`.
    pub type_name: String,
    /// Its properties, in source order.
    pub properties: Vec<Property>,
    /// Attributes this model does not name, kept verbatim.
    pub extra: Vec<Property>,
    /// The section.
    pub span: Span,
}

/// A `[node]` of a scene.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// `name=`.
    pub name: String,
    /// `type=`; absent on instances and on overrides of an instanced scene's nodes.
    pub type_name: Option<String>,
    /// `parent=`: `.` for the root's children, absent on the root.
    pub parent: Option<String>,
    /// `instance=`: the scene this node instances.
    pub instance: Option<ResourceRef>,
    /// `instance_placeholder=`: a scene loaded later, at run time.
    pub instance_placeholder: Option<ResPath>,
    /// `owner=` (older files).
    pub owner: Option<String>,
    /// `groups=`.
    pub groups: Vec<String>,
    /// `unique_id=` (Godot 4.6+).
    pub unique_id: Option<i64>,
    /// `index=`: the child index of an override inside an instance.
    pub index: Option<i64>,
    /// Attributes this model does not name, kept verbatim.
    pub extra: Vec<Property>,
    /// Its properties, in source order.
    pub properties: Vec<Property>,
    /// The section.
    pub span: Span,
}

/// A `[connection]`: a signal wired to a method.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    /// `signal=`.
    pub signal: String,
    /// `from=`: the emitting node's path.
    pub from: String,
    /// `to=`: the receiving node's path.
    pub to: String,
    /// `method=`.
    pub method: String,
    /// `flags=` (`CONNECT_*` bits).
    pub flags: Option<i64>,
    /// `binds=`: extra arguments.
    pub binds: Vec<GodotVariant>,
    /// `unbinds=`: how many trailing arguments are dropped.
    pub unbinds: Option<i64>,
    /// Attributes this model does not name, kept verbatim.
    pub extra: Vec<Property>,
    /// The section.
    pub span: Span,
}

/// An `[editable path=...]`: an instance whose children are editable here.
#[derive(Debug, Clone, PartialEq)]
pub struct Editable {
    /// The instance node's path.
    pub path: String,
    /// The section.
    pub span: Span,
}

/// The `[resource]` section of a tres: the main resource's properties.
#[derive(Debug, Clone, PartialEq)]
pub struct MainResource {
    /// Its properties, in source order.
    pub properties: Vec<Property>,
    /// The section.
    pub span: Span,
}

/// A parsed tscn or tres file.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceDocument {
    /// The header.
    pub header: Header,
    /// The `[ext_resource]` sections, in order.
    pub ext_resources: Vec<ExtResource>,
    /// The `[sub_resource]` sections, in order.
    pub sub_resources: Vec<SubResource>,
    /// The `[node]` sections, in order (scenes only).
    pub nodes: Vec<Node>,
    /// The `[connection]` sections, in order (scenes only).
    pub connections: Vec<Connection>,
    /// The `[editable]` sections, in order (scenes only).
    pub editables: Vec<Editable>,
    /// The `[resource]` section (resources only).
    pub resource: Option<MainResource>,
}

impl ResourceDocument {
    /// Parses a tscn or tres file.
    pub fn parse(src: &str) -> Result<Self, ParseError> {
        Self::from_text(&parse_document(src)?)
    }

    /// Parses a file's bytes: a binary resource (`RSRC`) or UTF-8 tscn/tres text.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ParseError> {
        if crate::binary::is_binary(bytes) {
            return Self::from_text(&crate::binary::parse_binary(bytes)?);
        }
        let text = std::str::from_utf8(bytes).map_err(|e| {
            ParseError::new(
                ParseErrorKind::Binary(format!("neither UTF-8 text nor a binary resource: {e}")),
                Span::default(),
            )
        })?;
        Self::parse(text)
    }

    /// Builds the model from an already-parsed text document.
    pub fn from_text(text: &TextDocument) -> Result<Self, ParseError> {
        if let Some(stray) = text.preamble.first() {
            return Err(ParseError::new(
                ParseErrorKind::Expected {
                    expected: "a [gd_scene] or [gd_resource] header first",
                    found: format!("key {:?}", stray.key),
                },
                stray.span,
            ));
        }
        let Some((first, rest)) = text.sections.split_first() else {
            return Err(ParseError::new(
                ParseErrorKind::Expected {
                    expected: "a [gd_scene] or [gd_resource] header",
                    found: "end of input".into(),
                },
                Span::default(),
            ));
        };
        let mut builder = Builder::new(Header::read(first)?);
        for section in rest {
            builder.add(section)?;
        }
        Ok(builder.doc)
    }

    /// The `[ext_resource]` with `id`.
    #[must_use]
    pub fn ext_resource(&self, id: &str) -> Option<&ExtResource> {
        self.ext_resources.iter().find(|e| e.id == id)
    }

    /// The `[sub_resource]` with `id`.
    #[must_use]
    pub fn sub_resource(&self, id: &str) -> Option<&SubResource> {
        self.sub_resources.iter().find(|s| s.id == id)
    }
}

const HEADER_KEYS: &[&str] = &["format", "uid", "load_steps", "type", "script_class"];

impl Header {
    fn read(section: &Section) -> Result<Self, ParseError> {
        let tag = &section.tag;
        let kind = match tag.name.as_str() {
            "gd_scene" => DocumentKind::Scene,
            "gd_resource" => DocumentKind::Resource,
            other => {
                return Err(ParseError::new(
                    ParseErrorKind::Expected {
                        expected: "a [gd_scene] or [gd_resource] header",
                        found: format!("[{other}]"),
                    },
                    tag.span,
                ));
            }
        };
        if let Some(stray) = section.properties.first() {
            return Err(ParseError::new(
                ParseErrorKind::UnexpectedSection(format!("{} body", tag.name)),
                stray.span,
            ));
        }
        let attrs = &tag.attributes;
        let number = typed::required(typed::int(attrs, "format")?, tag, "format")?;
        let format = Format::from_number(number)
            .ok_or_else(|| ParseError::new(ParseErrorKind::UnsupportedFormat(number), tag.span))?;
        Ok(Self {
            kind,
            format,
            uid: typed::uid(attrs, "uid")?,
            load_steps: load_steps(attrs)?,
            resource_type: typed::string(attrs, "type")?,
            script_class: typed::string(attrs, "script_class")?,
            extra: typed::extra(attrs, HEADER_KEYS),
            span: tag.span,
        })
    }
}

fn load_steps(attrs: &[Property]) -> Result<Option<u32>, ParseError> {
    let Some(n) = typed::int(attrs, "load_steps")? else {
        return Ok(None);
    };
    u32::try_from(n).map(Some).map_err(|_| {
        let p = attrs.entry("load_steps").expect("just read");
        typed::wrong_type(p, "a non-negative integer")
    })
}

/// Builds a document section by section, checking ids, references and the node tree.
struct Builder {
    doc: ResourceDocument,
    ext_ids: HashSet<String>,
    sub_ids: HashSet<String>,
}

impl Builder {
    fn new(header: Header) -> Self {
        Self {
            doc: ResourceDocument {
                header,
                ext_resources: Vec::new(),
                sub_resources: Vec::new(),
                nodes: Vec::new(),
                connections: Vec::new(),
                editables: Vec::new(),
                resource: None,
            },
            ext_ids: HashSet::new(),
            sub_ids: HashSet::new(),
        }
    }

    fn is_scene(&self) -> bool {
        self.doc.header.kind == DocumentKind::Scene
    }

    fn add(&mut self, section: &Section) -> Result<(), ParseError> {
        let name = section.tag.name.as_str();
        let allowed = match name {
            "ext_resource" | "sub_resource" => true,
            "node" | "connection" | "editable" => self.is_scene(),
            "resource" => !self.is_scene() && self.doc.resource.is_none(),
            _ => false,
        };
        if !allowed {
            return Err(ParseError::new(
                ParseErrorKind::UnexpectedSection(name.to_owned()),
                section.tag.span,
            ));
        }
        self.check_references(&section.tag.attributes)?;
        self.check_references(&section.properties)?;
        match name {
            "ext_resource" => self.ext_resource(section),
            "sub_resource" => self.sub_resource(section),
            "node" => self.node(section),
            "connection" => self.connection(section),
            "editable" => self.editable(section),
            _ => {
                self.doc.resource = Some(MainResource {
                    properties: section.properties.clone(),
                    span: section.span,
                });
                Ok(())
            }
        }
    }

    fn check_references(&self, props: &[Property]) -> Result<(), ParseError> {
        let mut missing = None;
        for p in props {
            p.value.visit(&mut |v| {
                if missing.is_none() {
                    missing = self.undeclared(v);
                }
            });
            if let Some(reference) = missing {
                return Err(ParseError::new(
                    ParseErrorKind::UndeclaredReference(reference.to_string()),
                    p.span,
                ));
            }
        }
        Ok(())
    }

    /// The first reference in `value` itself (not nested) that is not declared yet.
    fn undeclared(&self, value: &GodotVariant) -> Option<ResourceRef> {
        let script = |spec: &TypeSpec| match spec {
            TypeSpec::Script(r) => Some(r.clone()),
            TypeSpec::Named(_) => None,
        };
        let refs: Vec<ResourceRef> = match value {
            GodotVariant::Resource(r) => vec![r.clone()],
            GodotVariant::TypedArray { element, .. } => script(element).into_iter().collect(),
            GodotVariant::TypedDictionary { key, value, .. } => {
                script(key).into_iter().chain(script(value)).collect()
            }
            _ => Vec::new(),
        };
        refs.into_iter().find(|r| !self.declared(r))
    }

    fn declared(&self, r: &ResourceRef) -> bool {
        match r {
            ResourceRef::External(id) => self.ext_ids.contains(id),
            ResourceRef::Internal(id) => self.sub_ids.contains(id),
        }
    }

    fn claim_id(ids: &mut HashSet<String>, id: &str, section: &Section) -> Result<(), ParseError> {
        if ids.insert(id.to_owned()) {
            Ok(())
        } else {
            Err(ParseError::new(
                ParseErrorKind::DuplicateId(format!("{} {id:?}", section.tag.name)),
                section.tag.span,
            ))
        }
    }

    fn ext_resource(&mut self, section: &Section) -> Result<(), ParseError> {
        let tag = &section.tag;
        let attrs = &tag.attributes;
        let id = typed::required(typed::string(attrs, "id")?, tag, "id")?;
        let ext = ExtResource {
            type_name: typed::required(typed::string(attrs, "type")?, tag, "type")?,
            uid: typed::uid(attrs, "uid")?,
            path: typed::required(typed::res_path(attrs, "path")?, tag, "path")?,
            extra: typed::extra(attrs, &["id", "type", "uid", "path"]),
            span: section.span,
            id,
        };
        Self::claim_id(&mut self.ext_ids, &ext.id, section)?;
        self.doc.ext_resources.push(ext);
        Ok(())
    }

    fn sub_resource(&mut self, section: &Section) -> Result<(), ParseError> {
        let tag = &section.tag;
        let attrs = &tag.attributes;
        let sub = SubResource {
            id: typed::required(typed::string(attrs, "id")?, tag, "id")?,
            type_name: typed::required(typed::string(attrs, "type")?, tag, "type")?,
            properties: section.properties.clone(),
            extra: typed::extra(attrs, &["id", "type"]),
            span: section.span,
        };
        Self::claim_id(&mut self.sub_ids, &sub.id, section)?;
        self.doc.sub_resources.push(sub);
        Ok(())
    }

    fn node(&mut self, section: &Section) -> Result<(), ParseError> {
        let node = Node::read(section)?;
        let has_root = !self.doc.nodes.is_empty();
        let problem = match (&node.parent, has_root) {
            (None, true) => Some("a second node without a parent"),
            (Some(_), false) => Some("the first node has a parent"),
            _ => None,
        };
        if let Some(problem) = problem {
            return Err(ParseError::new(
                ParseErrorKind::InvalidTree(format!("{problem} ({:?})", node.name)),
                section.tag.span,
            ));
        }
        self.doc.nodes.push(node);
        Ok(())
    }

    fn connection(&mut self, section: &Section) -> Result<(), ParseError> {
        let tag = &section.tag;
        let attrs = &tag.attributes;
        let need = |key: &'static str| -> Result<String, ParseError> {
            typed::required(typed::string(attrs, key)?, tag, key)
        };
        let binds = match attrs.entry("binds") {
            None => Vec::new(),
            Some(p) => p
                .value
                .as_array()
                .ok_or_else(|| typed::wrong_type(p, "an array"))?
                .to_vec(),
        };
        self.doc.connections.push(Connection {
            signal: need("signal")?,
            from: need("from")?,
            to: need("to")?,
            method: need("method")?,
            flags: typed::int(attrs, "flags")?,
            binds,
            unbinds: typed::int(attrs, "unbinds")?,
            extra: typed::extra(
                attrs,
                &[
                    "signal", "from", "to", "method", "flags", "binds", "unbinds",
                ],
            ),
            span: section.span,
        });
        Ok(())
    }

    fn editable(&mut self, section: &Section) -> Result<(), ParseError> {
        let tag = &section.tag;
        let path = typed::required(typed::string(&tag.attributes, "path")?, tag, "path")?;
        self.doc.editables.push(Editable {
            path,
            span: section.span,
        });
        Ok(())
    }
}

const NODE_KEYS: &[&str] = &[
    "name",
    "type",
    "parent",
    "instance",
    "instance_placeholder",
    "owner",
    "groups",
    "unique_id",
    "index",
];

impl Node {
    fn read(section: &Section) -> Result<Self, ParseError> {
        let tag = &section.tag;
        let attrs = &tag.attributes;
        Ok(Self {
            name: typed::required(typed::string(attrs, "name")?, tag, "name")?,
            type_name: typed::string(attrs, "type")?,
            parent: typed::string(attrs, "parent")?,
            instance: instance(attrs)?,
            instance_placeholder: typed::res_path(attrs, "instance_placeholder")?,
            owner: typed::string(attrs, "owner")?,
            groups: groups(attrs)?,
            unique_id: typed::int(attrs, "unique_id")?,
            index: index(attrs)?,
            extra: typed::extra(attrs, NODE_KEYS),
            properties: section.properties.clone(),
            span: section.span,
        })
    }
}

fn instance(attrs: &[Property]) -> Result<Option<ResourceRef>, ParseError> {
    let Some(p) = attrs.entry("instance") else {
        return Ok(None);
    };
    match &p.value {
        GodotVariant::Resource(r @ ResourceRef::External(_)) => Ok(Some(r.clone())),
        _ => Err(typed::wrong_type(p, "an ExtResource")),
    }
}

fn groups(attrs: &[Property]) -> Result<Vec<String>, ParseError> {
    let Some(p) = attrs.entry("groups") else {
        return Ok(Vec::new());
    };
    let not_strings = || typed::wrong_type(p, "an array of strings");
    match &p.value {
        GodotVariant::PackedStringArray(items) => Ok(items.clone()),
        other => other
            .as_array()
            .ok_or_else(not_strings)?
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(not_strings))
            .collect(),
    }
}

/// `index=`, which Godot writes as a quoted number.
fn index(attrs: &[Property]) -> Result<Option<i64>, ParseError> {
    let Some(p) = attrs.entry("index") else {
        return Ok(None);
    };
    let parsed = match &p.value {
        GodotVariant::Int(i) => Some(*i),
        GodotVariant::String(s) => s.parse().ok(),
        _ => None,
    };
    parsed
        .map(Some)
        .ok_or_else(|| typed::wrong_type(p, "an integer"))
}
