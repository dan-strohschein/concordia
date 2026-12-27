//! The provider registry: later providers replace earlier ones with the same id; removal by id or
//! by instance leaves the others.

use std::sync::Arc;

use concordia_gen_api::{
    ContentProvider, GenContext, GenError, GenKind, Generated, ProviderRegistry,
};
use serde_json::{Value, json};

struct Fixed(&'static str);

impl ContentProvider for Fixed {
    fn id(&self) -> &str {
        self.0
    }
    fn kind(&self) -> GenKind {
        GenKind::mesh
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> Vec<&str> {
        vec!["glb"]
    }
    fn request_schema(&self) -> Value {
        json!({})
    }
    fn generate(&self, _: &Value, _: u64, _: &GenContext<'_>) -> Result<Generated, GenError> {
        Err(GenError::Output("unused".into()))
    }
}

fn ids(registry: &ProviderRegistry) -> Vec<&str> {
    registry.iter().map(|p| p.id()).collect()
}

#[test]
fn a_later_provider_replaces_one_with_its_id() {
    let first: Arc<dyn ContentProvider> = Arc::new(Fixed("a"));
    let second: Arc<dyn ContentProvider> = Arc::new(Fixed("a"));
    let registry = ProviderRegistry::default()
        .with(first)
        .with(Arc::new(Fixed("b")))
        .with(Arc::clone(&second));
    assert_eq!(ids(&registry), ["b", "a"]);
    assert!(Arc::ptr_eq(registry.get("a").unwrap(), &second));
}

#[test]
fn removal_by_id_or_instance_keeps_the_rest() {
    let b: Arc<dyn ContentProvider> = Arc::new(Fixed("b"));
    let registry = ProviderRegistry::default()
        .with(Arc::new(Fixed("a")))
        .with(Arc::clone(&b));
    assert_eq!(ids(&registry.clone().without("a")), ["b"]);
    assert_eq!(ids(&registry.clone().without("nope")), ["a", "b"]);
    let other: Arc<dyn ContentProvider> = Arc::new(Fixed("b"));
    assert_eq!(ids(&registry.clone().without_instance(&other)), ["a", "b"]);
    assert_eq!(ids(&registry.without_instance(&b)), ["a"]);
}
