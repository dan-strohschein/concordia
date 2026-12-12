//! Save commands in the native run envelope (M21 21.26): command tag 7, then the op's tag and its
//! fields. Settings cross as JSON.

use super::{Reader, Writer, invalid};
use crate::ProtocolError;
use crate::save::{SaveData, SaveFormat, SaveOp, UserSettings};

impl Writer {
    pub(super) fn save(&mut self, op: &SaveOp) {
        match op {
            SaveOp::Write { slot, user, data } => {
                self.u8(0);
                self.str(slot);
                self.u32(*user);
                self.u8(format_tag(data.format));
                self.bytes(&data.bytes);
            }
            SaveOp::Delete { slot, user } => {
                self.u8(1);
                self.str(slot);
                self.u32(*user);
            }
            SaveOp::WriteSettings(settings) => {
                self.u8(2);
                self.settings(settings);
            }
        }
    }

    /// Settings as JSON (they always serialize: string keys; a non-finite float becomes null and
    /// fails the host's check). Also `ApplySettings` (M21 21.33).
    pub(super) fn settings(&mut self, settings: &UserSettings) {
        self.str(&serde_json::to_string(settings).unwrap_or_default());
    }
}

fn format_tag(format: SaveFormat) -> u8 {
    match format {
        SaveFormat::Json => 0,
        SaveFormat::Ron => 1,
        SaveFormat::Text => 2,
        SaveFormat::Bytes => 3,
    }
}

impl Reader<'_> {
    pub(super) fn save(&mut self) -> Result<SaveOp, ProtocolError> {
        Ok(match self.u8()? {
            0 => SaveOp::Write {
                slot: self.string()?,
                user: self.u32()?,
                data: SaveData {
                    format: self.save_format()?,
                    bytes: self.bytes()?,
                },
            },
            1 => SaveOp::Delete {
                slot: self.string()?,
                user: self.u32()?,
            },
            2 => SaveOp::WriteSettings(self.settings()?),
            tag => return Err(invalid(format!("unknown save op tag {tag}"))),
        })
    }

    /// Settings written by [`Writer::settings`].
    pub(super) fn settings(&mut self) -> Result<Box<UserSettings>, ProtocolError> {
        let json = self.string()?;
        serde_json::from_str(&json).map_err(|e| invalid(format!("settings: {e}")))
    }

    fn save_format(&mut self) -> Result<SaveFormat, ProtocolError> {
        Ok(match self.u8()? {
            0 => SaveFormat::Json,
            1 => SaveFormat::Ron,
            2 => SaveFormat::Text,
            3 => SaveFormat::Bytes,
            tag => return Err(invalid(format!("unknown save format tag {tag}"))),
        })
    }
}
