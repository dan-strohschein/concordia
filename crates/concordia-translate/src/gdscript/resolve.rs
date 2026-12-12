//! Call resolution: which class (an engine class, a Variant type or a project script) a call
//! goes to, and the map's status for it. Global functions come before the script's base class;
//! `ByName` only takes an engine method no Variant type or property shares; the rest stays
//! `Unresolved`.

use std::collections::{BTreeMap, BTreeSet};

use super::infer::{Declared, Init, base_type};
use super::scope::{ProjectScope, resolve_res};
use super::{ApiStatus, Resolution, Structure};
use crate::maps::ApiMap;

/// Lower-case built-in types whose calls are conversions, not API calls.
const CONVERSIONS: [&str; 3] = ["bool", "int", "float"];

/// Methods called on a signal (`hit.connect(..)`).
pub(super) const SIGNAL_METHODS: [&str; 4] = ["connect", "disconnect", "emit", "is_connected"];

/// What a call's receiver is.
pub(super) enum Receiver {
    /// A class (engine, Variant or project), found as said.
    Class(String, Resolution),
    /// A signal.
    Signal,
    /// Unknown.
    Unknown,
}

/// A resolved call: its key, status, how its class was found, and the project script it enters.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Resolved {
    pub godot: String,
    pub status: ApiStatus,
    pub resolution: Resolution,
    pub script: Option<String>,
}

impl Resolved {
    fn new(godot: String, status: ApiStatus, resolution: Resolution) -> Self {
        Self {
            godot,
            status,
            resolution,
            script: None,
        }
    }

    fn unknown(member: &str) -> Self {
        Self::new(
            format!("?.{member}"),
            ApiStatus::Unresolved,
            Resolution::Unknown,
        )
    }
}

/// What one script knows for resolving its calls.
pub(super) struct Resolver<'a> {
    api: &'a ApiMap,
    scope: &'a ProjectScope,
    here: String,
    /// The script's Godot base class (direct, or at the root of its project chain).
    self_class: Option<String>,
    /// The project script it extends, if any.
    base_script: Option<String>,
    own_functions: BTreeMap<String, Option<String>>,
    signals: BTreeSet<String>,
    /// Names that stand for a project script here: preloaded scripts and inner classes.
    scripts: BTreeMap<String, String>,
    types: BTreeMap<String, (String, Resolution)>,
}

impl<'a> Resolver<'a> {
    /// The resolver for `s` (at `here`), with `declared` from its tree.
    pub(super) fn new(
        api: &'a ApiMap,
        scope: &'a ProjectScope,
        here: &str,
        s: &Structure,
        declared: Vec<Declared>,
    ) -> Self {
        let extends = s.classes.first().and_then(|c| c.extends.clone());
        let base_script = extends
            .as_deref()
            .filter(|e| !api.is_class(e))
            .and_then(|e| scope.base_script(e, here));
        let self_class = match (&extends, &base_script) {
            (Some(e), _) if api.is_class(e) => Some(e.clone()),
            (_, Some(base)) => scope.engine_base(base, api),
            _ => None,
        };
        let mut r = Self {
            api,
            scope,
            here: here.to_owned(),
            self_class,
            base_script,
            own_functions: s
                .classes
                .iter()
                .flat_map(|c| &c.functions)
                .map(|f| (f.name.clone(), f.return_type.clone()))
                .collect(),
            signals: s
                .classes
                .iter()
                .flat_map(|c| c.signals.iter().map(|x| x.name.clone()))
                .collect(),
            scripts: s
                .classes
                .iter()
                .skip(1)
                .map(|c| (c.name.clone(), here.to_owned()))
                .collect(),
            types: BTreeMap::new(),
        };
        for d in declared {
            r.declare(d);
        }
        r
    }

    /// Records one declaration's type (declared, else inferred) or the script it names.
    fn declare(&mut self, d: Declared) {
        match &d.init {
            Some(Init::Script(path)) => {
                self.scripts
                    .insert(d.name.clone(), resolve_res(&self.here, path));
            }
            Some(Init::Root(node)) if self.is_autoload(node) => {
                let path = self.scope.autoloads[node].clone();
                self.scripts.insert(d.name.clone(), path);
                return;
            }
            _ => {}
        }
        let typed = match (d.ty, d.init) {
            (Some(ty), _) => Some((ty, Resolution::Typed)),
            (None, Some(init)) => self.infer(init).map(|t| (t, Resolution::Inferred)),
            _ => None,
        };
        if let Some(t) = typed {
            self.types.insert(d.name, t);
        }
    }

    /// The type an initializer gives (generic arguments dropped).
    fn infer(&self, init: Init) -> Option<String> {
        let ty = match init {
            Init::Type(t) => Some(t),
            Init::Call(f) => self.own_functions.get(&f).cloned().flatten().or_else(|| {
                self.base_script
                    .as_deref()
                    .and_then(|b| self.scope.return_type(b, &f))
            }),
            Init::Member(class, m) => self
                .project_script(&class)
                .and_then(|p| self.scope.return_type(&p, &m)),
            Init::Script(_) | Init::Root(_) => None,
        };
        ty.map(|t| base_type(&t))
    }

    /// The project script `name` stands for here: a preloaded script or inner class, a global
    /// `class_name` or an autoload.
    fn project_script(&self, name: &str) -> Option<String> {
        self.scripts
            .get(name)
            .cloned()
            .or_else(|| self.scope.script_named(name).map(str::to_owned))
    }

