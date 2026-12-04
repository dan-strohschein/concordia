//! The module skeleton: a reflected struct per class (exported and state fields, original
//! names kept), enums, literal constants, and `todo!()` methods pointing at their GDScript.

use std::fmt::Write;

use super::names::{ident, pascal, snake};
use crate::error::TranslateError;
use crate::gdscript::{Class, Constant, EnumDef, Function, Param, Structure, Variable};

/// The derives every generated type carries.
const DERIVES: &str = "#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]";

/// A Rust module skeleton for the script at `path` (`res://...`).
pub fn module(s: &Structure, path: &str) -> Result<String, TranslateError> {
    if !path.starts_with("res://") {
        return Err(TranslateError::Scaffold(format!(
            "{path:?} is not a res:// path"
        )));
    }
    let script = s
        .classes
        .first()
        .ok_or_else(|| TranslateError::Scaffold(format!("{path}: no class")))?;
    let main = match script.name.is_empty() {
        true => pascal(stem(path)),
        false => pascal(&script.name),
    };
    let ctx = Ctx {
        path,
        enums: s
            .classes
            .iter()
            .flat_map(|c| &c.enums)
            .map(|e| e.name.clone())
            .collect(),
    };
    let mut out = format!(
        "//! `{path}`, scaffolded by `translate.scaffold`: a typed skeleton whose bodies are\n\
         //! `todo!()`. Translate behaviour, not structure (`translate.map` has the idioms); keep\n\
         //! exported names so imported values bind.\n\n\
         use concordia_reflect::Reflect;\n\
         use serde::{{Deserialize, Serialize}};\n"
    );
    for class in &s.classes {
        let name = match &class.outer {
            None => main.clone(),
            Some(_) => format!("{main}{}", pascal(&class.name)),
        };
        ctx.class(&mut out, class, &name);
    }
    Ok(out)
}

struct Ctx<'a> {
    path: &'a str,
    enums: Vec<String>,
}

