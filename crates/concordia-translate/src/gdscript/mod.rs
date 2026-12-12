//! The GDScript front end: tree-sitter-gdscript parses, and this module turns the tree into our
//! own stable, versioned structure output ([`Structure`], [`STRUCTURE_VERSION`]). Raw
//! tree-sitter nodes never leave the crate.

mod calls;
mod decls;
mod infer;
mod resolve;
mod scope;
mod suite;
mod syntax;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;
use crate::maps::ApiMap;
pub use crate::maps::ApiStatus;
pub use scope::{ProjectScope, ScriptMembers, resolve_res};
pub use suite::{LabelGroup, SuiteGroups, suite_groups};

/// The structure output's format version (bumped on any breaking change; 2: `Project` calls,
/// inferred receivers and each call's `script`).
pub const STRUCTURE_VERSION: u32 = 2;

/// A source range: 1-based lines and columns (columns count bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct Span {
    /// First line.
    pub start_line: u32,
    /// First column.
    pub start_column: u32,
    /// Last line.
    pub end_line: u32,
    /// Column just past the end.
    pub end_column: u32,
}

/// A script's structure: what an agent needs to translate it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Structure {
    /// [`STRUCTURE_VERSION`].
    pub version: u32,
    /// `@tool`: the script also runs in the editor.
    pub tool: bool,
    /// The global `class_name`, if any.
    pub class_name: Option<String>,
    /// The script's class first (named by `class_name`, else empty), then inner classes.
    pub classes: Vec<Class>,
    /// `#region` blocks.
    pub regions: Vec<Region>,
    /// `await`, signal emits, tweens, timers and `Engine.time_scale` writes.
    pub sites: Vec<Site>,
    /// Calls that aren't the script's own functions, with their mapping status.
    pub api_calls: Vec<ApiCall>,
    /// Files it names: path `extends`, `preload` and `load` literals.
    pub references: Vec<Reference>,
    /// Every identifier it uses, sorted (the graph matches class names and autoloads).
    pub identifiers: Vec<String>,
    /// Syntax errors (the parse still covers the rest).
    pub errors: Vec<Span>,
}

/// A class: the script's own, or an inner `class`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct Class {
    /// Its name (the script's class: its `class_name`, else empty).
    pub name: String,
    /// The class it is nested in.
    pub outer: Option<String>,
    /// `extends`: a class name or a `res://` path.
    pub extends: Option<String>,
    /// Its `##` documentation.
    pub doc: String,
    /// `signal`s.
    pub signals: Vec<Signal>,
    /// `enum`s.
    pub enums: Vec<EnumDef>,
    /// `const`s.
    pub constants: Vec<Constant>,
    /// `var`s.
    pub variables: Vec<Variable>,
    /// `func`s.
    pub functions: Vec<Function>,
    /// Where it is.
    pub span: Option<Span>,
}

/// A `signal`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Signal {
    /// Name.
    pub name: String,
    /// Parameters.
    pub params: Vec<Param>,
    /// Where it is.
    pub span: Span,
}

/// A function or signal parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Param {
    /// Name.
    pub name: String,
    /// Declared type (`:=` is none).
    pub ty: Option<String>,
    /// Default value, as source text.
    pub default: Option<String>,
}

/// An `enum`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EnumDef {
    /// Name (empty for an unnamed enum).
    pub name: String,
    /// Values in order.
    pub values: Vec<EnumValue>,
    /// Where it is.
    pub span: Span,
}

/// One enum value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EnumValue {
    /// Name.
    pub name: String,
    /// Explicit value, as source text.
    pub value: Option<String>,
}

/// A `const`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Constant {
    /// Name.
    pub name: String,
    /// Declared type.
    pub ty: Option<String>,
    /// Value, as source text.
    pub value: String,
    /// The path, when the value is `preload("...")`.
    pub preload: Option<String>,
    /// Where it is.
    pub span: Span,
}

