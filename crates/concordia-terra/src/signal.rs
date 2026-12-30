//! Signals (M2 phase 2.0b, ADR-0069): typed values raised on entities and delivered on the next
//! tick, in entity order. Modeled on Mass signals (public docs only).

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_reflect::{DynReflect, DynamicValue, canonical_hash};

use crate::component::Component;
use crate::entity::EntityTable;
use crate::error::EcsError;
use crate::processor::Phase;
use crate::world::World;

/// One signal type's list of (target, payload), in raise order until delivered.
trait SignalList: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn clone_box(&self) -> Box<dyn SignalList>;
    fn is_empty(&self) -> bool;
    /// Pending signals for `id`.
    fn count_for(&self, id: EntityId) -> usize;
    /// Sorts by target (stable, so raise order holds per target) and drops dead targets.
    fn prepare(&mut self, entities: &EntityTable);
    /// Hashes the list in delivery order.
    fn hash(&self, h: &mut blake3::Hasher) -> Result<(), EcsError>;
    /// Every (target, payload), in list order.
    fn entries(&self) -> Vec<(EntityId, &dyn DynReflect)>;
    /// Appends a payload of another Rust type with the same stable name (a typed and a dynamic
    /// raise of one signal), converted through its JSON form; false if it doesn't convert.
    fn push_dyn(&mut self, target: EntityId, value: &dyn DynReflect) -> bool;
    /// Appends every entry of `other` (a list of the same signal type).
    fn extend_from(&mut self, other: &dyn SignalList);
}

/// A signal type's list, with how to convert a payload raised as another Rust type into `S`.
struct Typed<S> {
    items: Vec<(EntityId, S)>,
    from_dyn: fn(&dyn DynReflect) -> Option<S>,
}

/// A payload as JSON.
fn json_of(value: &dyn DynReflect) -> Option<serde_json::Value> {
    serde_json::to_value(value.as_serialize()).ok()
}

/// Any reflected payload as the Rust type `S`.
fn concrete<S: Component>(value: &dyn DynReflect) -> Option<S> {
    serde_json::from_value(json_of(value)?).ok()
}

/// Any reflected payload as a dynamic value of its own type.
fn dynamic(value: &dyn DynReflect) -> Option<DynamicValue> {
    DynamicValue::from_json(value.info(), json_of(value)?).ok()
}

impl<S: DynReflect + Clone> SignalList for Typed<S> {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn clone_box(&self) -> Box<dyn SignalList> {
        Box::new(Typed {
            items: self.items.clone(),
            from_dyn: self.from_dyn,
        })
    }
    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    fn count_for(&self, id: EntityId) -> usize {
        self.items.iter().filter(|(t, _)| *t == id).count()
    }
    fn prepare(&mut self, entities: &EntityTable) {
        self.items.retain(|(id, _)| entities.contains(*id));
        self.items.sort_by_key(|(id, _)| *id);
    }
    fn hash(&self, h: &mut blake3::Hasher) -> Result<(), EcsError> {
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        order.sort_by_key(|&i| self.items[i].0);
        h.update(&(order.len() as u64).to_le_bytes());
        for i in order {
            let (id, payload) = &self.items[i];
            h.update(id.as_uuid().as_bytes());
            canonical_hash(payload, h)?;
        }
        Ok(())
    }
    fn push_dyn(&mut self, target: EntityId, value: &dyn DynReflect) -> bool {
        match (self.from_dyn)(value) {
            Some(v) => {
                self.items.push((target, v));
                true
            }
            None => false,
        }
    }
    fn entries(&self) -> Vec<(EntityId, &dyn DynReflect)> {
        self.items
            .iter()
            .map(|(id, s)| (*id, s as &dyn DynReflect))
            .collect()
    }
    fn extend_from(&mut self, other: &dyn SignalList) {
        match other.as_any().downcast_ref::<Typed<S>>() {
            Some(same) => self.items.extend(same.items.iter().cloned()),
            None => {
                for (id, value) in other.entries() {
                    let pushed = self.push_dyn(id, value);
                    debug_assert!(pushed, "signal lists of one name hold one type");
                }
            }
        }
    }
}

type Lists = BTreeMap<&'static str, Box<dyn SignalList>>;

/// Signals raised after a phase's commands (ADR-0533), by that phase.
type Staged = BTreeMap<Phase, Lists>;

