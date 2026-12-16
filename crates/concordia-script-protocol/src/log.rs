//! Log severity (M21 21.33): Unreal's `UE_LOG` verbosities, Godot's `push_error` /
//! `push_warning` / `print`. Lines keep crossing every binding as plain strings (the WIT `host.log`
//! import, the native ABI's log callback, the run envelope), so no binding changes: a level other
//! than [`LogLevel::Info`] is an in-band prefix, [`MARK`] then the level's letter, that
//! [`decode`] strips. An older host shows the prefix verbatim; an unprefixed line is `Info`.

use serde::{Deserialize, Serialize};

/// Starts a line that carries a level (a control character no log text starts with).
pub const MARK: char = '\u{1}';

/// How severe a script log line is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum LogLevel {
    /// A script error (Unreal's `Error`, Godot's `push_error`): an oracle suite fails on one.
    Error,
    /// A warning (Unreal's `Warning`, Godot's `push_warning`).
    Warning,
    /// Ordinary output (Unreal's `Log` / `Display`, Godot's `print`).
    #[default]
    Info,
    /// Detail (Unreal's `Verbose`, Godot's `print_verbose`).
    Verbose,
    /// Fine detail (Unreal's `VeryVerbose`).
    VeryVerbose,
}

impl LogLevel {
    /// The letter after [`MARK`] (`None` for `Info`, which is unprefixed).
    fn letter(self) -> Option<char> {
        match self {
            Self::Error => Some('E'),
            Self::Warning => Some('W'),
            Self::Info => None,
            Self::Verbose => Some('V'),
            Self::VeryVerbose => Some('T'),
        }
    }

    fn of_letter(letter: char) -> Option<Self> {
        match letter {
            'E' => Some(Self::Error),
            'W' => Some(Self::Warning),
            'I' => Some(Self::Info),
            'V' => Some(Self::Verbose),
            'T' => Some(Self::VeryVerbose),
            _ => None,
        }
    }
}

/// `message` as one line at `level`, ready for any binding's log call.
pub fn encode(level: LogLevel, message: &str) -> String {
    match level.letter() {
        Some(letter) => format!("{MARK}{letter}{message}"),
        None => message.to_owned(),
    }
}

/// A logged line's level and text; a line without a known prefix is `Info`, unchanged.
pub fn decode(line: &str) -> (LogLevel, &str) {
    let mut chars = line.chars();
    if chars.next() != Some(MARK) {
        return (LogLevel::Info, line);
    }
    match chars.next().and_then(LogLevel::of_letter) {
        Some(level) => (level, &line[MARK.len_utf8() + 1..]),
        None => (LogLevel::Info, line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_round_trips() {
        for level in [
            LogLevel::Error,
            LogLevel::Warning,
            LogLevel::Info,
            LogLevel::Verbose,
            LogLevel::VeryVerbose,
        ] {
            assert_eq!(decode(&encode(level, "hit: ü")), (level, "hit: ü"));
        }
    }

    #[test]
    fn plain_and_unknown_lines_are_info_unchanged() {
        assert_eq!(decode("plain"), (LogLevel::Info, "plain"));
        assert_eq!(encode(LogLevel::Info, "plain"), "plain");
        assert_eq!(decode(""), (LogLevel::Info, ""));
        assert_eq!(decode("\u{1}"), (LogLevel::Info, "\u{1}"));
        assert_eq!(decode("\u{1}Zx"), (LogLevel::Info, "\u{1}Zx"));
    }
}
