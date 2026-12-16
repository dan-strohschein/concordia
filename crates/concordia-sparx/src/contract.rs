//! The module contract over an emitter's stacks, and the purity lint over a module's Slang source.
//!
//! Every problem is a [`VfxDiagnostic`] of kind `Contract`; errors between modules name both.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::suggest::did_you_mean;

use crate::format::{AttrType, Value};
use crate::layout::Builtin;
use crate::module::{ModuleDescriptor, Stage};
use crate::validate::VfxDiagnostic;

/// One module in a stack: its reference (as the effect names it) and its descriptor.
#[derive(Debug, Clone, Copy)]
pub struct StackModule<'a> {
    /// The reference, `builtin:vfx-module/<name>` or `asset:<id>`.
    pub reference: &'a str,
    /// Its descriptor.
    pub descriptor: &'a ModuleDescriptor,
}

/// An emitter's stacks to check, and the attribute defaults it declares.
#[derive(Debug, Clone, Copy)]
pub struct Stacks<'a> {
    /// JSON Pointer to the emitter (`/emitters/<name>`).
    pub at: &'a str,
    /// The Spawn stack, in order.
    pub spawn: &'a [StackModule<'a>],
    /// The Update stack, in order.
    pub update: &'a [StackModule<'a>],
    /// Attribute defaults the emitter declares.
    pub defaults: &'a BTreeMap<String, Value>,
    /// The data interfaces available to the emitter, by name (11.10's registry fills it).
    pub interfaces: &'a BTreeSet<String>,
}

/// The per-tick alive flag (`U32`, 1 while alive): the Update kernel sets it before the stack runs,
/// and a module kills its particle by writing 0. It is not stored in the pool.
pub const ALIVE: &str = "alive";

/// The per-tick collision flag (`U32`, 0 until a collider touches the particle): a collide module
/// writes 1 on contact, bounced or killed, and the particle joins the step's collision events (M21
/// 21.56). It is not stored in the pool.
pub const COLLIDED: &str = "collided";

/// Per-tick flags the Update kernel keeps in locals, not in the pool.
pub const TICK_FLAGS: [&str; 2] = [ALIVE, COLLIDED];

/// Who first gave an attribute its type.
#[derive(Debug, Clone)]
struct Typed {
    ty: AttrType,
    by: String,
}

/// Every contract problem in `stacks` (empty when the stacks are sound).
pub fn check_stacks(stacks: &Stacks<'_>) -> Vec<VfxDiagnostic> {
    let mut out = Vec::new();
    let mut types = builtin_types();
    for (name, value) in stacks.defaults {
        agree(
            &mut types,
            name,
            value.ty(),
            "the emitter's defaults",
            stacks.at,
            &mut out,
        );
    }
    let mut written: BTreeMap<String, String> = BTreeMap::new();
    // The simulation writes the always-present built-ins (11.2's layout rule).
    for builtin in Builtin::ALL.into_iter().filter(|b| b.always_present()) {
        written.insert(builtin.name().to_owned(), "the simulation".to_owned());
    }
    for flag in TICK_FLAGS {
        written.insert(flag.to_owned(), "the simulation".to_owned());
    }
    for name in stacks.defaults.keys() {
        written.insert(name.clone(), "the emitter's defaults".to_owned());
    }
    // The Update stack sees everything the Spawn stack wrote.
    for (stage, modules) in [(Stage::Spawn, stacks.spawn), (Stage::Update, stacks.update)] {
        for (i, module) in modules.iter().enumerate() {
            let at = format!("{}/{}/{i}", stacks.at, stage.stack());
            check_stage(module, stage, &at, &mut out);
            check_interfaces(module, stacks.interfaces, &at, &mut out);
            for (attr, ty) in module
                .descriptor
                .reads
                .iter()
                .chain(&module.descriptor.writes)
            {
                agree(&mut types, attr, *ty, module.reference, &at, &mut out);
            }
            for attr in module.descriptor.reads.keys() {
                // A zeroed read is the module's own default: it reads zero when nothing writes it.
                if !written.contains_key(attr) && !module.descriptor.zeroed.contains(attr) {
                    out.push(unwritten(stacks, stage, i, module, attr, &at));
                }
            }
            for attr in module.descriptor.writes.keys() {
                written
                    .entry(attr.clone())
                    .or_insert_with(|| module.reference.to_owned());
            }
        }
    }
    out
}