impl Ctx<'_> {
    fn at(&self, line: u32) -> String {
        format!("{}:{line}", self.path)
    }

    fn class(&self, out: &mut String, class: &Class, name: &str) {
        for c in &class.constants {
            self.constant(out, c);
        }
        for e in &class.enums {
            self.enumeration(out, e);
        }
        let fields: Vec<&Variable> = class
            .variables
            .iter()
            .filter(|v| !v.onready && !v.is_static)
            .collect();
        let line = class.span.map_or(1, |s| s.start_line);
        let _ = write!(
            out,
            "\n/// GDScript class `{name}` ({}).\n{DERIVES}\n",
            self.at(line)
        );
        if fields.iter().any(|v| snake(&v.name) != v.name) {
            out.push_str("#[allow(non_snake_case)]\n");
        }
        let _ = writeln!(out, "pub struct {name} {{");
        for v in &fields {
            self.field(out, v);
        }
        out.push_str("}\n");
        for v in class.variables.iter().filter(|v| v.onready || v.is_static) {
            let _ = writeln!(
                out,
                "// Not a field ({}): `{}` ({}).",
                if v.onready {
                    "resolved at start"
                } else {
                    "static"
                },
                v.name,
                self.at(v.span.start_line)
            );
        }
        if !class.functions.is_empty() {
            let _ = writeln!(out, "\nimpl {name} {{");
            for f in &class.functions {
                self.function(out, f);
            }
            out.push_str("}\n");
        }
    }

    fn constant(&self, out: &mut String, c: &Constant) {
        let _ = writeln!(
            out,
            "\n/// GDScript `const {}` ({}).",
            c.name,
            self.at(c.span.start_line)
        );
        match literal(&c.value) {
            Some((ty, value)) => {
                let _ = writeln!(out, "pub const {}: {ty} = {value};", c.name);
            }
            None => {
                let _ = writeln!(out, "// const {} = {}", c.name, c.value);
            }
        }
    }

    fn enumeration(&self, out: &mut String, e: &EnumDef) {
        let name = if e.name.is_empty() {
            "Unnamed".to_owned()
        } else {
            pascal(&e.name)
        };
        let _ = write!(
            out,
            "\n/// GDScript `enum {}` ({}).\n#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]\npub enum {name} {{\n",
            e.name,
            self.at(e.span.start_line)
        );
        for v in &e.values {
            let _ = writeln!(
                out,
                "    /// `{}`{}.\n    {},",
                v.name,
                v.value
                    .as_deref()
                    .map(|x| format!(" = {x}"))
                    .unwrap_or_default(),
                pascal(&v.name)
            );
        }
        out.push_str("}\n");
    }

    fn field(&self, out: &mut String, v: &Variable) {
        let declared = v.ty.as_deref().unwrap_or("Variant");
        let _ = writeln!(
            out,
            "    /// `{}{}: {declared}{}` ({}).",
            if v.export { "@export var " } else { "var " },
            v.name,
            v.default
                .as_deref()
                .map(|d| format!(" = {d}"))
                .unwrap_or_default(),
            self.at(v.span.start_line)
        );
        let _ = writeln!(
            out,
            "    pub {}: {},",
            ident(&v.name),
            self.rust_type(v.ty.as_deref())
        );
    }

    fn function(&self, out: &mut String, f: &Function) {
        let name = ident(&snake(f.name.trim_start_matches('_')));
        let params: Vec<String> = f.params.iter().map(|p| self.param(p)).collect();
        let receiver = if f.is_static { "" } else { "&mut self" };
        let args = std::iter::once(receiver.to_owned())
            .filter(|r| !r.is_empty())
            .chain(params)
            .collect::<Vec<_>>()
            .join(", ");
        let ret = match f.return_type.as_deref() {
            None | Some("void") => String::new(),
            Some(t) => format!(" -> {}", self.rust_type(Some(t))),
        };
        let _ = write!(
            out,
            "    /// GDScript `{}func {}` ({}).\n    pub fn {name}({args}){ret} {{\n        todo!()\n    }}\n",
            if f.is_static { "static " } else { "" },
            f.name,
            self.at(f.span.start_line)
        );
    }

    fn param(&self, p: &Param) -> String {
        format!("{}: {}", ident(&p.name), self.rust_type(p.ty.as_deref()))
    }

    /// The Rust type for a GDScript type (64-bit scalars, as GDScript's are).
    fn rust_type(&self, ty: Option<&str>) -> String {
        let Some(ty) = ty.map(str::trim) else {
            return "serde_json::Value".into();
        };
        if let Some(inner) = generic(ty, "Array") {
            return format!("Vec<{}>", self.rust_type(Some(inner)));
        }
        if let Some(inner) = generic(ty, "Dictionary") {
            let (k, v) = inner.split_once(',').unwrap_or((inner, "Variant"));
            return format!(
                "std::collections::BTreeMap<{}, {}>",
                self.rust_type(Some(k)),
                self.rust_type(Some(v))
            );
        }
        match ty {
            "int" => "i64".into(),
            "float" => "f64".into(),
            "bool" => "bool".into(),
            "String" | "StringName" | "NodePath" => "String".into(),
            "Vector2" => "glam::Vec2".into(),
            "Vector3" => "glam::Vec3".into(),
            "Quaternion" => "glam::Quat".into(),
            "Color" => "[f32; 4]".into(),
            "Array" => "Vec<serde_json::Value>".into(),
            "Dictionary" => "std::collections::BTreeMap<String, serde_json::Value>".into(),
            "PackedStringArray" => "Vec<String>".into(),
            "PackedInt32Array" => "Vec<i32>".into(),
            "PackedInt64Array" => "Vec<i64>".into(),
            "PackedFloat32Array" => "Vec<f32>".into(),
            "PackedFloat64Array" => "Vec<f64>".into(),
            "PackedVector3Array" => "Vec<glam::Vec3>".into(),
            "Variant" => "serde_json::Value".into(),
            t if self.enums.iter().any(|e| e == t) => pascal(t),
            // Nodes and resources: bind to an entity id or an asset when translating.
            _ => "Option<String>".into(),
        }
    }
}

/// `Array[int]` → `int`.
fn generic<'a>(ty: &'a str, outer: &str) -> Option<&'a str> {
    ty.strip_prefix(outer)?.strip_prefix('[')?.strip_suffix(']')
}

/// A literal constant's Rust type and value.
fn literal(value: &str) -> Option<(&'static str, String)> {
    let v = value.trim();
    if v.parse::<i64>().is_ok() {
        return Some(("i64", v.to_owned()));
    }
    if v.parse::<f64>().is_ok_and(f64::is_finite) {
        let v = if v.contains('.') || v.contains('e') {
            v.to_owned()
        } else {
            format!("{v}.0")
        };
        return Some(("f64", v));
    }
    if v == "true" || v == "false" {
        return Some(("bool", v.to_owned()));
    }
    let quoted = v.len() >= 2
        && v.starts_with('"')
        && v.ends_with('"')
        && !v[1..v.len() - 1].contains(['"', '\\']);
    quoted.then(|| ("&str", v.to_owned()))
}

/// `res://scripts/door.gd` → `door`.
fn stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.split('.').next().unwrap_or(file)
}
