//! The property table: a stable `PropertyId` per replicated (component, field), built the same
//! way on the server and every client from the type registry.

use concordia_net_wire::codec::check_rule;
use concordia_net_wire::{Quantize, ValueShape};
use concordia_reflect::wire::{field_offsets, layout};
use concordia_reflect::{
    FieldInfo, JsonBuilder, NetCondition, NetQuantize, Reflect, Replicated, Shape, TypeInfo,
    TypeRegistration, TypeRegistry, is_signal,
};
use concordia_replication::{PropertyCondition, PropertyId};
use concordia_terra::ReflectComponent;

use super::source::TRANSFORM;
use crate::{NetEngineError, NetOrigin, NetParent};

/// One replicated field.
#[derive(Debug, Clone, Copy)]
pub struct Property {
    /// Its id, the same on the server and every client.
    pub id: PropertyId,
    /// The component's stable name.
    pub component: &'static str,
    /// The field's name.
    pub field: &'static str,
    /// The field's declaration index in the component.
    pub field_index: usize,
    /// The field's type.
    pub ty: &'static TypeInfo,
    /// Who receives it.
    pub condition: PropertyCondition,
    /// How it is squeezed onto the wire.
    pub quantize: Quantize,
    /// How far a prediction may be from it, per number (0: only the wire's rounding).
    pub tolerance: f32,
}

/// One component with replicated fields.
#[derive(Clone)]
pub(crate) struct ComponentEntry {
    pub(crate) info: &'static TypeInfo,
    pub(crate) reflect: ReflectComponent,
    pub(crate) builder: JsonBuilder,
    /// Its properties: `properties[first..end]`.
    pub(crate) first: usize,
    pub(crate) end: usize,
    /// For a component without arena data: each property's byte range in one value.
    pub(crate) slices: Option<Vec<(usize, usize)>>,
}

impl std::fmt::Debug for ComponentEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComponentEntry")
            .field("name", &self.info.name)
            .field("properties", &(self.first..self.end))
            .finish_non_exhaustive()
    }
}

/// Every replicated field of every registered component, with a stable `PropertyId` each.
#[derive(Debug, Clone, Default)]
pub struct PropertyTable {
    components: Vec<ComponentEntry>,
    properties: Vec<Property>,
}

impl PropertyTable {
    /// Builds the table from `registry`; errors on a replicated presentation component, a
    /// quantize rule its field can't take, or more than 65,536 properties.
    pub fn build(registry: &TypeRegistry) -> Result<Self, NetEngineError> {
        let mut table = Self::default();
        for registration in replicated_components(registry) {
            table.add_component(registration)?;
        }
        Ok(table)
    }

    fn add_component(&mut self, registration: &TypeRegistration) -> Result<(), NetEngineError> {
        let info = registration.info();
        if info.presentation {
            return Err(presentation_error(info));
        }
        let reflect = *registration.data::<ReflectComponent>().ok_or_else(|| {
            NetEngineError::Marks(format!("{} is not a registered component", info.name))
        })?;
        let first = self.properties.len();
        for (index, field, marks) in replicated_fields(info) {
            let id = next_id(self.properties.len())?;
            self.properties
                .push(property(id, info.name, index, field, marks)?);
        }
        let end = self.properties.len();
        let slices = flat_slices(info, &self.properties[first..end])?;
        self.components.push(ComponentEntry {
            info,
            reflect,
            builder: registration.json_builder(),
            first,
            end,
            slices,
        });
        Ok(())
    }

    /// Every property, in `PropertyId` order.
    pub fn properties(&self) -> &[Property] {
        &self.properties
    }

    /// One property.
    pub fn property(&self, id: PropertyId) -> Option<&Property> {
        self.properties.get(usize::from(id.0))
    }

