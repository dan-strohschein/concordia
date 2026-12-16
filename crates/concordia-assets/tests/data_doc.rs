//! `.data.ron` typed data documents (M5 5.6): canonical round trips and validation that names
//! the field at fault.

use std::collections::BTreeMap;

use concordia_assets::{
    DATA_DOC_VERSION, DataDoc, DataDocError, DataObject, DataValue, read_data_doc, write_data_doc,
};

fn doc(fields: Vec<(&str, DataValue)>) -> DataDoc {
    DataDoc {
        version: DATA_DOC_VERSION,
        r#type: "LootTable".into(),
        source: None,
        fields: fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    }
}

#[test]
fn data_docs_round_trip_canonically() {
    let nested = DataObject {
        r#type: "Item".into(),
        fields: BTreeMap::from([("weight".to_owned(), DataValue::Int(5))]),
    };
    let d = doc(vec![
        ("grid", DataValue::Bytes("AAEC".into())),
        (
            "items",
            DataValue::List(vec![DataValue::Text("gem".into())]),
        ),
        ("best", DataValue::Object(nested)),
        ("icon", DataValue::File("textures/gem.png".into())),
        ("chance", DataValue::Float(0.25)),
        ("none", DataValue::Nil),
    ]);
    let text = write_data_doc(&d).unwrap();
    assert!(text.contains("type: \"LootTable\""), "{text}");
    let back = read_data_doc(&text).unwrap();
    assert_eq!(back, d);
    assert_eq!(write_data_doc(&back).unwrap(), text, "canonical");
}

#[test]
fn invalid_data_docs_name_the_field() {
    let at = |d: DataDoc| match d.validate() {
        Err(DataDocError::Field { at, .. }) => at,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        at(doc(vec![("grid", DataValue::Bytes("*".into()))])),
        "fields/grid"
    );
    assert_eq!(
        at(doc(vec![(
            "x",
            DataValue::List(vec![DataValue::Float(f64::NAN)])
        )])),
        "fields/x/0"
    );
    let blank = DataValue::Object(DataObject {
        r#type: " ".into(),
        fields: BTreeMap::new(),
    });
    assert_eq!(at(doc(vec![("o", blank)])), "fields/o/type");
    assert_eq!(
        at(doc(vec![("icon", DataValue::File(" ".into()))])),
        "fields/icon"
    );
    assert_eq!(
        at(doc(vec![("inf", DataValue::Float(f64::INFINITY))])),
        "fields/inf"
    );
    let map = BTreeMap::from([("bad".to_owned(), DataValue::Float(f64::NEG_INFINITY))]);
    assert_eq!(at(doc(vec![("m", DataValue::Map(map))])), "fields/m/bad");
    let inner = DataValue::Object(DataObject {
        r#type: "Item".into(),
        fields: BTreeMap::from([("w".to_owned(), DataValue::Float(f64::NAN))]),
    });
    assert_eq!(at(doc(vec![("o", inner)])), "fields/o/fields/w");
    let mut d = doc(Vec::new());
    d.r#type = String::new();
    assert_eq!(at(d), "type");
    let mut d = doc(Vec::new());
    d.version = 2;
    assert_eq!(at(d), "version");
    assert!(matches!(
        read_data_doc("DataDoc(version: 1)"),
        Err(DataDocError::Read(_))
    ));
}
