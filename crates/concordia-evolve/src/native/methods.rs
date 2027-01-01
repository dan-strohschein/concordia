//! A plugin's methods in the engine's dynamic tier (ADR-0143): each call runs the plugin with an
//! [`EngineHost`], so its Engine API calls are recorded as `plugin:<id>`.

use std::sync::{Arc, RwLock};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, DynMethodInfo, Engine, MethodRegistry};
use concordia_core::id::SessionId;
use concordia_evolve_api::{HostApi, MethodDecl, PluginDesc, PluginError};
use serde_json::Value;

use super::caller::{CallerSlot, PluginCaller, current};

/// The engine as a native plugin's method sees it: Engine API calls in the caller's session,
/// mutating ones as `plugin:<id>`. Native plugins are trusted, so calls are not gated by grants
/// (WASM grants are 6.4's); a method declared read-only may not mutate through it, whoever owns it.
pub struct EngineHost<'a> {
    engine: &'a mut Engine,
    session: SessionId,
    actor: String,
    /// The method being served, when it is declared read-only.
    read_only: Option<String>,
}

impl std::fmt::Debug for EngineHost<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHost")
            .field("actor", &self.actor)
            .finish_non_exhaustive()
    }
}

impl<'a> EngineHost<'a> {
    /// A host for plugin `id`'s calls in `session`.
    pub fn new(engine: &'a mut Engine, session: SessionId, id: &str) -> Self {
        Self {
            engine,
            session,
            actor: format!("plugin:{id}"),
            read_only: None,
        }
    }

    /// The same host for `method`, which is declared read-only: mutating calls are refused.
    #[must_use]
    pub fn read_only(mut self, method: &str) -> Self {
        self.read_only = Some(method.to_owned());
        self
    }

    /// Refuses mutating method `callee` while a read-only method is served: agents, role gates and
    /// other plugins trust that declaration.
    fn check_declaration(&self, callee: &str) -> Result<(), PluginError> {
        let Some(method) = &self.read_only else {
            return Ok(());
        };
        let error = ApiError::new(
            ApiErrorKind::NotPermitted,
            format!("{method} is declared read-only, so it can't call {callee}, which mutates"),
        )
        .suggest([format!(
            "declare {method} as mutating (MethodDesc::mutating) in its plugin"
        )]);
        Err(host_error(&error))
    }
}

/// An Engine API error as a plugin sees it.
fn host_error(error: &ApiError) -> PluginError {
    PluginError::Host {
        code: i64::from(error.code()),
        message: error.message.clone(),
        data: error.to_jsonrpc()["data"].clone(),
    }
}

impl HostApi for EngineHost<'_> {
    fn invoke(&mut self, method: &str, mut params: Value) -> Result<Value, PluginError> {
        let mutates = self
            .engine
            .methods()
            .lookup(method)
            .is_some_and(|m| m.mutates());
        if mutates {
            self.check_declaration(method)?;
            if let Some(fields) = params.as_object_mut() {
                fields.insert("actor".into(), Value::String(self.actor.clone()));
            }
        }
        self.engine
            .call(self.session, method, params)
            .map_err(|e| host_error(&e))
    }

    fn log(&mut self, message: &str) {
        tracing::info!(target: "concordia::plugin", actor = %self.actor, "{message}");
    }

    fn mutates(&self, method: &str) -> Option<bool> {
        self.engine.methods().lookup(method).map(|m| m.mutates())
    }

    fn is_pure_read(&self, method: &str) -> bool {
        self.engine
            .methods()
            .lookup(method)
            .is_some_and(|m| m.pure())
    }
}

/// Registers `desc`'s methods in the dynamic tier, owned by its plugin id, each calling `caller`
/// with an [`EngineHost`] (any host's plugins: a denial maps to −32020); if one is refused, none
/// stay.
pub fn register_plugin_methods(
    methods: &MethodRegistry,
    desc: &PluginDesc,
    caller: Arc<dyn PluginCaller>,
) -> Result<Vec<String>, ApiError> {
    register(methods, desc, &Arc::new(RwLock::new(caller)))
}

/// Registers every method in `desc`, owned by its plugin id; if one is refused, the ones
/// already registered are removed again.
pub(super) fn register(
    methods: &MethodRegistry,
    desc: &PluginDesc,
    caller: &CallerSlot,
) -> Result<Vec<String>, ApiError> {
    let owner = desc.id.as_str();
    for decl in &desc.methods {
        if let Err(e) = methods.register_dyn(owner, info(owner, decl, caller)) {
            methods.remove_owner(owner);
            return Err(e);
        }
    }
    Ok(desc.methods.iter().map(|m| m.name.clone()).collect())
}

