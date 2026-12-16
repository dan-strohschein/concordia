//! Registering a module's types: helper types, components and signals as dynamic reflect types,
//! then traits.

use concordia_reflect::{RegistryError, TypeDesc, TypeInfo, TypeRegistry, dependency_order};
use concordia_terra::register_dynamic_component;

use crate::{ModuleDesc, ScriptError};

/// Validates `desc`, then registers (or, on reload, replaces) its helper types, components,
/// signals and traits in `registry`. All or nothing: when any of them fails, the module's types
/// are put back as they were, so no half-registered module is left to report stale types.
pub fn register_module(registry: &mut TypeRegistry, desc: &ModuleDesc) -> Result<(), ScriptError> {
    desc.validate()?;
    let snapshot = registry.dynamic_snapshot(declared_types(desc).map(|t| t.name.as_str()));
    let registered = register_all(registry, desc);
    if registered.is_err() {
        registry.restore_dynamic(snapshot);
    }
    registered
}

fn register_all(registry: &mut TypeRegistry, desc: &ModuleDesc) -> Result<(), ScriptError> {
    let helpers: Vec<&TypeDesc> = desc.types.iter().collect();
    let components: Vec<&TypeDesc> = desc.components.iter().chain(&desc.signals).collect();
    register_types(registry, &desc.name, &helpers, &components)?;
    // Script signals can't carry `#[reflect(signal)]`: mark their registrations (M4 4.9).
    for ty in &desc.signals {
        if let Some(r) = registry.get_by_name_mut(&ty.name) {
            r.insert_data(concordia_reflect::SignalMarker);
        }
    }
    for s in &desc.subsystems {
        crate::declare_subsystem(registry, &s.component, s.scope)?;
    }
    crate::reload::register_traits(registry, desc)
}

/// Registers helper `types` and component/signal `components` of module `module`, every type
/// after the ones of the batch it names (Unreal's header tool gathers all reflected types before
/// resolving references), so declaration order never matters; returns the components' new
/// infos in their given order.
pub(crate) fn register_types(
    registry: &mut TypeRegistry,
    module: &str,
    types: &[&TypeDesc],
    components: &[&TypeDesc],
) -> Result<Vec<&'static TypeInfo>, ScriptError> {
    let fail = |name: &str, reason: String| ScriptError::Type {
        module: module.to_owned(),
        name: name.to_owned(),
        reason,
    };
    let batch: Vec<&TypeDesc> = types.iter().chain(components).copied().collect();
    let ordered = dependency_order(&batch).map_err(|e| {
        let first = match &e {
            RegistryError::Cycle { cycle } => cycle.first().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        fail(&first, e.to_string())
    })?;
    let mut infos: Vec<(&str, &'static TypeInfo)> = Vec::with_capacity(components.len());
    for ty in ordered {
        let is_component = components.iter().any(|c| std::ptr::eq(*c, ty));
        if is_component {
            let info = register_dynamic_component(registry, ty)
                .map_err(|e| fail(&ty.name, e.to_string()))?;
            infos.push((ty.name.as_str(), info));
        } else {
            registry
                .register_dynamic(ty)
                .map_err(|e| fail(&ty.name, e.to_string()))?;
        }
    }
    Ok(components
        .iter()
        .filter_map(|c| infos.iter().find(|(n, _)| *n == c.name).map(|(_, i)| *i))
        .collect())
}

/// Every type a description declares, in declaration order.
pub(crate) fn declared_types(desc: &ModuleDesc) -> impl Iterator<Item = &TypeDesc> {
    desc.types
        .iter()
        .chain(&desc.components)
        .chain(&desc.signals)
}
