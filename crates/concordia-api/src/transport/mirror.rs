//! Mirrors a remote engine's plugin methods into the local registry (M6 6.5b, ADR-0143), so an
//! MCP server attached to another process's engine lists them and sees `tools/list_changed`.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use super::remote::Requests;
use crate::dyn_method::{AnyMethod, DynMethodInfo};
use crate::engine::internal;
use crate::error::{ApiError, ApiErrorKind};
use crate::method::MethodRegistry;

/// Subscribes to the host's `methods` topic, mirrors its plugin methods now, then keeps them in
/// step with every `methods` event. A host that can't push leaves the static set alone.
pub(super) async fn follow(
    requests: &Requests,
    methods: Arc<MethodRegistry>,
    mut events: mpsc::UnboundedReceiver<Value>,
) {
    let topics = json!({"topics": ["methods"]});
    if request(requests, "events.subscribe", topics).await.is_err() {
        return;
    }
    match fetch(requests, &methods).await {
        Ok(dynamic) => mirror(&methods, &dynamic),
        Err(e) => {
            tracing::warn!(target: "concordia::api", error = %e, "plugin methods not mirrored")
        }
    }
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            if event["topic"] == "methods"
                && let Some(dynamic) = event["dynamic"].as_array()
            {
                mirror(&methods, dynamic);
            }
        }
    });
}

/// One request on the connection behind `requests`.
async fn request(requests: &Requests, method: &str, params: Value) -> Result<Value, ApiError> {
    let (reply, answer) = oneshot::channel();
    requests
        .send((method.to_owned(), params, reply))
        .map_err(|_| internal("the connection closed"))?;
    answer
        .await
        .unwrap_or_else(|_| Err(internal("the connection closed")))
}

/// The host's plugin methods: every listed method the local static tier lacks, described by
/// `schema.get` (only those naming an owner are dynamic).
async fn fetch(requests: &Requests, methods: &MethodRegistry) -> Result<Vec<Value>, ApiError> {
    let index = request(requests, "schema.get", json!({})).await?;
    let names = index["schema"]["methods"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut dynamic = Vec::new();
    for name in names.iter().filter_map(Value::as_str) {
        if methods.get(name).is_some() {
            continue;
        }
        let described = request(requests, "schema.get", json!({"name": name})).await?;
        if described["schema"]["owner"].is_string() {
            dynamic.push(described["schema"].clone());
        }
    }
    Ok(dynamic)
}

/// Makes the local dynamic tier hold exactly `descriptions` (`schema.get` method descriptions);
/// unchanged sets leave it, and its generation, alone.
pub(crate) fn mirror(methods: &MethodRegistry, descriptions: &[Value]) {
    let mut wanted: Vec<DynMethodInfo> = descriptions.iter().filter_map(info).collect();
    wanted.sort_by(|a, b| a.name.cmp(&b.name));
    let current: Vec<Arc<DynMethodInfo>> = methods
        .all()
        .into_iter()
        .filter_map(|m| match m {
            AnyMethod::Dynamic(info) => Some(info),
            AnyMethod::Static(..) => None,
        })
        .collect();
    let same =
        current.len() == wanted.len() && current.iter().zip(&wanted).all(|(a, b)| key(a) == key(b));
    if same {
        return;
    }
    let mut owners: Vec<&str> = current.iter().map(|m| m.owner.as_str()).collect();
    owners.dedup();
    for owner in owners {
        methods.remove_owner(owner);
    }
    for info in wanted {
        let owner = info.owner.clone();
        if let Err(e) = methods.register_dyn(&owner, info) {
            tracing::warn!(target: "concordia::api", error = %e, "a plugin method was not mirrored");
        }
    }
}

/// What makes two mirrored methods the same.
fn key(m: &DynMethodInfo) -> (&str, &str, bool, &str, &Value, &Value) {
    (
        &m.name,
        &m.owner,
        m.mutates,
        &m.description,
        &m.params_schema,
        &m.result_schema,
    )
}

/// A described method as a local entry whose body refuses to run: calls go to the host.
fn info(described: &Value) -> Option<DynMethodInfo> {
    let name = described["method"].as_str()?;
    let owner = described["owner"].as_str()?;
    let runs_remotely = name.to_owned();
    let invoke = Arc::new(move |_: &mut crate::Engine, _: &crate::CallCtx, _: Value| {
        Err(ApiError::new(
            ApiErrorKind::Internal,
            format!("{runs_remotely} runs on the host engine, not in this client"),
        ))
    });
    let description = described["description"].as_str().unwrap_or_default();
    let mut info = DynMethodInfo::new(name, description, invoke);
    info.owner = owner.to_owned();
    info.mutates = described["mutates"].as_bool().unwrap_or(true);
    info.params_schema = described["params"].clone();
    info.result_schema = described["result"].clone();
    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described(name: &str, description: &str) -> Value {
        json!({
            "method": name, "owner": "acme.hello", "mutates": false, "description": description,
            "params": {"type": "object"}, "result": {"type": "object"},
        })
    }

    #[test]
    fn mirror_replaces_the_dynamic_tier_and_skips_unchanged_sets() {
        let methods = MethodRegistry::with_core(&[]).unwrap();
        mirror(&methods, &[described("hello.greet", "Greets.")]);
        assert!(methods.lookup("hello.greet").is_some());
        let generation = methods.generation();
        mirror(&methods, &[described("hello.greet", "Greets.")]);
        assert_eq!(
            methods.generation(),
            generation,
            "an unchanged set is left alone"
        );
        mirror(&methods, &[described("hello.wave", "Waves.")]);
        assert!(methods.lookup("hello.greet").is_none());
        assert!(methods.lookup("hello.wave").is_some());
        mirror(&methods, &[]);
        assert!(methods.lookup("hello.wave").is_none());
    }

    #[test]
    fn described_methods_keep_their_fields_and_default_to_mutating() {
        let read = info(&described("hello.greet", "Greets.")).unwrap();
        assert_eq!(
            (read.name.as_str(), read.owner.as_str(), read.mutates),
            ("hello.greet", "acme.hello", false)
        );
        assert_eq!(read.description, "Greets.");
        assert_eq!(read.params_schema, json!({"type": "object"}));
        let mut unsure = described("hello.wave", "Waves.");
        unsure.as_object_mut().unwrap().remove("mutates");
        assert!(info(&unsure).unwrap().mutates, "unknown counts as mutating");
        let mut ownerless = described("hello.wave", "Waves.");
        ownerless.as_object_mut().unwrap().remove("owner");
        assert!(
            info(&ownerless).is_none(),
            "a static method is not mirrored"
        );
    }
}
