//! The dynamic method tier (M6 6.2b, ADR-0143): methods registered at run time by an owner (a
//! plugin id), beside the `'static` tier fixed at `Engine::new`.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use serde_json::{Value, json};
use tokio::sync::watch;

use crate::engine::Engine;
use crate::error::{ApiError, ApiErrorKind};
use crate::method::{Audience, CallCtx, MethodInfo, params_schema, result_schema};

/// A dynamic method's body.
pub type DynInvoke =
    Arc<dyn Fn(&mut Engine, &CallCtx, Value) -> Result<Value, ApiError> + Send + Sync>;

/// A method registered at run time, owned rather than `'static`.
#[derive(Clone)]
pub struct DynMethodInfo {
    /// Wire name, `domain.verb`.
    pub name: String,
    /// Who registered it (a plugin id); set by [`crate::MethodRegistry::register_dyn`].
    pub owner: String,
    /// Requires an actor.
    pub mutates: bool,
    /// Who the method is for.
    pub audience: Audience,
    /// Agent-facing description.
    pub description: String,
    /// JSON Schema of the params (an object).
    pub params_schema: Value,
    /// JSON Schema of the result (an object).
    pub result_schema: Value,
    /// The body.
    pub invoke: DynInvoke,
}

impl std::fmt::Debug for DynMethodInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DynMethodInfo")
            .field("name", &self.name)
            .field("owner", &self.owner)
            .field("mutates", &self.mutates)
            .finish_non_exhaustive()
    }
}

impl DynMethodInfo {
    /// A read-only agent method taking `{}` and returning an object.
    pub fn new(name: &str, description: &str, invoke: DynInvoke) -> Self {
        Self {
            name: name.to_owned(),
            owner: String::new(),
            mutates: false,
            audience: Audience::agent,
            description: description.to_owned(),
            params_schema: json!({"type": "object", "properties": {}, "additionalProperties": false}),
            result_schema: json!({"type": "object"}),
            invoke,
        }
    }
}

/// A static or dynamic method, as clients list and call it.
#[derive(Debug, Clone)]
pub enum AnyMethod {
    /// A method fixed at `Engine::new`, with its module.
    Static(MethodInfo, &'static str),
    /// A method registered at run time.
    Dynamic(Arc<DynMethodInfo>),
}

impl AnyMethod {
    /// Wire name.
    pub fn name(&self) -> &str {
        match self {
            Self::Static(m, _) => m.name,
            Self::Dynamic(m) => &m.name,
        }
    }

    /// Requires an actor.
    pub fn mutates(&self) -> bool {
        match self {
            Self::Static(m, _) => m.mutates,
            Self::Dynamic(m) => m.mutates,
        }
    }

    /// A pure query a plugin may call with `api.read`; a dynamic (plugin) method never is.
    pub fn pure(&self) -> bool {
        match self {
            Self::Static(m, _) => m.pure,
            Self::Dynamic(_) => false,
        }
    }

    /// Who the method is for.
    pub fn audience(&self) -> Audience {
        match self {
            Self::Static(m, _) => m.audience,
            Self::Dynamic(m) => m.audience,
        }
    }

    /// The module (static) or plugin id (dynamic) that provides it.
    pub fn owner(&self) -> Option<&str> {
        match self {
            Self::Static(_, module) => Some(module),
            Self::Dynamic(m) => Some(&m.owner),
        }
    }

    /// Agent-facing description.
    pub fn description(&self) -> &str {
        match self {
            Self::Static(m, _) => m.docs,
            Self::Dynamic(m) => &m.description,
        }
    }

    /// JSON Schema of the params.
    pub fn params_schema(&self) -> Value {
        match self {
            Self::Static(m, _) => params_schema(m),
            Self::Dynamic(m) => m.params_schema.clone(),
        }
    }

    /// JSON Schema of the result.
    pub fn result_schema(&self) -> Value {
        match self {
            Self::Static(m, _) => result_schema(m),
            Self::Dynamic(m) => m.result_schema.clone(),
        }
    }

    /// The MCP tool name (`.` → `_`).
    pub fn tool_name(&self) -> String {
        tool_name(self.name())
    }

