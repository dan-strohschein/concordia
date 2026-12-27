//! Platform-independent path text and the stay-inside check (M19 19.7).

use std::path::Path;

use concordia_core::paths::{canonicalize, leaves_root, slashed};

#[test]
fn only_plain_relative_paths_stay_below_their_root() {
    for inside in ["", "a", "a/b.txt", "./a", "scenes/**"] {
        assert!(!leaves_root(Path::new(inside)), "{inside}");
    }
    for outside in ["/etc/passwd", "/", "..", "a/../../b", "../a"] {
        assert!(leaves_root(Path::new(outside)), "{outside}");
    }
    #[cfg(windows)]
    for outside in [r"\etc", r"C:\x", "C:x", r"\\server\share\x", r"a\..\..\b"] {
        assert!(leaves_root(Path::new(outside)), "{outside}");
    }
}

#[test]
fn path_text_uses_forward_slashes() {
    assert_eq!(
        slashed(&Path::new("a").join("b").join("c.ron")),
        "a/b/c.ron"
    );
}

#[test]
fn a_canonical_path_names_the_same_file_without_a_verbatim_prefix() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.txt"), "x").unwrap();
    let path = canonicalize(&dir.path().join(".").join("x.txt")).unwrap();
    assert!(path.is_absolute(), "{}", path.display());
    assert!(!slashed(&path).starts_with("//?/"), "{}", path.display());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
    assert!(canonicalize(&dir.path().join("missing")).is_err());
}
