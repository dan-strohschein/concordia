//! Uses: sites (await, emits, tweens, timers, time scale), API calls with their map status,
//! file references and identifiers.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use super::syntax::{declared_type, field_text, named, span, string_value, text};
use super::{
    ApiCall, ApiStatus, Reference, ReferenceKind, Resolution, Site, SiteKind, Span, Structure,
};
use crate::maps::ApiMap;

/// Global pseudo-classes searched for bare calls, in order.
const GLOBALS: [&str; 2] = ["@GlobalScope", "@GDScript"];

/// Methods called on a signal (`hit.connect(..)`).
const SIGNAL_METHODS: [&str; 4] = ["connect", "disconnect", "emit", "is_connected"];

/// Lower-case built-in types whose calls are conversions, not API calls.
const CONVERSIONS: [&str; 3] = ["bool", "int", "float"];

/// Fills the sites, API calls, references and identifiers of `s` from the tree.
pub(super) fn uses(root: Node, source: &str, api: &ApiMap, s: &mut Structure) {
    let mut ctx = Ctx::new(root, source, api, s);
    ctx.visit(root, None);
    let Ctx {
        sites,
        calls,
        references,
        identifiers,
        ..
    } = ctx;
    s.sites = sorted(sites, |x| x.span);
    s.api_calls = sorted(calls, |x| x.span);
    s.references = sorted(references, |x| x.span);
    s.identifiers = identifiers.into_iter().collect();
}

fn sorted<T>(mut v: Vec<T>, key: impl Fn(&T) -> Span) -> Vec<T> {
    v.sort_by_key(|x| {
        let s = key(x);
        (s.start_line, s.start_column)
    });
    v
}

/// What a call's receiver is.
enum Receiver {
    /// A class, found as said.
    Class(String, Resolution),
    /// A signal.
    Signal,
    /// Unknown.
    Unknown,
}

struct Ctx<'a> {
    source: &'a str,
    api: &'a ApiMap,
    /// The script's Godot base class, when it extends one directly.
    self_class: Option<String>,
    own_functions: BTreeSet<String>,
    signals: BTreeSet<String>,
    types: BTreeMap<String, String>,
    sites: Vec<Site>,
    calls: Vec<ApiCall>,
    references: Vec<Reference>,
    identifiers: BTreeSet<String>,
}

impl<'a> Ctx<'a> {
    fn new(root: Node, source: &'a str, api: &'a ApiMap, s: &Structure) -> Self {
        let script = s.classes.first();
        let self_class = script
            .and_then(|c| c.extends.clone())
            .filter(|e| api.is_class(e));
        let mut ctx = Self {
            source,
            api,
            self_class,
            own_functions: s
                .classes
                .iter()
                .flat_map(|c| c.functions.iter().map(|f| f.name.clone()))
                .collect(),
            signals: s
                .classes
                .iter()
                .flat_map(|c| c.signals.iter().map(|x| x.name.clone()))
                .collect(),
            types: BTreeMap::new(),
            sites: Vec::new(),
            calls: Vec::new(),
            references: Vec::new(),
            identifiers: BTreeSet::new(),
        };
        ctx.collect_types(root);
        ctx
    }

    /// Declared types of variables and parameters anywhere in the script (by name).
    fn collect_types(&mut self, node: Node) {
        if matches!(
            node.kind(),
            "variable_statement" | "typed_parameter" | "typed_default_parameter"
        ) {
            let name = match node.kind() {
                "variable_statement" => field_text(node, "name", self.source),
                _ => named(node)
                    .into_iter()
                    .find(|c| c.kind() == "identifier")
                    .map(|c| text(c, self.source).to_owned()),
            };
            if let (Some(name), Some(ty)) = (name, declared_type(node, self.source)) {
                let base = ty.split('[').next().unwrap_or_default().trim().to_owned();
                self.types.insert(name, base);
            }
        }
        for child in named(node) {
            self.collect_types(child);
        }
    }

    fn visit(&mut self, node: Node, function: Option<&str>) {
        let function = match node.kind() {
            "function_definition" => field_text(node, "name", self.source),
            _ => function.map(str::to_owned),
        };
        let f = function.as_deref();
        match node.kind() {
            "identifier" => {
                self.identifiers.insert(text(node, self.source).to_owned());
            }
            "await_expression" => self.await_site(node, f),
            "assignment" | "augmented_assignment" => self.time_scale(node, f),
            "call" => self.bare_call(node, f),
            "attribute" => self.attribute(node, f),
            "extends_statement" => self.extends_reference(node),
            _ => {}
        }
        for child in named(node) {
            self.visit(child, f);
        }
    }

