//! `.cube` 3D LUTs: parsing, the CPU trilinear reference, the importer and its derived data
//! (M16 16.3a).

mod common;

use std::path::Path;

use common::Project;
use concordia_assets::{
    AssetDb, AssetError, AssetRef, Builtin, BuiltinAsset, CubeError, LutData, LutError, encode,
    parse_cube,
};
use concordia_core::id::DeterministicIdGen;
use proptest::prelude::*;

/// Our own warm grade (`tools/fixtures/make_lut.py`).
const WARM: &str = include_str!("../../../tests/fixtures/lut/warm_17.cube");

/// A size-`n` identity table over `domain_min..domain_max` (the same on every channel).
fn identity_cube(n: u32, min: f32, max: f32, header: &str) -> String {
    let mut text = format!("{header}LUT_3D_SIZE {n}\n");
    let at = |i: u32| min + (max - min) * i as f32 / (n - 1) as f32;
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                text += &format!("{} {} {}\n", at(r), at(g), at(b));
            }
        }
    }
    text
}

fn close(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= eps)
}

#[test]
fn cube_parses_sizes_domain_and_comments() {
    let lut = parse_cube(WARM).unwrap();
    assert_eq!(lut.size(), 17);
    assert_eq!(lut.title(), Some("Concordia warm 17"));
    assert_eq!((lut.domain_min(), lut.domain_max()), ([0.0; 3], [1.0; 3]));
    // Red varies fastest: the second row is (r = 1/16, g = 0, b = 0).
    assert!(close(lut.texel(0, 0, 0), [0.01, 0.005, 0.0], 1e-3));
    assert!(close(lut.texel(1, 0, 0), [0.084665, 0.005, 0.0], 1e-3));
    assert!(close(lut.texel(16, 16, 16), [1.0, 0.995, 0.9], 1e-3));

    let text = "# leading comment\r\n\r\nTITLE \"Two # with a hash\"\r\n# between\r\n\
                DOMAIN_MIN -1 0 0.5\r\nDOMAIN_MAX 3 2 1.5\r\nLUT_3D_SIZE 2\r\n\
                0 0 0\r\n1 0 0\r\n0 1 0\r\n1 1 0\r\n# in the table\r\n\
                0 0 1\r\n1 0 1\r\n0 1 1\r\n  1 1 1  \r\n";
    let lut = parse_cube(text).unwrap();
    assert_eq!(
        (lut.size(), lut.title()),
        (2, Some("Two # with a hash")),
        "CRLF, comments, blank lines and keywords in any order"
    );
    assert_eq!(
        (lut.domain_min(), lut.domain_max()),
        ([-1.0, 0.0, 0.5], [3.0, 2.0, 1.5])
    );
    assert_eq!(lut.texel(1, 0, 1), [1.0, 0.0, 1.0]);

    let resolve = parse_cube(&identity_cube(3, 0.0, 4.0, "LUT_3D_INPUT_RANGE 0 4\n")).unwrap();
    assert_eq!(
        (resolve.domain_min(), resolve.domain_max()),
        ([0.0; 3], [4.0; 3]),
        "Resolve's LUT_3D_INPUT_RANGE sets the domain on every channel"
    );
    assert_eq!(
        parse_cube(&identity_cube(64, 0.0, 1.0, "")).unwrap().size(),
        64
    );
}