fn builtin_types() -> BTreeMap<String, Typed> {
    let mut types: BTreeMap<String, Typed> = Builtin::ALL
        .into_iter()
        .map(|b| {
            let by = "the built-in attribute".to_owned();
            (b.name().to_owned(), Typed { ty: b.ty(), by })
        })
        .collect();
    for flag in TICK_FLAGS {
        let by = format!("the simulation's `{flag}` flag");
        types.insert(
            flag.to_owned(),
            Typed {
                ty: AttrType::U32,
                by,
            },
        );
    }
    types
}

/// Every interface `module` names must be available to the emitter.
fn check_interfaces(
    module: &StackModule<'_>,
    available: &BTreeSet<String>,
    at: &str,
    out: &mut Vec<VfxDiagnostic>,
) {
    for name in &module.descriptor.interfaces {
        if available.contains(name) {
            continue;
        }
        let suggestion = match did_you_mean(name, available.iter().map(String::as_str)).first() {
            Some(best) => format!("did you mean `{best}`?"),
            None if available.is_empty() => "this emitter has no data interfaces".to_owned(),
            None => format!(
                "available: {}",
                available.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
        };
        out.push(
            VfxDiagnostic::contract(
                at,
                format!(
                    "`{}` needs the `{name}` data interface, which this emitter doesn't have",
                    module.reference
                ),
            )
            .suggesting(Some(suggestion)),
        );
    }
}

fn check_stage(module: &StackModule<'_>, stage: Stage, at: &str, out: &mut Vec<VfxDiagnostic>) {
    if module.descriptor.stages.contains(&stage) {
        return;
    }
    let allowed: Vec<_> = module
        .descriptor
        .stages
        .iter()
        .map(|s| format!("{s:?}"))
        .collect();
    out.push(
        VfxDiagnostic::contract(
            at,
            format!(
                "`{}` runs only in {}, not in the {stage:?} stage",
                module.reference,
                allowed.join(" and ")
            ),
        )
        .suggesting(Some(format!(
            "move it to the {}",
            module
                .descriptor
                .stages
                .first()
                .map_or("other stack", |s| s.stack())
        ))),
    );
}

fn agree(
    types: &mut BTreeMap<String, Typed>,
    attr: &str,
    ty: AttrType,
    by: &str,
    at: &str,
    out: &mut Vec<VfxDiagnostic>,
) {
    match types.get(attr) {
        Some(first) if first.ty != ty => out.push(
            VfxDiagnostic::contract(
                at,
                format!(
                    "`{by}` uses `{attr}` as {ty:?}, but `{}` uses it as {:?}",
                    first.by, first.ty
                ),
            )
            .suggesting(Some(format!("declare `{attr}` as {:?}", first.ty))),
        ),
        Some(_) => {}
        None => {
            let by = by.to_owned();
            types.insert(attr.to_owned(), Typed { ty, by });
        }
    }
}

/// A read with no earlier writer: names the module that writes it later, if one does.
fn unwritten(
    stacks: &Stacks<'_>,
    stage: Stage,
    index: usize,
    module: &StackModule<'_>,
    attr: &str,
    at: &str,
) -> VfxDiagnostic {
    let later = later_writer(stacks, stage, index, attr);
    let message = match later {
        Some(writer) => format!(
            "`{}` reads `{attr}` before `{writer}` writes it",
            module.reference
        ),
        None => format!(
            "`{}` reads `{attr}`, which nothing writes and has no default",
            module.reference
        ),
    };
    let suggestion = match later {
        Some(writer) => format!("move `{writer}` before `{}`", module.reference),
        None => format!("add a module that writes `{attr}`, or declare a default for it"),
    };
    VfxDiagnostic::contract(at, message).suggesting(Some(suggestion))
}

fn later_writer<'a>(
    stacks: &Stacks<'a>,
    stage: Stage,
    index: usize,
    attr: &str,
) -> Option<&'a str> {
    let rest: Vec<&StackModule<'a>> = match stage {
        Stage::Spawn => stacks.spawn[index + 1..]
            .iter()
            .chain(stacks.update)
            .collect(),
        Stage::Update => stacks.update[index + 1..].iter().collect(),
    };
    rest.into_iter()
        .find(|m| m.descriptor.writes.contains_key(attr))
        .map(|m| m.reference)
}

