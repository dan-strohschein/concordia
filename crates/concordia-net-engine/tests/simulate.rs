//! 22.3e: `[net.simulate]` on a real connection (QUIC on localhost), changed while it runs, and how
//! a client's connection shows in its world.

#[path = "support/predict.rs"]
mod support;

use std::net::UdpSocket;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_net_engine::driver::{NetDriver, NetServer};
use concordia_net_engine::module::start_driver;
use concordia_net_engine::{
    ConnectionState, NetConnection, NetEngineError, NetRole, NetSection, SimulateSection,
};
use concordia_terra::{Schedule, World};
use support::{Game, Mover, Peer, build, one_mover, registry};

const TICK: Duration = Duration::from_micros(16_667);

/// A server and a client on a real connection, ticking in real time.
struct Real {
    _dir: tempfile::TempDir,
    server: Peer,
    client: Peer,
    mover: EntityId,
    jobs: JobSystem,
}

fn section(role: NetRole, address: &str, simulate: SimulateSection) -> NetSection {
    NetSection {
        role,
        bind: address.into(),
        connect: address.into(),
        simulate,
        ..NetSection::default()
    }
}

fn start(section: &NetSection, root: &Path) -> NetDriver {
    start_driver(section, &registry(), build(), TickRate::HZ_60, root).unwrap()
}

fn free_address() -> String {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().to_string()
}

impl Real {
    fn new(simulate: SimulateSection) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let address = free_address();
        let still: Game = Arc::new(|_, _| Schedule::new());
        let (there, mover) = one_mover();
        let peer = |role, world| {
            let driver = start(&section(role, &address, simulate), dir.path());
            Peer::new(role, Some(driver), world, &still)
        };
        // The server first: it writes the certificate the client reads.
        let server = peer(NetRole::Server, there);
        let client = peer(NetRole::Client, World::new());
        let mut real = Self {
            _dir: dir,
            server,
            client,
            mover,
            jobs: JobSystem::new(NonZeroUsize::MIN).unwrap(),
        };
        real.until("the client joins", |r| r.shown().is_some());
        real
    }

    fn tick(&mut self) {
        let next = Instant::now() + TICK;
        self.server.step(&self.jobs);
        self.client.step(&self.jobs);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }

    fn simulate(&self, section: SimulateSection) -> Result<(), NetEngineError> {
        self.client.handle.simulate(section)
    }

    fn simulated(&self) -> SimulateSection {
        self.client.client(|c| c.simulated())
    }

    /// Ticks until `done` (10 s at most); how long it took.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> Duration {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
            self.tick();
        }
        start.elapsed()
    }

    /// The mover's place on the client's screen.
    fn shown(&self) -> Option<f32> {
        let net = self.server.server(|s| s.map().net(self.mover))?;
        let local = self.client.client(|c| c.map().entity(net))?;
        self.client.world.get::<Mover>(local).map(|m| m.x)
    }

    /// How long a change on the server takes to show on the client.
    fn one_way(&mut self, x: f32) -> Duration {
        self.server.world.get_mut::<Mover>(self.mover).unwrap().x = x;
        self.until("the change shows", |r| r.shown() == Some(x))
    }

    fn connection(&self) -> NetConnection {
        self.client.client(|c| c.connection())
    }
}

fn lag(latency_ms: u32) -> SimulateSection {
    SimulateSection {
        latency_ms,
        ..SimulateSection::default()
    }
}

#[test]
fn simulated_lag_delays_a_real_connection() {
    let mut real = Real::new(lag(150));
    let far = real.one_way(1.0);
    assert!(far >= Duration::from_millis(140), "{far:?}");

    // Changed while it runs, both ways.
    real.simulate(SimulateSection::default()).unwrap();
    real.one_way(2.0);
    let near = real.one_way(3.0);
    assert!(near < Duration::from_millis(100), "{near:?}");
    real.simulate(lag(300)).unwrap();
    let further = real.one_way(4.0);
    assert!(further >= Duration::from_millis(290), "{further:?}");
    assert_eq!(real.simulated(), lag(300));
}

#[test]
fn a_bad_simulation_changes_nothing_and_names_the_field() {
    let real = Real::new(lag(20));
    for (bad, field) in [
        (lag(2001), "simulate.latency_ms"),
        (
            SimulateSection {
                jitter_ms: 2001,
                ..lag(0)
            },
            "simulate.jitter_ms",
        ),
        (
            SimulateSection {
                loss: 1.5,
                ..lag(0)
            },
            "simulate.loss",
        ),
        (
            SimulateSection {
                loss: f64::NAN,
                ..lag(0)
            },
            "simulate.loss",
        ),
    ] {
        let err = real.simulate(bad).unwrap_err().to_string();
        assert!(err.contains(field), "{err}");
    }
    assert_eq!(real.simulated(), lag(20));
}

#[test]
fn a_client_that_leaves_frees_its_place_at_once() {
    for simulate in [lag(0), lag(200)] {
        let mut real = Real::new(simulate);
        assert_eq!(real.connection().state, ConnectionState::Joined);
        assert_eq!(real.connection().player, Some(0));
        let longest = Duration::from_millis(500);
        real.client.client(|c| c.leave_now(longest)).unwrap();
        let start = Instant::now();
        while !real.server.server(|s| s.players()).is_empty() {
            assert!(start.elapsed() < Duration::from_secs(2), "{simulate:?}");
            real.server.step(&real.jobs);
            std::thread::sleep(TICK);
        }
    }
}

#[test]
fn a_clients_world_shows_its_connection() {
    let mut real = Real::new(lag(0));
    let shown = |r: &Real| -> Vec<NetConnection> {
        r.client
            .world
            .iter::<NetConnection>()
            .map(|(_, c)| *c)
            .collect()
    };
    let joined = NetConnection {
        state: ConnectionState::Joined,
        player: Some(0),
    };
    assert_eq!(shown(&real), [joined]);
    let kick = |s: &mut NetServer| s.kick(s.players()[0], "enough");
    real.server.server(kick).unwrap();
    real.until("the client sees it is out", |r| {
        r.connection().state != ConnectionState::Joined
    });
    let states: Vec<_> = shown(&real).iter().map(|c| c.state).collect();
    assert_eq!(states, [ConnectionState::Lost]);
}