    fn site(&mut self, kind: SiteKind, text: String, span: Span, function: Option<&str>) {
        let idiom = match kind {
            SiteKind::Await if text.contains("create_timer(") => "await_timer",
            SiteKind::Await => "await_signal",
            SiteKind::Emit => "signal",
            SiteKind::Tween => "tween",
            SiteKind::Timer => "timer",
            SiteKind::TimeScale => "time_scale",
        };
        self.sites.push(Site {
            kind,
            text,
            span,
            function: function.map(str::to_owned),
            idiom: Some(idiom.to_owned()),
            hint: format!("translate.map {{\"idiom\": \"{idiom}\"}}"),
        });
    }

    fn await_site(&mut self, node: Node, function: Option<&str>) {
        let t = text(node, self.source).to_owned();
        self.site(SiteKind::Await, t, span(node), function);
    }

    fn time_scale(&mut self, node: Node, function: Option<&str>) {
        let left = node
            .child_by_field_name("left")
            .map(|l| text(l, self.source));
        let compact: Option<String> =
            left.map(|l| l.chars().filter(|c| !c.is_whitespace()).collect());
        if compact.as_deref() == Some("Engine.time_scale") {
            let t = text(node, self.source).to_owned();
            self.site(SiteKind::TimeScale, t, span(node), function);
        }
    }

    fn extends_reference(&mut self, node: Node) {
        if let Some(target) = named(node)
            .into_iter()
            .next()
            .and_then(|t| string_value(t, self.source))
        {
            self.references.push(Reference {
                kind: ReferenceKind::Extends,
                target,
                span: span(node),
            });
        }
    }

    /// `f(..)`: references, sites and the API call.
    fn bare_call(&mut self, node: Node, function: Option<&str>) {
        let Some(callee) = named(node).into_iter().next() else {
            return;
        };
        if callee.kind() != "identifier" {
            return;
        }
        let name = text(callee, self.source).to_owned();
        let args = node.child_by_field_name("arguments");
        match name.as_str() {
            "preload" => return self.reference(ReferenceKind::Preload, args, node),
            "load" => return self.reference(ReferenceKind::Load, args, node),
            "emit_signal" => self.site_of(SiteKind::Emit, node, node, function),
            "create_tween" => self.site_of(SiteKind::Tween, node, node, function),
            "create_timer" => self.site_of(SiteKind::Timer, node, node, function),
            _ => {}
        }
        if let Some((godot, status, resolution)) = self.resolve_bare(&name) {
            self.push_call(godot, status, resolution, node, function);
        }
    }

    /// `a.b(..).c(..)`: each attribute call in the chain.
    fn attribute(&mut self, node: Node, function: Option<&str>) {
        let parts = named(node);
        for (i, part) in parts.iter().enumerate() {
            if part.kind() != "attribute_call" {
                continue;
            }
            let Some(method) = named(*part)
                .into_iter()
                .find(|c| c.kind() == "identifier")
                .map(|c| text(c, self.source).to_owned())
            else {
                continue;
            };
            let prefix = Span {
                end_line: span(*part).end_line,
                end_column: span(*part).end_column,
                ..span(node)
            };
            let prefix_text = self
                .source
                .get(node.start_byte()..part.end_byte())
                .unwrap_or_default()
                .to_owned();
            match method.as_str() {
                "emit" => self.site(SiteKind::Emit, prefix_text.clone(), prefix, function),
                "create_tween" => self.site(SiteKind::Tween, prefix_text.clone(), prefix, function),
                "create_timer" => self.site(SiteKind::Timer, prefix_text.clone(), prefix, function),
                "load" if i == 1 => {
                    let args = part.child_by_field_name("arguments");
                    self.reference(ReferenceKind::Load, args, *part);
                }
                _ => {}
            }
            let receiver = self.receiver(&parts, i, &method);
            let (godot, status, resolution) = self.resolve_member(receiver, &method);
            self.push_call(godot, status, resolution, *part, function);
        }
    }

    fn site_of(&mut self, kind: SiteKind, node: Node, at: Node, function: Option<&str>) {
        let t = text(node, self.source).to_owned();
        self.site(kind, t, span(at), function);
    }