/// Converted pending and delivered payloads of one dynamic signal type (`None`: no such list).
pub(crate) type ConvertedSignals = [Option<Vec<(EntityId, DynamicValue)>>; 2];

/// How an exported signal type is delivered (M22 22.2b: RPCs leave the world through these).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignalExport {
    /// Delivered here as usual, and a copy of each delivery is kept for export.
    Copy,
    /// Never delivered here: every raise is kept for export only.
    Withhold,
}

/// One exported signal type.
#[derive(Debug, Clone)]
struct Export {
    how: SignalExport,
    /// The place among all exported raises of each pending signal, parallel to its pending list.
    order: Vec<u64>,
}

/// An exported signal waiting to be taken.
struct Exported {
    order: u64,
    target: EntityId,
    signal: Box<dyn DynReflect>,
}

impl Clone for Exported {
    fn clone(&self) -> Self {
        Self {
            order: self.order,
            target: self.target,
            signal: self.signal.clone_dyn(),
        }
    }
}

/// Pending (raised, not yet delivered) and delivered (this tick's) signals, by stable type name.
#[derive(Default)]
pub(crate) struct SignalQueue {
    pending: Lists,
    delivered: Lists,
    /// Exported signal types and how; empty in a world without networking.
    exports: BTreeMap<String, Export>,
    outbox: Vec<Exported>,
    /// Exported signals raised so far (the next one's place).
    exported: u64,
    /// Raised this tick after a phase's commands: the later phases see them now.
    staged: Staged,
    /// Raised last tick after a phase's commands: that phase and the earlier ones see them now.
    carried: Staged,
    /// The phase reading signals (`None`: between ticks, after every phase).
    phase: Option<Phase>,
    /// `delivered` with what `staged` and `carried` give `phase`, for the names they hold.
    overlay: Lists,
}

impl Clone for SignalQueue {
    fn clone(&self) -> Self {
        let copy = |lists: &Lists| lists.iter().map(|(k, v)| (*k, v.clone_box())).collect();
        let copy_staged = |staged: &Staged| staged.iter().map(|(p, l)| (*p, copy(l))).collect();
        Self {
            pending: copy(&self.pending),
            delivered: copy(&self.delivered),
            exports: self.exports.clone(),
            outbox: self.outbox.clone(),
            exported: self.exported,
            staged: copy_staged(&self.staged),
            carried: copy_staged(&self.carried),
            phase: self.phase,
            overlay: copy(&self.overlay),
        }
    }
}

impl SignalQueue {
    /// Raises a Rust-typed signal. A list raised dynamically first becomes typed, so typed
    /// readers see every raise.
    fn raise<S: Component>(&mut self, target: EntityId, signal: S) {
        self.note_raise(S::type_info().name);
        raise_typed(&mut self.pending, target, signal);
    }

    /// Raises a Rust-typed signal into this tick's deliveries, kept in entity order (nothing for
    /// a dead `target`). An exported type is raised as usual, so it still leaves by the outbox.
    fn raise_now<S: Component>(&mut self, target: EntityId, signal: S, entities: &EntityTable) {
        let name = S::type_info().name;
        if self.exports.contains_key(name) {
            self.raise(target, signal);
            return;
        }
        raise_typed(&mut self.delivered, target, signal);
        if let Some(list) = self.delivered.get_mut(name) {
            list.prepare(entities);
        }
        self.rebuild_overlay(entities);
    }

    /// Raises a Rust-typed signal after the current phase's commands (ADR-0533): the phases
    /// after it read it this tick, it and the earlier ones next tick. Outside a phase (or for an
    /// exported type) it is raised as usual.
    fn raise_after_phase<S: Component>(
        &mut self,
        target: EntityId,
        signal: S,
        entities: &EntityTable,
    ) {
        let Some(phase) = self.phase else {
            self.raise(target, signal);
            return;
        };
        if self.exports.contains_key(S::type_info().name) {
            self.raise(target, signal);
            return;
        }
        raise_typed(self.staged.entry(phase).or_default(), target, signal);
        self.rebuild_overlay(entities);
    }

    /// Moves readers to `phase` (`None`: after the tick).
    pub(crate) fn enter_phase(&mut self, phase: Option<Phase>, entities: &EntityTable) {
        self.phase = phase;
        self.rebuild_overlay(entities);
    }

