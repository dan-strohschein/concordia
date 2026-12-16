//! Save commands in the native run envelope (M21 21.26): command tag 7, then the op's tag and its
//! fields. Settings cross as JSON.

use super::{Reader, Writer, invalid};
use crate::ProtocolError;
use crate::report::ReportOp;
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
            SaveOp::Report(report) => {
                self.u8(3);
                self.report(report);
            }
        }
    }

    /// A report write (M21 21.58): its tag, then its paths and bytes.
    fn report(&mut self, op: &ReportOp) {
        match op {
            ReportOp::MakeDir { path } => {
                self.u8(0);
                self.str(path);
            }
            ReportOp::Write { path, bytes } => {
                self.u8(1);
                self.str(path);
                self.bytes(bytes);
            }
            ReportOp::Copy { from, to } => {
                self.u8(2);
                self.str(from);
                self.str(to);
            }
            ReportOp::Capture { path } => {
                self.u8(3);
                self.str(path);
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
            3 => SaveOp::Report(self.report()?),
            tag => return Err(invalid(format!("unknown save op tag {tag}"))),
        })
    }

    fn report(&mut self) -> Result<ReportOp, ProtocolError> {
        Ok(match self.u8()? {
            0 => ReportOp::MakeDir {
                path: self.string()?,
            },
            1 => ReportOp::Write {
                path: self.string()?,
                bytes: self.bytes()?,
            },
            2 => ReportOp::Copy {
                from: self.string()?,
                to: self.string()?,
            },
            3 => ReportOp::Capture {
                path: self.string()?,
            },
            tag => return Err(invalid(format!("unknown report op tag {tag}"))),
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
