//! 22.2c: the `[net]` engine module. Standalone it adds types and nothing else; as a server or a
//! client it opens a QUIC session, tags the schedule with its role, and runs the driver at tick
//! start (`net.receive`) and tick end (`net.send`).

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineModule, PlaySetup};
use concordia_core::time::TickRate;
use concordia_net::Transport;
use concordia_net::quic::{CertificatePin, QuicConfig, QuicTransport};
use concordia_net::session::{BuildIdentity, ServerSecret};
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::{Phase, PredictPass, Predictor, Schedule, SystemCtx, World, system};
use concordia_terra_sim::TemplateLibrary;

use crate::driver::{NetClient, NetDriver, NetServer};
use crate::{NetEngineError, NetRole, NetSection, SimulateSection};

/// The longest a stopping client waits for the server to take its leave.
pub(crate) const LEAVE_WAIT: Duration = Duration::from_millis(300);

/// The running session's driver and the project's `[net]`, shared by the schedule's systems and
/// the `net.*` tools.
#[derive(Clone, Default)]
pub struct NetHandle {
    driver: Arc<Mutex<Option<NetDriver>>>,
    section: Arc<NetSection>,
}

impl NetHandle {
    /// A handle for `section` with no session.
    pub fn new(section: NetSection) -> Self {
        Self {
            driver: Arc::default(),
            section: Arc::new(section),
        }
    }

    /// The project's `[net]` settings.
    pub fn section(&self) -> &NetSection {
        &self.section
    }

    /// Locks the driver slot (a poisoned lock is recovered: the driver holds no invariants a
    /// panic could break half-way that a later tick relies on).
    pub fn lock(&self) -> MutexGuard<'_, Option<NetDriver>> {
        self.driver
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Installs `driver`, dropping (closing) any earlier one.
    pub fn set(&self, driver: NetDriver) {
        *self.lock() = Some(driver);
    }

    /// Removes and returns the driver.
    pub fn take(&self) -> Option<NetDriver> {
        self.lock().take()
    }

    /// Makes a running client's connection as bad as `section` says, from now on (all zero: back to
    /// normal). Errors without a client, or on a bad value.
    pub fn simulate(&self, section: SimulateSection) -> Result<(), NetEngineError> {
        match self.lock().as_mut() {
            Some(NetDriver::Client(client)) => client.simulate(section),
            _ => Err(NetEngineError::Config(
                "only a running client simulates a bad connection".into(),
            )),
        }
    }

    /// True while a session runs.
    pub fn is_running(&self) -> bool {
        self.lock().is_some()
    }

    /// Runs `f` on the driver, if a session runs.
    pub fn with<R>(&self, f: impl FnOnce(&mut NetDriver) -> R) -> Option<R> {
        self.lock().as_mut().map(f)
    }
}

impl std::fmt::Debug for NetHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let role = self.with(|d| d.role());
        f.debug_tuple("NetHandle").field(&role).finish()
    }
}

/// The `[net]` module.
#[derive(Debug, Clone)]
pub struct NetModule {
    section: NetSection,
    handle: NetHandle,
}

impl NetModule {
    /// The module for `section` (checked).
    pub fn new(section: NetSection) -> Result<Self, NetEngineError> {
        section.check()?;
        Ok(Self {
            handle: NetHandle::new(section.clone()),
            section,
        })
    }

    /// Its configuration.
    pub fn section(&self) -> &NetSection {
        &self.section
    }

    /// The handle the play schedule and the tools share.
    pub fn handle(&self) -> &NetHandle {
        &self.handle
    }

    /// Opens the session, prepares `world` and returns the role-tagged schedule.
    fn start(&self, engine: &Engine, world: &mut World) -> Result<(), NetEngineError> {
        let registry = engine.registry();
        crate::bridge::check_presentation(registry, world)?;
        let build = build_identity(engine)?;
        let driver = start_driver(
            &self.section,
            registry,
            build,
            engine.sim_rate(),
            engine.project(),
        )?;
        driver.prepare(world, template_library(engine));
        self.handle.set(driver);
        Ok(())
    }

    /// The play schedule's net systems (idle while no driver runs), tagged with the running
    /// session's role, and the shared handle.
    fn setup(&self) -> PlaySetup {
        let role = self.handle.with(|d| d.role());
        PlaySetup {
            schedule: play_schedule(role.unwrap_or(NetRole::Standalone), &self.handle),
            state: Some(Box::new(self.handle.clone())),
        }
    }
}

impl EngineModule for NetModule {
    fn name(&self) -> &'static str {
        "net"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        crate::register_types(registry)
    }

    fn methods(&self) -> Vec<concordia_api::MethodInfo> {
        crate::methods::methods()
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(self.handle.clone()))
    }

    fn start_play(&self, _world: &mut World) -> Result<PlaySetup, ApiError> {
        Ok(PlaySetup::default())
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        // Standalone: `net.session.start` may install a driver later; until then the systems
        // do nothing and hashes are unchanged.
        if self.handle.is_running() {
            // `net.session.start` came before play did, and wins over `[net] role`.
            let templates = template_library(engine);
            self.handle.with(|d| d.prepare(world, templates));
        } else if self.section.role != NetRole::Standalone {
            self.start(engine, world)
                .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
        }
        Ok(self.setup())
    }

    fn stop_play(&self, _engine: &mut Engine, _world: &mut World) {
        if let Some(NetDriver::Client(mut client)) = self.handle.take()
            && client.player().is_some()
            && let Err(e) = client.leave_now(LEAVE_WAIT)
        {
            tracing::warn!(target: "concordia::net", error = %e, "leave not sent");
        }
    }
}

