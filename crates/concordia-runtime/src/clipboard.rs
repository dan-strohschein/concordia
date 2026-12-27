//! The clipboard windowed play uses (M2 phase 2.7b.3): pastes read it, the UI's copies
//! (`ui.clipboard`) are written to it. Behind a trait, so play links no OS clipboard (M19 19.1a)
//! and can be tested without one.

/// A clipboard the player reads and writes.
pub trait Clipboard: Send {
    /// Its text, if it holds any.
    fn get(&mut self) -> Option<String>;
    /// Replaces its text.
    fn set(&mut self, text: &str);
}

/// No OS clipboard: pastes fall back to the game's own copies and copies stay inside the game
/// (the play-time default; `concordia-app`'s `OsClipboard` is the OS one).
#[derive(Debug, Default, Clone, Copy)]
pub struct NoClipboard;

impl Clipboard for NoClipboard {
    fn get(&mut self) -> Option<String> {
        None
    }

    fn set(&mut self, _text: &str) {}
}

/// `text` cut to at most `max` bytes on a character boundary.
pub(crate) fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
