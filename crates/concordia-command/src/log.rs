//! `CommandLog`: the only way to mutate an edit world.

use std::time::{SystemTime, UNIX_EPOCH};

use concordia_core::id::{IdSource, TxnId};
use concordia_reflect::TypeRegistry;
use concordia_terra::{World, WorldHash};

use crate::actor::Author;
use std::sync::Arc;

use crate::actor::Actor;
use crate::apply::{Docs, RunError, apply, reapply, revert};
use crate::documents::Documents;
use crate::error::CommandError;
use crate::journal::{Event, JOURNAL_VERSION, Journal, JournalEntry};
use crate::op::{AppliedOp, EditOp};
use crate::txn::{EntryKind, History, HistoryEntry, OpenTxn, Transaction};

/// A document an apply, undo, redo or abort wrote, and the actor it is attributed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentChange {
    /// Project-relative path.
    pub path: String,
    /// Who changed it.
    pub actor: Actor,
}

/// Transactions, linear undo/redo and the optional persisted journal.
#[derive(Debug, Default)]
pub struct CommandLog {
    done: Vec<Transaction>,
    undone: Vec<Transaction>,
    open: Option<OpenTxn>,
    journal: Option<Journal>,
    history: Vec<HistoryEntry>,
    next_seq: u64,
    stale: Option<String>,
    documents: Option<Arc<dyn Documents>>,
    changed: Vec<DocumentChange>,
}

impl CommandLog {
    /// An empty log with no journal.
    pub fn new() -> Self {
        Self {
            next_seq: 1,
            ..Self::default()
        }
    }

    /// Reads and writes document ops' files through `documents` (M4 4.10c).
    pub fn attach_documents(&mut self, documents: Arc<dyn Documents>) {
        self.documents = Some(documents);
    }

    /// The documents changed since the last call, with who changed each (oldest first).
    pub fn take_changed_documents(&mut self) -> Vec<DocumentChange> {
        std::mem::take(&mut self.changed)
    }

    /// Persists every future event to `journal`.
    pub fn attach_journal(&mut self, journal: Journal) {
        self.journal = Some(journal);
    }

    /// Undone transactions, most recently undone last (the redo stack).
    pub fn undone(&self) -> &[Transaction] {
        &self.undone
    }

    /// Committed transactions, oldest first (the undo stack).
    pub fn done(&self) -> &[Transaction] {
        &self.done
    }

    /// The open transaction, if any.
    pub fn open_txn(&self) -> Option<&OpenTxn> {
        self.open.as_ref()
    }

    /// True if `undo` would succeed (no open txn and a commit to undo).
    pub fn can_undo(&self) -> bool {
        self.open.is_none() && !self.done.is_empty()
    }

    /// True if `redo` would succeed.
    pub fn can_redo(&self) -> bool {
        self.open.is_none() && !self.undone.is_empty()
    }

    /// The last `limit` events, oldest first.
    pub fn history(&self, limit: usize) -> Vec<HistoryEntry> {
        let start = self.history.len().saturating_sub(limit);
        self.history[start..].to_vec()
    }

    /// Opens a transaction.
    pub fn begin(
        &mut self,
        world: &World,
        author: Author,
        label: impl Into<String>,
        ids: &mut impl IdSource,
    ) -> Result<TxnId, CommandError> {
        self.ensure_closed()?;
        let id = ids.next_id()?;
        let hash_before = world.state_hash()?;
        self.open = Some(OpenTxn {
            id,
            author,
            label: label.into(),
            hash_before,
            ops: Vec::new(),
        });
        Ok(id)
    }

    /// Applies `op` inside the open transaction, by its author. On failure the whole
    /// transaction is rolled back and aborted.
    pub fn apply(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
        op: EditOp,
    ) -> Result<(), CommandError> {
        self.apply_as(world, reg, op, None)
    }

