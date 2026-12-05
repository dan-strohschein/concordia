//! The bindings match the vendored header and the C++ compiler's struct sizes.

use std::path::PathBuf;
use xatlas_sys::ffi;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn bindings_match_the_header_hash() {
    let header = std::fs::read(root().join("third_party/xatlas/source/xatlas_c.h")).unwrap();
    let expected = format!("// header blake3: {}", blake3::hash(&header).to_hex());
    let bindings =
        std::fs::read_to_string(root().join("crates/xatlas-sys/src/bindings.rs")).unwrap();
    assert!(
        bindings.lines().any(|l| l == expected),
        "xatlas_c.h changed: update src/bindings.rs by hand, then its hash line ({expected})"
    );
}

#[test]
fn struct_sizes_match_the_c_compiler() {
    let rust = [
        size_of::<ffi::xatlasChart>(),
        size_of::<ffi::xatlasVertex>(),
        size_of::<ffi::xatlasMesh>(),
        size_of::<ffi::xatlasAtlas>(),
        size_of::<ffi::xatlasMeshDecl>(),
        size_of::<ffi::xatlasChartOptions>(),
        size_of::<ffi::xatlasPackOptions>(),
    ];
    for (which, size) in rust.iter().enumerate() {
        // SAFETY: pure lookup.
        let c = unsafe { ffi::cm_xa_struct_size(which as u32) };
        assert_eq!(c, *size, "struct {which}");
    }
}

#[test]
fn transcendental_calls_are_routed_to_rust_libm() {
    // The archive's undefined symbols are what it imports from the platform.
    let syms = std::process::Command::new("nm")
        .arg("-u")
        .arg(env!("XATLAS_ARCHIVE"))
        .output();
    let Ok(out) = syms else { return };
    assert!(out.status.success(), "nm failed");
    let undefined = String::from_utf8_lossy(&out.stdout);
    for f in ["sinf", "cosf", "acosf", "atan2f", "qsort"] {
        assert!(
            !undefined.lines().any(|l| l
                .split_whitespace()
                .last()
                .is_some_and(|s| s.starts_with(&format!("{f}@")) || s == f)),
            "{f} is still imported from the platform libc"
        );
    }
}