/// Words a module's source may not use: hidden state and resources.
const FORBIDDEN: &[&str] = &[
    "static",
    "groupshared",
    "uniform",
    "cbuffer",
    "tbuffer",
    "ConstantBuffer",
    "ParameterBlock",
    "Buffer",
    "RWBuffer",
    "StructuredBuffer",
    "RWStructuredBuffer",
    "AppendStructuredBuffer",
    "ConsumeStructuredBuffer",
    "ByteAddressBuffer",
    "RWByteAddressBuffer",
    "SamplerState",
    "SamplerComparisonState",
];

/// Prefixes of resource type names a module's source may not use (`Texture2D`, `RWTexture3D`, ...).
const FORBIDDEN_PREFIXES: &[&str] = &["Texture", "RWTexture", "Sampler"];

/// Every purity problem in a module's Slang source: `static`, globals and resource declarations,
/// each with `file` and line. A module touches only its structs and `SparxCtx`.
pub fn lint_module_source(file: &str, source: &str) -> Vec<VfxDiagnostic> {
    let mut out = Vec::new();
    let code = strip_comments_and_strings(source);
    for (word, line) in words(&code) {
        if FORBIDDEN.contains(&word) || FORBIDDEN_PREFIXES.iter().any(|p| word.starts_with(p)) {
            out.push(lint(
                file,
                line,
                format!("`{word}` is not allowed in a module"),
            ));
        }
    }
    for line in top_level_statements(&code) {
        out.push(lint(
            file,
            line,
            "a module may not declare globals".to_owned(),
        ));
    }
    out
}

fn lint(file: &str, line: usize, message: String) -> VfxDiagnostic {
    VfxDiagnostic::contract("", format!("{file}:{line}: {message}")).suggesting(Some(
        "keep state in the module's reads and writes, and resources behind SparxCtx interfaces"
            .to_owned(),
    ))
}

/// The source with comments and string literals blanked out, newlines kept.
fn strip_comments_and_strings(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('/', Some('/')) => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut prev = ' ';
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                    }
                    if prev == '*' && c == '/' {
                        break;
                    }
                    prev = c;
                }
                out.push(' ');
            }
            ('"', _) => {
                let mut escaped = false;
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                    }
                    if c == '"' && !escaped {
                        break;
                    }
                    escaped = c == '\\' && !escaped;
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

/// Identifier words with their 1-based lines.
fn words(code: &str) -> impl Iterator<Item = (&str, usize)> {
    code.lines().enumerate().flat_map(|(i, line)| {
        line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
            .map(move |w| (w, i + 1))
    })
}

/// Lines where a statement ends with `;` outside every brace: a global declaration.
fn top_level_statements(code: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    for (i, line) in code.lines().enumerate() {
        if depth == 0 && line.trim_start().starts_with('#') {
            continue;
        }
        for c in line.chars() {
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                ';' if depth == 0 => found.push(i + 1),
                _ => {}
            }
        }
    }
    found
}