#[test]
fn malformed_cube_errors_name_the_line() {
    let table = "0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
    let cases: [(String, usize, &str); 13] = [
        (
            format!("LUT_3D_SIZE 2\n0 0 0\n1 x 0\n{}", &table[12..]),
            3,
            "x",
        ),
        (
            format!("LUT_3D_SIZE 2\n0 0\n{}", &table[6..]),
            2,
            "3 values",
        ),
        (
            format!("LUT_3D_SIZE 2\n0 0 0 0\n{}", &table[6..]),
            2,
            "3 values",
        ),
        (
            format!("LUT_3D_SIZE 2\nnan 0 0\n{}", &table[6..]),
            2,
            "finite",
        ),
        (
            format!("LUT_3D_SIZE 2\ninf 0 0\n{}", &table[6..]),
            2,
            "finite",
        ),
        (format!("# c\nLUT_3D_SIZE 65\n{table}"), 2, "2..=64"),
        (format!("LUT_3D_SIZE 1\n{table}"), 1, "2..=64"),
        (
            format!("DOMAIN_MIN 0 1 0\nDOMAIN_MAX 1 1 1\nLUT_3D_SIZE 2\n{table}"),
            2,
            "DOMAIN",
        ),
        (
            format!("LUT_3D_SIZE 2\n# again\nLUT_3D_SIZE 2\n{table}"),
            3,
            "twice",
        ),
        (
            format!("LUT_3D_SIZE 2\nLUT_FLAVOUR 3\n{table}"),
            2,
            "LUT_FLAVOUR",
        ),
        (format!("LUT_3D_SIZE 2\n{table}1 1 1\n"), 10, "8"),
        (format!("LUT_3D_SIZE 2\n{}", &table[6..]), 8, "8"),
        (
            format!("0 0 0\nLUT_3D_SIZE 2\n{}", &table[6..]),
            1,
            "LUT_3D_SIZE",
        ),
    ];
    for (text, line, mentions) in cases {
        let err = parse_cube(&text).expect_err(&text);
        let message = err.to_string();
        assert_eq!(err.line(), Some(line), "{message}\n--\n{text}");
        assert!(
            message.contains(&format!("line {line}")) && message.contains(mentions),
            "{message:?} should name line {line} and {mentions:?}"
        );
    }
    let keyword_after_table = format!("LUT_3D_SIZE 2\n{table}TITLE \"late\"\n");
    assert_eq!(
        parse_cube(&keyword_after_table).unwrap_err().line(),
        Some(10)
    );
    assert_eq!(parse_cube("# nothing\n").unwrap_err(), CubeError::NoSize);

    let mut p = Project::new();
    std::fs::write(p.path("bad.cube"), "LUT_3D_SIZE 2\n0 0 0\n1 x 0\n").unwrap();
    let err = p.db.import(Path::new("bad.cube")).unwrap_err().to_string();
    assert!(err.contains("bad.cube") && err.contains("line 3"), "{err}");
}

#[test]
fn one_d_cube_is_rejected_clearly() {
    for (text, line) in [
        ("TITLE \"curve\"\nLUT_1D_SIZE 2\n0 0 0\n1 1 1\n", 2),
        ("LUT_1D_INPUT_RANGE 0 1\nLUT_3D_SIZE 2\n", 1),
        ("LUT_3D_SIZE 2\n# shaper\nLUT_1D_SIZE 4\n", 3),
    ] {
        let err = parse_cube(text).unwrap_err();
        assert!(matches!(err, CubeError::OneDimensional { .. }), "{err:?}");
        assert_eq!(err.line(), Some(line));
        let message = err.to_string();
        assert!(
            message.contains("1D") && message.contains("LUT_3D_SIZE"),
            "says it is 1D and what to export instead: {message}"
        );
    }
}

#[test]
fn identity_lut_samples_to_identity() {
    let identity = LutData::identity(33).unwrap();
    let steps = [0.0, 0.001, 0.1, 0.25, 0.3333, 0.5, 0.71, 0.99, 1.0];
    for r in steps {
        for g in steps {
            for b in steps {
                let got = identity.sample([r, g, b]);
                assert!(close(got, [r, g, b], 1e-6), "{:?} → {got:?}", [r, g, b]);
            }
        }
    }
    assert_eq!(
        identity.sample([-0.5, 1.5, f32::NAN]),
        [0.0, 1.0, 0.0],
        "clamped"
    );

    let Some(BuiltinAsset::Lut(builtin)) =
        Builtin::of(&"builtin:lut/identity".parse::<AssetRef>().unwrap())
    else {
        panic!("builtin:lut/identity is a LUT");
    };
    assert_eq!(builtin, identity);
    let mut p = Project::new();
    let loaded =
        p.db.load_lut(&"builtin:lut/identity".parse().unwrap())
            .unwrap();
    assert_eq!(loaded, identity);

    // Domain-aware: an identity over 0..4 maps 0..4 to itself, not 0..1.
    let wide = parse_cube(&identity_cube(5, 0.0, 4.0, "DOMAIN_MAX 4 4 4\n")).unwrap();
    for v in [0.0, 0.7, 2.0, 3.3, 4.0] {
        assert!(close(
            wide.sample([v, 4.0 - v, v / 2.0]),
            [v, 4.0 - v, v / 2.0],
            2e-3
        ));
    }
    assert_eq!(wide.sample([5.0, -1.0, 4.0]), [4.0, 0.0, 4.0]);
}