    /// [`CommandLog::apply`] by `actor` (`None`: the author). An actor other than the author is
    /// recorded on the op, so the journal attributes it while undo still groups the transaction.
    pub fn apply_as(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
        op: EditOp,
        actor: Option<&Actor>,
    ) -> Result<(), CommandError> {
        let open = self.open.as_mut().ok_or(CommandError::NoOpenTxn)?;
        let index = open.ops.len();
        let own = actor.filter(|a| **a != open.author.actor).cloned();
        match apply(world, reg, docs_of(&self.documents), &op) {
            Ok(inverse) => {
                let actor = own.clone().unwrap_or_else(|| open.author.actor.clone());
                self.note_changed(std::iter::once(&op), &actor);
                if let Some(open) = self.open.as_mut() {
                    open.ops.push(AppliedOp {
                        op,
                        inverse,
                        actor: own,
                    });
                }
                Ok(())
            }
            Err(source) => match self.abort(world, reg, "op_failed") {
                // A refused rollback leaves the transaction open and whole: report why.
                Err(refused) if self.open.is_some() => Err(refused),
                // The failure is the error to report; a journal problem while recording the abort is secondary.
                _ => Err(source.op_failed(index)),
            },
        }
    }

    /// Commits the open transaction. If the journal write fails, the world is rolled back.
    pub fn commit(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
    ) -> Result<TxnId, CommandError> {
        let open = self.open.take().ok_or(CommandError::NoOpenTxn)?;
        let txn = Transaction {
            id: open.id,
            author: open.author,
            label: open.label,
            ops: open.ops,
            hash_before: open.hash_before,
            hash_after: world.state_hash()?,
        };
        if txn.ops.is_empty() {
            return Ok(txn.id);
        }
        if let Err(e) = self.record(commit_event(&txn), &txn.author) {
            revert(world, reg, docs_of(&self.documents), &txn.ops)
                .map_err(RunError::inconsistent)?;
            self.note_changed(edits(&txn.ops), &txn.author.actor);
            return Err(e);
        }
        let id = txn.id;
        self.done.push(txn);
        self.undone.clear();
        self.stale = None;
        Ok(id)
    }

    /// Rolls back and closes the open transaction, journaling `reason`. All or nothing: if an
    /// op can't be reverted (a file changed outside the engine), the transaction stays open and whole.
    pub fn abort(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
        reason: &str,
    ) -> Result<(), CommandError> {
        let open = self.open.take().ok_or(CommandError::NoOpenTxn)?;
        match revert(world, reg, docs_of(&self.documents), &open.ops) {
            Ok(()) => self.note_changed(edits(&open.ops), &open.author.actor),
            Err(RunError::Refused(e)) => {
                self.open = Some(open);
                return Err(e.into());
            }
            Err(broken) => return Err(broken.into()),
        }
        let event = Event::Abort {
            txn: open.id,
            actor: open.author.actor.clone(),
            label: open.label,
            reason: reason.to_owned(),
        };
        self.record(event, &open.author)
    }

    /// Applies one op as its own transaction. A failure leaves no trace in history.
    pub fn apply_one(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
        author: Author,
        label: impl Into<String>,
        op: EditOp,
        ids: &mut impl IdSource,
    ) -> Result<TxnId, CommandError> {
        self.ensure_closed()?;
        let id = ids.next_id()?;
        let hash_before = world.state_hash()?;
        let inverse = apply(world, reg, docs_of(&self.documents), &op)
            .map_err(|source| source.op_failed(0))?;
        self.note_changed(std::iter::once(&op), &author.actor);
        let ops = vec![AppliedOp {
            op,
            inverse,
            actor: None,
        }];
        self.open = Some(OpenTxn {
            id,
            author,
            label: label.into(),
            hash_before,
            ops,
        });
        self.commit(world, reg)
    }

    /// Undoes the latest commit, attributed to `author`.
    pub fn undo(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
        author: Author,
    ) -> Result<TxnId, CommandError> {
        self.ensure_closed()?;
        let txn = self.done.pop().ok_or_else(|| CommandError::NothingToUndo {
            reason: self.nothing_to_undo(),
        })?;
        if let Err(e) = revert(world, reg, docs_of(&self.documents), &txn.ops) {
            self.done.push(txn);
            return Err(e.into());
        }
        let event = Event::Undo {
            target: txn.id,
            actor: author.actor.clone(),
            hash_after: world.state_hash()?,
        };
        if let Err(e) = self.record(event, &author) {
            reapply(world, reg, docs_of(&self.documents), &txn.ops)
                .map_err(RunError::inconsistent)?;
            self.done.push(txn);
            return Err(e);
        }
        self.note_changed(edits(&txn.ops), &author.actor);
        let id = txn.id;
        self.undone.push(txn);
        Ok(id)
    }

