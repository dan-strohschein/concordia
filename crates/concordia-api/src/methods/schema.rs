//! `schema.get`.

use concordia_core::suggest::did_you_mean;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::dyn_method::AnyMethod;
use crate::engine::Engine;
use crate::error::{ApiError, ApiErrorKind};
use crate::method::{CallCtx, Method, MethodInfo};

/// Get the JSON Schema of a component, type or method; with no name, the index of all types and methods.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SchemaGet;

/// `schema.get` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SchemaGetParams {
    /// A type name (e.g. "Transform") or method name (e.g. "entity.spawn").
    pub name: Option<String>,
}

/// `schema.get` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SchemaGetResult {
    /// The schema, method description or index.
    pub schema: Value,
}

impl Method for SchemaGet {
    const NAME: &'static str = "schema.get";
    const MUTATES: bool = false;
    const PURE: bool = true;
    type Params = SchemaGetParams;
    type Result = SchemaGetResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: SchemaGetParams,
    ) -> Result<SchemaGetResult, ApiError> {
        let schema = match p.name {
            None => {
                let mut index = engine.registry.schema_index();
                index["components"] = components(engine);
                index["methods"] = json!(engine.methods.all_names());
                index
            }
            Some(name) => match engine.methods.lookup(&name) {
                Some(method) => describe(&method),
                None => engine
                    .registry
                    .schema_for(&name)
                    .ok_or_else(|| unknown(engine, &name))?,
            },
        };
        Ok(SchemaGetResult { schema })
    }
}

/// Every dynamic (plugin) method's description, in name order: what an attached client mirrors.
pub(crate) fn dynamic_descriptions(engine: &Engine) -> Vec<Value> {
    engine
        .methods
        .all()
        .iter()
        .filter(|m| matches!(m, AnyMethod::Dynamic(_)))
        .map(describe)
        .collect()
}

/// A method's description; a dynamic method also names its owner.
fn describe(method: &AnyMethod) -> Value {
    let mut out = json!({
        "method": method.name(),
        "mutates": method.mutates(),
        "description": method.description(),
        "params": method.params_schema(),
        "result": method.result_schema(),
    });
    if let AnyMethod::Dynamic(info) = method {
        out["owner"] = json!(info.owner);
    }
    out
}

/// One row per component: name, category, first doc line and whether `component.add` works.
fn components(engine: &Engine) -> Value {
    let rows: Vec<Value> = crate::map::component_names(&engine.registry)
        .into_iter()
        .filter_map(|name| engine.registry.get_by_name(name))
        .map(|r| {
            let info = r.info();
            json!({
                "name": info.name,
                "category": info.category,
                "description": info.docs.lines().next().unwrap_or(""),
                "addable": info.default.is_some(),
            })
        })
        .collect();
    Value::Array(rows)
}

fn unknown(engine: &Engine, name: &str) -> ApiError {
    let methods = engine.methods.all_names();
    let mut candidates: Vec<&str> = engine.registry.names().collect();
    candidates.extend(methods.iter().map(String::as_str));
    let similar = did_you_mean(name, candidates)
        .into_iter()
        .map(|n| format!("did you mean \"{n}\"?"));
    ApiError::new(
        ApiErrorKind::ComponentNotRegistered,
        format!("no type or method named {name:?}"),
    )
    .suggest(similar)
    .see("concordia://schema/index")
}

pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![MethodInfo::of::<SchemaGet>()]
}
