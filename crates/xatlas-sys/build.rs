//! Compiles the vendored xatlas twice (multi- and single-threaded) and Concordia's shim with `cc`.

use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let src = manifest.join("../../third_party/xatlas/source");
    let shim = manifest.join("shim");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", shim.display());
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .include(&src)
        .include(&shim)
        // C++14: the XA_MULTITHREADED=0 scheduler brace-initialises a struct with a default member initialiser.
        .std("c++14")
        .opt_level(2)
        .define("NDEBUG", None)
        .define("XATLAS_C_API", "1")
        // No fused multiply-add: x86 and ARM compute the same floats.
        .flag_if_supported("-ffp-contract=off")
        .flag_if_supported("-fno-exceptions")
        .flag_if_supported("-fno-rtti")
        .flag("-include")
        .flag(path(&shim.join("xatlas_libm.h")))
        .warnings(false);
    // Spike-only: XATLAS_SYS_NATIVE=math,qsort builds without those redirects, to measure them.
    println!("cargo:rerun-if-env-changed=XATLAS_SYS_NATIVE");
    let native = std::env::var("XATLAS_SYS_NATIVE").unwrap_or_default();
    if native.contains("math") {
        build.define("CM_XA_NATIVE_MATH", None);
    }
    if native.contains("qsort") {
        build.define("CM_XA_NATIVE_QSORT", None);
    }
    let objects_mt = build
        .clone()
        .define("XA_MULTITHREADED", "1")
        .file(src.join("xatlas.cpp"))
        .file(shim.join("concordia_xatlas.cpp"))
        .compile_intermediates();
    let objects_st = build
        .clone()
        .define("XA_MULTITHREADED", "0")
        .flag("-include")
        .flag(path(&shim.join("xatlas_st_rename.h")))
        .file(src.join("xatlas.cpp"))
        .out_dir(PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it")).join("st"))
        .compile_intermediates();
    cc::Build::new()
        .cpp(true)
        .objects(objects_mt)
        .objects(objects_st)
        .compile("concordia_xatlas");
    let out = std::env::var("OUT_DIR").expect("cargo sets it");
    println!("cargo:rustc-env=XATLAS_ARCHIVE={out}/libconcordia_xatlas.a");
}

fn path(p: &Path) -> &str {
    p.to_str().expect("UTF-8 path")
}