    /// True for methods offered to agents as MCP tools ([`MethodInfo::is_agent_tool`]).
    pub fn is_agent_tool(&self) -> bool {
        match self {
            Self::Static(m, _) => m.is_agent_tool(),
            Self::Dynamic(m) => m.audience == Audience::agent,
        }
    }
}

/// The MCP tool name of method `name`.
pub(crate) fn tool_name(name: &str) -> String {
    name.replace('.', "_")
}

/// The owned tier: methods by name, plus a generation that counts changes.
#[derive(Debug)]
pub(crate) struct DynTier {
    methods: RwLock<BTreeMap<String, Arc<DynMethodInfo>>>,
    generation: watch::Sender<u64>,
}

impl Default for DynTier {
    fn default() -> Self {
        Self {
            methods: RwLock::default(),
            generation: watch::Sender::new(0),
        }
    }
}

impl DynTier {
    pub(crate) fn get(&self, name: &str) -> Option<Arc<DynMethodInfo>> {
        self.read().get(name).cloned()
    }

    pub(crate) fn all(&self) -> Vec<Arc<DynMethodInfo>> {
        self.read().values().cloned().collect()
    }

    pub(crate) fn generation(&self) -> u64 {
        *self.generation.borrow()
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<u64> {
        self.generation.subscribe()
    }

    /// Adds `info` unless its name or tool name is taken; `taken` reports a static holder.
    pub(crate) fn insert(
        &self,
        info: DynMethodInfo,
        taken: impl Fn(&str) -> Option<(String, String)>,
    ) -> Result<(), ApiError> {
        let mut methods = self.methods.write().unwrap_or_else(PoisonError::into_inner);
        let tool = tool_name(&info.name);
        let holder = taken(&tool).or_else(|| {
            methods
                .values()
                .find(|m| tool_name(&m.name) == tool)
                .map(|m| (m.name.clone(), m.owner.clone()))
        });
        if let Some((name, owner)) = holder {
            return Err(conflict(&info, &name, &owner));
        }
        methods.insert(info.name.clone(), Arc::new(info));
        drop(methods);
        self.bump();
        Ok(())
    }

    /// Removes `owner`'s methods, returning their names in order.
    pub(crate) fn remove_owner(&self, owner: &str) -> Vec<String> {
        let mut methods = self.methods.write().unwrap_or_else(PoisonError::into_inner);
        let removed: Vec<String> = methods
            .values()
            .filter(|m| m.owner == owner)
            .map(|m| m.name.clone())
            .collect();
        for name in &removed {
            methods.remove(name);
        }
        drop(methods);
        if !removed.is_empty() {
            self.bump();
        }
        removed
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<String, Arc<DynMethodInfo>>> {
        self.methods.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn bump(&self) {
        self.generation.send_modify(|g| *g += 1);
    }
}

fn conflict(info: &DynMethodInfo, held: &str, owner: &str) -> ApiError {
    let what = if held == info.name {
        format!("method {}", info.name)
    } else {
        format!(
            "method {} (MCP tool {}, the same as method {held})",
            info.name,
            tool_name(&info.name)
        )
    };
    ApiError::new(
        ApiErrorKind::NotPermitted,
        format!("{what} is provided by both {owner} and {}", info.owner),
    )
    .suggest([format!(
        "rename the method in plugin {}; methods are <plugin-id-last-segment>.<verb>",
        info.owner
    )])
}

/// Checks an owner and a method before registration.
pub(crate) fn validate(owner: &str, info: &DynMethodInfo) -> Result<(), ApiError> {
    if owner.trim().is_empty() {
        return Err(invalid("owner is empty", "/owner"));
    }
    if !is_method_name(&info.name) {
        return Err(invalid(
            &format!(
                "method name {:?} must be domain.verb: lowercase letters, digits, '_' and '-', \
                 segments joined by '.'",
                info.name
            ),
            "/name",
        ));
    }
    if info.description.trim().is_empty() {
        return Err(invalid(
            &format!("{}: description is empty", info.name),
            "/description",
        ));
    }
    for (field, schema) in [
        ("params_schema", &info.params_schema),
        ("result_schema", &info.result_schema),
    ] {
        if schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err(invalid(
                &format!(
                    "{}: {field} must be a JSON Schema with \"type\": \"object\"",
                    info.name
                ),
                &format!("/{field}"),
            ));
        }
    }
    Ok(())
}

fn invalid(message: &str, at: &str) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message.to_owned()).at(at)
}

fn is_method_name(name: &str) -> bool {
    let segment = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_lowercase())
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    };
    name.contains('.') && name.split('.').all(segment)
}
