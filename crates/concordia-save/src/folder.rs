//! Where a game keeps the player's data: the platform's per-user folder for the game (ADR-0400
//! D9), or a development folder inside the project.

use std::path::{Path, PathBuf};

use concordia_script_protocol::save::check_name;

use crate::SaveError;

/// The platforms with a per-user data folder convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// `~/Library/Application Support/<game id>`.
    MacOs,
    /// `$XDG_DATA_HOME/<game id>`, or `~/.local/share/<game id>`.
    Linux,
    /// `%APPDATA%\<game id>`.
    Windows,
}

/// What resolving a per-user folder reads from the environment (testable without changing it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformEnv {
    /// The platform.
    pub os: Os,
    /// `HOME`.
    pub home: Option<PathBuf>,
    /// `XDG_DATA_HOME`.
    pub xdg_data_home: Option<PathBuf>,
    /// `APPDATA`.
    pub appdata: Option<PathBuf>,
}

impl PlatformEnv {
    /// This process's platform and environment.
    pub fn current() -> Self {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let os = if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        };
        Self {
            os,
            home: var("HOME"),
            xdg_data_home: var("XDG_DATA_HOME"),
            appdata: var("APPDATA"),
        }
    }

    /// The folder every game's per-user folder sits in.
    fn data_dir(&self) -> Result<PathBuf, SaveError> {
        let missing = |name: &str| SaveError::NoUserFolder(format!("{name} is not set"));
        match self.os {
            Os::MacOs => self
                .home
                .as_ref()
                .map(|h| h.join("Library/Application Support"))
                .ok_or_else(|| missing("HOME")),
            Os::Linux => match (&self.xdg_data_home, &self.home) {
                (Some(xdg), _) if xdg.is_absolute() => Ok(xdg.clone()),
                (_, Some(home)) => Ok(home.join(".local/share")),
                _ => Err(missing("HOME")),
            },
            Os::Windows => self.appdata.clone().ok_or_else(|| missing("APPDATA")),
        }
    }
}

/// A game's per-user folder: saves under `saves/<user>/`, settings in `settings.ron`. Godot's
/// `user://` is this folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserFolder {
    root: PathBuf,
}

impl UserFolder {
    /// The folder at `root` (tests, overrides).
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The development folder of the project at `project`: `.concordia/user`, beside the DDC.
    pub fn dev(project: &Path) -> Self {
        Self::at(project.join(".concordia").join("user"))
    }

    /// The platform's per-user folder for `game_id` (a safe folder name).
    pub fn for_game(game_id: &str, env: &PlatformEnv) -> Result<Self, SaveError> {
        check_name("game id", game_id).map_err(SaveError::Invalid)?;
        Ok(Self::at(env.data_dir()?.join(game_id)))
    }

    /// The folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder holding `user`'s slots.
    pub fn saves(&self, user: u32) -> PathBuf {
        self.root.join("saves").join(user.to_string())
    }
}
