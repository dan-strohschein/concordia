//! Map validation: unique keys, valid statuses, known classes and idioms, and every engine
//! target present in the reflection registry or the WIT world.

use std::collections::BTreeSet;

use concordia_reflect::TypeRegistry;

use super::{ApiStatus, EngineTarget, Maps, WitWorld};

/// One problem in the maps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapProblem {
    /// A key appears twice.
    Duplicate {
        /// The key.
        key: String,
    },
    /// An entry's status isn't one a map may use (`Unresolved`).
    InvalidStatus {
        /// The entry.
        key: String,
    },
    /// An entry's class (or a class's parent) isn't in the class table.
    UnknownClass {
        /// The entry or class.
        key: String,
    },
    /// A target doesn't exist.
    UnknownTarget {
        /// The entry or idiom.
        key: String,
        /// The target.
        target: String,
    },
    /// An entry names an idiom the idiom map doesn't have.
    UnknownIdiom {
        /// The entry.
        key: String,
        /// The idiom.
        idiom: String,
    },
    /// A `Mapped` entry (other than a global function) names no checked target.
    MappedWithoutTarget {
        /// The entry.
        key: String,
    },
    /// A K2 entry maps a pin to one its graph node doesn't have.
    UnknownPin {
        /// The entry.
        key: String,
        /// The graph pin.
        pin: String,
    },
}

/// Every problem in `maps`, checked against `registry` and `wit`.
pub fn validate(maps: &Maps, registry: &TypeRegistry, wit: &WitWorld) -> Vec<MapProblem> {
    let mut out = Vec::new();
    duplicates(maps.api.entries.iter().map(|e| e.godot.as_str()), &mut out);
    duplicates(maps.idioms.idioms.iter().map(|i| i.key.as_str()), &mut out);
    classes(maps, &mut out);
    for e in &maps.api.entries {
        entry(maps, e, registry, wit, &mut out);
    }
    for i in &maps.idioms.idioms {
        targets(&i.key, &i.engine, registry, wit, &mut out);
    }
    out
}

pub(super) fn duplicates<'a>(keys: impl Iterator<Item = &'a str>, out: &mut Vec<MapProblem>) {
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key) {
            out.push(MapProblem::Duplicate { key: key.into() });
        }
    }
}

fn classes(maps: &Maps, out: &mut Vec<MapProblem>) {
    for (class, parent) in &maps.api.classes {
        if !parent.is_empty() && !maps.api.is_class(parent) {
            out.push(MapProblem::UnknownClass { key: class.clone() });
        }
    }
}

fn entry(
    maps: &Maps,
    e: &super::ApiEntry,
    registry: &TypeRegistry,
    wit: &WitWorld,
    out: &mut Vec<MapProblem>,
) {
    let key = || e.godot.clone();
    let class = e.godot.rsplit_once('.').map(|(c, _)| c);
    if !class.is_some_and(|c| maps.api.is_class(c)) {
        out.push(MapProblem::UnknownClass { key: key() });
    }
    if e.status == ApiStatus::Unresolved {
        out.push(MapProblem::InvalidStatus { key: key() });
    }
    if let Some(idiom) = &e.idiom
        && maps.idioms.get(idiom).is_none()
    {
        out.push(MapProblem::UnknownIdiom {
            key: key(),
            idiom: idiom.clone(),
        });
    }
    let checked = e.engine.iter().any(|t| !matches!(t, EngineTarget::Rust(_)));
    // Global functions (`@GlobalScope.clampi`) map to Rust's own functions, not engine types.
    if e.status == ApiStatus::Mapped && !checked && !e.godot.starts_with('@') {
        out.push(MapProblem::MappedWithoutTarget { key: key() });
    }
    targets(&e.godot, &e.engine, registry, wit, out);
}

fn targets(
    key: &str,
    engine: &[EngineTarget],
    registry: &TypeRegistry,
    wit: &WitWorld,
    out: &mut Vec<MapProblem>,
) {
    for t in engine {
        let ok = match t {
            EngineTarget::Component(name) => {
                let type_name = name.split('.').next().unwrap_or_default();
                registry.get_by_name(type_name).is_some()
            }
            EngineTarget::Wit(name) => wit.contains(name),
            EngineTarget::Rust(path) => !path.trim().is_empty(),
        };
        if !ok {
            out.push(MapProblem::UnknownTarget {
                key: key.into(),
                target: format!("{t:?}"),
            });
        }
    }
}
