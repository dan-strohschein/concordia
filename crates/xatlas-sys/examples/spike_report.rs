//! M15 spike 15.0b: measures xatlas on the 15.0a corpus and prints a Markdown table.
//!
//! `cargo run --release -p xatlas-sys --example spike_report` (timings: median of 5, needs an idle
//! machine). `-- --no-time` skips timing; `--normalise` scales each mesh to a unit diagonal first, `--unit-area` to a mean triangle area of 1; `-- --png <dir>` writes layout PNGs for three meshes.

use std::path::{Path, PathBuf};
use std::time::Instant;

use concordia_unwrap::corpus::{Corpus, CorpusError, NAMES};
use concordia_unwrap::{MetricSettings, UvMesh, measure, uv_hash};
use xatlas_sys::safe::{Options, Unwrapped, Variant, unwrap};

const RESOLUTION: u32 = 1024;
const PADDING: u32 = 2;
const PNG_MESHES: [&str; 3] = ["obj_rock", "fox", "flight_helmet"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let time = !args.iter().any(|a| a == "--no-time");
    let normalise = args.iter().any(|a| a == "--normalise");
    let area = args.iter().any(|a| a == "--unit-area");
    let png_dir = args
        .iter()
        .position(|a| a == "--png")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let all = std::thread::available_parallelism()
        .map_or(2, |n| n.get() as u32)
        .clamp(2, 256);
    println!(
        "xatlas {} · resolution {RESOLUTION}, padding {PADDING} · MT = {all} threads\n",
        xatlas_sys::XATLAS_COMMIT
    );
    println!(
        "| mesh | tris | L2 | L∞ | flips | overlaps | charts (xatlas) | util | seams (norm) | split | atlases (size) | out□ | unparam. v | hash ST | ST=MT2=MT8, run-to-run | t ST ms | t MT ms |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let corpus = Corpus::workspace();
    for name in NAMES {
        match corpus.load(name) {
            Ok(mesh) => row(
                name,
                &scaled(mesh.positions, &mesh.indices, normalise, area),
                &mesh.indices,
                time,
                all,
                png_dir.as_deref(),
            ),
            Err(CorpusError::Missing { path, .. }) => {
                println!("| {name} | skipped: {} missing |", path.display())
            }
            Err(e) => println!("| {name} | load error: {e} |"),
        }
    }
    Ok(())
}

fn opts(variant: Variant) -> Options {
    Options {
        resolution: RESOLUTION,
        padding: PADDING,
        variant,
        brute_force: false,
    }
}

fn row(name: &str, p: &[[f32; 3]], ix: &[u32], time: bool, all: u32, png: Option<&Path>) {
    let st = match unwrap(p, ix, &opts(Variant::SingleThreaded)) {
        Ok(u) => u,
        Err(e) => return println!("| {name} | {} | xatlas error: {e} |", ix.len() / 3),
    };
    let hash = |u: &Unwrapped| uv_hash(&u.uvs, &u.indices);
    let h = hash(&st);
    let variants = [
        Variant::SingleThreaded,
        Variant::MultiThreaded(2),
        Variant::MultiThreaded(8),
    ];
    let same = variants.iter().all(|&v| {
        (0..2).all(|_| unwrap(p, ix, &opts(v)).is_ok_and(|u| hash(&u) == h && u.xref == st.xref))
    });
    let positions: Vec<[f32; 3]> = st.xref.iter().map(|&i| p[i as usize]).collect();
    let mesh = UvMesh {
        positions: &positions,
        indices: &st.indices,
        uvs: &st.uvs,
    };
    let settings = MetricSettings {
        resolution: RESOLUTION,
        padding_texels: PADDING,
    };
    let m = match measure(&mesh, &settings) {
        Ok(m) => m,
        Err(e) => return println!("| {name} | {} | metrics error: {e} |", ix.len() / 3),
    };
    let (t_st, t_mt) = if time {
        (
            median_ms(|| drop(unwrap(p, ix, &opts(Variant::SingleThreaded)))),
            median_ms(|| drop(unwrap(p, ix, &opts(Variant::MultiThreaded(all))))),
        )
    } else {
        (f64::NAN, f64::NAN)
    };
    println!(
        "| {name} | {} | {:.3} | {:.2} | {} | {} | {} ({}) | {:.3} | {:.1} ({:.2}) | {:.3} | {} ({}×{}) | {} | {} | {} | {} | {:.1} | {:.1} |",
        ix.len() / 3,
        m.l2_stretch,
        m.linf_stretch,
        m.flips,
        m.overlaps,
        m.charts,
        st.charts,
        m.utilisation,
        m.seam_length,
        m.seam_length_normalised,
        st.uvs.len() as f64 / p.len() as f64,
        st.atlases,
        st.size[0],
        st.size[1],
        m.out_of_unit_square,
        st.unparameterised,
        hex8(&h),
        if same { "yes" } else { "**NO**" },
        t_st,
        t_mt
    );
    if let Some(dir) = png.filter(|_| PNG_MESHES.contains(&name)) {
        let path = dir.join(format!("m15-15.0b-layout-{name}.png"));
        if let Err(e) = write_layout(&path, &st) {
            eprintln!("{name}: png: {e}");
        }
    }
}

fn hex8(h: &[u8; 32]) -> String {
    h[..4].iter().map(|b| format!("{b:02x}")).collect()
}

fn median_ms(mut f: impl FnMut()) -> f64 {
    let mut t: Vec<f64> = (0..5)
        .map(|_| {
            let s = Instant::now();
            f();
            s.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    t.sort_by(f64::total_cmp);
    t[2]
}

/// Draws every triangle edge light grey and chart boundaries (edges used once) black.
fn write_layout(path: &Path, u: &Unwrapped) -> Result<(), Box<dyn std::error::Error>> {
    const N: usize = 1024;
    let mut img = vec![255u8; N * N];
    let mut edges = std::collections::BTreeMap::new();
    for t in u.indices.as_chunks::<3>().0 {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edges.entry((a.min(b), a.max(b))).or_insert(0u32) += 1;
        }
    }
    for pass in [false, true] {
        for (&(a, b), &n) in &edges {
            if (n == 1) == pass {
                line(
                    &mut img,
                    N,
                    u.uvs[a as usize],
                    u.uvs[b as usize],
                    if pass { 0 } else { 200 },
                );
            }
        }
    }
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, N as u32, N as u32);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&img)?;
    Ok(())
}