#[test]
fn cube_without_domain_lines_spans_zero_to_one() {
    let lut = parse_cube(&identity_cube(3, 0.0, 1.0, "")).unwrap();
    assert_eq!((lut.domain_min(), lut.domain_max()), ([0.0; 3], [1.0; 3]));
    assert_eq!(lut.sample([1.0; 3]), [1.0; 3], "1.0 is the last entry");
    assert_eq!(lut.sample([0.75, 0.25, 0.5]), [0.75, 0.25, 0.5]);
}

#[test]
fn lut_data_rejects_bad_sizes_counts_values_and_domains() {
    let rows = |n: usize| vec![[0.5f32; 3]; n];
    let (lo, hi) = ([0.0; 3], [1.0; 3]);
    assert_eq!(LutData::new(1, lo, hi, &rows(1)), Err(LutError::Size(1)));
    assert_eq!(LutData::new(65, lo, hi, &rows(8)), Err(LutError::Size(65)));
    assert_eq!(
        LutData::new(2, lo, hi, &rows(7)),
        Err(LutError::Count {
            size: 2,
            expected: 8,
            found: 7
        })
    );
    for bad in [f32::NAN, f32::INFINITY, 70_000.0, -70_000.0] {
        let mut table = rows(8);
        table[5][1] = bad;
        let err = LutData::new(2, lo, hi, &table).unwrap_err();
        assert!(
            matches!(err, LutError::Value { index: 5, value } if value.to_bits() == bad.to_bits()),
            "{bad}: {err:?}"
        );
    }
    assert!(matches!(
        LutData::new(2, [0.0, 1.0, 0.0], hi, &rows(8)),
        Err(LutError::Domain { channel: 1, .. })
    ));
    assert!(matches!(
        LutData::new(2, lo, [1.0, 1.0, f32::NAN], &rows(8)),
        Err(LutError::Domain { channel: 2, .. })
    ));
}

#[test]
fn corrupt_lut_derived_data_is_an_error_not_a_panic() {
    let mut p = Project::new();
    std::fs::write(p.path("grade.cube"), WARM).unwrap();
    let report = p.db.import(Path::new("grade.cube")).unwrap();
    let reference: AssetRef = format!("asset:{}", report.id).parse().unwrap();
    let (_, good) = p.db.load_artifact(&reference).unwrap();

    // Decodes as a LutData, but holds one texel where a 17³ LUT needs 4913.
    let corrupt = encode(&(
        17u32,
        [0.0f32; 3],
        [1.0f32; 3],
        None::<String>,
        vec![0u8; 8],
    ))
    .unwrap();
    let mut replaced = 0;
    for shard in std::fs::read_dir(p.path(".concordia/ddc")).unwrap() {
        for entry in std::fs::read_dir(shard.unwrap().path()).unwrap() {
            let path = entry.unwrap().path();
            if std::fs::read(&path).unwrap() == good {
                std::fs::write(&path, &corrupt).unwrap();
                replaced += 1;
            }
        }
    }
    assert_eq!(replaced, 1, "the LUT's artifact is in the DDC");

    let mut db = AssetDb::new(p.dir.path(), Box::new(DeterministicIdGen::new(5))).unwrap();
    let err = db.load_lut(&reference).unwrap_err();
    assert!(matches!(err, AssetError::Decode(_)), "{err:?}");
    let message = err.to_string();
    assert!(
        message.contains(&reference.to_string()) && message.contains("4913"),
        "{message}"
    );
}

#[test]
fn lut_sample_is_trilinear_between_texels() {
    let lut = parse_cube(WARM).unwrap();
    let step = 1.0 / 16.0;
    assert_eq!(
        lut.sample([3.0 * step, 5.0 * step, 7.0 * step]),
        lut.texel(3, 5, 7)
    );
    let mid = lut.sample([3.5 * step, 5.0 * step, 7.0 * step]);
    let (a, b) = (lut.texel(3, 5, 7), lut.texel(4, 5, 7));
    assert!(close(mid, [0, 1, 2].map(|c| (a[c] + b[c]) / 2.0), 1e-6));
}