/// A `var`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Variable {
    /// Name.
    pub name: String,
    /// Declared type (`:=` is none).
    pub ty: Option<String>,
    /// Default value, as source text.
    pub default: Option<String>,
    /// Its annotations, as source text (`@export_range(0, 1)`).
    pub annotations: Vec<String>,
    /// Exported (`@export` or any `@export_*`).
    pub export: bool,
    /// `@onready`.
    pub onready: bool,
    /// `static var`.
    pub is_static: bool,
    /// The node path when the value is `$Path` or `%Name`.
    pub node_path: Option<String>,
    /// Where it is.
    pub span: Span,
}

/// A `func`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Function {
    /// Name.
    pub name: String,
    /// Parameters.
    pub params: Vec<Param>,
    /// Declared return type.
    pub return_type: Option<String>,
    /// `static func`.
    pub is_static: bool,
    /// Where it is.
    pub span: Span,
}

/// A `#region` block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Region {
    /// Its label.
    pub label: String,
    /// From `#region` to `#endregion` (or the file's end).
    pub span: Span,
}

/// What a [`Site`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum SiteKind {
    /// An `await`.
    Await,
    /// A signal emit (`x.emit(..)`, `emit_signal(..)`).
    Emit,
    /// `create_tween()`.
    Tween,
    /// `create_timer(..)`.
    Timer,
    /// A write to `Engine.time_scale`.
    TimeScale,
}

/// A construct whose translation changes the program's shape (an idiom, not an API call).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Site {
    /// What it is.
    pub kind: SiteKind,
    /// Its source text.
    pub text: String,
    /// Where it is.
    pub span: Span,
    /// The function it is in.
    pub function: Option<String>,
    /// The idiom that translates it (`maps/idioms.ron`).
    pub idiom: Option<String>,
    /// How to look the translation up.
    pub hint: String,
}

/// How an API call's receiver class was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Resolution {
    /// The receiver is declared with a type.
    Typed,
    /// The receiver's type is inferred from its `:=` initializer (a constructor, a literal, a
    /// cast or a typed return).
    Inferred,
    /// A call on the script's own (Godot) base class.
    SelfClass,
    /// A call on a class or singleton by name (`Input.get_vector`).
    Static,
    /// A global function (`@GlobalScope`, `@GDScript`).
    Global,
    /// The receiver's type is unknown; the member is the only engine method by that name in the
    /// map (no Variant type or property shares it).
    ByName,
    /// Unknown.
    Unknown,
}

/// A call into Godot's API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ApiCall {
    /// `Class.member` (the map's key; `?.member` when unresolved).
    pub godot: String,
    /// The map's status for it (`Unresolved`: no entry could be found; `Project`: the project's
    /// own script).
    pub status: ApiStatus,
    /// How the class was found.
    pub resolution: Resolution,
    /// The project script (`res://`) a `Project` call goes into.
    #[serde(default)]
    pub script: Option<String>,
    /// Where it is.
    pub span: Span,
    /// The function it is in.
    pub function: Option<String>,
}

/// How a script names another file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ReferenceKind {
    /// `extends "res://..."`.
    Extends,
    /// `preload("res://...")`.
    Preload,
    /// `load("res://...")`.
    Load,
}

/// A file named by a literal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Reference {
    /// How.
    pub kind: ReferenceKind,
    /// The path.
    pub target: String,
    /// Where it is.
    pub span: Span,
}

/// The structure of GDScript `source`, with API calls looked up in `api`.
pub fn structure(source: &str, api: &ApiMap) -> Result<Structure, TranslateError> {
    structure_in(source, api, &ProjectScope::default(), "")
}

/// The structure of the script at `here` (`res://`) in a project: calls into the project's own
/// scripts (`class_name`s, autoloads, preloaded scripts, inherited functions) are `Project`.
pub fn structure_in(
    source: &str,
    api: &ApiMap,
    scope: &ProjectScope,
    here: &str,
) -> Result<Structure, TranslateError> {
    let tree = syntax::parse(source)?;
    let root = tree.root_node();
    let (tool, class_name, classes, regions) = decls::declarations(root, source);
    let mut s = Structure {
        version: STRUCTURE_VERSION,
        tool,
        class_name,
        classes,
        regions,
        sites: Vec::new(),
        api_calls: Vec::new(),
        references: Vec::new(),
        identifiers: Vec::new(),
        errors: syntax::errors(root),
    };
    calls::uses(root, source, api, scope, here, &mut s);
    Ok(s)
}
