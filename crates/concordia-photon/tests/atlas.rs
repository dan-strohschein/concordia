//! The surface cache's atlas (M9 9.3a): deterministic allocation that reuses freed space, and the
//! per-frame capture budget.

use concordia_photon::atlas::{Atlas, CaptureRequest, schedule};

#[test]
fn atlas_allocation_is_deterministic_and_reuses_freed_space() {
    let sizes = [(64, 32), (16, 16), (128, 128), (8, 40), (32, 32), (16, 16)];
    let run = || {
        let mut atlas = Atlas::new(512).unwrap();
        sizes
            .iter()
            .map(|&(w, h)| atlas.alloc(w, h).expect("room"))
            .collect::<Vec<_>>()
    };
    let first = run();
    assert_eq!(first, run(), "the same rectangles every time");
    for (r, &(w, h)) in first.iter().zip(&sizes) {
        assert!(r.width >= w && r.height >= h, "{r:?} holds {w} × {h}");
    }
    for (i, a) in first.iter().enumerate() {
        for b in &first[i + 1..] {
            assert!(!a.overlaps(b), "{a:?} and {b:?} overlap");
        }
    }
    let mut atlas = Atlas::new(512).unwrap();
    let placed: Vec<_> = sizes
        .iter()
        .map(|&(w, h)| atlas.alloc(w, h).unwrap())
        .collect();
    let used = atlas.used_texels();
    atlas.free(placed[2]);
    assert!(atlas.used_texels() < used, "freeing returns texels");
    let again = atlas.alloc(128, 128).expect("the freed space");
    assert_eq!(again, placed[2], "a freed rectangle is reused");
}

#[test]
fn a_full_atlas_refuses_and_bad_sizes_are_errors() {
    let mut atlas = Atlas::new(64).unwrap();
    assert!(atlas.alloc(64, 64).is_some());
    assert!(atlas.alloc(1, 1).is_none(), "full");
    assert!(Atlas::new(100).is_err(), "not a power of two");
    assert!(Atlas::new(0).is_err());
    let mut atlas = Atlas::new(64).unwrap();
    assert!(atlas.alloc(0, 4).is_none(), "nothing to place");
    assert!(atlas.alloc(65, 1).is_none(), "wider than the atlas");
}

#[test]
fn capture_respects_the_per_frame_budget_and_prioritizes_by_screen_size() {
    let requests = [
        CaptureRequest {
            card: 0,
            texels: 1000,
            screen: 50.0,
        },
        CaptureRequest {
            card: 1,
            texels: 4000,
            screen: 400.0,
        },
        CaptureRequest {
            card: 2,
            texels: 2000,
            screen: 200.0,
        },
        CaptureRequest {
            card: 3,
            texels: 500,
            screen: 200.0,
        },
        CaptureRequest {
            card: 4,
            texels: 9000,
            screen: 10.0,
        },
    ];
    let picked = schedule(&requests, 7000);
    assert_eq!(
        picked,
        [1, 2, 3],
        "largest on screen first, ties by card, within the budget"
    );
    let texels: u64 = picked.iter().map(|&c| requests[c as usize].texels).sum();
    assert!(texels <= 7000);
    assert_eq!(
        schedule(&requests, 7600),
        [1, 2, 3, 0],
        "smaller ones fill what's left"
    );
    assert_eq!(
        schedule(&requests, 100),
        [1],
        "the first is captured even over budget"
    );
    assert!(schedule(&requests, 0).is_empty(), "no budget, no capture");
    assert_eq!(schedule(&requests, 7000), picked, "deterministic");
}

#[test]
fn a_full_atlas_takes_smaller_squares_and_what_is_freed() {
    let mut atlas = Atlas::new(64).unwrap();
    let big = atlas.alloc(32, 32).unwrap();
    for _ in 0..2 {
        atlas.alloc(32, 32).unwrap();
    }
    atlas.alloc(16, 16).unwrap();
    assert!(atlas.alloc(32, 32).is_none(), "only 16s are left");
    assert!(atlas.alloc(64, 64).is_none());
    assert!(atlas.alloc(16, 16).is_some(), "a smaller square still fits");
    atlas.free(big);
    assert!(atlas.alloc(32, 32).is_some(), "the freed square is found");
}

/// A crowd asks for thousands of cards a full atlas can't hold, every frame (M7 7.0d).
#[test]
fn asking_a_full_atlas_again_is_cheap() {
    let mut atlas = Atlas::new(1024).unwrap();
    while atlas.alloc(4, 4).is_some() {}
    let start = std::time::Instant::now();
    for _ in 0..50_000 {
        assert!(atlas.alloc(4, 4).is_none());
    }
    // Searching its 65,536 squares each time takes over ten seconds.
    assert!(start.elapsed().as_secs_f32() < 1.0, "{:?}", start.elapsed());
}
