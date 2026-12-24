//! Layout fingerprints: a hash of what a positional decoder (postcard) of a type depends on, so
//! data stored under a key that includes it goes stale when the layout changes (ADR-0545).

use std::collections::BTreeSet;

use crate::info::{FieldInfo, Shape, TypeInfo, TypeRef, VariantShape};

/// BLAKE3 of the wire layouts of `types` and every type they reach: names, field and variant
/// order and payload shapes; docs, defaults, ranges and widgets are left out.
pub fn layout_fingerprint(types: &[&'static TypeInfo]) -> [u8; 32] {
    let mut feed = Feed {
        hasher: blake3::Hasher::new(),
        seen: BTreeSet::new(),
    };
    feed.text("concordia-layout-v1");
    for info in types {
        feed.ty(info);
    }
    *feed.hasher.finalize().as_bytes()
}

struct Feed {
    hasher: blake3::Hasher,
    /// Definitions already described (a second mention is its name only; breaks recursion).
    seen: BTreeSet<&'static str>,
}

impl Feed {
    fn text(&mut self, s: &str) {
        self.hasher.update(&(s.len() as u64).to_le_bytes());
        self.hasher.update(s.as_bytes());
    }

    fn count(&mut self, n: usize) {
        self.hasher.update(&(n as u64).to_le_bytes());
    }

    fn ty(&mut self, info: &'static TypeInfo) {
        self.text(info.name);
        if info.is_definition() && !self.seen.insert(info.name) {
            return;
        }
        self.shape(&info.shape);
    }

    fn refs(&mut self, refs: &[TypeRef]) {
        self.count(refs.len());
        for r in refs {
            self.ty(r.info());
        }
    }

    fn fields(&mut self, fields: &[FieldInfo]) {
        self.count(fields.len());
        for field in fields {
            self.text(field.name);
            self.ty(field.ty.info());
        }
    }

    fn shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Primitive(p) => self.text(&format!("primitive {p:?}")),
            Shape::Struct { fields, .. } => {
                self.text("struct");
                self.fields(fields);
            }
            Shape::TupleStruct { fields } => {
                self.text("tuple struct");
                self.refs(fields);
            }
            Shape::Newtype { inner, .. } => {
                self.text("newtype");
                self.ty(inner.info());
            }
            Shape::Unit => self.text("unit"),
            Shape::Enum { variants } => {
                self.text("enum");
                self.count(variants.len());
                for v in variants {
                    self.text(v.name);
                    self.variant(&v.shape);
                }
            }
            Shape::Option(r) => {
                self.text("option");
                self.ty(r.info());
            }
            Shape::List(r) => {
                self.text("list");
                self.ty(r.info());
            }
            Shape::Map { value } => {
                self.text("map");
                self.ty(value.info());
            }
            Shape::Array { elem, len } => {
                self.text("array");
                self.count(*len);
                self.ty(elem.info());
            }
            Shape::Tuple(refs) => {
                self.text("tuple");
                self.refs(refs);
            }
            Shape::Any => self.text("any"),
        }
    }

    fn variant(&mut self, shape: &VariantShape) {
        match shape {
            VariantShape::Unit => self.text("unit"),
            VariantShape::Newtype(r) => {
                self.text("newtype");
                self.ty(r.info());
            }
            VariantShape::Tuple(refs) => {
                self.text("tuple");
                self.refs(refs);
            }
            VariantShape::Struct(fields) => {
                self.text("struct");
                self.fields(fields);
            }
        }
    }
}
