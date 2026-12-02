//! Custom units (12.7, R5): Rust `RigUnit`s a project registers on the rig module, each with
//! a declared version, checked like the built-in table and fingerprinted for replays.
//!
//! Linked Rust units have no source folder at run time, so the native tier's source check
//! (`check_module_source`) can't apply; the `RigUnit` contract (no state between evaluations)
//! and the declared version stand in for it.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::unit::{FieldType, RigUnit, UnitCatalog, UnitDescriptor};
use crate::validate::{is_custom_name, is_valid_name};

/// The fingerprint's domain tag: the hash format, versioned.
const FINGERPRINT_DOMAIN: &[u8] = b"concordia-rig/custom-unit/1\0";

/// A custom unit ready to register: its implementation and its declared version.
#[derive(Clone)]
pub struct CustomUnit {
    unit: Arc<dyn RigUnit>,
    version: NonZeroU32,
    fingerprint: String,
}

/// Why a custom unit can't be registered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UnitRegistryError {
    /// Its descriptor breaks a rule every built-in keeps.
    #[error("custom unit `{name}`: {problem}; {fix}")]
    Invalid {
        /// The unit's name.
        name: String,
        /// What is wrong.
        problem: String,
        /// How to fix it.
        fix: String,
    },
    /// Two units share a name.
    #[error("custom unit `{0}` is registered twice; register each name once")]
    Duplicate(String),
}

impl CustomUnit {
    /// Checks `unit`'s descriptor and fingerprints it with `version`.
    pub fn new(unit: Arc<dyn RigUnit>, version: NonZeroU32) -> Result<Self, UnitRegistryError> {
        check_descriptor(unit.descriptor())?;
        let fingerprint = fingerprint(unit.descriptor(), version);
        Ok(Self {
            unit,
            version,
            fingerprint,
        })
    }

    /// Its name, `<module>/<name>`.
    pub fn name(&self) -> &str {
        &self.descriptor().name
    }

    /// Its declared version; bump it when `evaluate`'s behaviour changes.
    pub fn version(&self) -> NonZeroU32 {
        self.version
    }

    /// Its descriptor.
    pub fn descriptor(&self) -> &UnitDescriptor {
        self.unit.descriptor()
    }

    /// The implementation the compiler runs.
    pub fn unit(&self) -> &Arc<dyn RigUnit> {
        &self.unit
    }

    /// BLAKE3 (hex) of its descriptor and version, for replay fingerprints.
    pub fn fingerprint(&self) -> String {
        self.fingerprint.clone()
    }
}

impl fmt::Debug for CustomUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomUnit")
            .field("name", &self.name())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// The custom units a rig module knows, by name; the catalogue the compiler and validation use.
#[derive(Debug, Clone, Default)]
pub struct UnitRegistry {
    units: BTreeMap<String, CustomUnit>,
}

impl UnitRegistry {
    /// Adds `unit`; a name already registered is an error.
    pub fn register(&mut self, unit: CustomUnit) -> Result<(), UnitRegistryError> {
        let name = unit.name().to_owned();
        if self.units.contains_key(&name) {
            return Err(UnitRegistryError::Duplicate(name));
        }
        self.units.insert(name, unit);
        Ok(())
    }

    /// The custom unit named `name`.
    pub fn get(&self, name: &str) -> Option<&CustomUnit> {
        self.units.get(name)
    }

    /// Every custom unit, by name.
    pub fn custom_units(&self) -> impl Iterator<Item = &CustomUnit> {
        self.units.values()
    }
}

impl UnitCatalog for UnitRegistry {
    fn custom(&self, name: &str) -> Option<UnitDescriptor> {
        self.get(name).map(|u| u.descriptor().clone())
    }

    fn custom_unit(&self, name: &str) -> Option<Arc<dyn RigUnit>> {
        self.get(name).map(|u| Arc::clone(&u.unit))
    }
}

/// BLAKE3 of the domain tag, the descriptor's JSON and the version (little-endian), as hex.
fn fingerprint(descriptor: &UnitDescriptor, version: NonZeroU32) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(FINGERPRINT_DOMAIN);
    // Plain data with string keys: serializing it can't fail.
    hasher.update(&serde_json::to_vec(descriptor).unwrap_or_default());
    hasher.update(&version.get().to_le_bytes());
    hasher.finalize().to_hex().to_string()
}

/// The rules the built-in table keeps (names, docs, pins only, unique names, sane ranges).
fn check_descriptor(d: &UnitDescriptor) -> Result<(), UnitRegistryError> {
    let invalid = |problem: String, fix: &str| UnitRegistryError::Invalid {
        name: d.name.clone(),
        problem,
        fix: fix.to_owned(),
    };
    if !is_custom_name(&d.name) {
        return Err(invalid(
            "its name is not `<module>/<name>`".into(),
            "name it `<module>/<name>`, each part [A-Za-z0-9_-]+",
        ));
    }
    if d.doc.trim().is_empty() {
        return Err(invalid(
            "it has no doc".into(),
            "give it a one-line doc for agents",
        ));
    }
    if d.is_pure() && d.outputs.is_empty() {
        return Err(invalid(
            "it is pure but has no outputs, so nothing would run it".into(),
            "give it an output, or make it Mutating and list it in events",
        ));
    }
    check_inputs(d).map_err(|(p, f)| invalid(p, f))?;
    check_outputs(d).map_err(|(p, f)| invalid(p, f))
}

type Problem = (String, &'static str);

fn check_inputs(d: &UnitDescriptor) -> Result<(), Problem> {
    let mut seen = BTreeSet::new();
    for input in &d.inputs {
        let name = &input.name;
        check_member("argument", name, &input.doc, &mut seen)?;
        let FieldType::Pin { range, .. } = input.ty else {
            return Err((
                format!("argument `{name}` is not a pin; custom arguments are inputs"),
                "declare it FieldType::Pin (a rig passes bones as `Bone(name)` inputs)",
            ));
        };
        if let Some(r) = range
            && !(r.min.is_finite() && r.max.is_finite() && r.min <= r.max)
        {
            return Err((
                format!("argument `{name}` has the range {}..={}", r.min, r.max),
                "give finite bounds with min <= max",
            ));
        }
    }
    Ok(())
}

fn check_outputs(d: &UnitDescriptor) -> Result<(), Problem> {
    let mut seen = BTreeSet::new();
    for output in &d.outputs {
        check_member("output", &output.name, &output.doc, &mut seen)?;
    }
    Ok(())
}

/// One argument or output: a valid, unique, documented name.
fn check_member<'a>(
    what: &str,
    name: &'a str,
    doc: &str,
    seen: &mut BTreeSet<&'a str>,
) -> Result<(), Problem> {
    if !is_valid_name(name) {
        return Err((
            format!("{what} `{name}` is not a valid name"),
            "use [A-Za-z0-9_-]+",
        ));
    }
    if !seen.insert(name) {
        return Err((
            format!("{what} `{name}` is declared twice"),
            "declare each name once",
        ));
    }
    if doc.trim().is_empty() {
        return Err((
            format!("{what} `{name}` has no doc"),
            "give it a one-line doc for agents",
        ));
    }
    Ok(())
}
