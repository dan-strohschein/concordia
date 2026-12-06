//! Spike S2 (M6 6.0b, throwaway): median parse time of one scene over 20 runs.

use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: spike_parse_bench <file.scene.ron>")?;
    let text = std::fs::read_to_string(&path)?;
    concordia_scene::spike_parse(&text)?; // warm-up
    let mut times: Vec<f64> = (0..20)
        .map(|_| {
            let start = Instant::now();
            concordia_scene::spike_parse(std::hint::black_box(&text)).map(|()| start.elapsed())
        })
        .map(|t| t.map(|d| d.as_secs_f64() * 1e3))
        .collect::<Result<_, _>>()?;
    times.sort_by(f64::total_cmp);
    println!(
        "{path}: {} bytes, parse median {:.3} ms (min {:.3}, max {:.3}) over 20",
        text.len(),
        (times[9] + times[10]) / 2.0,
        times[0],
        times[19]
    );
    Ok(())
}
