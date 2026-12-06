//! Resolution: engine and Evolve API ranges, dependency versions, and a deterministic load order.

use std::collections::{BTreeMap, BTreeSet};

use semver::{Version, VersionReq};

use crate::{PluginId, PluginManifest};

/// The Evolve extension-point API version (ADR-0140; 6.2b moves it to `concordia-evolve-api`).
pub const EVOLVE_API_VERSION: Version = Version::new(0, 1, 0);

/// The versions plugins are resolved against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    engine: Version,
    api: Version,
}

impl Environment {
    /// An explicit engine and Evolve API version.
    pub fn new(engine: Version, api: Version) -> Self {
        Self { engine, api }
    }

    /// This engine build: its crate version and [`EVOLVE_API_VERSION`].
    pub fn current() -> Self {
        let engine = Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0));
        Self::new(engine, EVOLVE_API_VERSION)
    }

    /// The engine version.
    pub fn engine(&self) -> &Version {
        &self.engine
    }

    /// The Evolve API version.
    pub fn api(&self) -> &Version {
        &self.api
    }
}

/// A resolution failure; each names the plugins involved and what to do.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    /// Two manifests share an id.
    #[error("plugin {id} is listed twice; keep one source for it")]
    Duplicate {
        /// The id.
        id: PluginId,
    },
    /// The engine is outside the plugin's `concordia` range.
    #[error(
        "{id} needs Concordia {requires}, but this engine is {engine}; use a plugin version that supports {engine}"
    )]
    EngineVersion {
        /// The plugin.
        id: PluginId,
        /// Its `concordia` range.
        requires: VersionReq,
        /// The engine version.
        engine: Version,
    },
    /// The Evolve API is outside the plugin's `evolve_api` range.
    #[error(
        "{id} needs Evolve API {requires}, but this engine provides {api}; use a plugin version built for Evolve API {api}"
    )]
    EvolveApiVersion {
        /// The plugin.
        id: PluginId,
        /// Its `evolve_api` range.
        requires: VersionReq,
        /// The engine's Evolve API version.
        api: Version,
    },
    /// A dependency the project does not have.
    #[error(
        "{requirer} depends on {dependency} {requires}, which the project does not have; add it with `concordia plugin add <path or git url>` (it must be {dependency})"
    )]
    Missing {
        /// The plugin that needs it.
        requirer: PluginId,
        /// The missing plugin.
        dependency: PluginId,
        /// The requirement.
        requires: VersionReq,
    },
    /// A dependency whose version no requirer accepts.
    #[error(
        "{requirer} needs {dependency} {requires}, but the project has {dependency} {found}; change its source to a matching version"
    )]
    Unsatisfied {
        /// The plugin that needs it.
        requirer: PluginId,
        /// The dependency.
        dependency: PluginId,
        /// The requirement.
        requires: VersionReq,
        /// The version present.
        found: Version,
    },
    /// Two plugins need incompatible versions of one dependency.
    #[error("{dependency} {found} satisfies {} ({}) but not {} ({}); the requirements conflict, so align {} and {} on one {dependency} version", accepted.by, accepted.range, rejected.by, rejected.range, rejected.by, accepted.by)]
    Conflict {
        /// The dependency.
        dependency: PluginId,
        /// The version present.
        found: Version,
        /// The requirer it fails.
        rejected: Box<Requirement>,
        /// A requirer it satisfies.
        accepted: Box<Requirement>,
    },
    /// A dependency cycle, as a closed path.
    #[error("dependency cycle: {}; remove one of these dependencies", arrows(path))]
    Cycle {
        /// The cycle, starting and ending at its smallest id.
        path: Vec<PluginId>,
    },
}

/// One plugin's requirement on a dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    /// The requiring plugin.
    pub by: PluginId,
    /// Its range.
    pub range: VersionReq,
}

fn arrows(path: &[PluginId]) -> String {
    path.iter()
        .map(PluginId::as_str)
        .collect::<Vec<_>>()
        .join(" → ")
}

/// A successful resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    order: Vec<PluginId>,
    dependencies: BTreeMap<PluginId, BTreeMap<PluginId, Version>>,
}

impl Resolution {
    /// Load order: dependencies first, ties broken by id.
    pub fn order(&self) -> &[PluginId] {
        &self.order
    }

    /// `id`'s dependencies with their resolved versions.
    pub fn dependencies(&self, id: &PluginId) -> Option<&BTreeMap<PluginId, Version>> {
        self.dependencies.get(id)
    }
}

/// Checks `manifest`'s `concordia` and `evolve_api` ranges against `env`.
pub fn check_compat(manifest: &PluginManifest, env: &Environment) -> Result<(), ResolveError> {
    let info = &manifest.plugin;
    if !info.concordia.matches(&env.engine) {
        return Err(ResolveError::EngineVersion {
            id: info.id.clone(),
            requires: info.concordia.clone(),
            engine: env.engine.clone(),
        });
    }
    if !info.evolve_api.matches(&env.api) {
        return Err(ResolveError::EvolveApiVersion {
            id: info.id.clone(),
            requires: info.evolve_api.clone(),
            api: env.api.clone(),
        });
    }
    Ok(())
}

