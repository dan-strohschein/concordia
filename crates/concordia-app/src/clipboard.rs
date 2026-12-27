//! The OS clipboard for windowed play (M2 phase 2.7b.3), behind `concordia_runtime::Clipboard`
//! (the runtime links no OS clipboard, M19 19.1a).

use concordia_runtime::Clipboard;

/// The OS clipboard (arboard), opened on first use; a failure is warned about once and the
/// clipboard reads as empty.
#[derive(Default)]
pub struct OsClipboard {
    board: Option<arboard::Clipboard>,
    failed: bool,
}

impl OsClipboard {
    fn board(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.board.is_none() && !self.failed {
            match arboard::Clipboard::new() {
                Ok(board) => self.board = Some(board),
                Err(e) => {
                    self.failed = true;
                    tracing::warn!(target: "concordia::app", error = %e, "no OS clipboard; copy and paste stay inside the game");
                }
            }
        }
        self.board.as_mut()
    }
}

impl Clipboard for OsClipboard {
    fn get(&mut self) -> Option<String> {
        self.board()?.get_text().ok().filter(|t| !t.is_empty())
    }

    fn set(&mut self, text: &str) {
        if let Some(board) = self.board()
            && let Err(e) = board.set_text(text.to_owned())
        {
            tracing::warn!(target: "concordia::app", error = %e, "couldn't write the OS clipboard");
        }
    }
}
