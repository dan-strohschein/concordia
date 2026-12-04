//! The variant parser: literals, packed arrays in formats 3 and 4, and error spans.

use concordia_import_godot::document::ResourceDocument;
use concordia_import_godot::import_file::ImportFile;
use concordia_import_godot::project::ProjectSettings;
use concordia_import_godot::text::{
    Format, GodotVariant, MAX_DEPTH, ParseError, ParseErrorKind, PropertyList, ResourceRef,
    TypeSpec, emit_variant, parse_document, parse_variant,
};
use concordia_import_godot::uid::parse_uid_file;
use proptest::prelude::*;

use crate::support::{fixture, fixture_names};

fn float() -> impl Strategy<Value = f64> {
    prop_oneof![
        4 => -1.0e6f64..1.0e6,
        2 => any::<f64>().prop_filter("not nan", |f| !f.is_nan()),
        1 => prop::sample::select(vec![0.0, -0.0, 1.0, 0.1, 1e20, 1.5e-7, f64::INFINITY, f64::NEG_INFINITY]),
    ]
}

fn float32() -> impl Strategy<Value = f32> {
    any::<f32>().prop_filter("not nan", |f| !f.is_nan())
}

fn floats<const N: usize>() -> impl Strategy<Value = [f64; N]> {
    prop::array::uniform::<_, N>(float())
}

fn ints<const N: usize>() -> impl Strategy<Value = [i32; N]> {
    prop::array::uniform::<_, N>(any::<i32>())
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "\\PC{0,12}",
        1 => "[a\"\\\\\n\t\r é😀]{0,8}",
    ]
}

fn ident() -> impl Strategy<Value = String> {
    "[A-Z][A-Za-z0-9_]{0,10}"
}

fn resource_ref() -> impl Strategy<Value = ResourceRef> {
    prop_oneof![
        "[A-Za-z0-9_]{1,12}".prop_map(ResourceRef::External),
        "[A-Za-z0-9_]{1,12}".prop_map(ResourceRef::Internal),
    ]
}

fn type_spec() -> impl Strategy<Value = TypeSpec> {
    prop_oneof![
        ident().prop_map(TypeSpec::Named),
        resource_ref().prop_map(TypeSpec::Script),
    ]
}

fn leaf() -> impl Strategy<Value = GodotVariant> {
    use GodotVariant as V;
    prop_oneof![
        Just(V::Nil),
        any::<bool>().prop_map(V::Bool),
        any::<i64>().prop_map(V::Int),
        float().prop_map(V::Float),
        text().prop_map(V::String),
        text().prop_map(V::StringName),
        text().prop_map(V::NodePath),
        floats::<2>().prop_map(V::Vector2),
        ints::<2>().prop_map(V::Vector2i),
        floats::<3>().prop_map(V::Vector3),
        ints::<3>().prop_map(V::Vector3i),
        floats::<4>().prop_map(V::Vector4),
        ints::<4>().prop_map(V::Vector4i),
        floats::<4>().prop_map(V::Rect2),
        ints::<4>().prop_map(V::Rect2i),
        floats::<4>().prop_map(V::Plane),
        floats::<4>().prop_map(V::Quaternion),
        floats::<6>().prop_map(V::Aabb),
        floats::<9>().prop_map(V::Basis),
        floats::<6>().prop_map(V::Transform2D),
        floats::<12>().prop_map(V::Transform3D),
        floats::<16>().prop_map(V::Projection),
        floats::<4>().prop_map(V::Color),
        Just(V::Rid),
        Just(V::Callable),
        Just(V::Signal),
        resource_ref().prop_map(V::Resource),
        prop::collection::vec(any::<u8>(), 0..12).prop_map(V::PackedByteArray),
        prop::collection::vec(any::<i32>(), 0..6).prop_map(V::PackedInt32Array),
        prop::collection::vec(any::<i64>(), 0..6).prop_map(V::PackedInt64Array),
        prop::collection::vec(float32(), 0..6).prop_map(V::PackedFloat32Array),
        prop::collection::vec(float(), 0..6).prop_map(V::PackedFloat64Array),
        prop::collection::vec(text(), 0..4).prop_map(V::PackedStringArray),
        prop::collection::vec(floats::<2>(), 0..4).prop_map(V::PackedVector2Array),
        prop::collection::vec(floats::<3>(), 0..4).prop_map(V::PackedVector3Array),
        prop::collection::vec(floats::<4>(), 0..4).prop_map(V::PackedVector4Array),
        prop::collection::vec(floats::<4>(), 0..4).prop_map(V::PackedColorArray),
    ]
}

