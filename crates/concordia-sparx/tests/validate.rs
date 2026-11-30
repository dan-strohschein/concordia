//! Structural validation of `.vfx.ron` effects (M11 11.1a).

use concordia_sparx::{DiagnosticKind, VfxDiagnostic, read_effect};

/// A one-emitter effect with `emitter` spliced into the emitter's fields.
fn effect(params: &str, emitter: &str) -> String {
    format!(
        r#"Effect(version: 1, params: {{ {params} }}, emitters: {{ "e": Emitter(
            capacity: 64, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)), {emitter}) }})"#
    )
}

fn errors(text: &str) -> Vec<VfxDiagnostic> {
    match read_effect(text) {
        Ok(effect) => panic!("expected errors, got {effect:?}"),
        Err(errors) => {
            assert!(errors.iter().all(|e| e.kind == DiagnosticKind::Schema));
            errors
        }
    }
}

fn paths(errors: &[VfxDiagnostic]) -> Vec<&str> {
    errors.iter().map(|e| e.path.as_str()).collect()
}

#[test]
fn unknown_fields_are_errors_with_their_path() {
    let found = errors(&effect(
        "",
        "colour: 1, spawn: [Burst(at: 0.0, count: 1, when: 2.0)]",
    ));
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        ["/emitters/e/colour", "/emitters/e/spawn/0/Burst/when"],
        "{found:#?}"
    );
    assert!(
        found.iter().all(|e| e.message.contains("unknown field")),
        "{found:#?}"
    );

    let top = errors(r#"Effect(version: 1, emiters: {}, emitters: {})"#);
    assert_eq!(paths(&top), ["/emiters"], "{top:#?}");
    assert_eq!(
        top[0].suggestion.as_deref(),
        Some("did you mean `emitters`?")
    );
}

#[test]
fn every_schema_error_is_reported_not_just_the_first() {
    // Shape errors: two unknown fields and an out-of-range capacity, in different emitters.
    let text = r#"Effect(version: 1, emitters: {
        "a": Emitter(capacity: 0, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0)), bogus: 1),
        "b": Emitter(capacity: 8, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0), extra: 2)),
    })"#;
    let found = errors(text);
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "/emitters/a/bogus",
            "/emitters/a/capacity",
            "/emitters/b/bounds/extra"
        ],
        "{found:#?}"
    );

    // Structural errors: a bad name, a reserved attribute, empty bounds, an unknown parameter.
    let text = r#"Effect(version: 1, params: { "bad name": F32(1.0) }, emitters: { "e": Emitter(
        capacity: 8, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 0.0, 1.0)),
        attributes: { "position": Float3 },
        update_stack: [(module: "builtin:vfx-module/drag", args: { "coefficient": Param(name: "drag") })],
    ) })"#;
    let found = errors(text);
    let mut got = paths(&found);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "/emitters/e/attributes/position",
            "/emitters/e/bounds",
            "/emitters/e/update_stack/0/args/coefficient/Param/name",
            "/params/bad name",
        ],
        "{found:#?}"
    );
    assert!(found.iter().all(|e| !e.message.is_empty()));
}

#[test]
fn unknown_param_reference_suggests_the_nearest_name() {
    let text = effect(
        r#""intensity": F32(1.0), "tint": Float4((1.0, 1.0, 1.0, 1.0))"#,
        r#"spawn: [Rate(per_second: Param(name: "intensty", scale: 10.0))]"#,
    );
    let found = errors(&text);
    assert_eq!(
        paths(&found),
        ["/emitters/e/spawn/0/Rate/per_second/Param/name"],
        "{found:#?}"
    );
    assert!(found[0].message.contains("intensty"), "{found:#?}");
    assert_eq!(
        found[0].suggestion.as_deref(),
        Some("did you mean `intensity`?")
    );
}

#[test]
fn capacity_and_rate_bounds_are_enforced() {
    let ok = |emitter: &str| read_effect(&effect("", emitter)).map(|_| ());
    let bad = |emitter: &str| {
        paths(&errors(&effect("", emitter)))
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
    };
    let cap = |n: u64| {
        format!(
            r#"Effect(version: 1, emitters: {{ "e": Emitter(capacity: {n},
            bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0))) }})"#
        )
    };

    // Capacity: 1..=4,194,304.
    assert!(read_effect(&cap(1)).is_ok());
    assert!(read_effect(&cap(4_194_304)).is_ok());
    for n in [0, 4_194_305, 1 << 40] {
        assert_eq!(
            paths(&errors(&cap(n))),
            ["/emitters/e/capacity"],
            "capacity {n}"
        );
    }

    // Rates: finite and at least 0, as literals or random ranges.
    assert!(ok("spawn: [Rate(per_second: Lit(F32(0.0)))]").is_ok());
    assert_eq!(
        bad("spawn: [Rate(per_second: Lit(F32(-1.0)))]"),
        ["/emitters/e/spawn/0/Rate/per_second/Lit"]
    );
    assert_eq!(
        bad("spawn: [PerDistance(per_metre: Lit(F32(-0.5)))]"),
        ["/emitters/e/spawn/0/PerDistance/per_metre/Lit"]
    );
    assert_eq!(
        bad("spawn: [Rate(per_second: Random(min: F32(-1.0), max: U32(3)))]"),
        [
            "/emitters/e/spawn/0/Rate/per_second/Random/min",
            "/emitters/e/spawn/0/Rate/per_second/Random/max"
        ]
    );
    assert_eq!(
        bad(r#"spawn: [Rate(per_second: Curve("asset:x"))]"#),
        ["/emitters/e/spawn/0/Rate/per_second"]
    );
    assert_eq!(
        bad("spawn: [Burst(at: -1.0, count: 3)]"),
        ["/emitters/e/spawn/0/Burst/at"]
    );

    // Bounds non-empty; duration and cull distance above 0.
    assert_eq!(
        paths(&errors(
            r#"Effect(version: 1, emitters: { "e": Emitter(capacity: 1,
            bounds: (min: (0.0, 0.0, 0.0), max: (0.0, 1.0, 1.0))) })"#
        )),
        ["/emitters/e/bounds"]
    );
    assert_eq!(bad("duration: Some(0.0)"), ["/emitters/e/duration"]);
    assert_eq!(
        bad("cull: Some((distance: -3.0))"),
        ["/emitters/e/cull/distance"]
    );
}