    /// Recomputes `overlay` for the current phase (nothing to do without staged signals).
    fn rebuild_overlay(&mut self, entities: &EntityTable) {
        self.overlay.clear();
        if self.staged.is_empty() && self.carried.is_empty() {
            return;
        }
        let phase = self.phase;
        let carried = self
            .carried
            .iter()
            .filter(|(p, _)| phase.is_some_and(|q| q <= **p));
        let staged = self
            .staged
            .iter()
            .filter(|(p, _)| phase.is_none_or(|q| q > **p));
        let seen: Vec<&Lists> = carried.chain(staged).map(|(_, l)| l).collect();
        let names: BTreeSet<&'static str> = seen.iter().flat_map(|l| l.keys().copied()).collect();
        for name in names {
            let mut merged: Option<Box<dyn SignalList>> =
                self.delivered.get(name).map(|l| l.clone_box());
            for list in seen.iter().filter_map(|l| l.get(name)) {
                match merged.as_mut() {
                    Some(m) => m.extend_from(list.as_ref()),
                    None => merged = Some(list.clone_box()),
                }
            }
            if let Some(mut m) = merged {
                m.prepare(entities);
                self.overlay.insert(name, m);
            }
        }
    }

    /// The list readers see for `name` this phase.
    fn visible(&self, name: &str) -> Option<&dyn SignalList> {
        self.overlay
            .get(name)
            .or_else(|| self.delivered.get(name))
            .map(|l| l.as_ref())
    }

    /// Notes the place of a raise of `name` among all exported ones (nothing unless exported).
    fn note_raise(&mut self, name: &str) {
        if let Some(export) = self.exports.get_mut(name) {
            export.order.push(self.exported);
            self.exported += 1;
        }
    }

    /// Raises a dynamic (script or API) signal.
    fn raise_dynamic(&mut self, target: EntityId, signal: DynamicValue) {
        self.note_raise(signal.info().name);
        raise_value(
            &mut self.pending,
            signal.info().name,
            target,
            signal,
            dynamic,
        );
    }
}

/// Raises a Rust-typed signal into `lists`. A list raised dynamically first becomes typed, so
/// typed readers see every raise.
fn raise_typed<S: Component>(lists: &mut Lists, target: EntityId, signal: S) {
    let name = S::type_info().name;
    let typed = lists.get(name).map(|l| l.as_any().is::<Typed<S>>());
    if typed == Some(false) {
        let converted: Option<Vec<(EntityId, S)>> = lists[name]
            .entries()
            .into_iter()
            .map(|(id, v)| concrete::<S>(v).map(|s| (id, s)))
            .collect();
        if let Some(items) = converted {
            lists.insert(
                name,
                Box::new(Typed {
                    items,
                    from_dyn: concrete::<S>,
                }),
            );
        }
    }
    raise_value(lists, name, target, signal, concrete::<S>);
}

/// Appends one raise to `name`'s list in `lists`.
fn raise_value<S: DynReflect + Clone>(
    lists: &mut Lists,
    name: &'static str,
    target: EntityId,
    signal: S,
    from_dyn: fn(&dyn DynReflect) -> Option<S>,
) {
    let list = lists.entry(name).or_insert_with(|| {
        Box::new(Typed::<S> {
            items: Vec::new(),
            from_dyn,
        })
    });
    match list.as_any_mut().downcast_mut::<Typed<S>>() {
        Some(typed) => typed.items.push((target, signal)),
        None => {
            // Types sharing a stable name are one type (the component index forbids others).
            let pushed = list.push_dyn(target, &signal);
            debug_assert!(pushed, "signal {name} raised as an incompatible Rust type");
        }
    }
}

impl SignalQueue {
    /// The pending and delivered signals named `name` with payloads converted by `convert`
    /// (`None` where there is no such list of dynamic values); changes nothing.
    pub(crate) fn converted<E>(
        &self,
        name: &str,
        convert: &mut impl FnMut(&DynamicValue) -> Result<DynamicValue, E>,
    ) -> Result<ConvertedSignals, E> {
        let convert_list = |lists: &Lists,
                            convert: &mut dyn FnMut(&DynamicValue) -> Result<DynamicValue, E>|
         -> Result<Option<Vec<(EntityId, DynamicValue)>>, E> {
            let Some(typed) = lists
                .get(name)
                .and_then(|l| l.as_any().downcast_ref::<Typed<DynamicValue>>())
            else {
                return Ok(None);
            };
            let mut out = Vec::with_capacity(typed.items.len());
            for (id, payload) in &typed.items {
                out.push((*id, convert(payload)?));
            }
            Ok(Some(out))
        };
        Ok([
            convert_list(&self.pending, convert)?,
            convert_list(&self.delivered, convert)?,
        ])
    }