    /// Undoes every commit down to and including `target`, latest first, each attributed to `author`.
    pub fn undo_to(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
        author: &Author,
        target: TxnId,
    ) -> Result<Vec<TxnId>, CommandError> {
        self.ensure_closed()?;
        if !self.done.iter().any(|t| t.id == target) {
            return Err(CommandError::NotUndoable { txn: target });
        }
        let mut undone = Vec::new();
        while undone.last() != Some(&target) {
            undone.push(self.undo(world, reg, author.clone())?);
        }
        Ok(undone)
    }

    /// Redoes the latest undone transaction, attributed to `author`.
    pub fn redo(
        &mut self,
        world: &mut World,
        reg: &mut TypeRegistry,
        author: Author,
    ) -> Result<TxnId, CommandError> {
        self.ensure_closed()?;
        let txn = self.undone.pop().ok_or(CommandError::NothingToRedo)?;
        if let Err(e) = reapply(world, reg, docs_of(&self.documents), &txn.ops) {
            self.undone.push(txn);
            return Err(e.into());
        }
        let event = Event::Redo {
            target: txn.id,
            actor: author.actor.clone(),
            hash_after: world.state_hash()?,
        };
        if let Err(e) = self.record(event, &author) {
            revert(world, reg, docs_of(&self.documents), &txn.ops)
                .map_err(RunError::inconsistent)?;
            self.undone.push(txn);
            return Err(e);
        }
        self.note_changed(edits(&txn.ops), &author.actor);
        let id = txn.id;
        self.done.push(txn);
        Ok(id)
    }

    /// Journals a scene save.
    pub fn record_save(
        &mut self,
        author: Author,
        path: &str,
        hash: WorldHash,
    ) -> Result<(), CommandError> {
        let event = Event::Save {
            actor: author.actor.clone(),
            path: path.to_owned(),
            hash,
        };
        self.record(event, &author)
    }

    /// Rebuilds undo/redo stacks from journal entries if the scene's `current` hash matches the journal's last state.
    pub fn resume(entries: &[JournalEntry], current: WorldHash) -> (Self, History) {
        let mut log = Self::new();
        log.next_seq = entries.last().map_or(1, |e| e.seq + 1);
        for entry in entries {
            let row = summarize(entry, &log.history);
            log.history.push(row);
        }
        let Some(last) = entries.iter().rev().find_map(|e| e.event.hash_after()) else {
            return (log, History::None);
        };
        let rebuilt = rebuild_stacks(entries);
        let reason = match rebuilt {
            Ok(_) if last != current => Some(
                "the scene was changed outside the engine since the journal's last entry"
                    .to_owned(),
            ),
            Ok((done, undone)) => {
                log.done = done;
                log.undone = undone;
                None
            }
            Err(e) => Some(format!("the journal is inconsistent: {e}")),
        };
        match reason {
            None => (log, History::Restored),
            Some(reason) => {
                log.stale = Some(reason.clone());
                (log, History::Stale { reason })
            }
        }
    }

    /// Remembers the documents `ops` wrote, attributed to `actor` (one entry per path, latest actor).
    fn note_changed<'o>(&mut self, ops: impl Iterator<Item = &'o EditOp>, actor: &Actor) {
        for op in ops {
            if let Some(path) = op.document_path() {
                self.changed.retain(|c| c.path != path);
                self.changed.push(DocumentChange {
                    path: path.to_owned(),
                    actor: actor.clone(),
                });
            }
        }
    }

    fn ensure_closed(&self) -> Result<(), CommandError> {
        match &self.open {
            Some(open) => Err(CommandError::AlreadyOpen {
                txn: open.id,
                actor: open.author.actor.clone(),
                label: open.label.clone(),
            }),
            None => Ok(()),
        }
    }

    fn nothing_to_undo(&self) -> String {
        match &self.stale {
            Some(reason) => {
                format!("history is stale ({reason}); new changes can be undone; see txn.history")
            }
            None => "no committed transactions to undo; see txn.history".to_owned(),
        }
    }

    fn record(&mut self, event: Event, author: &Author) -> Result<(), CommandError> {
        let entry = JournalEntry {
            v: JOURNAL_VERSION,
            seq: self.next_seq,
            event,
            session: author.session,
            ts_ms: now_ms(),
        };
        if let Some(journal) = &mut self.journal {
            journal.append(&entry)?;
        }
        let row = summarize(&entry, &self.history);
        self.history.push(row);
        self.next_seq += 1;
        Ok(())
    }
}

