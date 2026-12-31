//! The engine module and the running play-test.

use std::any::Any;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use concordia_api::{Engine, EngineModule, MethodInfo};
use concordia_terra::World;

use crate::client::{Client, ClientSpec};
use crate::methods::PlaytestStatus;
use crate::{PlaytestError, Program};

/// Adds `net.playtest.*`.
#[derive(Debug)]
pub struct PlaytestModule {
    state: PlaytestState,
}

/// What the module and its methods share.
#[derive(Debug, Clone)]
pub(crate) struct PlaytestState {
    pub program: Arc<Program>,
    running: Arc<Mutex<Option<Running>>>,
}

/// A play-test: its server's address and its clients.
#[derive(Debug)]
pub(crate) struct Running {
    pub address: String,
    pub clients: Vec<Client>,
}

impl Running {
    /// Starts `count` clients, logging to `logs`; none stays when one can't start.
    pub fn start(spec: &ClientSpec, count: u16, logs: &Path) -> Result<Self, PlaytestError> {
        let clients: Result<_, _> = (1..=count).map(|n| Client::start(spec, n, logs)).collect();
        Ok(Self {
            address: spec.address.clone(),
            clients: clients?,
        })
    }
}

impl PlaytestState {
    pub fn lock(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How it stands.
    pub fn status(&self) -> PlaytestStatus {
        let mut running = self.lock();
        PlaytestStatus {
            address: running.as_ref().map(|r| r.address.clone()),
            clients: running
                .iter_mut()
                .flat_map(|r| &mut r.clients)
                .map(Client::report)
                .collect(),
        }
    }
}

impl PlaytestModule {
    /// Runs clients with `program`.
    pub fn new(program: Program) -> Self {
        Self {
            state: PlaytestState {
                program: Arc::new(program),
                running: Arc::default(),
            },
        }
    }
}

impl EngineModule for PlaytestModule {
    fn name(&self) -> &'static str {
        "playtest"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        crate::methods::methods()
    }

    fn engine_state(&self) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(self.state.clone()))
    }

    /// The clients go with the play world they show, however it ended.
    fn stop_play(&self, _: &mut Engine, _: &mut World) {
        self.state.lock().take();
    }
}
