//! Procedural textures (M3 phase 3.7b): tileable noise and patterns as PNG, made on the CPU.

use concordia_gen::ProviderRegistry;
use serde_json::{Value, json};

/// RGBA8 pixels and the size.
fn generate(request: Value, seed: u64) -> (Vec<[u8; 4]>, u32, Vec<u8>) {
    let registry = ProviderRegistry::procedural();
    let out = registry
        .get("texture")
        .unwrap()
        .generate(
            &request,
            seed,
            &concordia_gen::GenContext::new(std::path::Path::new(".")),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let decoder = png::Decoder::new(std::io::Cursor::new(out.bytes.clone()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    let pixels = buf[..info.buffer_size()]
        .chunks(4)
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect();
    (pixels, info.width, out.bytes)
}

/// A tileable noise wraps: the step from the last column to the first (and the last row to the
/// first) is no larger than the largest step between neighbours inside the image.
#[test]
fn tileable_noise_texture_wraps_seamlessly() {
    for kind in ["Value", "Worley"] {
        let (p, w, _) = generate(
            json!({"size": 64, "pattern": {"Noise": {"kind": kind, "cells": 4, "octaves": 3}},
                   "colors": [[0, 0, 0, 255], [255, 255, 255, 255]]}),
            5,
        );
        let w = w as usize;
        let at = |x: usize, y: usize| i32::from(p[y * w + x][0]);
        let inside = (0..w)
            .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
            .map(|(x, y)| {
                (at(x, y) - at(x + 1, y))
                    .abs()
                    .max((at(y, x) - at(y, x + 1)).abs())
            })
            .max()
            .unwrap();
        let seam = (0..w)
            .map(|i| {
                (at(w - 1, i) - at(0, i))
                    .abs()
                    .max((at(i, w - 1) - at(i, 0)).abs())
            })
            .max()
            .unwrap();
        assert!(seam <= inside, "{kind}: seam {seam} > inside {inside}");
        assert!(inside > 0, "{kind}: not flat");
    }
}

/// A 64 px checker of 8 cells has 8 px squares: (0, 0) is the first colour, (8, 0) the second,
/// (8, 8) the first again. Stripes of 4 alternate every 16 px along x.
#[test]
fn patterns_have_their_cells() {
    let colors = json!([[255, 0, 0, 255], [0, 0, 255, 255]]);
    let (p, w, _) = generate(
        json!({"size": 64, "pattern": {"Checker": {"cells": 8}}, "colors": colors}),
        0,
    );
    let at = |x: usize, y: usize| p[y * w as usize + x];
    assert_eq!(
        (at(0, 0), at(8, 0), at(8, 8), at(15, 7)),
        (
            [255, 0, 0, 255],
            [0, 0, 255, 255],
            [255, 0, 0, 255],
            [0, 0, 255, 255]
        )
    );
    let (p, w, _) = generate(
        json!({"size": 64, "pattern": {"Stripes": {"count": 4}}, "colors": colors}),
        0,
    );
    let at = |x: usize, y: usize| p[y * w as usize + x];
    assert_eq!(
        (at(0, 30), at(16, 30), at(32, 0)),
        ([255, 0, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255])
    );
}

/// The same request and seed give the same PNG bytes; another seed changes noise.
#[test]
fn textures_are_deterministic() {
    let req = json!({"size": 32, "pattern": {"Noise": {"kind": "Value", "cells": 4, "octaves": 2}}, "colors": [[0, 0, 0, 255], [255, 255, 255, 255]]});
    assert_eq!(generate(req.clone(), 1).2, generate(req.clone(), 1).2);
    assert_ne!(generate(req.clone(), 1).2, generate(req, 2).2);
}

/// Sizes are powers of two from 4 to 4096 and cells divide the size.
#[test]
fn bad_texture_requests_are_refused() {
    let registry = ProviderRegistry::procedural();
    let colors = json!([[0, 0, 0, 255], [255, 255, 255, 255]]);
    for (request, field) in [
        (
            json!({"size": 100, "pattern": {"Checker": {"cells": 4}}, "colors": colors}),
            "size",
        ),
        (
            json!({"size": 8192, "pattern": {"Checker": {"cells": 4}}, "colors": colors}),
            "size",
        ),
        (
            json!({"size": 64, "pattern": {"Checker": {"cells": 7}}, "colors": colors}),
            "cells",
        ),
        (
            json!({"size": 64, "pattern": {"Noise": {"kind": "Value", "cells": 4, "octaves": 0}}, "colors": colors}),
            "octaves",
        ),
    ] {
        let err = registry
            .get("texture")
            .unwrap()
            .generate(
                &request,
                0,
                &concordia_gen::GenContext::new(std::path::Path::new(".")),
            )
            .unwrap_err()
            .to_string();
        assert!(err.contains(field), "{request}: {err}");
    }
}

/// The largest step in channel `c` between horizontal or vertical neighbours.
fn largest_step(p: &[[u8; 4]], w: usize, c: usize) -> i32 {
    let at = |x: usize, y: usize| i32::from(p[y * w + x][c]);
    (0..w)
        .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
        .map(|(x, y)| {
            (at(x, y) - at(x + 1, y))
                .abs()
                .max((at(y, x) - at(y, x + 1)).abs())
        })
        .max()
        .unwrap()
}

/// The largest alpha on the ring of pixels at least `from` (a share of the half size) from the
/// centre, and the alpha at the centre.
fn ring_and_centre_alpha(p: &[[u8; 4]], w: usize, from: f32) -> (u8, u8) {
    let half = w as f32 / 2.0;
    let ring = (0..w * w)
        .filter(|i| {
            let (x, y) = ((i % w) as f32 + 0.5 - half, (i / w) as f32 + 0.5 - half);
            (x * x + y * y).sqrt() >= from * half
        })
        .map(|i| p[i][3])
        .max()
        .unwrap();
    (ring, p[(w / 2) * w + w / 2][3])
}

/// A radial mask makes a soft sprite (the particles' smoke puff, M11 post-close fix): the noise
/// fades to the first colour (clear) toward a circle's edge, so the quad's border and corners
/// are clear, the centre isn't, and no neighbouring texels step by more than a few levels.
#[test]
fn radial_mask_fades_noise_to_clear_at_the_edge() {
    let request = |mask: Value| {
        let mut r = json!({"size": 128, "pattern": {"Noise": {"kind": "Value", "cells": 4, "octaves": 3}},
                           "colors": [[255, 255, 255, 0], [228, 226, 222, 255]]});
        if !mask.is_null() {
            r["mask"] = mask;
        }
        r
    };
    let (plain, w, _) = generate(request(Value::Null), 11);
    let (masked, _, _) = generate(request(json!("Radial")), 11);
    let w = w as usize;
    let (plain_ring, _) = ring_and_centre_alpha(&plain, w, 0.95);
    let (ring, centre) = ring_and_centre_alpha(&masked, w, 0.95);
    assert!(
        plain_ring > 64,
        "unmasked noise reaches the edge: {plain_ring}"
    );
    assert!(ring <= 2, "masked: alpha {ring} near the edge (want ≤ 2)");
    assert!(centre >= 64, "masked: alpha {centre} at the centre");
    let step = largest_step(&masked, w, 3);
    assert!(
        step <= 16,
        "masked: alpha steps by {step} between neighbours"
    );
}

/// `Flat` is the second colour everywhere; under a radial mask it is a soft round glow (the
/// sparks', embers' and motes' sprite): full at the centre, clear at the edge, smooth between.
#[test]
fn flat_pattern_under_a_radial_mask_is_a_soft_glow() {
    let colors = json!([[255, 255, 255, 0], [255, 255, 255, 255]]);
    let (flat, w, _) = generate(json!({"size": 64, "pattern": "Flat", "colors": colors}), 0);
    assert!(flat.iter().all(|p| *p == [255, 255, 255, 255]));
    let (glow, w2, _) = generate(
        json!({"size": 64, "pattern": "Flat", "colors": colors, "mask": "Radial"}),
        0,
    );
    assert_eq!(w, w2);
    let w = w as usize;
    let (ring, centre) = ring_and_centre_alpha(&glow, w, 0.95);
    assert!(ring <= 2, "glow: alpha {ring} near the edge");
    assert!(centre >= 250, "glow: alpha {centre} at the centre");
    let step = largest_step(&glow, w, 3);
    assert!(step <= 16, "glow: alpha steps by {step} between neighbours");
}
