//! xatlas behind the shim gives the same bits on every thread count, variant and run.

use xatlas_sys::XatlasError;
use xatlas_sys::safe::{Options, Variant, unwrap};

/// A displaced torus (genus 1), built with `libm` so the input is the same on every platform.
fn torus(major: u32, minor: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut p = Vec::new();
    for i in 0..major {
        for j in 0..minor {
            let u = i as f32 / major as f32 * std::f32::consts::TAU;
            let v = j as f32 / minor as f32 * std::f32::consts::TAU;
            let r = 0.35 + 0.03 * libm::sinf(5.0 * u) * libm::cosf(3.0 * v);
            let c = 1.0 + r * libm::cosf(v);
            p.push([c * libm::cosf(u), r * libm::sinf(v), c * libm::sinf(u)]);
        }
    }
    let mut ix = Vec::new();
    for i in 0..major {
        for j in 0..minor {
            let a = i * minor + j;
            let b = ((i + 1) % major) * minor + j;
            let c = ((i + 1) % major) * minor + (j + 1) % minor;
            let d = i * minor + (j + 1) % minor;
            ix.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    (p, ix)
}

fn hash(variant: Variant) -> [u8; 32] {
    let (p, ix) = torus(64, 24);
    let out = unwrap(
        &p,
        &ix,
        &Options {
            variant,
            ..Options::default()
        },
    )
    .expect("unwraps");
    assert!(
        out.charts > 1 && out.atlases == 1,
        "charts {} atlases {}",
        out.charts,
        out.atlases
    );
    let mut h = blake3::Hasher::new();
    for uv in &out.uvs {
        h.update(&uv[0].to_le_bytes());
        h.update(&uv[1].to_le_bytes());
    }
    for i in out.indices.iter().chain(&out.xref) {
        h.update(&i.to_le_bytes());
    }
    *h.finalize().as_bytes()
}

#[test]
fn thread_counts_give_identical_uvs() {
    let two = hash(Variant::MultiThreaded(2));
    for threads in [3, 8, 16] {
        assert_eq!(
            hash(Variant::MultiThreaded(threads)),
            two,
            "{threads} threads"
        );
    }
}

#[test]
fn single_and_multi_threaded_variants_agree() {
    assert_eq!(
        hash(Variant::SingleThreaded),
        hash(Variant::MultiThreaded(8))
    );
}

#[test]
fn run_to_run_is_identical() {
    for v in [Variant::SingleThreaded, Variant::MultiThreaded(8)] {
        assert_eq!(hash(v), hash(v), "{v:?}");
    }
}

#[test]
fn output_hash_is_pinned() {
    let got = blake3::Hash::from(hash(Variant::SingleThreaded))
        .to_hex()
        .to_string();
    assert_eq!(
        got, "dd18c0e4eaa9745e8a678fc358f8237abcd661ecb296b60458dc5c9dba7bc916",
        "xatlas output changed: re-pin only for a deliberate change"
    );
}

#[test]
fn bad_input_is_refused_not_panicked() {
    let (p, ix) = torus(8, 6);
    let o = Options::default();
    assert_eq!(unwrap(&p, &ix[..4], &o), Err(XatlasError::IndexCount(4)));
    assert_eq!(unwrap(&p, &[], &o), Err(XatlasError::IndexCount(0)));
    assert!(matches!(
        unwrap(&p, &[0, 1, 999], &o),
        Err(XatlasError::IndexRange { index: 999, .. })
    ));
    let mut bad = p.clone();
    bad[3][1] = f32::NAN;
    assert_eq!(
        unwrap(&bad, &ix, &o),
        Err(XatlasError::NonFinitePosition(3))
    );
    assert_eq!(
        unwrap(&p, &ix, &Options { resolution: 0, ..o }),
        Err(XatlasError::Resolution(0))
    );
    assert_eq!(
        unwrap(&p, &ix, &Options { padding: 1000, ..o }),
        Err(XatlasError::Padding(1000))
    );
    let one = Options {
        variant: Variant::MultiThreaded(1),
        ..o
    };
    assert_eq!(unwrap(&p, &ix, &one), Err(XatlasError::Threads(1)));
}
