//! Save commands out through the gameplay world's `save` imports (M21 21.26), after the run
//! recorded them.

use concordia_script_protocol::report::ReportOp;
use concordia_script_protocol::save::{SaveData, SaveFormat, SaveOp, UserSettings};

use crate::wasm::bindings::concordia::game::save as w;

/// Sends `op`.
pub(crate) fn send(op: SaveOp) -> Result<(), String> {
    match op {
        SaveOp::Write { slot, user, data } => w::write(&slot, user, &save_data(data)),
        SaveOp::Delete { slot, user } => w::delete(&slot, user),
        SaveOp::WriteSettings(settings) => w::write_settings(&settings_json(&settings)?),
        SaveOp::Report(report) => send_report(report),
    }
}

/// Sends a report write (M21 21.58).
fn send_report(op: ReportOp) -> Result<(), String> {
    match op {
        ReportOp::MakeDir { path } => w::report_dir(&path),
        ReportOp::Write { path, bytes } => w::report_write(&path, &bytes),
        ReportOp::Copy { from, to } => w::report_copy(&from, &to),
        ReportOp::Capture { path } => w::report_capture(&path),
    }
}

/// Sends settings to put into effect (M21 21.33).
pub(crate) fn apply_settings(settings: &UserSettings) -> Result<(), String> {
    w::apply_settings(&settings_json(settings)?)
}

fn settings_json(settings: &UserSettings) -> Result<String, String> {
    serde_json::to_string(settings).map_err(|e| format!("settings: {e}"))
}

fn save_data(d: SaveData) -> w::SaveData {
    w::SaveData {
        format: match d.format {
            SaveFormat::Json => w::SaveFormat::Json,
            SaveFormat::Ron => w::SaveFormat::Ron,
            SaveFormat::Text => w::SaveFormat::Text,
            SaveFormat::Bytes => w::SaveFormat::Bytes,
        },
        bytes: d.bytes,
    }
}