/// One method's dynamic-tier entry.
fn info(owner: &str, decl: &MethodDecl, caller: &CallerSlot) -> DynMethodInfo {
    let slot = Arc::clone(caller);
    let (id, name, mutates) = (owner.to_owned(), decl.name.clone(), decl.desc.mutates);
    let invoke = Arc::new(move |engine: &mut Engine, ctx: &CallCtx, params: Value| {
        let host = EngineHost::new(engine, ctx.session, &id);
        let mut host = if mutates { host } else { host.read_only(&name) };
        current(&slot)
            .call(&name, &params, &mut host)
            .map_err(|e| api_error(&name, e))
    });
    let mut info = DynMethodInfo::new(&decl.name, &decl.desc.description, invoke);
    info.mutates = decl.desc.mutates;
    info.params_schema = decl.desc.params_schema.clone();
    info.result_schema = decl.desc.result_schema.clone();
    info
}

/// A plugin's error as the Engine API's: a host error is passed on whole, a denial as −32020.
fn api_error(method: &str, error: PluginError) -> ApiError {
    let kind = match &error {
        PluginError::Host { code, data, .. } => {
            let suggestions = data["suggestions"].as_array().into_iter().flatten();
            let suggestions = suggestions.filter_map(Value::as_str).map(str::to_owned);
            return ApiError::new(kind_of(*code), error.to_string()).suggest(suggestions);
        }
        PluginError::CapabilityDenied {
            plugin,
            capability,
            scope,
        } => return ApiError::capability_denied(plugin, capability, scope.as_deref()),
        PluginError::InvalidParams(_) => ApiErrorKind::InvalidParams,
        PluginError::MethodNotFound { .. } => ApiErrorKind::MethodNotFound,
        PluginError::Failed(_) | PluginError::Panicked { .. } | PluginError::Unsupported { .. } => {
            ApiErrorKind::ScriptFailed
        }
    };
    ApiError::new(kind, format!("{method}: {error}"))
}

/// The kind for a JSON-RPC code (unknown codes are `ScriptFailed`).
fn kind_of(code: i64) -> ApiErrorKind {
    ApiErrorKind::ALL
        .iter()
        .copied()
        .find(|k| i64::from(k.code()) == code)
        .unwrap_or(ApiErrorKind::ScriptFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes_keep_their_kind_and_unknown_ones_are_script_failed() {
        let not_permitted = i64::from(ApiErrorKind::NotPermitted.code());
        assert_eq!(kind_of(not_permitted), ApiErrorKind::NotPermitted);
        assert_eq!(kind_of(-1), ApiErrorKind::ScriptFailed);
        assert_eq!(kind_of(i64::MAX), ApiErrorKind::ScriptFailed);
    }

    #[test]
    fn plugin_errors_map_to_api_kinds() {
        let missing = PluginError::MethodNotFound {
            plugin: "acme.x".into(),
            method: "x.nope".into(),
        };
        let cases = [
            (missing, ApiErrorKind::MethodNotFound),
            (
                PluginError::InvalidParams("n".into()),
                ApiErrorKind::InvalidParams,
            ),
            (PluginError::Failed("f".into()), ApiErrorKind::ScriptFailed),
            (
                PluginError::Panicked {
                    message: "p".into(),
                },
                ApiErrorKind::ScriptFailed,
            ),
            (
                PluginError::unsupported("generate"),
                ApiErrorKind::ScriptFailed,
            ),
        ];
        for (error, kind) in cases {
            let api = api_error("x.do", error.clone());
            assert_eq!(api.kind, kind, "{error:?}");
            assert!(api.message.starts_with("x.do: "), "{}", api.message);
        }
        let host = PluginError::Host {
            code: i64::from(ApiErrorKind::NotPermitted.code()),
            message: "no".into(),
            data: serde_json::json!({"suggestions": ["concordia plugin grant acme.x fs.read"]}),
        };
        let api = api_error("x.do", host);
        assert_eq!(api.kind, ApiErrorKind::NotPermitted);
        assert_eq!(
            api.data.suggestions.first().map(String::as_str),
            Some("concordia plugin grant acme.x fs.read"),
            "the host's suggestion comes first"
        );
        let denied = PluginError::CapabilityDenied {
            plugin: "acme.x".into(),
            capability: "api.mutate".into(),
            scope: Some("entity.spawn".into()),
        };
        let api = api_error("x.do", denied);
        assert_eq!(api.kind, ApiErrorKind::CapabilityDenied);
        assert_eq!(
            api.data.suggestions.first().map(String::as_str),
            Some("concordia plugin grant acme.x api.mutate=entity.spawn")
        );
    }
}
