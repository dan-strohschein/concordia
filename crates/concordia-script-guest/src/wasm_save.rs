//! Save commands out through the gameplay world's `save` imports (M21 21.26), after the run
//! recorded them.

use concordia_script_protocol::save::{SaveData, SaveFormat, SaveOp};

use crate::wasm::bindings::concordia::game::save as w;

/// Sends `op`.
pub(crate) fn send(op: SaveOp) -> Result<(), String> {
    match op {
        SaveOp::Write { slot, user, data } => w::write(&slot, user, &save_data(data)),
        SaveOp::Delete { slot, user } => w::delete(&slot, user),
        SaveOp::WriteSettings(settings) => {
            let json = serde_json::to_string(&settings).map_err(|e| format!("settings: {e}"))?;
            w::write_settings(&json)
        }
    }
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
