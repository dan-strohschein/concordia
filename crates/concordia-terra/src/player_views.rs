//! What each player of a server saw when it raised what the server acts on now (M22 22.3c,
//! ADR-0462). The network module fills it; the physics module rewinds a query to it, so neither
//! knows the other.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use concordia_core::id::EntityId;
use concordia_core::time::TickRate;

/// A moment on the server's clock, in 1/256 ticks since play began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Moment(pub u64);

impl Moment {
    /// Steps in one tick.
    pub const PER_TICK: u64 = 256;

    /// The end of tick `tick`.
    pub fn at_tick(tick: u64) -> Self {
        Self(tick.saturating_mul(Self::PER_TICK))
    }

    /// The nearest moment to `ticks` (0 when negative or not a number).
    pub fn from_ticks(ticks: f64) -> Self {
        Self((ticks * Self::PER_TICK as f64).round() as u64)
    }

    /// The last tick that had ended.
    pub fn tick(self) -> u64 {
        self.0 / Self::PER_TICK
    }

    /// Ticks, with the part of one.
    pub fn ticks(self) -> f64 {
        self.0 as f64 / Self::PER_TICK as f64
    }

    /// `ticks` later.
    pub fn later(self, ticks: u64) -> Self {
        Self(self.0.saturating_add(Self::at_tick(ticks).0))
    }

    /// `ticks` earlier (never before play began).
    pub fn earlier(self, ticks: u64) -> Self {
        Self(self.0.saturating_sub(Self::at_tick(ticks).0))
    }
}

/// What a player had on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seen {
    /// The moment it was shown.
    pub at: Moment,
    /// The newest tick it had heard of: what spawned by then stood where it spawned.
    pub newest: u64,
}

/// Why a query can't be answered as a player saw the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RewindRefused {
    /// The player sent nothing that says what it saw.
    #[error("player {player} sent no RPC yet, so what it saw is unknown")]
    NoView {
        /// The player.
        player: u16,
    },
    /// The player saw the world too long ago.
    #[error(
        "player {player} saw the world {behind_ms} ms ago, past [net] rewind_cap_ms ({cap_ms})"
    )]
    PastCap {
        /// The player.
        player: u16,
        /// How long ago.
        behind_ms: u32,
        /// The cap.
        cap_ms: u32,
    },
}

/// Where a query goes back to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewind {
    /// What the player saw.
    pub seen: Seen,
    /// The player's own entities, which stay where they are.
    pub own: Arc<BTreeSet<EntityId>>,
}

/// How often queries were rewound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RewindStats {
    /// Queries answered as a player saw the world.
    pub used: u64,
    /// Queries refused ([`RewindRefused`]).
    pub refused: u64,
}

/// One player's view.
#[derive(Debug, Clone)]
struct View {
    seen: Seen,
    /// The tick it was set on; it moves on with the server's clock.
    set_on: u64,
    own: Arc<BTreeSet<EntityId>>,
}

#[derive(Debug)]
struct Views {
    cap_ms: u32,
    rate: TickRate,
    now: u64,
    players: BTreeMap<u16, View>,
    stats: RewindStats,
}

/// Every player's view (a resource of a server's play world, never hashed; clones share it).
#[derive(Debug, Clone)]
pub struct PlayerViews(Arc<Mutex<Views>>);

impl PlayerViews {
    /// No views yet; a query may go back `cap_ms` milliseconds at `rate`.
    pub fn new(cap_ms: u32, rate: TickRate) -> Self {
        Self(Arc::new(Mutex::new(Views {
            cap_ms,
            rate,
            now: 0,
            players: BTreeMap::new(),
            stats: RewindStats::default(),
        })))
    }

    /// Whole ticks a query may go back, rounded up.
    pub fn cap_ticks(&self) -> u64 {
        let views = self.lock();
        views.cap().0.div_ceil(Moment::PER_TICK)
    }

    /// Sets the current tick (completed ticks).
    pub fn begin_tick(&self, tick: u64) {
        self.lock().now = tick;
    }

    /// `player` saw `seen` when it raised what the server acts on this tick.
    pub fn set(&self, player: u16, seen: Seen) {
        let mut views = self.lock();
        let set_on = views.now;
        let own = views.players.get(&player).map(|v| v.own.clone());
        let own = own.unwrap_or_default();
        views.players.insert(player, View { seen, set_on, own });
    }

    /// Players with a view.
    pub fn players(&self) -> Vec<u16> {
        self.lock().players.keys().copied().collect()
    }

    /// Names the entities of a player with a view.
    pub fn set_own(&self, player: u16, own: BTreeSet<EntityId>) {
        if let Some(view) = self.lock().players.get_mut(&player)
            && *view.own != own
        {
            view.own = Arc::new(own);
        }
    }

    /// Forgets a player.
    pub fn forget(&self, player: u16) {
        self.lock().players.remove(&player);
    }

    /// Where a query as `player` goes back to; counts it, refused or not.
    pub fn rewind(&self, player: u16) -> Result<Rewind, RewindRefused> {
        let mut views = self.lock();
        let result = views.rewind(player);
        match result {
            Ok(_) => views.stats.used += 1,
            Err(_) => views.stats.refused += 1,
        }
        result
    }

    /// How often queries were rewound.
    pub fn stats(&self) -> RewindStats {
        self.lock().stats
    }

    /// The views (a poisoned lock is recovered: each change is a single write).
    fn lock(&self) -> MutexGuard<'_, Views> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Views {
    fn cap(&self) -> Moment {
        let hz = u64::from(self.rate.hz());
        Moment((u64::from(self.cap_ms) * hz * Moment::PER_TICK).div_ceil(1000))
    }

    fn rewind(&self, player: u16) -> Result<Rewind, RewindRefused> {
        let view = self
            .players
            .get(&player)
            .ok_or(RewindRefused::NoView { player })?;
        let since = self.now.saturating_sub(view.set_on);
        let seen = Seen {
            at: view.seen.at.later(since),
            newest: view.seen.newest.saturating_add(since),
        };
        let behind = Moment::at_tick(self.now).0.saturating_sub(seen.at.0);
        if behind > self.cap().0 {
            let per_second = u64::from(self.rate.hz()) * Moment::PER_TICK;
            let ms = behind.saturating_mul(1000) / per_second.max(1);
            return Err(RewindRefused::PastCap {
                player,
                behind_ms: u32::try_from(ms).unwrap_or(u32::MAX),
                cap_ms: self.cap_ms,
            });
        }
        Ok(Rewind {
            seen,
            own: view.own.clone(),
        })
    }
}