    /// Puts back lists made by [`SignalQueue::converted`].
    pub(crate) fn replace_converted(
        &mut self,
        name: &str,
        lists: [Option<Vec<(EntityId, DynamicValue)>>; 2],
    ) {
        let [pending, delivered] = lists;
        for (target, list) in [
            (&mut self.pending, pending),
            (&mut self.delivered, delivered),
        ] {
            if let Some(list) = list
                && let Some(typed) = target
                    .get_mut(name)
                    .and_then(|l| l.as_any_mut().downcast_mut::<Typed<DynamicValue>>())
            {
                typed.items = list;
            }
        }
    }

    /// Raised `S` signals not yet delivered, sorted by target (raise order kept per target).
    pub(crate) fn pending<S: Component>(&self) -> Vec<(EntityId, &S)> {
        let mut out: Vec<(EntityId, &S)> = self
            .pending
            .get(S::type_info().name)
            .and_then(|l| l.as_any().downcast_ref::<Typed<S>>())
            .map(|t| t.items.iter().map(|(id, s)| (*id, s)).collect())
            .unwrap_or_default();
        out.sort_by_key(|(id, _)| *id);
        out
    }

    /// This tick's `S` signals.
    pub(crate) fn delivered<S: Component>(&self) -> &[(EntityId, S)] {
        self.visible(S::type_info().name)
            .and_then(|l| l.as_any().downcast_ref::<Typed<S>>())
            .map_or(&[], |t| &t.items)
    }

    /// This tick's signals of the type named `name` (static or runtime-described).
    pub(crate) fn delivered_named(&self, name: &str) -> Vec<(EntityId, &dyn DynReflect)> {
        self.visible(name).map(|l| l.entries()).unwrap_or_default()
    }

    /// How many signals of the type named `name` are pending.
    pub(crate) fn pending_named_count(&self, name: &str) -> usize {
        self.pending.get(name).map_or(0, |l| l.entries().len())
    }

