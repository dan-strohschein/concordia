//! Hardware traversal (M9 9.0c): the GPU tracer finds hits with the device's ray queries where they
//! are accelerated, else with its software BVH; both trace the same image (the same random
//! streams, the same hits).

mod common;

use std::sync::Arc;

use common::{compiler, lit_boxes as scene, mean_value as mean, rmse};
use concordia_pathtrace::{GpuTracer, Settings, Traversal};

/// The device, when it has ray queries.
fn ray_query_device() -> Option<Arc<dyn concordia_rhi::Device>> {
    let device: Arc<dyn concordia_rhi::Device> =
        Arc::from(concordia_rhi_metal::new_headless().ok()?);
    if !device.caps().ray_tracing {
        eprintln!("no ray queries on this device: skipped");
        return None;
    }
    Some(device)
}

#[test]
fn hardware_and_software_traversal_trace_the_same_image() {
    let Some(device) = ray_query_device() else {
        return;
    };
    let soft = GpuTracer::with_traversal(device.clone(), &compiler(), Traversal::Software).unwrap();
    let hard = GpuTracer::with_traversal(device, &compiler(), Traversal::Hardware).unwrap();
    assert_eq!(
        (soft.traversal(), hard.traversal()),
        (Traversal::Software, Traversal::Hardware)
    );
    let scene = scene();
    let settings = Settings {
        width: 48,
        height: 32,
        spp: 64,
        seed: 7,
        max_bounces: 4,
        threads: None,
        firefly_cap: None,
    };
    let (a, b) = (
        soft.render(&scene, &settings).unwrap(),
        hard.render(&scene, &settings).unwrap(),
    );
    let m = mean(&a);
    assert!(m > 0.01, "the scene is lit: {m}");
    assert!(
        (mean(&b) - m).abs() <= 0.005 * m,
        "means {m} and {}",
        mean(&b)
    );
    assert!(
        rmse(&a, &b) <= 0.02 * m,
        "per pixel: rmse {} of mean {m}",
        rmse(&a, &b)
    );
}

#[test]
fn the_tracer_traverses_in_hardware_where_it_is_accelerated() {
    let Ok(device) = concordia_rhi_metal::new_headless() else {
        return;
    };
    let device: Arc<dyn concordia_rhi::Device> = Arc::from(device);
    let caps = device.caps();
    let want = match caps.ray_tracing && caps.hw_ray_tracing {
        true => Traversal::Hardware,
        false => Traversal::Software,
    };
    let tracer = GpuTracer::new(device, &compiler()).unwrap();
    assert_eq!(tracer.traversal(), want);
}

#[test]
#[ignore = "timing: cargo nextest run --release --run-ignored only -E 'test(traversal_speed)'"]
fn traversal_speed() {
    let Some(device) = ray_query_device() else {
        return;
    };
    let scene = scene();
    let settings = Settings {
        width: 1024,
        height: 576,
        spp: 256,
        seed: 3,
        max_bounces: 8,
        threads: None,
        firefly_cap: None,
    };
    for t in [Traversal::Software, Traversal::Hardware] {
        let tracer = GpuTracer::with_traversal(device.clone(), &compiler(), t).unwrap();
        tracer
            .render(&scene, &Settings { spp: 4, ..settings })
            .unwrap();
        let start = std::time::Instant::now();
        tracer.render(&scene, &settings).unwrap();
        println!("{t:?}: {:.2} s", start.elapsed().as_secs_f64());
    }
}
