//! Golden-image harness: FLIP compare, failure artifacts, blessing rules (M1 phase 1.2b; planned for 1.5a).

use concordia_testkit::golden::{
    Golden, GoldenError, RgbaImage, Tolerance, flip_score, flip_score_masked,
};

fn gradient(width: u32, height: u32, shift: u32) -> RgbaImage {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let v = (((x + shift) * 255) / width).min(255) as u8;
            pixels.extend_from_slice(&[v, (y * 255 / height) as u8, 128, 255]);
        }
    }
    RgbaImage::new(width, height, pixels).unwrap()
}

fn store(dir: &tempfile::TempDir, bless: bool, ci: bool) -> Golden {
    Golden::new(
        dir.path().join("golden"),
        dir.path().join("failures"),
        bless,
        ci,
    )
}

#[test]
fn identical_images_have_zero_flip() {
    let score = flip_score(&gradient(64, 64, 0), &gradient(64, 64, 0)).unwrap();
    assert_eq!(score.mean, 0.0);
    assert_eq!(score.p99, 0.0);
}

#[test]
fn one_pixel_change_is_below_default_tolerance_but_large_shift_is_not() {
    let base = gradient(128, 128, 0);
    let mut one = base.clone();
    one.pixels_mut()[0..3].copy_from_slice(&[255, 0, 0]);
    assert!(Tolerance::default().accepts(&flip_score(&base, &one).unwrap()));
    let shifted = gradient(128, 128, 40);
    assert!(!Tolerance::default().accepts(&flip_score(&base, &shifted).unwrap()));
}

#[test]
fn image_size_mismatch_is_an_error_not_a_panic() {
    assert!(flip_score(&gradient(8, 8, 0), &gradient(8, 9, 0)).is_err());
    assert!(RgbaImage::new(2, 2, vec![0; 15]).is_err());
}

/// `base` with its left `columns` columns inverted.
fn left_inverted(base: &RgbaImage, columns: u32) -> RgbaImage {
    let mut out = base.clone();
    let width = base.width() as usize;
    for (i, p) in out.pixels_mut().chunks_mut(4).enumerate() {
        if ((i % width) as u32) < columns {
            p[0] = 255 - p[0];
            p[1] = 255 - p[1];
            p[2] = 255 - p[2];
        }
    }
    out
}

/// The pixels of a `width` × `height` image whose column is in `columns`.
fn column_mask(width: u32, height: u32, columns: std::ops::Range<u32>) -> Vec<bool> {
    (0..width * height)
        .map(|i| columns.contains(&(i % width)))
        .collect()
}

#[test]
fn masked_flip_scores_only_the_masked_pixels() {
    let base = gradient(64, 64, 0);
    let changed = left_inverted(&base, 32);
    let full = flip_score(&base, &changed).unwrap();
    // FLIP filters spatially, so the right half is scored from a few columns past the change.
    let right = flip_score_masked(&base, &changed, &column_mask(64, 64, 40..64)).unwrap();
    let left = flip_score_masked(&base, &changed, &column_mask(64, 64, 0..32)).unwrap();
    assert!(full.mean > 0.1, "the change is large: {full:?}");
    assert!(right.mean < 0.01, "unchanged pixels score ~0: {right:?}");
    assert!(left.mean > full.mean * 1.5, "{left:?} against {full:?}");
    let all = flip_score_masked(&base, &changed, &[true; 64 * 64]).unwrap();
    assert!(
        (all.mean - full.mean).abs() < 1e-5,
        "{all:?} against {full:?}"
    );
}

#[test]
fn masked_flip_refuses_an_empty_or_misfit_mask() {
    let base = gradient(8, 8, 0);
    assert!(flip_score_masked(&base, &base, &[false; 64]).is_err());
    assert!(flip_score_masked(&base, &base, &[true; 63]).is_err());
    assert!(flip_score_masked(&base, &gradient(8, 9, 0), &[true; 64]).is_err());
}

#[test]
fn missing_golden_fails_with_bless_hint() {
    let dir = tempfile::tempdir().unwrap();
    let err = store(&dir, false, false)
        .check("suite", "new", &gradient(8, 8, 0))
        .unwrap_err();
    assert!(matches!(err, GoldenError::Missing { .. }), "{err}");
    assert!(err.to_string().contains("just bless"), "{err}");
}

#[test]
fn bless_overwrites_only_when_enabled_and_never_in_ci() {
    let dir = tempfile::tempdir().unwrap();
    let image = gradient(16, 16, 0);
    let err = store(&dir, true, true).check("s", "n", &image).unwrap_err();
    assert!(matches!(err, GoldenError::BlessInCi), "{err}");
    store(&dir, true, false).check("s", "n", &image).unwrap();
    assert!(dir.path().join("golden/s/n.png").exists());
    let changed = gradient(16, 16, 9);
    assert!(store(&dir, false, false).check("s", "n", &changed).is_err());
    store(&dir, true, false).check("s", "n", &changed).unwrap();
    store(&dir, false, false).check("s", "n", &changed).unwrap();
}

#[test]
fn is_blessing_only_when_enabled_and_not_in_ci() {
    let dir = tempfile::tempdir().unwrap();
    assert!(store(&dir, true, false).is_blessing());
    assert!(!store(&dir, false, false).is_blessing());
    assert!(!store(&dir, true, true).is_blessing());
}

#[test]
fn failure_writes_actual_expected_and_flip_heatmap() {
    let dir = tempfile::tempdir().unwrap();
    store(&dir, true, false)
        .check("s", "n", &gradient(32, 32, 0))
        .unwrap();
    let err = store(&dir, false, false)
        .check("s", "n", &gradient(32, 32, 20))
        .unwrap_err();
    assert!(matches!(err, GoldenError::Mismatch { .. }), "{err}");
    for kind in ["actual", "expected", "flip"] {
        assert!(
            dir.path().join(format!("failures/s/n.{kind}.png")).exists(),
            "{kind}"
        );
    }
}

#[test]
fn golden_names_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let err = store(&dir, true, false)
        .check("../escape", "n", &gradient(4, 4, 0))
        .unwrap_err();
    assert!(matches!(err, GoldenError::Name(_)), "{err}");
}

#[test]
fn png_bytes_decode_to_the_same_pixels_and_bad_bytes_are_an_error() {
    let image = gradient(8, 4, 3);
    let dir = tempfile::tempdir().unwrap();
    let golden = store(&dir, true, false);
    golden.check("png", "roundtrip", &image).unwrap();
    let bytes = std::fs::read(dir.path().join("golden/png/roundtrip.png")).unwrap();
    assert_eq!(RgbaImage::from_png(&bytes).unwrap(), image);
    assert!(matches!(
        RgbaImage::from_png(b"not a png"),
        Err(GoldenError::Io(_))
    ));
}

/// A store outside the repository (M5 5.9: the private port's goldens) reads its goldens there.
#[test]
fn a_store_at_other_folders_reads_its_goldens_there() {
    let dir = tempfile::tempdir().unwrap();
    let image = gradient(8, 8, 0);
    store(&dir, true, false)
        .check("suite", "shot", &image)
        .unwrap();
    let store = Golden::from_env_at(dir.path().join("golden"), dir.path().join("failures"));
    let score = store.check("suite", "shot", &image).unwrap();
    assert_eq!(score.mean, 0.0);
    let err = store.check("suite", "other", &image).unwrap_err();
    assert!(matches!(err, GoldenError::Missing { .. }), "{err}");
}