fn variant() -> impl Strategy<Value = GodotVariant> {
    use GodotVariant as V;
    leaf().prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(V::Array),
            (type_spec(), prop::collection::vec(inner.clone(), 0..4))
                .prop_map(|(element, items)| V::TypedArray { element, items }),
            prop::collection::vec((inner.clone(), inner.clone()), 0..3).prop_map(V::Dictionary),
            (
                type_spec(),
                type_spec(),
                prop::collection::vec((inner.clone(), inner.clone()), 0..3)
            )
                .prop_map(|(key, value, entries)| V::TypedDictionary {
                    key,
                    value,
                    entries
                }),
            (ident(), prop::collection::vec((text(), inner), 0..3))
                .prop_map(|(class, properties)| V::Object { class, properties }),
        ]
    })
}

proptest! {
    #[test]
    fn variant_parser_roundtrips_all_literal_kinds(value in variant(), v4 in any::<bool>()) {
        let format = if v4 { Format::V4 } else { Format::V3 };
        let written = emit_variant(&value, format);
        let parsed = parse_variant(&written);
        prop_assert_eq!(parsed.as_ref(), Ok(&value), "text: {}", written);
        prop_assert_eq!(emit_variant(&parsed.unwrap(), format), written);
    }
}

/// Canonical Godot text for every literal kind; each must parse and re-emit byte for byte.
const CANONICAL: &[(&str, Format)] = &[
    ("null", Format::V3),
    ("true", Format::V3),
    ("false", Format::V3),
    ("-42", Format::V3),
    ("9223372036854775807", Format::V3),
    ("1.0", Format::V3),
    ("0.1", Format::V3),
    ("-2.5", Format::V3),
    ("1e+20", Format::V3),
    ("1.5e-07", Format::V3),
    ("inf", Format::V3),
    ("-inf", Format::V3),
    ("nan", Format::V3),
    ("\"plain\"", Format::V3),
    ("\"quote \\\" and \\\\ backslash\nnewline é\"", Format::V3),
    ("&\"StringName\"", Format::V3),
    ("NodePath(\"A/B:position:x\")", Format::V3),
    ("Vector2(1, 2.5)", Format::V3),
    ("Vector2i(1, -2)", Format::V3),
    ("Vector3(0, 0.5, 1e+20)", Format::V3),
    ("Vector3i(1, 2, 3)", Format::V3),
    ("Vector4(1, 2, 3, 4)", Format::V3),
    ("Vector4i(-1, 2, -3, 4)", Format::V3),
    ("Color(1, 0.5, 0.25, 1)", Format::V3),
    ("Rect2(1, 2, 3, 4)", Format::V3),
    ("Rect2i(1, 2, 3, 4)", Format::V3),
    ("Plane(0, 1, 0, 2)", Format::V3),
    ("Quaternion(0, 0, 0, 1)", Format::V3),
    ("AABB(1, 2, 3, 4, 5, 6)", Format::V3),
    ("Basis(1, 0, 0, 0, 1, 0, 0, 0, 1)", Format::V3),
    (
        "Transform2D(0.87758255, 0.47942555, -0.47942555, 0.87758255, 3, 4)",
        Format::V3,
    ),
    (
        "Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 2, 3)",
        Format::V3,
    ),
    (
        "Projection(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)",
        Format::V3,
    ),
    ("RID()", Format::V3),
    ("Callable()", Format::V3),
    ("Signal()", Format::V3),
    ("[]", Format::V3),
    ("[1, \"two\", 3.0, null, true]", Format::V3),
    (
        "Array[Color]([Color(1, 0, 0, 1), Color(0, 1, 0, 1)])",
        Format::V3,
    ),
    ("Array[StringName]([&\"x\"])", Format::V3),
    (
        "Array[ExtResource(\"2_abc\")]([SubResource(\"Res_1\")])",
        Format::V3,
    ),
    ("{}", Format::V3),
    (
        "{\n2: [3],\n\"a\": 1,\n&\"s\": Vector2(1, 1)\n}",
        Format::V3,
    ),
    ("Dictionary[String, int]({\n\"k\": 1\n})", Format::V3),
    (
        "Object(InputEventKey,\"resource_local_to_scene\":false,\"physical_keycode\":87,\"script\":null)\n",
        Format::V3,
    ),
    ("ExtResource(\"1_door\")", Format::V3),
    ("SubResource(\"BoxShape3D_slab\")", Format::V3),
    ("PackedByteArray(1, 2, 3, 255)", Format::V3),
    ("PackedByteArray(\"AQID/w==\")", Format::V4),
    ("PackedByteArray()", Format::V4),
    ("PackedInt32Array(1, -2)", Format::V3),
    ("PackedInt64Array(1, -2)", Format::V3),
    ("PackedFloat32Array(1, 0.5)", Format::V3),
    ("PackedFloat64Array(1, 0.1)", Format::V3),
    ("PackedStringArray(\"a\", \"b\")", Format::V3),
    ("PackedVector2Array(1, 2)", Format::V3),
    ("PackedVector3Array(1, 2, 3)", Format::V3),
    ("PackedVector4Array(1, 2, 3, 4)", Format::V3),
    ("PackedColorArray(1, 1, 1, 1)", Format::V3),
];

