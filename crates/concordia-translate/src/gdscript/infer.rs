//! Light type inference: declared types (variables, constants, parameters, typed `for`), and
//! what a `:=` initializer says (a constructor, `X.new()`, a literal, a cast, a call whose return
//! type is declared), plus scripts bound by `preload`/`load`. Nothing else is guessed.

use tree_sitter::Node;

use super::syntax::{declared_type, field_text, loaded_path, named, root_child, text};

/// The calls that load a file.
const LOADS: [&str; 2] = ["preload", "load"];

/// What a declaration's initializer tells about its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Init {
    /// A type, as written (`Vector3(..)`, `Foo.new()`, `[]`, `x as Label`).
    Type(String),
    /// A call of the script's own function: its return type.
    Call(String),
    /// `X.member(..)`: the return type of a project script's function.
    Member(String, String),
    /// `preload`/`load` of a script: the name stands for that script.
    Script(String),
    /// `get_node("/root/X")` / `$"/root/X"`: the name stands for top-level node `X` (an autoload).
    Root(String),
}

/// One declaration: its name, declared type and initializer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Declared {
    /// The name.
    pub name: String,
    /// Its declared type (generic arguments dropped: `Array[Node]` is `Array`).
    pub ty: Option<String>,
    /// What its initializer says, when it has no declared type.
    pub init: Option<Init>,
}

/// Every declaration in the tree under `root`, in source order.
pub(super) fn declarations(root: Node, source: &str) -> Vec<Declared> {
    let mut out = Vec::new();
    collect(root, source, &mut out);
    out
}

fn collect(node: Node, source: &str, out: &mut Vec<Declared>) {
    if let Some(d) = declared(node, source) {
        out.push(d);
    }
    for child in named(node) {
        collect(child, source, out);
    }
}

fn declared(node: Node, source: &str) -> Option<Declared> {
    let name = match node.kind() {
        "variable_statement" | "const_statement" => field_text(node, "name", source),
        "for_statement" => field_text(node, "left", source),
        "typed_parameter" | "typed_default_parameter" => named(node)
            .into_iter()
            .find(|c| c.kind() == "identifier")
            .map(|c| text(c, source).to_owned()),
        _ => None,
    }?;
    let ty = declared_type(node, source).map(|t| base_type(&t));
    let value = node.child_by_field_name("value");
    let init = match (&ty, value) {
        (None, Some(v)) if inferred(node) => init_of(v, source),
        (_, Some(v)) => script_of(v, source)
            .map(Init::Script)
            .or_else(|| root_child(v, source, false).map(Init::Root)),
        _ => None,
    };
    Some(Declared { name, ty, init })
}

/// `Array[Node]` → `Array`.
pub(super) fn base_type(ty: &str) -> String {
    ty.split('[').next().unwrap_or_default().trim().to_owned()
}

/// Whether the declaration's type comes from its value: `:=`, or a `const`.
fn inferred(node: Node) -> bool {
    node.kind() == "const_statement"
        || node
            .child_by_field_name("type")
            .is_some_and(|t| t.kind() == "inferred_type")
}

/// What an initializer says about its type.
fn init_of(value: Node, source: &str) -> Option<Init> {
    let literal = match value.kind() {
        "array" => Some("Array"),
        "dictionary" => Some("Dictionary"),
        "string" => Some("String"),
        "string_name" => Some("StringName"),
        "node_path" => Some("NodePath"),
        "integer" => Some("int"),
        "float" => Some("float"),
        "true" | "false" => Some("bool"),
        _ => None,
    };
    if let Some(t) = literal {
        return Some(Init::Type(t.to_owned()));
    }
    if let Some(name) = root_child(value, source, false) {
        return Some(Init::Root(name));
    }
    match value.kind() {
        "parenthesized_expression" => named(value)
            .into_iter()
            .next()
            .and_then(|v| init_of(v, source)),
        "binary_operator" => cast(value, source),
        "call" => call_init(value, source),
        "attribute" => attribute_init(value, source),
        _ => None,
    }
}

/// `x as T` → `T`.
fn cast(node: Node, source: &str) -> Option<Init> {
    let op = node.child_by_field_name("op").map(|o| text(o, source))?;
    (op == "as")
        .then(|| field_text(node, "right", source))
        .flatten()
        .map(|t| Init::Type(base_type(&t)))
}

/// `Vector3(..)` → `Vector3`; `own(..)` → its return type; `preload("x.gd")` → the script.
fn call_init(node: Node, source: &str) -> Option<Init> {
    if let Some(path) = script_of(node, source) {
        return Some(Init::Script(path));
    }
    let callee = named(node).into_iter().next()?;
    if callee.kind() != "identifier" {
        return None;
    }
    let name = text(callee, source);
    match name {
        "preload" | "load" => {
            loaded_path(node, source, &LOADS).map(|p| Init::Type(resource_type(&p).into()))
        }
        n if n.starts_with(|c: char| c.is_ascii_uppercase()) => Some(Init::Type(n.to_owned())),
        n => Some(Init::Call(n.to_owned())),
    }
}

/// `Foo.new()` → `Foo`; `Foo.make()` → `Foo.make`'s return type.
fn attribute_init(node: Node, source: &str) -> Option<Init> {
    let parts = named(node);
    let [receiver, call] = parts.as_slice() else {
        return None;
    };
    if receiver.kind() != "identifier" || call.kind() != "attribute_call" {
        return None;
    }
    let class = text(*receiver, source).to_owned();
    let method = named(*call)
        .into_iter()
        .find(|c| c.kind() == "identifier")
        .map(|c| text(c, source).to_owned())?;
    Some(match method.as_str() {
        "new" => Init::Type(class),
        _ => Init::Member(class, method),
    })
}

/// The script a `preload("x.gd")`/`load("x.gd")` value names.
fn script_of(value: Node, source: &str) -> Option<String> {
    loaded_path(value, source, &LOADS).filter(|p| p.ends_with(".gd"))
}

/// The Godot type a loaded resource file has.
fn resource_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("tscn" | "scn") => "PackedScene",
        Some("gdshader") => "Shader",
        Some("png" | "jpg" | "jpeg" | "webp" | "svg") => "Texture2D",
        _ => "Resource",
    }
}
