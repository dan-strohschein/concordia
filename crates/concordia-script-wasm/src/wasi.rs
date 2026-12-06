//! WASI virtualized to the simulation: clocks read simulated time, randomness comes from the
//! processor's stream, and there is no network, environment or stdin, and no filesystem beyond a
//! plugin's granted preopens; stdout and stderr become log lines.

use std::time::Duration;

use concordia_core::rng::SimRng;
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{FsPerms, HostMonotonicClock, HostWallClock, WasiCtx, WasiCtxBuilder};

/// Most bytes of stdout or stderr kept per run.
const PIPE_CAPACITY: usize = 64 << 10;

/// Simulated seconds as whole nanoseconds (what the guest's clocks report); negative or
/// non-finite times read as zero.
pub fn sim_nanos(time: f64) -> u64 {
    if time.is_finite() && time > 0.0 {
        (time * 1e9).round() as u64
    } else {
        0
    }
}

/// A clock frozen at the run's simulated time (both wall and monotonic).
#[derive(Debug, Clone, Copy)]
struct SimClock(u64);

impl HostWallClock for SimClock {
    fn resolution(&self) -> Duration {
        Duration::from_nanos(1)
    }

    fn now(&self) -> Duration {
        Duration::from_nanos(self.0)
    }
}

impl HostMonotonicClock for SimClock {
    fn resolution(&self) -> u64 {
        1
    }

    fn now(&self) -> u64 {
        self.0
    }
}

/// A directory a plugin may reach: its host path and the project-relative path the guest sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Preopen {
    pub(crate) host: std::path::PathBuf,
    pub(crate) guest: String,
    pub(crate) perms: FsPerms,
}

/// A builder with simulated clocks and randomness, captured output and no network.
fn closed(time: f64, seed: u64) -> (WasiCtxBuilder, MemoryOutputPipe, MemoryOutputPipe) {
    let clock = SimClock(sim_nanos(time));
    let stdout = MemoryOutputPipe::new(PIPE_CAPACITY);
    let stderr = MemoryOutputPipe::new(PIPE_CAPACITY);
    let rng = SimRng::new(seed);
    let mut builder = WasiCtx::builder();
    builder
        .wall_clock(clock)
        .monotonic_clock(clock)
        .secure_random(rng.fork(1))
        .insecure_random(rng.fork(2))
        .insecure_random_seed(u128::from(seed))
        .stdout(stdout.clone())
        .stderr(stderr.clone())
        // Two locks on purpose: wasmtime-wasi 51 refuses TCP/UDP when they're not allowed, and
        // every bind/connect/send address also goes through this deny-all check, so either alone
        // keeps the guest off the network (flipping one is an equivalent mutant).
        .socket_addr_check(|_, _| Box::pin(async { false }))
        .allow_tcp(false)
        .allow_udp(false)
        .allow_ip_name_lookup(false);
    (builder, stdout, stderr)
}

/// A run's WASI context and its captured stdout and stderr.
pub(crate) struct RunWasi {
    pub(crate) ctx: WasiCtx,
    stdout: MemoryOutputPipe,
    stderr: MemoryOutputPipe,
}

impl RunWasi {
    /// A closed context at simulated `time`, with randomness from `seed`'s streams 1 and 2.
    pub(crate) fn new(time: f64, seed: u64) -> Self {
        let (mut builder, stdout, stderr) = closed(time, seed);
        Self {
            ctx: builder.build(),
            stdout,
            stderr,
        }
    }

    /// As [`RunWasi::new`], plus `preopens` (a plugin's granted directories, ADR-0141).
    pub(crate) fn sandboxed(time: f64, seed: u64, preopens: &[Preopen]) -> Result<Self, String> {
        let (mut builder, stdout, stderr) = closed(time, seed);
        for p in preopens {
            builder
                .preopened_dir(&p.host, &p.guest, p.perms)
                .map_err(|e| format!("preopen {}: {e}", p.guest))?;
        }
        Ok(Self {
            ctx: builder.build(),
            stdout,
            stderr,
        })
    }

    /// Captured output as log lines: stdout, then stderr.
    pub(crate) fn lines(&self) -> Vec<String> {
        [&self.stdout, &self.stderr]
            .into_iter()
            .flat_map(|pipe| {
                String::from_utf8_lossy(&pipe.contents())
                    .lines()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}
