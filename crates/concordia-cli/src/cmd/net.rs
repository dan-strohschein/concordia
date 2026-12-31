//! `concordia run`'s network flags (M22 22.3e): the same project as a server or as one of several
//! clients, without editing its `[net]`.

use std::path::{Path, PathBuf};

use concordia_app::{NetRole, Project};

use crate::Failure;

/// What a flag without an address stands for: the address in `[net]`.
const FROM_PROJECT: &str = "";

/// Which side of a network session this run is, and how bad its connection.
#[derive(Debug, clap::Args)]
pub(crate) struct NetArgs {
    /// Serve the game: listen on ADDR (default: `[net] bind`), without a window, until Ctrl-C.
    #[arg(long, value_name = "ADDR", num_args = 0..=1, default_missing_value = FROM_PROJECT, conflicts_with = "connect")]
    server: Option<String>,
    /// Join the server at ADDR (default: `[net] connect`), which must be running.
    #[arg(long, value_name = "ADDR", num_args = 0..=1, default_missing_value = FROM_PROJECT)]
    connect: Option<String>,
    /// Join without a window (tests, bots).
    #[arg(long, requires = "connect", conflicts_with = "server")]
    no_window: bool,
    /// Simulated lag: milliseconds added one way, so twice this on the round trip
    /// (default: `[net.simulate]`).
    #[arg(
        long,
        value_name = "MS",
        requires = "connect",
        conflicts_with = "server"
    )]
    latency_ms: Option<u32>,
    /// Simulated lag: how much each message's latency varies, in milliseconds more or less.
    #[arg(
        long,
        value_name = "MS",
        requires = "connect",
        conflicts_with = "server"
    )]
    jitter_ms: Option<u32>,
    /// Simulated lag: the share of unreliable messages lost each way, 0 to 1.
    #[arg(
        long,
        value_name = "SHARE",
        requires = "connect",
        conflicts_with = "server"
    )]
    loss: Option<f64>,
    /// The server's certificate: a server writes it here and its clients read it (default:
    /// `[net] pin_file`; relative to the project).
    #[arg(long, value_name = "PATH")]
    pin_file: Option<String>,
    /// Serve the Engine API on stdin and stdout, and stop when stdin closes: how the program that
    /// started this client drives it (the editor's play-test).
    #[arg(long, requires = "connect", conflicts_with = "server")]
    serve_stdio: bool,
}

impl NetArgs {
    /// Whether this run is one side of a session.
    pub(crate) fn is_session(&self) -> bool {
        self.server.is_some() || self.connect.is_some()
    }

    /// Whether the program that started it drives it over stdin and stdout.
    pub(crate) fn serves_stdio(&self) -> bool {
        self.serve_stdio
    }

    /// Whether it runs without a window.
    pub(crate) fn windowless(&self) -> bool {
        self.server.is_some() || self.no_window
    }

    /// Puts the flags into `project`'s `[net]`, checked. Several processes may run one project, so
    /// each gets its own state folder; the certificate stays in the project for clients to find.
    pub(crate) fn apply(
        &self,
        mut project: Project,
        root: &Path,
    ) -> Result<(Project, Option<Scratch>), Failure> {
        if !self.is_session() {
            return Ok((project, None));
        }
        let mut net = project.manifest.net.clone().unwrap_or_default();
        if let Some(bind) = &self.server {
            net.role = NetRole::Server;
            set_address(&mut net.bind, bind);
        }
        if let Some(connect) = &self.connect {
            net.role = NetRole::Client;
            set_address(&mut net.connect, connect);
        }
        if let Some(pin_file) = &self.pin_file {
            net.pin_file.clone_from(pin_file);
        }
        let simulate = &mut net.simulate;
        simulate.latency_ms = self.latency_ms.unwrap_or(simulate.latency_ms);
        simulate.jitter_ms = self.jitter_ms.unwrap_or(simulate.jitter_ms);
        simulate.loss = self.loss.unwrap_or(simulate.loss);
        net.check().map_err(|e| Failure::usage(e.to_string()))?;
        project.manifest.net = Some(net);
        let scratch = Scratch::under(root);
        let project = project.with_state_dir(&scratch.0);
        Ok((project, Some(scratch)))
    }
}

fn set_address(address: &mut String, flag: &str) {
    if flag != FROM_PROJECT {
        flag.clone_into(address);
    }
}

/// One run's own state folder, gone when the run is.
#[derive(Debug)]
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    fn under(root: &Path) -> Self {
        let name = format!("run-{}", std::process::id());
        Self(root.join(".concordia/net").join(name))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // It may never have been written to.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
