//! What the player opens: the game's project from its install folder, with `[saves]` in the
//! platform's per-user folder (`location = "user"`), the engine's state and the log beside them,
//! and the window the saved settings ask for.

use std::path::{Path, PathBuf};

use concordia_api::EngineConfig;
use concordia_platform::WindowDesc;
use concordia_runtime::{Playback, ProjectTools, ProjectWith, SaveLocation, SavesSection};
use concordia_save::{PlatformEnv, SaveStore, UserFolder};
use concordia_script_protocol::save::{UserSettings, WindowMode};

use crate::PlayerError;

/// The log file, relative to the per-user folder.
pub const LOG_FILE: &str = "logs/player.log";

/// The engine's own state (scene journals, native module copies), relative to the per-user
/// folder.
pub const STATE_DIR: &str = "engine";

/// What the player adds to the play-time modules: nothing yet. The cooked pack's asset source
/// goes in [`ProjectTools::extend_assets`] here (M19 19.3/19.4's integration), so assets come
/// from the pack and never from an importer.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayerTools;

impl ProjectTools for PlayerTools {}

/// A project as the player plays it.
pub type PlayerProject = ProjectWith<PlayerTools>;

/// A game ready to play: its project, per-user folder and saved settings.
#[derive(Debug, Clone)]
pub struct Launch {
    /// The project, its `[saves]` and engine state in the per-user folder.
    pub project: PlayerProject,
    /// The game's per-user folder.
    pub user: UserFolder,
    /// The player's saved settings (defaults when there are none).
    pub settings: UserSettings,
}

impl Launch {
    /// Opens the game installed at `install` (for now a project folder), with its per-user
    /// folder resolved from `env`.
    pub fn prepare(install: &Path, env: &PlatformEnv) -> Result<Self, PlayerError> {
        let mut project = PlayerProject::load(install)?;
        let saves = project.manifest.saves.clone().unwrap_or_default();
        let user = project.user_folder_in(
            &SavesSection {
                location: SaveLocation::User,
                ..saves
            },
            env,
        )?;
        if let Some(saves) = &mut project.manifest.saves {
            saves.location = SaveLocation::User;
        }
        let project = project
            .with_user_folder(user.clone())
            .with_state_dir(user.root().join(STATE_DIR));
        let settings = SaveStore::new(user.clone()).read_settings()?;
        Ok(Self {
            project,
            user,
            settings,
        })
    }

    /// The engine's settings, with audio as `playback` wants (a window plays on the device).
    pub fn engine_config(&self, playback: Playback) -> Result<EngineConfig, PlayerError> {
        Ok(self.project.engine_config_for(playback)?)
    }

    /// The window: the manifest's, as the saved settings change it.
    pub fn window(&self) -> WindowDesc {
        window_for(&self.project.manifest.window, &self.settings)
    }

    /// The log file in the per-user folder.
    pub fn log_file(&self) -> PathBuf {
        self.user.root().join(LOG_FILE)
    }

    /// The scene the game opens with (`[scene] main`).
    pub fn scene(&self) -> Option<String> {
        self.project.manifest.scene.main.clone()
    }
}

/// `window` with the saved window mode and resolution applied: either fullscreen mode opens
/// borderless fullscreen (exclusive fullscreen isn't built), and a resolution of `[0, 0]` keeps
/// the manifest's size.
pub fn window_for(window: &WindowDesc, settings: &UserSettings) -> WindowDesc {
    let mut window = window.clone();
    window.fullscreen |= settings.window_mode != WindowMode::Windowed;
    if let [Some(width), Some(height)] = settings.resolution.map(std::num::NonZeroU32::new) {
        (window.width, window.height) = (width, height);
    }
    window
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saved settings change the manifest's window: fullscreen modes, and a non-zero resolution.
    #[test]
    fn saved_settings_shape_the_window() {
        let base = WindowDesc::default();
        let same = window_for(&base, &UserSettings::default());
        assert_eq!(same, base);
        let settings = UserSettings {
            window_mode: WindowMode::WindowedFullscreen,
            resolution: [1920, 1080],
            ..UserSettings::default()
        };
        let changed = window_for(&base, &settings);
        assert!(changed.fullscreen);
        assert_eq!((changed.width.get(), changed.height.get()), (1920, 1080));
        let half = UserSettings {
            resolution: [1920, 0],
            ..UserSettings::default()
        };
        assert_eq!(window_for(&base, &half).width, base.width);
    }
}