/// The systems the module adds: `net.receive` first in `PrePhysics`, `net.send` after the tick
/// (both idle without a driver), with the schedule tagged for `role` (none when standalone).
pub fn play_schedule(role: NetRole, handle: &NetHandle) -> Schedule {
    let mut schedule = Schedule::new();
    let receive = handle.clone();
    schedule.add_in(
        Phase::PrePhysics,
        system(
            "net.receive",
            move |world: &mut World, _: &SystemCtx<'_>| {
                // Even without a driver: `net.session.start` may come long after play began.
                crate::bridge::note_scene(world);
                run(&receive, "receive", |d| d.receive(world));
            },
        ),
    );
    let send = handle.clone();
    schedule.add_tick_end_system(system(
        "net.send",
        move |world: &mut World, _: &SystemCtx<'_>| {
            run(&send, "send", |d| d.send(world));
        },
    ));
    schedule.set_predictor(DriverPredictor(handle.clone()));
    schedule.set_net_role(crate::roles::run_role(role));
    schedule
}

/// Hands the prediction pass to the running driver.
struct DriverPredictor(NetHandle);

impl Predictor for DriverPredictor {
    fn predict(&mut self, world: &mut World, ctx: &SystemCtx<'_>, pass: &mut PredictPass<'_>) {
        self.0.with(|d| d.predict(world, ctx, pass));
    }
}

/// The project's templates, for a client to spawn what the server spawned from them.
pub(crate) fn template_library(engine: &Engine) -> TemplateLibrary {
    let templates = engine.compiled_templates().unwrap_or_else(|e| {
        tracing::warn!(target: "concordia::net", error = %e.message, "templates unavailable to the client");
        std::collections::BTreeMap::new()
    });
    TemplateLibrary(Arc::new(templates))
}

/// Runs one driver half, logging a failure (the session keeps going next tick).
fn run(
    handle: &NetHandle,
    half: &str,
    f: impl FnOnce(&mut NetDriver) -> Result<(), NetEngineError>,
) {
    if let Some(Err(e)) = handle.with(f) {
        tracing::error!(target: "concordia::net", error = %e, "net {half} failed");
    }
}

/// Opens a QUIC session for `section` (a server listening on `bind`, writing its certificate to
/// `pin_file`; or a client dialing `connect`, pinning that certificate). Errors standalone.
pub fn start_driver(
    section: &NetSection,
    registry: &TypeRegistry,
    build: BuildIdentity,
    rate: TickRate,
    project: &Path,
) -> Result<NetDriver, NetEngineError> {
    section.check()?;
    let config = QuicConfig::builder(crate::config::channels()?).build()?;
    let pin_path = project.join(&section.pin_file);
    match section.role {
        NetRole::Standalone => Err(NetEngineError::Config(
            "a standalone engine has no network session; set [net] role".into(),
        )),
        NetRole::Server => {
            let (transport, pin) = QuicTransport::server(&config, parse_addr(&section.bind)?)?;
            write_pin(&pin_path, &pin)?;
            let transport: Box<dyn Transport> = Box::new(transport);
            let secret = ServerSecret::from_os_entropy()?;
            let server = NetServer::new(transport, section.clone(), registry, secret, build, rate)?;
            Ok(NetDriver::Server(Box::new(server)))
        }
        NetRole::Client => {
            let pin = read_pin(&pin_path)?;
            let transport = QuicTransport::client(&config, parse_addr(&section.connect)?, pin)?;
            let transport: Box<dyn Transport> = Box::new(transport);
            let client = NetClient::new(transport, registry, build, None)?
                .with_prediction(section.prediction.clone())?
                .with_interpolation(section.interpolation_ms, rate)
                .with_simulation(section.simulate, rate)?;
            Ok(NetDriver::Client(Box::new(client)))
        }
    }
}

/// This build's identity: the engine version, the protocol and every module's fingerprints
/// (the replay header's code identity, ADR-0072; the manifest is left out, as roles differ).
pub fn build_identity(engine: &Engine) -> Result<BuildIdentity, NetEngineError> {
    let fingerprints: Vec<(String, String)> = engine
        .fingerprints()
        .into_iter()
        .map(|f| (format!("{}/{}/{}", f.module, f.name, f.kind), f.hash))
        .collect();
    Ok(BuildIdentity::new(
        concordia_core::version(),
        crate::config::PROTOCOL,
        &fingerprints,
    )?)
}

fn parse_addr(text: &str) -> Result<std::net::SocketAddr, NetEngineError> {
    text.parse()
        .map_err(|e| NetEngineError::Config(format!("{text:?} is not a socket address: {e}")))
}

/// Writes the server's certificate where clients read it.
fn write_pin(path: &Path, pin: &CertificatePin) -> Result<(), NetEngineError> {
    let io = |e: std::io::Error| {
        NetEngineError::Config(format!("writing the pin file {}: {e}", path.display()))
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    std::fs::write(path, pin.der()).map_err(io)
}

/// Reads the certificate a client pins.
fn read_pin(path: &Path) -> Result<CertificatePin, NetEngineError> {
    let der = std::fs::read(path).map_err(|e| {
        NetEngineError::Config(format!(
            "reading the server's pin file {} (start the server first, or copy its file): {e}",
            path.display()
        ))
    })?;
    Ok(CertificatePin::from_der(der)?)
}