#[test]
fn canonical_literals_reemit_identically() {
    for (text, format) in CANONICAL {
        let value = parse_variant(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(&emit_variant(&value, *format), text, "{value:?}");
    }
}

#[test]
fn special_floats_and_legacy_spellings_parse() {
    assert!(matches!(parse_variant("nan"), Ok(GodotVariant::Float(f)) if f.is_nan()));
    assert_eq!(
        parse_variant("inf_neg"),
        Ok(GodotVariant::Float(f64::NEG_INFINITY))
    );
    assert_eq!(
        parse_variant("@\"A/B\""),
        Ok(GodotVariant::NodePath("A/B".into()))
    );
    assert_eq!(
        parse_variant("\"\\u00e9\\t\""),
        Ok(GodotVariant::String("é\t".into()))
    );
    assert_eq!(
        parse_variant("\"\\ud83d\\ude00\""),
        Ok(GodotVariant::String("😀".into()))
    );
}

fn resource_values(name: &str) -> ResourceDocument {
    ResourceDocument::parse(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn tres_format4_packed_byte_array_decodes_base64() {
    let doc = resource_values("bytes_format4.tres");
    assert_eq!(doc.header.format, Format::V4);
    let props = &doc.resource.as_ref().expect("[resource]").properties;
    assert_eq!(
        props.value("metadata/payload"),
        Some(&GodotVariant::PackedByteArray(vec![
            0, 1, 2, 3, 255, 16, 32, 48, 64, 127, 128, 144
        ]))
    );
    assert_eq!(
        props.value("metadata/empty"),
        Some(&GodotVariant::PackedByteArray(vec![]))
    );
    let bad = parse_variant("PackedByteArray(\"not base64!\")").unwrap_err();
    assert!(
        matches!(bad.kind, ParseErrorKind::InvalidBase64(_)),
        "{bad}"
    );
}

#[test]
fn tres_format3_packed_arrays_decode_inline() {
    let v3 = resource_values("packed_format3.tres");
    let v4 = resource_values("bytes_format4.tres");
    assert_eq!(v3.header.format, Format::V3);
    assert_eq!(v3.header.load_steps, Some(1));
    let p3 = &v3.resource.as_ref().expect("[resource]").properties;
    let p4 = &v4.resource.as_ref().expect("[resource]").properties;
    for key in ["metadata/payload", "metadata/empty", "metadata/ints"] {
        assert_eq!(
            p3.value(key),
            p4.value(key),
            "{key} differs between formats"
        );
    }
    use GodotVariant as V;
    let expect = [
        (
            "metadata/longs",
            V::PackedInt64Array(vec![i64::MIN, i64::MAX]),
        ),
        (
            "metadata/floats",
            V::PackedFloat32Array(vec![0.0, 0.5, -1.25]),
        ),
        ("metadata/doubles", V::PackedFloat64Array(vec![0.1, 1e20])),
        (
            "metadata/names",
            V::PackedStringArray(vec!["alpha".into(), "beta \"quoted\"".into()]),
        ),
        (
            "metadata/points2",
            V::PackedVector2Array(vec![[1.0, 2.0], [3.5, -4.0]]),
        ),
        (
            "metadata/points3",
            V::PackedVector3Array(vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]),
        ),
        (
            "metadata/points4",
            V::PackedVector4Array(vec![[1.0, 2.0, 3.0, 4.0]]),
        ),
        (
            "metadata/colors",
            V::PackedColorArray(vec![[1.0, 0.0, 0.0, 1.0], [0.0, 0.5, 1.0, 0.25]]),
        ),
    ];
    for (key, value) in expect {
        assert_eq!(p3.value(key), Some(&value), "{key}");
    }
    let odd = parse_variant("PackedVector2Array(1, 2, 3)").unwrap_err();
    assert!(
        matches!(odd.kind, ParseErrorKind::WrongArity { .. }),
        "{odd}"
    );
    let big = parse_variant("PackedByteArray(256)").unwrap_err();
    assert!(
        matches!(big.kind, ParseErrorKind::InvalidNumber(_)),
        "{big}"
    );
}

/// Every reader over `src`; each error's span must lie inside the text.
fn check_all_readers(src: &str) -> Result<(), TestCaseError> {
    let results: [Result<(), ParseError>; 6] = [
        parse_variant(src).map(drop),
        parse_document(src).map(drop),
        ResourceDocument::parse(src).map(drop),
        ProjectSettings::parse(src).map(drop),
        ImportFile::parse(src).map(drop),
        parse_uid_file(src).map(drop),
    ];
    for err in results.into_iter().filter_map(Result::err) {
        prop_assert!(err.span.start <= err.span.end, "{err}");
        prop_assert!(err.span.end <= src.len(), "{err} past {}", src.len());
        let at = err.span.line_col(src);
        prop_assert!(at.line >= 1 && at.column >= 1);
        prop_assert!(!err.to_string().is_empty());
    }
    Ok(())
}

#[derive(Debug, Clone)]
enum Mutation {
    Truncate(usize),
    Delete(usize, usize),
    Insert(usize, char),
    Duplicate(usize, usize),
}

fn char_floor(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn mutate(src: &str, mutation: &Mutation) -> String {
    let len = src.len().max(1);
    match *mutation {
        Mutation::Truncate(at) => src[..char_floor(src, at % len)].to_owned(),
        Mutation::Delete(at, n) => {
            let a = char_floor(src, at % len);
            let b = char_floor(src, a + n);
            format!("{}{}", &src[..a], &src[b..])
        }
        Mutation::Insert(at, c) => {
            let a = char_floor(src, at % len);
            format!("{}{c}{}", &src[..a], &src[a..])
        }
        Mutation::Duplicate(at, n) => {
            let a = char_floor(src, at % len);
            let b = char_floor(src, a + n);
            format!("{}{}", &src[..b], &src[a..])
        }
    }
}

fn mutation() -> impl Strategy<Value = Mutation> {
    let special = prop::sample::select(vec![
        '[', ']', '(', ')', '"', '\\', '=', ',', ':', '{', '}', '&', '-', '\n', 'é',
    ]);
    prop_oneof![
        any::<usize>().prop_map(Mutation::Truncate),
        (any::<usize>(), 1usize..20).prop_map(|(a, n)| Mutation::Delete(a, n)),
        (any::<usize>(), special).prop_map(|(a, c)| Mutation::Insert(a, c)),
        (any::<usize>(), any::<char>()).prop_map(|(a, c)| Mutation::Insert(a, c)),
        (any::<usize>(), 1usize..40).prop_map(|(a, n)| Mutation::Duplicate(a, n)),
    ]
}

proptest! {
    #[test]
    fn parse_errors_carry_spans_and_never_panic(
        random in "\\PC{0,64}",
        tokens in "[\\[\\](){}\",:=&@a-zA-Z0-9.\\-\\n ]{0,64}",
        pick in any::<prop::sample::Index>(),
        mutations in prop::collection::vec(mutation(), 1..4),
    ) {
        check_all_readers(&random)?;
        check_all_readers(&tokens)?;
        let names = fixture_names();
        let mut src = fixture(&names[pick.index(names.len())]);
        for m in &mutations {
            src = mutate(&src, m);
        }
        check_all_readers(&src)?;
    }
}

#[test]
fn deep_nesting_is_an_error_not_a_stack_overflow() {
    let deep = "[".repeat(100_000);
    let err = parse_variant(&deep).unwrap_err();
    assert_eq!(err.kind, ParseErrorKind::TooDeep(MAX_DEPTH));
    let deep_doc = format!("[resource]\nx = {}", "{\"a\": ".repeat(10_000));
    assert!(ResourceDocument::parse(&deep_doc).is_err());
}

#[test]
fn errors_point_at_the_offending_text() {
    let src = "[gd_resource type=\"Resource\" format=3]\n\n[resource]\nsize = Vector3(1, 2)\n";
    let err = ResourceDocument::parse(src).unwrap_err();
    assert!(
        matches!(
            err.kind,
            ParseErrorKind::WrongArity {
                name: "Vector3",
                ..
            }
        ),
        "{err}"
    );
    assert_eq!(err.span.line_col(src).line, 4);
    assert_eq!(&src[err.span.start..err.span.end], "Vector3(1, 2)");
}

#[test]
fn hash_and_semicolon_comments_are_skipped() {
    let doc =
        parse_document("# hash\n[a]\n; semicolon\nk = 1 # trailing\nj = 2\n").expect("parses");
    assert_eq!(doc.sections.len(), 1);
    let keys: Vec<_> = doc.sections[0]
        .properties
        .iter()
        .map(|p| p.key.as_str())
        .collect();
    assert_eq!(keys, ["k", "j"]);
}
