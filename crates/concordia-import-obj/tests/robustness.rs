//! Malformed OBJ files are refused with an error, never a panic (M15 15.2a).

mod common;

use common::import_direct;
use concordia_assets::{AssetError, import_jobs};
use concordia_import_model::ModelSettings;
use proptest::prelude::*;

fn import(bytes: &[u8]) -> Result<(), AssetError> {
    import_direct(
        "bad.obj",
        bytes,
        ModelSettings::defaults(),
        import_jobs().unwrap(),
    )
    .map(|_| ())
}

const TRIANGLE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";

#[test]
fn malformed_obj_is_refused_not_panicked() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("no faces", TRIANGLE.into()),
        (
            "a bad float",
            b"v 1 x 2\nv 0 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
        ),
        (
            "a face out of range",
            format!("{TRIANGLE}f 1 2 9\n").into_bytes(),
        ),
        (
            "a relative index before the first vt",
            format!("{TRIANGLE}vt 0 0\nf 1/-5 2/1 3/1\n").into_bytes(),
        ),
        (
            "a NaN position",
            b"v nan 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
        ),
        (
            "an overflowing position",
            b"v 1e39 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
        ),
        ("w = 0", b"v 1 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec()),
        (
            "an infinite UV",
            format!("{TRIANGLE}vt inf 0\nf 1/1 2/1 3/1\n").into_bytes(),
        ),
        ("not UTF-8", vec![0xff, 0xfe, b'\n', b'v', b' ', 0xc3]),
    ];
    for (what, bytes) in cases {
        match import(&bytes) {
            Err(AssetError::Import { reason, .. }) => {
                assert!(reason.starts_with("OBJ"), "{what}: {reason}");
            }
            other => panic!("{what}: expected a refusal, got {other:?}"),
        }
    }
    let settings = serde_json::json!({ "meshlets": "sometimes" });
    let refused = import_direct(
        "ok.obj",
        format!("{TRIANGLE}f 1 2 3\n").as_bytes(),
        settings,
        import_jobs().unwrap(),
    );
    assert!(
        matches!(&refused, Err(AssetError::Import { reason, .. }) if reason.contains("meshlets")),
        "{refused:?}"
    );
}

const WORDS: &[&str] = &[
    "v", "vt", "vn", "f", "o", "g", "s", "usemtl", "mtllib", "l", "p", "0", "1", "-1", "2", "-3",
    "0.5", "1/1", "1//1", "1/1/1", "-1/-1/-1", "x", "nan", "1e40", "/", "//", "#",
];

proptest! {
    #[test]
    fn random_obj_lines_never_panic(
        lines in prop::collection::vec(prop::collection::vec(0..WORDS.len(), 0..6), 0..24)
    ) {
        let text: String = lines
            .iter()
            .map(|words| words.iter().map(|w| WORDS[*w]).collect::<Vec<_>>().join(" ") + "\n")
            .collect();
        let _ = import(format!("{TRIANGLE}{text}").as_bytes());
    }
}

#[test]
fn non_utf8_input_is_refused_by_name() {
    let refused = import(&[b'v', b' ', 0xff, b'\n']);
    assert!(
        matches!(&refused, Err(AssetError::Import { reason, .. }) if reason.contains("UTF-8")),
        "{refused:?}"
    );
}

#[test]
fn a_parser_panic_is_caught_and_refused() {
    // tobj 4.0.5 overflows `vt * 2` on a relative index before the first `vt` (lib.rs:852).
    let refused = import(format!("{TRIANGLE}vt 0 0\nf 1/-5 2/1 3/1\n").as_bytes());
    assert!(
        matches!(&refused, Err(AssetError::Import { reason, .. }) if reason.contains("parser gave up")),
        "{refused:?}"
    );
}
