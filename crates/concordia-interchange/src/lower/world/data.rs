//! Data documents (D7) → `<dest>/data/<name>.data.ron`, typed by their script class: plain
//! project files (no importer), read with `read_data_doc`.

use std::collections::BTreeMap;

use concordia_assets::{DATA_DOC_VERSION, DataDoc, DataObject, DataValue, write_data_doc};

use super::super::ctx::{Ctx, entry, source};
use super::super::names::unique_slugs;
use super::super::{PlannedContent, PlannedFile};
use crate::model::{IxDataDoc, IxDataValue};
use crate::report::{ReportCategory, Severity};

/// Every data document.
pub(crate) fn data_docs(docs: &[IxDataDoc], ctx: &mut Ctx<'_>) -> Vec<PlannedFile> {
    let names = unique_slugs(docs.iter().map(|d| d.name.as_str()));
    let mut out = Vec::new();
    for (d, name) in docs.iter().zip(names) {
        let doc = DataDoc {
            version: DATA_DOC_VERSION,
            r#type: d.type_name.clone(),
            source: Some(d.id.as_str().to_owned()),
            fields: fields(&d.fields),
        };
        match write_data_doc(&doc) {
            Ok(text) => out.push(PlannedFile {
                path: format!("{}/data/{name}.data.ron", ctx.opts.dest),
                content: PlannedContent::Text(text),
                asset: None,
                origin: Some(d.id.as_str().to_owned()),
            }),
            Err(e) => {
                ctx.report(entry(
                    Severity::Blocked,
                    ReportCategory::Data,
                    source("", d.id.as_str(), ""),
                    "data",
                    format!("the data document is invalid ({e}); it is not written"),
                ));
            }
        }
    }
    out
}

fn fields(f: &BTreeMap<String, IxDataValue>) -> BTreeMap<String, DataValue> {
    f.iter().map(|(k, v)| (k.clone(), value(v))).collect()
}

fn value(v: &IxDataValue) -> DataValue {
    match v {
        IxDataValue::Nil => DataValue::Nil,
        IxDataValue::Bool(b) => DataValue::Bool(*b),
        IxDataValue::Int(i) => DataValue::Int(*i),
        IxDataValue::Float(f) => DataValue::Float(*f),
        IxDataValue::Text(s) => DataValue::Text(s.clone()),
        IxDataValue::Bytes(b) => DataValue::Bytes(b.clone()),
        IxDataValue::List(l) => DataValue::List(l.iter().map(value).collect()),
        IxDataValue::Map(m) => DataValue::Map(fields(m)),
        IxDataValue::Object {
            type_name,
            fields: f,
        } => DataValue::Object(DataObject {
            r#type: type_name.clone(),
            fields: fields(f),
        }),
        IxDataValue::File(p) => DataValue::File(p.clone()),
    }
}
