//! M21 21.34: the SDK exports the engine's input types (the script protocol's, which
//! `concordia-input` re-exports), so a translated `_unhandled_input` reads its `InputListener`
//! with `ctx.read` and queries the events with Godot's calls, with no hand-mirrored wire types;
//! and it exports data documents, decoded into the struct a module names.

use concordia_core::id::{DeterministicIdGen, IdSource};
use concordia_reflect::Reflect;
use concordia_reflect::wire::ColumnWriter;
use concordia_script_guest::protocol::{Batch, Column, TickContext};
use concordia_script_guest::{
    ActionEvent, ActionValue, ConsumeRule, DataDoc, DataValue, InputEvent, InputListener,
    InputMessage, KeyCode, ListenerStage, MouseButton, RunCtx, TriggerEvent,
};

fn listener() -> InputListener {
    InputListener {
        stage: ListenerStage::Gameplay,
        priority: 5,
        actions: vec!["jump".into()],
        consume: vec![ConsumeRule::Action("jump".into())],
        events: vec![
            InputMessage::Device {
                event: InputEvent::Key {
                    key: KeyCode::Space,
                    pressed: true,
                    echo: false,
                },
                actions: vec!["jump".into()],
            },
            InputMessage::Device {
                event: InputEvent::MouseButton {
                    button: MouseButton::Left,
                    pressed: false,
                },
                actions: Vec::new(),
            },
            InputMessage::Action(ActionEvent {
                action: "jump".into(),
                trigger: TriggerEvent::Started,
                value: ActionValue::Button(true),
            }),
        ],
        ..InputListener::default()
    }
}

/// A one-row batch carrying `value`'s column.
fn batch_with<T: Reflect + serde::Serialize>(value: &T) -> Batch {
    let info = T::type_info();
    let mut writer = ColumnWriter::new(info, 1).unwrap();
    writer.write(0, value).unwrap();
    Batch {
        ids: vec![DeterministicIdGen::new(1).next_id().unwrap()],
        columns: vec![Column {
            name: info.name.into(),
            data: writer.finish().unwrap().into_bytes(),
        }],
        ..Batch::default()
    }
}

#[test]
fn a_module_reads_its_listeners_events_with_godots_queries() {
    assert_eq!(InputListener::type_info().name, "InputListener");
    let batch = batch_with(&listener());
    let mut sink = |_: &str| {};
    let ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let read: Vec<InputListener> = ctx.read().unwrap();
    assert_eq!(read, [listener()]);
    let events = &read[0].events;
    assert!(events[0].is_action_pressed("jump"));
    assert!(!events[0].is_action_released("jump"));
    assert_eq!(events[1].pressed(), Some(false));
    assert!(events[1].is_pointer() && !events[1].is_key());
    assert_eq!(events[0].as_text(), "Space");
    assert_eq!(
        read[0].triggers_of("jump").collect::<Vec<_>>(),
        [TriggerEvent::Started]
    );
    assert!(read[0].consumes(&events[0]) && read[0].consumes(&events[2]));
    assert!(!read[0].consumes(&events[1]));
}

#[test]
fn input_types_keep_their_json_shape() {
    let json = serde_json::to_value(listener()).unwrap();
    assert_eq!(json["events"][0]["Device"]["event"]["Key"]["key"], "Space");
    let back: InputListener = serde_json::from_value(json).unwrap();
    assert_eq!(back, listener());
}

#[test]
fn data_documents_decode_into_the_struct_a_module_names() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Loot {
        weight: f64,
        items: Vec<String>,
        best: Item,
        icon: String,
        missing: Option<i64>,
    }
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Item {
        name: String,
    }
    let doc = DataDoc {
        version: 1,
        r#type: "LootTable".into(),
        source: Some("godot:res://data/loot.tres".into()),
        fields: [
            ("weight".to_owned(), DataValue::Float(0.5)),
            (
                "items".to_owned(),
                DataValue::List(vec![DataValue::Text("gem".into())]),
            ),
            (
                "best".to_owned(),
                DataValue::Object(concordia_script_guest::DataObject {
                    r#type: "Item".into(),
                    fields: [("name".to_owned(), DataValue::Text("gem".into()))].into(),
                }),
            ),
            ("icon".to_owned(), DataValue::File("icons/gem.png".into())),
            ("missing".to_owned(), DataValue::Nil),
        ]
        .into(),
    };
    doc.validate().unwrap();
    let loot: Loot = doc.decode().unwrap();
    assert_eq!(
        loot,
        Loot {
            weight: 0.5,
            items: vec!["gem".into()],
            best: Item { name: "gem".into() },
            icon: "icons/gem.png".into(),
            missing: None,
        }
    );
    assert!(
        doc.decode::<Item>().is_err(),
        "a field it lacks is an error"
    );
    let json = serde_json::to_string(&doc).unwrap();
    assert_eq!(
        serde_json::from_str::<DataDoc>(&json).unwrap(),
        doc,
        "the wire form"
    );
}
