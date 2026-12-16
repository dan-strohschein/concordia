//! Subsystems and lookups (M21 21.32, ADR-0447): Unreal's `GetSubsystem<T>()` and reading another
//! actor's public state. Both arrive as side columns of the batch (declare them with
//! `reads_subsystem`, `writes_subsystem` and `looks_up`), as of this run: what every processor
//! ordered before it wrote, never a live alias.

use std::collections::HashMap;
use std::marker::PhantomData;

use concordia_core::id::EntityId;
use concordia_reflect::wire::WireColumn;
use concordia_reflect::{Reflect, TypeInfo};
use concordia_script_protocol::subsystem::unpack_rows;
use concordia_script_protocol::{Column, lookup_access, subsystem_access};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{RunCtx, encode};

/// Every entity's value of component `T` as of this run, by id (read only).
#[derive(Debug)]
pub struct Lookup<T> {
    ids: Vec<EntityId>,
    rows: HashMap<EntityId, usize>,
    column: WireColumn,
    _of: PhantomData<fn() -> T>,
}

impl<T: Reflect + DeserializeOwned> Lookup<T> {
    fn new(info: &'static TypeInfo, bytes: &[u8]) -> Result<Self, String> {
        let fail = |e: String| format!("{}: {e}", info.name);
        let (ids, data) = unpack_rows(bytes).map_err(|e| fail(e.to_string()))?;
        let column = WireColumn::from_bytes(info, ids.len(), data.to_vec())
            .map_err(|e| fail(e.to_string()))?;
        let rows = ids.iter().enumerate().map(|(row, id)| (*id, row)).collect();
        Ok(Self {
            ids,
            rows,
            column,
            _of: PhantomData,
        })
    }

    /// `id`'s value, or `None` when it has no `T` (or doesn't exist).
    pub fn get(&self, id: EntityId) -> Result<Option<T>, String> {
        let Some(&row) = self.rows.get(&id) else {
            return Ok(None);
        };
        let name = self.column.info().name;
        self.column
            .read(row)
            .map(Some)
            .map_err(|e| format!("{name}: {e}"))
    }

    /// Whether `id` has a `T`.
    pub fn contains(&self, id: EntityId) -> bool {
        self.rows.contains_key(&id)
    }

    /// Every entity with a `T`, in the world's iteration order.
    pub fn ids(&self) -> &[EntityId] {
        &self.ids
    }

    /// How many entities have a `T`.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether no entity has a `T`.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

impl RunCtx<'_> {
    /// Subsystem `T` (Unreal's `GetSubsystem<T>()`, a Godot autoload), with this run's own
    /// [`set_subsystem`](Self::set_subsystem) applied.
    pub fn subsystem<T: Reflect + DeserializeOwned>(&self) -> Result<T, String> {
        let info = T::type_info();
        let name = subsystem_access(info.name);
        if let Some(own) = self.out.writes.iter().find(|c| c.name == name) {
            return single(info, &own.data);
        }
        let (_, data) = self.subsystem_row(info)?;
        single(info, data)
    }

    /// Subsystem `T`'s entity (a target for signals and commands).
    pub fn subsystem_id<T: Reflect>(&self) -> Result<EntityId, String> {
        Ok(self.subsystem_row(T::type_info())?.0)
    }

    /// Writes subsystem `T` (declared with `writes_subsystem`; the host refuses an undeclared
    /// write and faults the run): later processors in the phase see it.
    pub fn set_subsystem<T: Reflect + Serialize>(&mut self, value: &T) -> Result<(), String> {
        let info = T::type_info();
        let name = subsystem_access(info.name);
        self.subsystem_row(info)?;
        let column = Column {
            name: name.clone(),
            data: encode(std::slice::from_ref(value))?,
        };
        match self.out.writes.iter_mut().find(|c| c.name == name) {
            Some(existing) => *existing = column,
            None => self.out.writes.push(column),
        }
        Ok(())
    }

    /// Every entity's component `T` by id (a declared `looks_up`).
    pub fn lookup<T: Reflect + DeserializeOwned>(&self) -> Result<Lookup<T>, String> {
        let info = T::type_info();
        let name = lookup_access(info.name);
        let column = self
            .batch
            .column(&name)
            .ok_or_else(|| format!("{name} is not in this batch; declare it with looks_up"))?;
        Lookup::new(info, &column.data)
    }

    /// `id`'s component `T`, or `None` when it has none (Unreal's `FindComponentByClass` on
    /// another actor; a declared `looks_up`).
    pub fn find_component<T: Reflect + DeserializeOwned>(
        &self,
        id: EntityId,
    ) -> Result<Option<T>, String> {
        self.lookup::<T>()?.get(id)
    }

    /// The subsystem's id and wire bytes from the batch.
    fn subsystem_row(&self, info: &'static TypeInfo) -> Result<(EntityId, &[u8]), String> {
        let name = subsystem_access(info.name);
        let column = self.batch.column(&name).ok_or_else(|| {
            format!(
                "{name} is not in this batch; declare it with reads_subsystem or writes_subsystem"
            )
        })?;
        let (ids, data) = unpack_rows(&column.data).map_err(|e| format!("{name}: {e}"))?;
        match ids.as_slice() {
            [id] => Ok((*id, data)),
            _ => Err(format!("{name}: {} rows, not one", ids.len())),
        }
    }
}

/// The one value of a one-row wire column.
fn single<T: DeserializeOwned>(info: &'static TypeInfo, data: &[u8]) -> Result<T, String> {
    super::decode::<T>(info, 1, data)?
        .pop()
        .ok_or_else(|| format!("{}: no row", info.name))
}