#[test]
fn lut_reimport_is_deterministic() {
    let mut a = Project::new();
    let mut b = Project::new();
    for p in [&a, &b] {
        std::fs::write(p.path("grade.cube"), WARM).unwrap();
    }
    let ia = a.db.import(Path::new("grade.cube")).unwrap();
    let ib = b.db.import(Path::new("grade.cube")).unwrap();
    assert_eq!(ia.key, ib.key, "same source and settings, same DDC key");
    let (ka, bytes_a) =
        a.db.load_artifact(&format!("asset:{}", ia.id).parse().unwrap())
            .unwrap();
    let (kb, bytes_b) =
        b.db.load_artifact(&format!("asset:{}", ib.id).parse().unwrap())
            .unwrap();
    assert_eq!((ka, bytes_a.len()), (kb, bytes_b.len()));
    assert_eq!(bytes_a, bytes_b, "same derived bytes");

    let again = a.db.import(Path::new("grade.cube")).unwrap();
    assert!(again.cached && again.key == ia.key, "{again:?}");
    std::fs::remove_dir_all(a.path(".concordia/ddc")).unwrap();
    let rebuilt = a.db.import(Path::new("grade.cube")).unwrap();
    assert!(!rebuilt.cached);
    let (_, bytes) =
        a.db.load_artifact(&format!("asset:{}", ia.id).parse().unwrap())
            .unwrap();
    assert_eq!(bytes, bytes_b, "a rebuilt DDC entry is byte-identical");

    let lut =
        a.db.load_lut(&format!("asset:{}", ia.id).parse().unwrap())
            .unwrap();
    assert_eq!(lut, parse_cube(WARM).unwrap());
    let gpu = lut.rgba16f_bytes();
    assert_eq!(gpu.len(), 17 * 17 * 17 * 8, "RGBA16F, tightly packed");
}

#[test]
fn lut_asset_round_trips_through_sidecar() {
    let mut p = Project::new();
    std::fs::create_dir_all(p.path("grades")).unwrap();
    std::fs::write(p.path("grades/warm.cube"), WARM).unwrap();
    let report = p.db.import(Path::new("grades/warm.cube")).unwrap();
    let sidecar = std::fs::read_to_string(p.path("grades/warm.cube.import.ron")).unwrap();
    assert!(
        sidecar.contains(&report.id.to_string()) && sidecar.contains("\"lut\""),
        "{sidecar}"
    );
    let reference: AssetRef = format!("asset:{}", report.id).parse().unwrap();

    std::fs::create_dir_all(p.path("looks")).unwrap();
    for (from, to) in [
        ("grades/warm.cube", "looks/warm.cube"),
        ("grades/warm.cube.import.ron", "looks/warm.cube.import.ron"),
    ] {
        std::fs::rename(p.path(from), p.path(to)).unwrap();
    }
    p.db.scan().unwrap();
    assert_eq!(p.db.path_of(report.id), Some(Path::new("looks/warm.cube")));
    assert_eq!(p.db.load_lut(&reference).unwrap().size(), 17);

    std::fs::write(p.path("looks/warm.cube"), identity_cube(2, 0.0, 1.0, "")).unwrap();
    let edited = p.db.import(Path::new("looks/warm.cube")).unwrap();
    assert_eq!(edited.id, report.id, "an edit keeps the id");
    assert_eq!(p.db.load_lut(&reference).unwrap().size(), 2);
    assert!(
        p.db.load_texture(&reference).is_err(),
        "a LUT is not a 2D texture"
    );
}

proptest! {
    #[test]
    fn cube_parser_never_panics(text in "(LUT_3D_SIZE|DOMAIN_MIN|DOMAIN_MAX|TITLE|#| |[-0-9.e]{1,6}|\n){0,40}") {
        let _ = parse_cube(&text);
    }

    #[test]
    fn samples_stay_within_their_cell(r in -0.5f32..1.5, g in -0.5f32..1.5, b in -0.5f32..1.5) {
        let lut = parse_cube(WARM).unwrap();
        let got = lut.sample([r, g, b]);
        let cell = |v: f32| ((v.clamp(0.0, 1.0) * 16.0).floor() as u32).min(15);
        let (x, y, z) = (cell(r), cell(g), cell(b));
        for c in 0..3 {
            let corners: Vec<f32> = (0..8)
                .map(|i| lut.texel(x + (i & 1), y + ((i >> 1) & 1), z + (i >> 2))[c])
                .collect();
            let lo = corners.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = corners.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            prop_assert!(got[c] >= lo - 1e-6 && got[c] <= hi + 1e-6, "{got:?} outside {lo}..{hi}");
        }
    }
}
