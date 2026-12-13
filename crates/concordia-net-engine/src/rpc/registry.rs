//! The RPC registry: every `#[reflect(rpc(..))]` signal type, with its Rust validation hooks.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use concordia_command::Actor;
use concordia_core::id::EntityId;
use concordia_reflect::{
    DynamicValue, Reflect, Rpc, RpcKind, TypeInfo, TypeRegistration, TypeRegistry, is_signal,
};
use concordia_terra::{ReflectComponent, World};
use serde::de::DeserializeOwned;

use crate::NetEngineError;

/// A server RPC's validation hook: `Err(reason)` refuses the call and changes nothing.
pub trait RpcValidator: Send + Sync {
    /// Checks one call from `caller` on `target`, with the already type-checked `args`.
    fn validate(
        &self,
        world: &World,
        caller: &Actor,
        target: EntityId,
        args: &DynamicValue,
    ) -> Result<(), String>;
}

impl<F> RpcValidator for F
where
    F: Fn(&World, &Actor, EntityId, &DynamicValue) -> Result<(), String> + Send + Sync,
{
    fn validate(
        &self,
        world: &World,
        caller: &Actor,
        target: EntityId,
        args: &DynamicValue,
    ) -> Result<(), String> {
        self(world, caller, target, args)
    }
}

/// One RPC type: its reflect info, its marks and how to raise it.
#[derive(Clone, Copy)]
pub struct RpcEntry {
    info: &'static TypeInfo,
    rpc: Rpc,
    component: ReflectComponent,
}

impl RpcEntry {
    /// The signal type.
    pub fn info(&self) -> &'static TypeInfo {
        self.info
    }

    /// Its stable name.
    pub fn name(&self) -> &'static str {
        self.info.name
    }

    /// Where it runs and how it is sent.
    pub fn rpc(&self) -> Rpc {
        self.rpc
    }

    /// How to decode and raise its values in a world.
    pub fn component(&self) -> ReflectComponent {
        self.component
    }
}

impl fmt::Debug for RpcEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RpcEntry")
            .field("name", &self.info.name)
            .field("rpc", &self.rpc)
            .finish()
    }
}

/// Every RPC type in the registry, plus Rust validation hooks. Rebuild it after a script
/// reload, since a reload replaces a script type's description.
#[derive(Default, Clone)]
pub struct RpcRegistry {
    entries: BTreeMap<&'static str, RpcEntry>,
    hooks: BTreeMap<&'static str, Arc<dyn RpcValidator>>,
}

impl fmt::Debug for RpcRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RpcRegistry")
            .field("entries", &self.entries)
            .field("hooks", &self.hooks.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl RpcRegistry {
    /// Collects every `rpc` type in `registry`, Rust and script alike.
    pub fn from_registry(registry: &TypeRegistry) -> Result<Self, NetEngineError> {
        let mut entries = BTreeMap::new();
        for name in registry.names() {
            let Some(registration) = registry.get_by_name(name) else {
                continue;
            };
            if let Some(entry) = entry_of(registration)? {
                entries.insert(entry.name(), entry);
            }
        }
        Ok(Self {
            entries,
            hooks: BTreeMap::new(),
        })
    }

    /// Adds (or replaces) the validation hook of the server RPC `name`.
    pub fn validate_with(
        &mut self,
        name: &str,
        hook: impl RpcValidator + 'static,
    ) -> Result<&mut Self, NetEngineError> {
        let entry = self
            .get(name)
            .ok_or_else(|| NetEngineError::Rpc(format!("{name:?} is not a registered rpc type")))?;
        if entry.rpc.kind != RpcKind::Server {
            return Err(NetEngineError::Rpc(format!(
                "{name} is a {:?} rpc; only server rpcs are validated",
                entry.rpc.kind
            )));
        }
        let key = entry.name();
        self.hooks.insert(key, Arc::new(hook));
        Ok(self)
    }

    /// Adds a validation hook that reads the arguments as the Rust type `T`.
    pub fn validate_typed<T: Reflect + DeserializeOwned + 'static>(
        &mut self,
        hook: impl Fn(&World, &Actor, EntityId, &T) -> Result<(), String> + Send + Sync + 'static,
    ) -> Result<&mut Self, NetEngineError> {
        let info = T::type_info();
        self.validate_with(
            info.name,
            move |world: &World, caller: &Actor, target, args: &DynamicValue| {
                let value: T = concordia_reflect::wire::decode(args.bytes(), info)
                    .map_err(|e| format!("{} arguments: {e}", info.name))?;
                hook(world, caller, target, &value)
            },
        )
    }

    /// The RPC type named `name`.
    pub fn get(&self, name: &str) -> Option<&RpcEntry> {
        self.entries.get(name)
    }

    /// The validation hook of `name`, if any.
    pub fn hook(&self, name: &str) -> Option<&dyn RpcValidator> {
        self.hooks.get(name).map(|h| h.as_ref())
    }

    /// Every RPC type of `kind`, by name.
    pub fn of_kind(&self, kind: RpcKind) -> impl Iterator<Item = &RpcEntry> + '_ {
        self.entries.values().filter(move |e| e.rpc.kind == kind)
    }

    /// Every RPC type, by name.
    pub fn iter(&self) -> impl Iterator<Item = &RpcEntry> + '_ {
        self.entries.values()
    }

    /// Number of RPC types.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True with no RPC types.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// `registration` as an RPC entry; `None` for a type without `rpc`, an error for a bad one.
fn entry_of(registration: &TypeRegistration) -> Result<Option<RpcEntry>, NetEngineError> {
    let info = registration.info();
    let Some(rpc) = info.rpc else {
        return Ok(None);
    };
    let bad = |why: &str| NetEngineError::Marks(format!("rpc type {}: {why}", info.name));
    if !is_signal(registration) {
        return Err(bad("an rpc must be a signal type"));
    }
    let component = *registration
        .data::<ReflectComponent>()
        .ok_or_else(|| bad("it is not registered as a component or signal"))?;
    concordia_reflect::wire::layout(info)
        .map_err(|e| bad(&format!("it has no wire layout: {e}")))?;
    Ok(Some(RpcEntry {
        info,
        rpc,
        component,
    }))
}
