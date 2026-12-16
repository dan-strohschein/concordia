//! A slot file: a versioned canonical RON document wrapping the script's payload. Text payloads
//! (JSON, RON, text) are kept as a string so the file stays readable; bytes are base64.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use concordia_reflect::Reflect;
use concordia_script_protocol::save::{SaveData, SaveFormat};
use serde::{Deserialize, Serialize};

/// The slot file format version this engine writes and reads.
pub const SAVE_VERSION: u32 = 1;

/// A slot file's contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "SaveDocument")]
pub struct SaveDocument {
    /// Format version ([`SAVE_VERSION`]).
    pub version: u32,
    /// How `data` holds the payload.
    pub format: SaveFormat,
    /// The payload: text as is, bytes as base64.
    pub data: String,
}

/// `data` as a slot file's text (its payload is checked first).
pub fn encode_save(data: &SaveData) -> Result<String, String> {
    data.check()?;
    let text = match data.as_text() {
        Some(text) => text.to_owned(),
        None => STANDARD.encode(&data.bytes),
    };
    let document = SaveDocument {
        version: SAVE_VERSION,
        format: data.format,
        data: text,
    };
    concordia_scene::write_document(&document).map_err(|e| e.to_string())
}

/// A slot file's text as its payload.
pub fn decode_save(text: &str) -> Result<SaveData, String> {
    let document: SaveDocument = concordia_scene::read_document(text).map_err(|e| e.to_string())?;
    if document.version == 0 || document.version > SAVE_VERSION {
        return Err(format!(
            "save version {} (this engine reads 1 to {SAVE_VERSION})",
            document.version
        ));
    }
    let bytes = match document.format {
        SaveFormat::Bytes => STANDARD
            .decode(document.data.as_bytes())
            .map_err(|e| format!("bytes: {e}"))?,
        _ => document.data.into_bytes(),
    };
    let data = SaveData {
        format: document.format,
        bytes,
    };
    data.check()?;
    Ok(data)
}