    fn reference(&mut self, kind: ReferenceKind, args: Option<Node>, at: Node) {
        let target = args
            .and_then(|a| named(a).into_iter().next())
            .and_then(|a| string_value(a, self.source));
        if let Some(target) = target {
            self.references.push(Reference {
                kind,
                target,
                span: span(at),
            });
        }
    }

    fn push_call(
        &mut self,
        godot: String,
        status: ApiStatus,
        resolution: Resolution,
        at: Node,
        function: Option<&str>,
    ) {
        self.calls.push(ApiCall {
            godot,
            status,
            resolution,
            span: span(at),
            function: function.map(str::to_owned),
        });
    }

    /// The receiver of the attribute call at `i` in `parts`.
    fn receiver(&self, parts: &[Node], i: usize, method: &str) -> Receiver {
        let Some(prev) = i.checked_sub(1).and_then(|p| parts.get(p)) else {
            return Receiver::Unknown;
        };
        if prev.kind() != "identifier" {
            return Receiver::Unknown;
        }
        let name = text(*prev, self.source);
        if SIGNAL_METHODS.contains(&method) && self.is_signal(name, i) {
            return Receiver::Signal;
        }
        if i > 1 {
            return Receiver::Unknown;
        }
        if name == "self" {
            return self.self_class.clone().map_or(Receiver::Unknown, |c| {
                Receiver::Class(c, Resolution::SelfClass)
            });
        }
        if let Some(ty) = self.types.get(name) {
            return Receiver::Class(ty.clone(), Resolution::Typed);
        }
        if self.api.is_class(name) {
            return Receiver::Class(name.to_owned(), Resolution::Static);
        }
        Receiver::Unknown
    }

    /// Whether `name` (before `.connect(..)` and the like, at chain position `i`) is a signal: a
    /// property in a chain, a declared signal, or an inherited one (no variable or class by that
    /// name).
    fn is_signal(&self, name: &str, i: usize) -> bool {
        i > 1
            || self.signals.contains(name)
            || !(self.types.contains_key(name) || self.api.is_class(name) || name == "self")
    }

    /// A bare call's API key, or none for the script's own functions and constructors.
    fn resolve_bare(&self, name: &str) -> Option<(String, ApiStatus, Resolution)> {
        if self.own_functions.contains(name)
            || CONVERSIONS.contains(&name)
            || name.starts_with(|c: char| c.is_ascii_uppercase())
        {
            return None;
        }
        if let Some(class) = &self.self_class
            && let Some(e) = self.api.resolve_member(class, name)
        {
            return Some((e.godot.clone(), e.status, Resolution::SelfClass));
        }
        for global in GLOBALS {
            if let Some(e) = self.api.entry(&format!("{global}.{name}")) {
                return Some((e.godot.clone(), e.status, Resolution::Global));
            }
        }
        if let Some(found) = self.by_name(name) {
            return Some(found);
        }
        Some(match &self.self_class {
            Some(class) => (
                format!("{class}.{name}"),
                ApiStatus::Unmapped,
                Resolution::SelfClass,
            ),
            None => (
                format!("?.{name}"),
                ApiStatus::Unresolved,
                Resolution::Unknown,
            ),
        })
    }

    fn resolve_member(&self, receiver: Receiver, name: &str) -> (String, ApiStatus, Resolution) {
        match receiver {
            Receiver::Class(class, how) => match self.api.resolve_member(&class, name) {
                Some(e) => (e.godot.clone(), e.status, how),
                None if self.api.is_class(&class) => {
                    (format!("{class}.{name}"), ApiStatus::Unmapped, how)
                }
                None => (format!("{class}.{name}"), ApiStatus::Unresolved, how),
            },
            Receiver::Signal => match self.api.entry(&format!("Signal.{name}")) {
                Some(e) => (e.godot.clone(), e.status, Resolution::Typed),
                None => (
                    format!("Signal.{name}"),
                    ApiStatus::Unmapped,
                    Resolution::Typed,
                ),
            },
            Receiver::Unknown => self.by_name(name).unwrap_or_else(|| {
                (
                    format!("?.{name}"),
                    ApiStatus::Unresolved,
                    Resolution::Unknown,
                )
            }),
        }
    }

    /// The one map entry with this member name (outside the globals), if exactly one.
    fn by_name(&self, name: &str) -> Option<(String, ApiStatus, Resolution)> {
        let found = self.api.by_member(name);
        match found.as_slice() {
            [e] => Some((e.godot.clone(), e.status, Resolution::ByName)),
            _ => None,
        }
    }
}