fn line(img: &mut [u8], n: usize, a: [f32; 2], b: [f32; 2], v: u8) {
    let s = (n - 1) as f32;
    let (x0, y0, x1, y1) = (a[0] * s, (1.0 - a[1]) * s, b[0] * s, (1.0 - b[1]) * s);
    let steps = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as usize).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        if (0.0..=s).contains(&x) && (0.0..=s).contains(&y) {
            img[y.round() as usize * n + x.round() as usize] = v;
        }
    }
}

/// Scales positions about the origin so the bounding box diagonal is 1 (xatlas's weld epsilon is absolute).
fn unit_diagonal(p: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in p {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let d = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt();
    if d <= 0.0 || !d.is_finite() {
        return p.to_vec();
    }
    p.iter().map(|v| [v[0] / d, v[1] / d, v[2] / d]).collect()
}

/// Scales positions so the mean triangle area is 1 (xatlas's area and weld epsilons are absolute).
fn unit_mean_area(p: &[[f32; 3]], ix: &[u32]) -> Vec<[f32; 3]> {
    let mut sum = 0.0f64;
    for t in ix.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| p[i as usize].map(f64::from));
        let (u, v) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        sum += 0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    }
    let mean = sum / (ix.len() / 3).max(1) as f64;
    if mean <= 0.0 || !mean.is_finite() {
        return p.to_vec();
    }
    let s = (1.0 / mean.sqrt()) as f32;
    p.iter().map(|v| [v[0] * s, v[1] * s, v[2] * s]).collect()
}

/// The positions the run unwraps: as loaded, or rescaled by `--normalise` / `--unit-area`.
fn scaled(p: Vec<[f32; 3]>, ix: &[u32], normalise: bool, area: bool) -> Vec<[f32; 3]> {
    if area {
        unit_mean_area(&p, ix)
    } else if normalise {
        unit_diagonal(&p)
    } else {
        p
    }
}
