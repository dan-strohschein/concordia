//! The firefly cap (M9 9.0c): each sample of light that reached the camera over two or more
//! surfaces is limited to the cap's luminance; light over one surface (direct light, from both
//! light sampling and bounces that land on a light) is exact. On every backend.

mod common;

use common::{backends, lit_boxes, lit_boxes_brighter, mean_value, rmse};
use concordia_pathtrace::{Backend, FireflyCap, HdrImage, Settings, render};

fn settings(max_bounces: u32, cap: Option<f32>) -> Settings {
    Settings {
        width: 32,
        height: 24,
        spp: 32,
        seed: 5,
        max_bounces,
        threads: None,
        firefly_cap: cap.map(|c| FireflyCap::new(c).unwrap()),
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn draw(backend: &Backend, s: &Settings) -> HdrImage {
    render(&lit_boxes(), s, backend).unwrap()
}

#[test]
fn a_firefly_cap_is_finite_and_positive() {
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(FireflyCap::new(bad).is_err(), "{bad} is refused");
    }
    assert_eq!(FireflyCap::new(10.0).unwrap().exposed(), 10.0);
    assert_eq!(FireflyCap::new(10.0).unwrap().nits(0.01), 1000.0);
}

/// One bounce gives only direct light, so even a tiny cap leaves the image as it was.
#[test]
fn a_firefly_cap_leaves_direct_light_exact() {
    for (name, backend) in backends() {
        let free = draw(&backend, &settings(1, None));
        let capped = draw(&backend, &settings(1, Some(1e-4)));
        assert!(mean_value(&free) > 0.01, "{name}: the scene is lit");
        assert_eq!(free.pixels, capped.pixels, "{name}: direct light is exact");
    }
}

/// A loose cap changes nothing. A tight one adds to the direct image (exposed) no more than the
/// cap for each capped term of each sample (a light sample and a hit per bounce past the first).
#[test]
fn a_firefly_cap_bounds_each_sample_of_indirect_light() {
    let (cap, bounces) = (0.0005, 8);
    for (name, backend) in backends() {
        let direct = draw(&backend, &settings(1, None));
        let free = draw(&backend, &settings(bounces, None));
        let loose = draw(&backend, &settings(bounces, Some(1e30)));
        let tight = draw(&backend, &settings(bounces, Some(cap)));
        assert_eq!(
            free.pixels, loose.pixels,
            "{name}: a loose cap changes nothing"
        );
        let bound = 2.0 * f64::from(bounces - 1) * f64::from(cap);
        let indirect = mean_value(&free) - mean_value(&direct);
        assert!(
            indirect > 10.0 * bound,
            "{name}: indirect light to cap ({indirect} vs {bound})"
        );
        for (k, (t, d)) in tight.pixels.iter().zip(&direct.pixels).enumerate() {
            for c in 0..3 {
                let (t, d) = (f64::from(t[c]), f64::from(d[c]));
                let slack = 1e-5 * d.abs() + 1e-7;
                assert!(
                    t >= d - slack && t <= d + bound + slack,
                    "{name}: pixel {k} channel {c}: capped {t}, direct {d}, bound {bound}"
                );
            }
        }
    }
}

/// The cap is in exposed units (1: the exposure's white), so a scene eight times brighter and
/// exposed eight times lower is capped alike: a sunlit room isn't darkened more than a lamplit one.
#[test]
fn a_firefly_cap_follows_the_exposure() {
    for (name, backend) in backends() {
        let s = settings(8, Some(0.05));
        let dim = render(&lit_boxes(), &s, &backend).unwrap();
        let bright = render(&lit_boxes_brighter(8.0), &s, &backend).unwrap();
        let m = mean_value(&dim);
        let apart = rmse(&dim, &bright);
        assert!(apart <= 1e-4 * m, "{name}: rmse {apart} of mean {m}");
    }
}

/// The GPU caps as the CPU does: their capped images differ no more than two CPU seeds do.
#[test]
fn gpu_and_cpu_cap_alike() {
    let Some((_, gpu)) = backends().into_iter().find(|(n, _)| *n == "gpu") else {
        return;
    };
    let at = |seed| Settings {
        width: 16,
        height: 12,
        spp: 2048,
        seed,
        ..settings(8, Some(0.05))
    };
    let (cpu_a, cpu_b, gpu_a) = (
        draw(&Backend::Cpu, &at(1)),
        draw(&Backend::Cpu, &at(2)),
        draw(&gpu, &at(3)),
    );
    let (noise, apart) = (rmse(&cpu_a, &cpu_b), rmse(&gpu_a, &cpu_a));
    assert!(
        apart <= 1.5 * noise,
        "gpu vs cpu rmse {apart}, noise {noise}"
    );
    let (g, c) = (mean_value(&gpu_a), mean_value(&cpu_a));
    assert!((g - c).abs() <= 0.01 * c, "means {g} vs {c}");
}