/// Resolves the enabled plugins: compatibility, dependency versions and load order.
pub fn resolve(
    manifests: &[PluginManifest],
    env: &Environment,
) -> Result<Resolution, ResolveError> {
    let by_id = index(manifests)?;
    by_id.values().try_for_each(|m| check_compat(m, env))?;
    let dependencies = dependency_versions(&by_id)?;
    let order = topological_order(&by_id)?;
    Ok(Resolution {
        order,
        dependencies,
    })
}

fn index(
    manifests: &[PluginManifest],
) -> Result<BTreeMap<&PluginId, &PluginManifest>, ResolveError> {
    let mut by_id = BTreeMap::new();
    for manifest in manifests {
        let id = &manifest.plugin.id;
        if by_id.insert(id, manifest).is_some() {
            return Err(ResolveError::Duplicate { id: id.clone() });
        }
    }
    Ok(by_id)
}

type DependencyVersions = BTreeMap<PluginId, BTreeMap<PluginId, Version>>;

/// Every dependency's version, after checking it exists and satisfies every requirer.
fn dependency_versions(
    by_id: &BTreeMap<&PluginId, &PluginManifest>,
) -> Result<DependencyVersions, ResolveError> {
    let mut requirers: BTreeMap<&PluginId, Vec<(&PluginId, &VersionReq)>> = BTreeMap::new();
    let mut resolved = DependencyVersions::new();
    for (id, manifest) in by_id {
        let mut versions = BTreeMap::new();
        for (dep, req) in &manifest.dependencies {
            let found = by_id.get(dep).ok_or_else(|| ResolveError::Missing {
                requirer: (*id).clone(),
                dependency: dep.clone(),
                requires: req.clone(),
            })?;
            versions.insert(dep.clone(), found.plugin.version.clone());
            requirers.entry(dep).or_default().push((id, req));
        }
        resolved.insert((*id).clone(), versions);
    }
    for (dep, reqs) in requirers {
        check_requirers(dep, &by_id[dep].plugin.version, &reqs)?;
    }
    Ok(resolved)
}

/// Fails if `found` misses a requirement, naming a satisfied requirer too when there is one.
fn check_requirers(
    dependency: &PluginId,
    found: &Version,
    reqs: &[(&PluginId, &VersionReq)],
) -> Result<(), ResolveError> {
    let Some((rejected_by, rejected)) = reqs.iter().find(|(_, r)| !r.matches(found)) else {
        return Ok(());
    };
    Err(match reqs.iter().find(|(_, r)| r.matches(found)) {
        Some((accepted_by, accepted)) => ResolveError::Conflict {
            dependency: dependency.clone(),
            found: found.clone(),
            rejected: Box::new(Requirement {
                by: (*rejected_by).clone(),
                range: (*rejected).clone(),
            }),
            accepted: Box::new(Requirement {
                by: (*accepted_by).clone(),
                range: (*accepted).clone(),
            }),
        },
        None => ResolveError::Unsatisfied {
            requirer: (*rejected_by).clone(),
            dependency: dependency.clone(),
            requires: (*rejected).clone(),
            found: found.clone(),
        },
    })
}

/// Kahn's algorithm, always taking the smallest ready id.
fn topological_order(
    by_id: &BTreeMap<&PluginId, &PluginManifest>,
) -> Result<Vec<PluginId>, ResolveError> {
    let mut waiting: BTreeMap<&PluginId, usize> = by_id
        .iter()
        .map(|(id, m)| (*id, m.dependencies.len()))
        .collect();
    let mut ready: BTreeSet<&PluginId> = waiting
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut order = Vec::with_capacity(by_id.len());
    while let Some(id) = ready.pop_first() {
        waiting.remove(id);
        order.push(id.clone());
        for (other, manifest) in by_id {
            if manifest.dependencies.contains_key(id)
                && let Some(n) = waiting.get_mut(other)
            {
                *n -= 1;
                if *n == 0 {
                    ready.insert(other);
                }
            }
        }
    }
    if waiting.is_empty() {
        return Ok(order);
    }
    Err(ResolveError::Cycle {
        path: find_cycle(by_id, &waiting.keys().copied().collect()),
    })
}

/// A cycle among `stuck` (each of which has a stuck dependency), rotated to its smallest id.
fn find_cycle(
    by_id: &BTreeMap<&PluginId, &PluginManifest>,
    stuck: &BTreeSet<&PluginId>,
) -> Vec<PluginId> {
    let mut path: Vec<&PluginId> = Vec::new();
    let mut current = stuck.first().copied();
    while let Some(id) = current {
        if let Some(start) = path.iter().position(|p| *p == id) {
            return closed_cycle(&path[start..]);
        }
        path.push(id);
        current = by_id[id].dependencies.keys().find(|d| stuck.contains(d));
    }
    debug_assert!(false, "every stuck plugin has a stuck dependency");
    path.into_iter().cloned().collect()
}

fn closed_cycle(cycle: &[&PluginId]) -> Vec<PluginId> {
    let start = cycle
        .iter()
        .enumerate()
        .min_by_key(|(_, id)| **id)
        .map_or(0, |(i, _)| i);
    let mut closed: Vec<PluginId> = cycle[start..]
        .iter()
        .chain(&cycle[..start])
        .map(|id| (*id).clone())
        .collect();
    if let Some(first) = closed.first().cloned() {
        closed.push(first);
    }
    closed
}