    /// The quantize rule of every property, in id order (for bit-packing in replication).
    pub fn rules(&self) -> impl Iterator<Item = (PropertyId, Quantize)> + '_ {
        self.properties.iter().map(|p| (p.id, p.quantize))
    }

    /// Number of properties.
    pub fn len(&self) -> usize {
        self.properties.len()
    }

    /// True with no properties.
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty()
    }

    /// The components with replicated fields, sorted by name.
    pub fn component_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.components.iter().map(|c| c.info.name)
    }

    /// The components that make an entity networked by themselves: every one with replicated fields
    /// but `Transform` (scenery has one too) and the ones the server derives.
    pub fn enrolling_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        let derived = [
            TRANSFORM,
            NetOrigin::type_info().name,
            NetParent::type_info().name,
        ];
        self.component_names().filter(move |n| !derived.contains(n))
    }

    /// The components a spawn's archetype names (see [`PropertyTable::archetype_of`]).
    pub fn archetype_names(&self, archetype: &str) -> Result<Vec<&'static str>, NetEngineError> {
        Ok(self
            .decode_archetype(archetype)?
            .into_iter()
            .map(|c| self.components[c].info.name)
            .collect())
    }

    pub(crate) fn components(&self) -> &[ComponentEntry] {
        &self.components
    }

    /// The entry of the component named `name`, if it has replicated fields.
    pub(crate) fn component(&self, name: &str) -> Option<&ComponentEntry> {
        self.components.iter().find(|c| c.info.name == name)
    }

    /// The index of the component owning `property`.
    pub(crate) fn component_of(&self, property: &Property) -> Option<usize> {
        let at = usize::from(property.id.0);
        self.components
            .iter()
            .position(|c| (c.first..c.end).contains(&at))
    }

    /// A spawn description: the ascending table indices of `components`, comma-joined (short,
    /// and the same on every peer because the table is).
    pub(crate) fn archetype_of(components: &[usize]) -> String {
        let parts: Vec<String> = components.iter().map(usize::to_string).collect();
        parts.join(",")
    }

    /// Parses and checks an archetype from [`PropertyTable::archetype_of`].
    pub(crate) fn decode_archetype(&self, archetype: &str) -> Result<Vec<usize>, NetEngineError> {
        if archetype.is_empty() {
            return Ok(Vec::new());
        }
        let mut out: Vec<usize> = Vec::new();
        for part in archetype.split(',') {
            let index: usize = part
                .parse()
                .map_err(|_| bad_archetype(archetype, "not a list of component indices"))?;
            if index >= self.components.len() {
                return Err(bad_archetype(
                    archetype,
                    "a component index is out of range",
                ));
            }
            if out.last().is_some_and(|&last| last >= index) {
                return Err(bad_archetype(
                    archetype,
                    "indices are not strictly ascending",
                ));
            }
            out.push(index);
        }
        Ok(out)
    }
}

fn bad_archetype(archetype: &str, why: &str) -> NetEngineError {
    NetEngineError::World(format!(
        "spawn archetype {archetype:?}: {why} (do the server and client register the same types?)"
    ))
}

/// Registered components (not signals) with at least one replicated field, sorted by name.
pub(crate) fn replicated_components(registry: &TypeRegistry) -> Vec<&TypeRegistration> {
    let mut out: Vec<&TypeRegistration> = registry
        .names()
        .filter_map(|name| registry.get_by_name(name))
        .filter(|r| r.data::<ReflectComponent>().is_some() && !is_signal(r))
        .filter(|r| replicated_fields(r.info()).next().is_some())
        .collect();
    out.sort_by_key(|r| r.info().name);
    out
}

/// A struct's replicated fields, in declaration order, with their indices.
pub(crate) fn replicated_fields(
    info: &'static TypeInfo,
) -> impl Iterator<Item = (usize, &'static FieldInfo, Replicated)> {
    let fields: &'static [FieldInfo] = match &info.shape {
        Shape::Struct { fields, .. } => fields,
        _ => &[],
    };
    fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| f.replicated.map(|r| (i, f, r)))
}