    /// Pending signal types and counts for `id`, by type name.
    pub(crate) fn pending_for(&self, id: EntityId) -> Vec<(&'static str, usize)> {
        self.pending
            .iter()
            .map(|(name, list)| (*name, list.count_for(id)))
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// Starts a tick: last tick's raises become this tick's deliveries, in entity order.
    /// Withheld types go to the outbox instead; copied ones go to both.
    /// Signals staged after a phase last tick reach that phase and the earlier ones (ADR-0533).
    pub(crate) fn deliver(&mut self, entities: &EntityTable) {
        self.export_pending(Some(entities));
        self.delivered = std::mem::take(&mut self.pending);
        self.delivered.retain(|_, list| {
            list.prepare(entities);
            !list.is_empty()
        });
        self.carried = std::mem::take(&mut self.staged);
        self.enter_phase(Some(Phase::PrePhysics), entities);
    }

    /// Exports `name` as `how`; signals already pending take their places now, in raise order.
    fn export(&mut self, name: &str, how: SignalExport) {
        if let Some(export) = self.exports.get_mut(name) {
            export.how = how;
            return;
        }
        let first = self.exported;
        self.exported += self.pending_named_count(name) as u64;
        let order = (first..self.exported).collect();
        self.exports.insert(name.to_owned(), Export { how, order });
    }

    /// Moves withheld types' pending signals to the outbox. At a delivery (`delivering` to its
    /// live entities) it also copies the copied types' signals there.
    fn export_pending(&mut self, delivering: Option<&EntityTable>) {
        for (name, export) in &mut self.exports {
            let withheld = export.how == SignalExport::Withhold;
            if !withheld && delivering.is_none() {
                continue;
            }
            let order = std::mem::take(&mut export.order);
            let Some(list) = self.pending.get(name.as_str()) else {
                continue;
            };
            let raised = order.into_iter().zip(list.entries());
            self.outbox.extend(
                raised
                    .filter(|(_, (id, _))| withheld || delivering.is_some_and(|e| e.contains(*id)))
                    .map(|(order, (target, signal))| Exported {
                        order,
                        target,
                        signal: signal.clone_dyn(),
                    }),
            );
            if withheld {
                self.pending.remove(name.as_str());
            }
        }
    }

    /// Takes the outbox and the withheld types' pending raises, in the order raised.
    fn take_exported(&mut self) -> Vec<(EntityId, Box<dyn DynReflect>)> {
        self.export_pending(None);
        let mut out = std::mem::take(&mut self.outbox);
        out.sort_by_key(|e| e.order);
        out.into_iter().map(|e| (e.target, e.signal)).collect()
    }

    /// Hashes pending signals; adds nothing when there are none, so quiet worlds hash as before.
    pub(crate) fn hash(&self, h: &mut blake3::Hasher) -> Result<(), EcsError> {
        hash_lists(&self.pending, b"signals", h)?;
        for (phase, lists) in &self.staged {
            let tag = format!("signals after {phase:?}");
            hash_lists(lists, tag.as_bytes(), h)?;
        }
        Ok(())
    }
}

/// Hashes the non-empty lists of `lists` under `tag`; adds nothing when there are none.
fn hash_lists(lists: &Lists, tag: &[u8], h: &mut blake3::Hasher) -> Result<(), EcsError> {
    let lists: Vec<_> = lists.iter().filter(|(_, l)| !l.is_empty()).collect();
    if lists.is_empty() {
        return Ok(());
    }
    h.update(tag);
    h.update(&(lists.len() as u64).to_le_bytes());
    for (name, list) in lists {
        h.update(&(name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        list.hash(h)?;
    }
    Ok(())
}

impl World {
    /// Raises `signal` on `target`; it is delivered at the start of the next tick, if `target`
    /// is still alive.
    pub fn signal<S: Component>(&mut self, target: EntityId, signal: S) {
        self.signals.raise(target, signal);
    }

    /// Raises `signal` on `target` for this tick (an input event; ADR-0527): readers later in
    /// the tick see it in entity order, and the next tick's start clears it. Raise it from an
    /// input system ([`crate::FnSystem::input`]), which runs before its phase's processors.
    pub fn signal_now<S: Component>(&mut self, target: EntityId, signal: S) {
        self.signals.raise_now(target, signal, &self.entities);
    }

    /// Raises `signal` on `target` from a phase-end system (ADR-0533): every reader gets it
    /// once, at its first run after the change (this tick's later phases, then next tick's phases
    /// up to this one). Outside a phase it is delivered next tick, like [`World::signal`].
    pub fn signal_after_phase<S: Component>(&mut self, target: EntityId, signal: S) {
        self.signals
            .raise_after_phase(target, signal, &self.entities);
    }

    /// Raises a signal of a runtime-described (script) type; delivered like [`World::signal`].
    pub fn signal_dynamic(&mut self, target: EntityId, signal: DynamicValue) {
        self.signals.raise_dynamic(target, signal);
    }

    /// This tick's delivered `S` signals, by entity then raise order.
    pub fn signals<S: Component>(&self) -> &[(EntityId, S)] {
        self.signals.delivered::<S>()
    }

    /// How many signals of the type named `name` were raised and not yet delivered (raised on
    /// the tick just run, when read after it).
    pub fn pending_signal_count(&self, name: &str) -> usize {
        self.signals.pending_named_count(name)
    }

    /// `S` signals raised and not yet delivered (they arrive next tick), sorted by entity then
    /// raise order; read-only, for inspection.
    pub fn pending_signals<S: Component>(&self) -> Vec<(EntityId, &S)> {
        self.signals.pending::<S>()
    }

    /// Exports signals named `name` (M22 22.2b): each is delivered as usual and a copy kept
    /// for [`World::take_exported_signals`]. Nothing is exported by default.
    pub fn export_signal_copies(&mut self, name: &str) {
        self.signals.export(name, SignalExport::Copy);
    }

    /// Withholds signals named `name` (M22 22.2b): they are never delivered here, only kept for
    /// [`World::take_exported_signals`].
    pub fn withhold_signals(&mut self, name: &str) {
        self.signals.export(name, SignalExport::Withhold);
    }

    /// Stops exporting `name`; signals already in its outbox are dropped.
    pub fn unexport_signals(&mut self, name: &str) {
        self.signals.exports.remove(name);
        self.signals.outbox.retain(|e| e.signal.info().name != name);
    }

    /// Takes every exported signal not taken yet, of all types, in the order they were raised
    /// (each value names its type); a withheld type's are taken even before their delivery tick.
    pub fn take_exported_signals(&mut self) -> Vec<(EntityId, Box<dyn DynReflect>)> {
        self.signals.take_exported()
    }
}
