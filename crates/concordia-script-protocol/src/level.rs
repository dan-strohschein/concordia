//! Levels (M21 21.35, ADR-0450): what a run reads about the play world's level and the level
//! changes it asks for. Unreal's `UGameplayStatics::OpenLevel` with its travel URL options
//! (`?key=value`, read with `ParseOption`, `HasOption` and `GetIntOption`) and
//! `LoadStreamLevel`/`UnloadStreamLevel`; Godot's `SceneTree.change_scene_to_file`,
//! `change_scene_to_packed` and `reload_current_scene`.

use serde::{Deserialize, Serialize};

/// Longest options string a travel may carry, in bytes.
pub const OPTIONS_MAX: usize = 4096;

/// The level a run sees, as the tick began.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LevelInfo {
    /// The project-relative scene the level was loaded from.
    pub scene: String,
    /// The travel URL options it was opened with (`?difficulty=hard?coop`).
    pub options: String,
    /// Travels this play session has made (0 in the first level).
    pub travels: u32,
    /// The tick the level was entered on (its first tick: Unreal's `PostLoadMapWithWorld`).
    pub entered_tick: u64,
    /// A travel asked for and not made yet (Unreal's `PreLoadMap`; a loading screen's cue).
    pub loading: Option<String>,
    /// Streamed scenes, in load order.
    pub streamed: Vec<String>,
}

impl LevelInfo {
    /// Option `key`'s value: `Some("")` for a bare `?key`, `None` when absent
    /// (`UGameplayStatics::ParseOption`; keys match without regard to case, as Unreal's).
    pub fn option(&self, key: &str) -> Option<&str> {
        options(&self.options)
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    /// Whether option `key` is present (`HasOption`).
    pub fn has_option(&self, key: &str) -> bool {
        self.option(key).is_some()
    }

    /// Option `key` as an integer, or `default` when absent or not a number (`GetIntOption`).
    pub fn int_option(&self, key: &str, default: i64) -> i64 {
        self.option(key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(default)
    }

    /// Whether `tick` is the level's first tick.
    pub fn is_first_tick(&self, tick: u64) -> bool {
        tick == self.entered_tick
    }
}

/// The `key=value` pairs of a travel URL's options, in order (`?a=1?b` → `(a, 1)`, `(b, "")`).
pub fn options(url: &str) -> impl Iterator<Item = (&str, &str)> {
    url.split('?')
        .filter(|part| !part.is_empty())
        .map(|part| part.split_once('=').unwrap_or((part, "")))
}

/// Checks a travel target: empty (the current level) or a project-relative `.scene.ron` path
/// without `..`, `\` or a leading `/`.
pub fn check_scene(scene: &str) -> Result<(), String> {
    if scene.is_empty() {
        return Ok(());
    }
    check_stream_scene(scene)
}

/// Checks a streamed scene: a project-relative `.scene.ron` path without `..`, `\` or a leading
/// `/`.
pub fn check_stream_scene(scene: &str) -> Result<(), String> {
    let escapes = scene.starts_with('/')
        || scene.contains('\\')
        || scene
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..");
    if escapes || !scene.ends_with(".scene.ron") || scene.len() == ".scene.ron".len() {
        return Err(format!(
            "{scene:?} must be a project-relative .scene.ron path without .. (e.g. \"scenes/level2.scene.ron\")"
        ));
    }
    Ok(())
}

/// Checks travel options: at most [`OPTIONS_MAX`] bytes, without control characters.
pub fn check_options(options: &str) -> Result<(), String> {
    if options.len() > OPTIONS_MAX {
        return Err(format!(
            "options are {} bytes; at most {OPTIONS_MAX}",
            options.len()
        ));
    }
    if options.chars().any(char::is_control) {
        return Err("options may not hold control characters".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(options: &str) -> LevelInfo {
        LevelInfo {
            options: options.into(),
            entered_tick: 4,
            ..LevelInfo::default()
        }
    }

    #[test]
    fn options_parse_like_unreal_travel_urls() {
        let l = level("?difficulty=hard?coop?Lives=3?name=a=b");
        assert_eq!(l.option("difficulty"), Some("hard"));
        assert_eq!(l.option("DIFFICULTY"), Some("hard"), "keys ignore case");
        assert_eq!(l.option("coop"), Some(""), "a bare key is present");
        assert!(l.has_option("coop"));
        assert!(!l.has_option("missing"));
        assert_eq!(l.int_option("lives", 1), 3);
        assert_eq!(l.int_option("difficulty", 1), 1, "not a number");
        assert_eq!(l.int_option("missing", -2), -2);
        assert_eq!(l.option("name"), Some("a=b"), "split at the first =");
        assert_eq!(level("").option("x"), None);
        assert_eq!(options("??a=1?").collect::<Vec<_>>(), [("a", "1")]);
        assert!(l.is_first_tick(4));
        assert!(!l.is_first_tick(5));
    }

    #[test]
    fn scenes_and_options_are_checked() {
        assert!(check_scene("").is_ok(), "empty: the current level");
        assert!(check_scene("scenes/b.scene.ron").is_ok());
        assert!(check_stream_scene("").is_err(), "a stream needs a scene");
        for bad in [
            "../b.scene.ron",
            "/abs/b.scene.ron",
            "scenes\\b.scene.ron",
            "scenes//b.scene.ron",
            "scenes/./b.scene.ron",
            "scenes/b.ron",
            ".scene.ron",
        ] {
            assert!(check_scene(bad).is_err(), "{bad}");
        }
        assert!(check_options("?a=1").is_ok());
        assert!(check_options(&"x".repeat(OPTIONS_MAX)).is_ok());
        assert!(check_options(&"x".repeat(OPTIONS_MAX + 1)).is_err());
        assert!(check_options("?a=\n").is_err());
    }
}
