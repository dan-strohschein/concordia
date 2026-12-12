//! Uses: sites (await, emits, tweens, timers, time scale), API calls with their map status,
//! file references and identifiers.

use std::collections::BTreeSet;

use tree_sitter::Node;

use super::infer;
use super::resolve::{Receiver, Resolved, Resolver};
use super::scope::ProjectScope;
use super::syntax::{field_text, named, root_child, span, string_value, text};
use super::{ApiCall, Reference, ReferenceKind, Site, SiteKind, Span, Structure};
use crate::maps::ApiMap;

/// Fills the sites, API calls, references and identifiers of `s` from the tree.
pub(super) fn uses(
    root: Node,
    source: &str,
    api: &ApiMap,
    scope: &ProjectScope,
    here: &str,
    s: &mut Structure,
) {
    let declared = infer::declarations(root, source);
    let mut ctx = Ctx {
        source,
        resolver: Resolver::new(api, scope, here, s, declared),
        sites: Vec::new(),
        calls: Vec::new(),
        references: Vec::new(),
        identifiers: BTreeSet::new(),
    };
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

struct Ctx<'a> {
    source: &'a str,
    resolver: Resolver<'a>,
    sites: Vec<Site>,
    calls: Vec<ApiCall>,
    references: Vec<Reference>,
    identifiers: BTreeSet<String>,
}

impl Ctx<'_> {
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
        if self.autoload_lookup(node, false).is_some() {
            return;
        }
        if let Some(resolved) = self.resolver.bare(&name) {
            self.push_call(resolved, node, function);
        }
    }

    /// The autoload a node lookup names (`get_node("/root/X")`, `$"/root/X"`, `root.get_node("X")`):
    /// a name, not an API call (M21 21.32).
    fn autoload_lookup(&self, node: Node, after_root: bool) -> Option<String> {
        root_child(node, self.source, after_root).filter(|n| self.resolver.is_autoload(n))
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
            let after_root = i
                .checked_sub(1)
                .and_then(|p| parts.get(p))
                .is_some_and(|p| text(*p, self.source) == "root");
            if self.autoload_lookup(*part, after_root).is_some() {
                continue;
            }
            let receiver = self.receiver(&parts, i, &method);
            if let Some(resolved) = self.resolver.member(receiver, &method) {
                self.push_call(resolved, *part, function);
            }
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

    fn push_call(&mut self, r: Resolved, at: Node, function: Option<&str>) {
        self.calls.push(ApiCall {
            godot: r.godot,
            status: r.status,
            resolution: r.resolution,
            script: r.script,
            span: span(at),
            function: function.map(str::to_owned),
        });
    }

    /// The receiver of the attribute call at `i` in `parts`.
    fn receiver(&self, parts: &[Node], i: usize, method: &str) -> Receiver {
        let Some(prev) = i.checked_sub(1).and_then(|p| parts.get(p)) else {
            return Receiver::Unknown;
        };
        let after_root = i
            .checked_sub(2)
            .and_then(|p| parts.get(p))
            .is_some_and(|p| text(*p, self.source) == "root");
        if let Some(autoload) = self.autoload_lookup(*prev, after_root) {
            return self.resolver.receiver(&autoload, 1, method);
        }
        match prev.kind() {
            "identifier" => self.resolver.receiver(text(*prev, self.source), i, method),
            _ => Receiver::Unknown,
        }
    }
}
