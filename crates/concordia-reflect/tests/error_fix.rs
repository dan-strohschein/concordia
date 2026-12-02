//! `ReflectError::{path, problem, fix}`: a located problem and its likely fix.

use concordia_reflect::ReflectError;

#[test]
fn each_error_names_its_path_problem_and_fix() {
    let range = ReflectError::OutOfRange {
        pointer: "/hp".into(),
        value: 5.0,
        min: 0.0,
        max: 1.0,
    };
    assert_eq!(range.path(), "/hp");
    assert_eq!(range.problem(), "5 is outside [0, 1]");
    assert_eq!(range.fix().as_deref(), Some("use a value from 0 to 1"));

    let missing = ReflectError::MissingField {
        pointer: "/a~1b".into(),
        field: "hp".into(),
    };
    assert_eq!(missing.path(), "/a~1b/hp");
    assert_eq!(missing.fix().as_deref(), Some("add `hp: ..`"));

    let near = ReflectError::UnknownField {
        pointer: String::new(),
        field: "armr".into(),
        expected: vec!["mana", "armor"],
    };
    assert_eq!(near.path(), "/armr");
    assert_eq!(near.fix().as_deref(), Some("did you mean `armor`?"));

    let far = ReflectError::UnknownField {
        pointer: String::new(),
        field: "zzz".into(),
        expected: vec!["mana", "hp", "armor"],
    };
    assert_eq!(
        far.fix().as_deref(),
        Some("expected one of armor, hp, mana")
    );

    let invalid = ReflectError::Invalid {
        pointer: "/hp".into(),
        expected: "number".into(),
        found: "string".into(),
    };
    assert_eq!((invalid.path().as_str(), invalid.fix()), ("/hp", None));
}
