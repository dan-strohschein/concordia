//! Typed RON documents beyond scenes: input maps, materials, sidecars (M1 phase 1.1).

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use concordia_scene::{SceneError, read_document, write_document};
use serde::{Deserialize, Serialize};

/// Movement mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
enum Mode {
    /// Fast.
    Fast,
    /// Slow by a factor.
    Slow {
        /// Slowdown.
        factor: f32,
    },
}

/// A test document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
struct Doc {
    /// Name.
    name: String,
    /// Speed.
    speed: f32,
    /// Modes by key.
    modes: BTreeMap<String, Mode>,
    /// Tags.
    tags: Vec<String>,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

fn doc() -> Doc {
    Doc {
        name: "walk".into(),
        speed: 1.5,
        modes: BTreeMap::from([
            ("a".to_owned(), Mode::Fast),
            ("b".to_owned(), Mode::Slow { factor: 0.5 }),
        ]),
        tags: vec!["x".into(), "y".into()],
        note: None,
    }
}

#[test]
fn document_round_trips_and_is_canonical() {
    let text = write_document(&doc()).unwrap();
    assert!(text.starts_with("Doc(\n"), "{text}");
    assert_eq!(read_document::<Doc>(&text).unwrap(), doc());
    let again = write_document(&read_document::<Doc>(&text).unwrap()).unwrap();
    assert_eq!(again, text);
}

#[test]
fn unnamed_root_is_accepted() {
    let text = r#"(name: "walk", speed: 1.5, modes: {"a": Fast, "b": Slow(factor: 0.5)}, tags: ["x", "y"])"#;
    assert_eq!(read_document::<Doc>(text).unwrap(), doc());
}

#[test]
fn unknown_field_reports_position_and_valid_fields() {
    let text = "Doc(\n    name: \"walk\",\n    sped: 1.0,\n)";
    let err = read_document::<Doc>(text).unwrap_err();
    let shown = err.to_string();
    assert!(shown.contains("sped"), "{shown}");
    match err {
        SceneError::InvalidValue { line, .. } | SceneError::Parse { line, .. } => {
            assert_eq!(line, 3, "{shown}")
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn wrong_type_names_the_pointer() {
    let text = r#"Doc(name: "walk", speed: "fast", modes: {}, tags: [])"#;
    let SceneError::InvalidValue { pointer, .. } = read_document::<Doc>(text).unwrap_err() else {
        panic!("expected InvalidValue");
    };
    assert_eq!(pointer, "/speed");
}

#[test]
fn non_finite_values_are_not_written() {
    let mut bad = doc();
    bad.speed = f32::NAN;
    assert!(matches!(
        write_document(&bad),
        Err(SceneError::NonFiniteValue { .. })
    ));
}

/// A document whose type has a dotted stable name (`ai.BehaviorTree`, M4 4.12b).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "t.Dotted")]
struct Dotted {
    /// A value.
    n: u32,
}

#[test]
fn documents_with_dotted_type_names_round_trip() {
    let text = write_document(&Dotted { n: 3 }).unwrap();
    assert!(text.starts_with("t.Dotted("), "{text}");
    assert_eq!(read_document::<Dotted>(&text).unwrap(), Dotted { n: 3 });
}

mod over {
    //! Writing a changed document over its own text (M23b 23b.3).

    use super::*;
    use concordia_scene::write_document_over;

    const HAND: &str = "// Walks about.\n\nDoc(\n    speed: 1.5, // brisk\n    name: \"walk\",\n    // How it may move.\n    modes: { \"b\": Slow(factor: 0.5), \"a\": Fast },\n    tags: [\"x\", \"y\"],\n)\n";

    /// Changes the hand-written text, checks that it reads back, and returns it.
    fn edited(text: &str, edit: impl FnOnce(&mut Doc)) -> String {
        let mut value = read_document::<Doc>(text).unwrap();
        edit(&mut value);
        let out = write_document_over(text, &value).unwrap();
        assert_eq!(read_document::<Doc>(&out).unwrap(), value, "{out}");
        out
    }

    #[test]
    fn nothing_changed_keeps_every_byte() {
        assert_eq!(edited(HAND, |_| {}), HAND);
    }

    #[test]
    fn a_changed_value_changes_only_itself() {
        let out = edited(HAND, |d| {
            d.speed = 2.0;
            d.modes.insert("b".into(), Mode::Slow { factor: 0.25 });
            d.tags[1] = "é \"z\"".into();
        });
        let expected = HAND
            .replace("1.5,", "2.0,")
            .replace("0.5", "0.25")
            .replace("\"y\"", "\"é \\\"z\\\"\"");
        assert_eq!(out, expected);
    }

    #[test]
    fn entries_come_and_go_on_one_line() {
        let add = |d: &mut Doc| {
            d.modes.insert("c".into(), Mode::Slow { factor: 1.0 });
        };
        let out = edited(HAND, add);
        assert_eq!(
            out,
            HAND.replace("\"a\": Fast", "\"a\": Fast, \"c\": Slow(factor: 1.0)")
        );
        let first = edited(HAND, |d| {
            d.modes.remove("b");
        });
        assert_eq!(first, HAND.replace("\"b\": Slow(factor: 0.5), ", ""));
        let last = edited(HAND, |d| {
            d.modes.remove("a");
        });
        assert_eq!(last, HAND.replace(", \"a\": Fast", ""));
        let none = edited(HAND, |d| d.modes.clear());
        assert!(none.contains("modes: {},\n"), "{none}");
        let again = edited(&none, add);
        assert!(
            again.contains("modes: { \"c\": Slow(factor: 1.0) },\n"),
            "{again}"
        );
    }

    #[test]
    fn entries_come_and_go_on_their_own_lines() {
        for (before, comma) in [("Fast, // quick\n", ","), ("Fast // quick\n", "")] {
            let lines = format!(
                "    modes: {{\n        // Half.\n        \"b\": Slow(factor: 0.5),\n        \"a\": {before}        // End.\n    }},\n"
            );
            let text = HAND.replace(
                "    modes: { \"b\": Slow(factor: 0.5), \"a\": Fast },\n",
                &lines,
            );
            let more = edited(&text, |d| {
                d.modes.insert("c".into(), Mode::Fast);
            });
            let expected = text.replace(before, "Fast, // quick\n        \"c\": Fast,\n");
            assert_eq!(more, expected, "comma {comma:?}");
            let less = edited(&text, |d| {
                d.modes.remove("a");
            });
            assert_eq!(less, text.replace(&format!("        \"a\": {before}"), ""));
        }
    }

    #[test]
    fn an_optional_value_is_written_as_the_file_writes_them() {
        let say = |d: &mut Doc| d.note = Some("new".into());
        let bare = edited(HAND, say);
        assert!(bare.ends_with("\n    note: \"new\",\n)\n"), "{bare}");
        let some = format!("// Some(x)\n{HAND}");
        assert!(edited(&some, say).contains("note: Some(\"new\")"));
    }

    #[test]
    fn text_it_cannot_read_is_written_afresh() {
        let fresh = write_document(&doc()).unwrap();
        assert_eq!(write_document_over("Doc(oops", &doc()).unwrap(), fresh);
        let bad = Doc {
            speed: f32::NAN,
            ..doc()
        };
        assert!(write_document_over(HAND, &bad).is_err());
    }
}