    /// Whether `name` is one of the project's autoloads.
    pub(super) fn is_autoload(&self, name: &str) -> bool {
        self.scope.autoloads.contains_key(name)
    }

    /// The receiver `name` (an identifier) of a call at chain position `i`.
    pub(super) fn receiver(&self, name: &str, i: usize, method: &str) -> Receiver {
        if SIGNAL_METHODS.contains(&method) && self.is_signal(name, i) {
            return Receiver::Signal;
        }
        if i > 1 {
            return Receiver::Unknown;
        }
        if name == "self" {
            return Receiver::Class("self".into(), Resolution::SelfClass);
        }
        if let Some((ty, how)) = self.types.get(name) {
            return Receiver::Class(ty.clone(), *how);
        }
        // A capitalized name nothing declares is a class the map doesn't know: keep its name
        // (`Gradient.new` stays Unresolved, but says what it constructs).
        if self.api.is_class(name)
            || self.project_script(name).is_some()
            || name.starts_with(|c: char| c.is_ascii_uppercase())
        {
            return Receiver::Class(name.to_owned(), Resolution::Static);
        }
        Receiver::Unknown
    }

    /// Whether `name` (before `.connect(..)` and the like, at chain position `i`) is a signal: a
    /// property in a chain, a declared signal, or an inherited one (no variable, class or script
    /// by that name).
    fn is_signal(&self, name: &str, i: usize) -> bool {
        i > 1
            || self.signals.contains(name)
            || !(self.types.contains_key(name)
                || self.api.is_class(name)
                || self.project_script(name).is_some()
                || name == "self")
    }

    /// A bare call `name(..)`: none for the script's own functions, conversions and constructors.
    pub(super) fn bare(&self, name: &str) -> Option<Resolved> {
        if self.own_functions.contains_key(name)
            || CONVERSIONS.contains(&name)
            || name.starts_with(|c: char| c.is_ascii_uppercase())
        {
            return None;
        }
        if let Some(e) = self.api.global(name) {
            return Some(Resolved::new(e.godot.clone(), e.status, Resolution::Global));
        }
        if let Some(base) = &self.base_script
            && self.scope.has_member(base, name)
        {
            let class = self.scope.display_name(base, base);
            return Some(self.project(&class, base, name, Resolution::SelfClass));
        }
        Some(self.on_self(name))
    }

    /// `self.name(..)` or a bare call that is the base class's.
    fn on_self(&self, name: &str) -> Resolved {
        if let Some(class) = &self.self_class {
            return self.engine(class, name, Resolution::SelfClass);
        }
        self.by_name(name)
            .unwrap_or_else(|| Resolved::unknown(name))
    }

    /// A call of `name` on `receiver`; none for `self.` calls of the script's own functions.
    pub(super) fn member(&self, receiver: Receiver, name: &str) -> Option<Resolved> {
        Some(match receiver {
            Receiver::Class(class, _) if class == "self" => {
                if self.own_functions.contains_key(name) {
                    return None;
                }
                self.bare(name)?
            }
            Receiver::Class(class, how) => match self.project_script(outer(&class)) {
                Some(path) => self.project(&class, &path, name, how),
                None => self.engine(&class, name, how),
            },
            Receiver::Signal => {
                let key = format!("Signal.{name}");
                match self.api.entry(&key) {
                    Some(e) => Resolved::new(e.godot.clone(), e.status, Resolution::Typed),
                    None => Resolved::new(key, ApiStatus::Unmapped, Resolution::Typed),
                }
            }
            Receiver::Unknown => self
                .by_name(name)
                .unwrap_or_else(|| Resolved::unknown(name)),
        })
    }

    /// `class.name` on an engine class or Variant type: its entry, else unmapped when the map
    /// knows the class, else unresolved.
    fn engine(&self, class: &str, name: &str, how: Resolution) -> Resolved {
        match self.api.resolve_member(class, name) {
            Some(e) => Resolved::new(e.godot.clone(), e.status, how),
            None if self.api.is_class(class) => {
                Resolved::new(format!("{class}.{name}"), ApiStatus::Unmapped, how)
            }
            None => Resolved::new(format!("{class}.{name}"), ApiStatus::Unresolved, how),
        }
    }

    /// `name` on the project script at `path` (called `class` here): its own member, its
    /// constructor, or what its engine base class has.
    fn project(&self, class: &str, path: &str, name: &str, how: Resolution) -> Resolved {
        let own = name == "new"
            || class.contains('.')
            || self.scope.has_member(path, name)
            || self.scripts.get(class).is_some_and(|p| *p == self.here);
        let base = self.scope.engine_base(path, self.api);
        if !own && let Some(base) = base {
            return self.engine(&base, name, how);
        }
        Resolved {
            godot: format!("{class}.{name}"),
            status: ApiStatus::Project,
            resolution: how,
            script: Some(path.to_owned()),
        }
    }

    /// The only engine method called `name`, for a receiver of unknown type.
    fn by_name(&self, name: &str) -> Option<Resolved> {
        self.api
            .method_by_name(name)
            .map(|e| Resolved::new(e.godot.clone(), e.status, Resolution::ByName))
    }
}

/// The outermost class of a dotted type (`Codec.Report` → `Codec`).
fn outer(class: &str) -> &str {
    class.split('.').next().unwrap_or(class)
}