/// The error for a replicated field on a presentation-only component.
pub(crate) fn presentation_error(info: &'static TypeInfo) -> NetEngineError {
    let field = replicated_fields(info)
        .next()
        .map_or("?", |(_, f, _)| f.name);
    NetEngineError::Marks(format!(
        "{}.{field} is #[reflect(replicated)], but {} is presentation-only: presentation state \
         never replicates (remove the mark, or make the component simulation state)",
        info.name, info.name
    ))
}

fn next_id(count: usize) -> Result<PropertyId, NetEngineError> {
    u16::try_from(count).map(PropertyId).map_err(|_| {
        NetEngineError::Marks(format!(
            "more than {} replicated fields; a PropertyId is 16 bits",
            usize::from(u16::MAX) + 1
        ))
    })
}

fn property(
    id: PropertyId,
    component: &'static str,
    field_index: usize,
    field: &'static FieldInfo,
    marks: Replicated,
) -> Result<Property, NetEngineError> {
    let ty = field.ty.info();
    let quantize = quantize(marks.quantize);
    check_rule(ValueShape::of(ty), quantize).map_err(|e| {
        NetEngineError::Marks(format!(
            "{component}.{}: its type {} can't take {:?}: {e}",
            field.name, ty.name, marks.quantize
        ))
    })?;
    check_tolerance(ty, marks.tolerance)
        .map_err(|e| NetEngineError::Marks(format!("{component}.{}: {e}", field.name)))?;
    Ok(Property {
        id,
        component,
        field: field.name,
        field_index,
        ty,
        condition: condition(marks.condition),
        quantize,
        tolerance: marks.tolerance,
    })
}

/// Errors on a tolerance that is negative, not finite, or on a field that isn't made of numbers.
fn check_tolerance(ty: &'static TypeInfo, tolerance: f32) -> Result<(), String> {
    if !(tolerance.is_finite() && tolerance >= 0.0) {
        return Err(format!(
            "tolerance must be finite and at least 0, got {tolerance}"
        ));
    }
    match tolerance > 0.0 && ValueShape::of(ty) == ValueShape::Opaque {
        true => Err(format!(
            "its type {} has no numbers for a tolerance",
            ty.name
        )),
        false => Ok(()),
    }
}

/// The replication crate's condition for a reflect mark.
pub(crate) fn condition(c: NetCondition) -> PropertyCondition {
    match c {
        NetCondition::All => PropertyCondition::All,
        NetCondition::OwnerOnly => PropertyCondition::OwnerOnly,
        NetCondition::SkipOwner => PropertyCondition::SkipOwner,
        NetCondition::InitialOnly => PropertyCondition::InitialOnly,
    }
}

/// The wire crate's rule for a reflect mark.
pub(crate) fn quantize(q: NetQuantize) -> Quantize {
    match q {
        NetQuantize::Exact => Quantize::Exact,
        NetQuantize::Range { min, max, bits } => Quantize::Range {
            min,
            max,
            bits: u32::from(bits),
        },
        NetQuantize::Unit { bits } => Quantize::Unit {
            bits: u32::from(bits),
        },
        NetQuantize::Rotation { bits } => Quantize::Rotation {
            bits: u32::from(bits),
        },
    }
}

/// Byte ranges of `props` in one value of `info`, when values have no arena (else `None`).
fn flat_slices(
    info: &'static TypeInfo,
    props: &[Property],
) -> Result<Option<Vec<(usize, usize)>>, NetEngineError> {
    let wire = |e: concordia_reflect::wire::WireError| {
        NetEngineError::Marks(format!("{} has no wire layout: {e}", info.name))
    };
    if layout(info).map_err(wire)?.has_arena() {
        return Ok(None);
    }
    let offsets = field_offsets(info).map_err(wire)?;
    props
        .iter()
        .map(|p| {
            let start = *offsets.get(p.field_index).ok_or_else(|| {
                NetEngineError::Marks(format!("{}.{} has no offset", info.name, p.field))
            })?;
            Ok((start, layout(p.ty).map_err(wire)?.stride()))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}
