//! Play-session commands (M21 21.8, ADR-0440): changes to state a play world owns (its transient
//! assets), applied in order, attributed to an actor and recorded so a replay re-applies them
//! identically. They never touch the edit world or its journal (ADR-0032).

use serde::{Deserialize, Serialize};

use crate::actor::Actor;

/// One change to play-session state `T`: data, applied in order.
pub trait PlayOp<T: ?Sized> {
    /// What applying it returns (e.g. a new handle).
    type Output;
    /// Why it was refused (nothing changed).
    type Error;
    /// Applies it to `target`, stamped `stamp`; on error `target` is unchanged.
    fn apply(&self, target: &mut T, stamp: &PlayStamp) -> Result<Self::Output, Self::Error>;
}

/// Who applied a play op, when, and in which order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayStamp {
    /// Position in the session's command order (from 0; refused ops take none).
    pub seq: u64,
    /// The play world's tick when it applied.
    pub tick: u64,
    /// Who applied it.
    pub actor: Actor,
}

/// An applied op and its stamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayEntry<O> {
    /// Who, when and in which order.
    pub stamp: PlayStamp,
    /// The op.
    pub op: O,
}

/// A play session's command order and its record of applied ops, dropped with the session.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayLog<O> {
    entries: Vec<PlayEntry<O>>,
    next: u64,
    recording: bool,
}

impl<O> Default for PlayLog<O> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            next: 0,
            recording: true,
        }
    }
}

/// Whether one applied op is recorded (M21 21.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Record {
    /// Recorded (while the log records at all).
    Yes,
    /// Only ordered: its maker makes it again on replay (a script's per-tick content).
    No,
}

impl From<bool> for Record {
    fn from(on: bool) -> Self {
        match on {
            true => Self::Yes,
            false => Self::No,
        }
    }
}

/// A recorded op that a replay could not apply.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("play op {seq} by {actor} did not replay: {reason}")]
pub struct PlayReplayError {
    /// The op's sequence number.
    pub seq: u64,
    /// Who applied it.
    pub actor: Actor,
    /// Why it was refused.
    pub reason: String,
}

impl<O: Clone> PlayLog<O> {
    /// Applies `op` to `target` as `actor` at `tick`; an applied op takes the next sequence
    /// number and, while recording, is recorded. A refused op changes nothing.
    pub fn apply<T: ?Sized>(
        &mut self,
        target: &mut T,
        actor: &Actor,
        tick: u64,
        op: O,
    ) -> Result<O::Output, O::Error>
    where
        O: PlayOp<T>,
    {
        self.apply_as(target, actor, tick, op, Record::Yes)
    }

    /// [`apply`](Self::apply), with `record` deciding whether this op is recorded (it takes its
    /// sequence number either way).
    pub fn apply_as<T: ?Sized>(
        &mut self,
        target: &mut T,
        actor: &Actor,
        tick: u64,
        op: O,
        record: Record,
    ) -> Result<O::Output, O::Error>
    where
        O: PlayOp<T>,
    {
        let stamp = PlayStamp {
            seq: self.next,
            tick,
            actor: actor.clone(),
        };
        let output = op.apply(target, &stamp)?;
        self.next += 1;
        if self.recording && record == Record::Yes {
            self.entries.push(PlayEntry { stamp, op });
        }
        Ok(output)
    }

    /// Records applied ops (the default) or only orders them. Content regenerated
    /// deterministically on replay (a script's own output, ADR-0062) needn't be recorded.
    pub fn set_recording(&mut self, on: bool) {
        self.recording = on;
    }

    /// The recorded ops, in order.
    pub fn entries(&self) -> &[PlayEntry<O>] {
        &self.entries
    }

    /// Ops applied so far (recorded or not).
    pub fn applied(&self) -> u64 {
        self.next
    }

    /// Re-applies recorded `entries` to a fresh `target`, in order, with their stamps.
    pub fn replay<T: ?Sized>(
        entries: &[PlayEntry<O>],
        target: &mut T,
    ) -> Result<(), PlayReplayError>
    where
        O: PlayOp<T>,
        O::Error: std::fmt::Display,
    {
        entries.iter().try_for_each(|entry| {
            entry
                .op
                .apply(target, &entry.stamp)
                .map(|_| ())
                .map_err(|e| PlayReplayError {
                    seq: entry.stamp.seq,
                    actor: entry.stamp.actor.clone(),
                    reason: e.to_string(),
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct Push(i32);

    impl PlayOp<Vec<(u64, i32)>> for Push {
        type Output = usize;
        type Error = String;
        fn apply(&self, target: &mut Vec<(u64, i32)>, stamp: &PlayStamp) -> Result<usize, String> {
            match self.0 {
                n if n < 0 => Err(format!("{n} is negative")),
                n => {
                    target.push((stamp.seq, n));
                    Ok(target.len())
                }
            }
        }
    }

    #[test]
    fn applied_ops_are_ordered_recorded_and_replay_identically() {
        let actor: Actor = "agent:test".parse().unwrap();
        let (mut log, mut target) = (PlayLog::default(), Vec::new());
        assert_eq!(log.apply(&mut target, &actor, 3, Push(7)), Ok(1));
        assert!(log.apply(&mut target, &actor, 3, Push(-1)).is_err());
        assert_eq!(log.apply(&mut target, &actor, 4, Push(9)), Ok(2));
        assert_eq!(target, [(0, 7), (1, 9)]);
        assert_eq!(log.applied(), 2);
        assert_eq!(log.entries()[1].stamp.tick, 4);
        let mut again = Vec::new();
        PlayLog::replay(log.entries(), &mut again).unwrap();
        assert_eq!(again, target);
    }

    #[test]
    fn unrecorded_ops_still_take_their_order() {
        let actor: Actor = "script:gen".parse().unwrap();
        let (mut log, mut target) = (PlayLog::default(), Vec::new());
        log.set_recording(false);
        log.apply(&mut target, &actor, 0, Push(1)).unwrap();
        assert!(log.entries().is_empty());
        assert_eq!(log.applied(), 1);
        log.set_recording(true);
        log.apply_as(&mut target, &actor, 1, Push(2), Record::No)
            .unwrap();
        log.apply_as(&mut target, &actor, 1, Push(3), Record::Yes)
            .unwrap();
        assert_eq!(log.entries().len(), 1);
        assert_eq!(log.entries()[0].stamp.seq, 2);
    }
}
