//! `.data.ron`: typed data documents (imported script-class resources: balance tables, level
//! data, item lists), read and written canonically. The types live in the script protocol so
//! scripts read the same documents (M21 21.34).

pub use concordia_script_protocol::data::{
    DATA_DOC_VERSION, DataDoc, DataDocError, DataObject, DataValue,
};

/// Reads and validates `.data.ron` text.
pub fn read_data_doc(text: &str) -> Result<DataDoc, DataDocError> {
    let doc = concordia_scene::read_document::<DataDoc>(text)
        .map_err(|e| DataDocError::Read(e.to_string()))?;
    doc.validate()?;
    Ok(doc)
}

/// Writes a data document as canonical `.data.ron` text.
pub fn write_data_doc(doc: &DataDoc) -> Result<String, DataDocError> {
    doc.validate()?;
    concordia_scene::write_document(doc).map_err(|e| DataDocError::Read(e.to_string()))
}
