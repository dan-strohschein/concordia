//! Plugin ids: `vendor.name`, validated where plugins link them (M6 6.2b).

use concordia_evolve_api::{IdError, MAX_ID_LEN, PluginId};

#[test]
fn valid_ids_parse_and_expose_their_last_segment() {
    for (text, last) in [
        ("acme.hello", "hello"),
        ("acme.tools.hello-native", "hello-native"),
        ("0day.x9", "x9"),
        ("a.b", "b"),
    ] {
        let id = PluginId::new(text).unwrap();
        assert_eq!(id.as_str(), text);
        assert_eq!(id.last_segment(), last, "{text}");
        assert_eq!(id.to_string(), text);
        assert_eq!(text.parse::<PluginId>().unwrap(), id);
        assert_eq!(String::from(id.clone()), text);
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{text}\""));
        assert_eq!(serde_json::from_str::<PluginId>(&json).unwrap(), id);
    }
}

#[test]
fn malformed_ids_are_refused_with_the_reason() {
    let long = format!("acme.{}", "a".repeat(MAX_ID_LEN));
    let exact = format!("acme.{}", "a".repeat(MAX_ID_LEN - 5));
    assert_eq!(exact.len(), MAX_ID_LEN);
    assert!(PluginId::new(&exact).is_ok(), "64 characters is the limit");
    for (text, reason) in [
        ("", "it is empty"),
        (long.as_str(), "it is longer than 64 characters"),
        ("acme", "it needs a vendor and a name, e.g. acme.hello"),
        ("acme..hello", "a segment is empty"),
        ("acme.", "a segment is empty"),
        (".acme", "a segment is empty"),
        (
            "-acme.hello",
            "it must start with a lowercase letter or digit",
        ),
        (
            "Acme.hello",
            "it must start with a lowercase letter or digit",
        ),
        (
            "acme.Hello",
            "segments may hold only lowercase letters, digits and '-'",
        ),
        (
            "acme.he_llo",
            "segments may hold only lowercase letters, digits and '-'",
        ),
        (
            "acme.he llo",
            "segments may hold only lowercase letters, digits and '-'",
        ),
    ] {
        let err = PluginId::new(text).unwrap_err();
        assert_eq!(
            err,
            IdError {
                id: text.to_owned(),
                reason
            },
            "{text:?}"
        );
        assert!(err.to_string().contains(reason), "{err}");
        assert!(text.parse::<PluginId>().is_err());
        assert!(serde_json::from_str::<PluginId>(&format!("{text:?}")).is_err());
    }
}