fn commit_event(txn: &Transaction) -> Event {
    Event::Commit {
        txn: txn.id,
        actor: txn.author.actor.clone(),
        label: txn.label.clone(),
        ops: txn.ops.clone(),
        hash_before: txn.hash_before,
        hash_after: txn.hash_after,
    }
}

type Stacks = (Vec<Transaction>, Vec<Transaction>);

fn rebuild_stacks(entries: &[JournalEntry]) -> Result<Stacks, CommandError> {
    let (mut done, mut undone): Stacks = (Vec::new(), Vec::new());
    for entry in entries {
        match &entry.event {
            Event::Commit {
                txn,
                actor,
                label,
                ops,
                hash_before,
                hash_after,
            } => {
                done.push(Transaction {
                    id: *txn,
                    author: Author {
                        actor: actor.clone(),
                        session: entry.session,
                    },
                    label: label.clone(),
                    ops: ops.clone(),
                    hash_before: *hash_before,
                    hash_after: *hash_after,
                });
                undone.clear();
            }
            Event::Undo { target, .. } => move_top(&mut done, &mut undone, *target, entry.seq)?,
            Event::Redo { target, .. } => move_top(&mut undone, &mut done, *target, entry.seq)?,
            Event::Abort { .. } | Event::Save { .. } => {}
        }
    }
    Ok((done, undone))
}

fn move_top(
    from: &mut Vec<Transaction>,
    to: &mut Vec<Transaction>,
    target: TxnId,
    seq: u64,
) -> Result<(), CommandError> {
    match from.pop() {
        Some(txn) if txn.id == target => {
            to.push(txn);
            Ok(())
        }
        _ => Err(CommandError::UnknownTarget { seq, txn: target }),
    }
}

/// The history row for `entry`; undo and redo rows take their target's entities from `earlier`.
fn summarize(entry: &JournalEntry, earlier: &[HistoryEntry]) -> HistoryEntry {
    let entities_of = |target: &TxnId| {
        earlier
            .iter()
            .rev()
            .find(|e| e.kind == EntryKind::Commit && e.txn == Some(*target))
            .map(|e| e.entities.clone())
            .unwrap_or_default()
    };
    let base = |kind, actor: &crate::actor::Actor| HistoryEntry {
        seq: entry.seq,
        kind,
        txn: None,
        target: None,
        actor: actor.clone(),
        label: String::new(),
        ops: 0,
        reason: None,
        ts_ms: entry.ts_ms,
        entities: Vec::new(),
    };
    match &entry.event {
        Event::Commit {
            txn,
            actor,
            label,
            ops,
            ..
        } => HistoryEntry {
            txn: Some(*txn),
            label: label.clone(),
            ops: ops.len(),
            entities: touched(ops),
            ..base(EntryKind::Commit, actor)
        },
        Event::Undo { target, actor, .. } => HistoryEntry {
            target: Some(*target),
            entities: entities_of(target),
            ..base(EntryKind::Undo, actor)
        },
        Event::Redo { target, actor, .. } => HistoryEntry {
            target: Some(*target),
            entities: entities_of(target),
            ..base(EntryKind::Redo, actor)
        },
        Event::Abort {
            txn,
            actor,
            label,
            reason,
        } => HistoryEntry {
            txn: Some(*txn),
            label: label.clone(),
            reason: Some(reason.clone()),
            ..base(EntryKind::Abort, actor)
        },
        Event::Save { actor, path, .. } => HistoryEntry {
            label: path.clone(),
            ..base(EntryKind::Save, actor)
        },
    }
}

/// The entities `ops` touch, sorted and unique (a type migration names them in its inverse).
fn touched(ops: &[AppliedOp]) -> Vec<concordia_core::id::EntityId> {
    let set: std::collections::BTreeSet<_> = ops
        .iter()
        .flat_map(|o| std::iter::once(&o.op).chain(&o.inverse))
        .filter_map(EditOp::entity)
        .collect();
    set.into_iter().collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The ops a transaction applied.
fn edits(ops: &[AppliedOp]) -> impl Iterator<Item = &EditOp> {
    ops.iter().map(|a| &a.op)
}

/// Document access for the log's ops.
fn docs_of(documents: &Option<Arc<dyn Documents>>) -> Docs<'_> {
    match documents {
        Some(d) => Docs::Use(d.as_ref()),
        None => Docs::Missing,
    }
}
