//! The unwrapper report: metrics, determinism and times on the M15 corpus.
//!
//! `cargo run --release -p concordia-unwrap --example unwrap_report [-- --no-time] [--png] [--only a,b]`

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::Instant;

use concordia_core::jobs::JobSystem;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
use concordia_unwrap::corpus::{Corpus, CorpusError, CorpusMesh, NAMES};
use concordia_unwrap::{
    MetricSettings, UnwrapInput, UnwrapSettings, Unwrapped, UvMesh, measure, unwrap, unwrap_timed,
    uv_hash,
};

/// Meshes whose UV layout is drawn with `--png`.
const DRAWN: &[&str] = &[
    "obj_rock",
    "obj_torus",
    "fox",
    "flight_helmet",
    "gen_sdf_rock",
];

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let time = !args.iter().any(|a| a == "--no-time");
    let png = args.iter().any(|a| a == "--png");
    let only: Option<Vec<String>> = args
        .iter()
        .position(|a| a == "--only")
        .and_then(|i| args.get(i + 1))
        .map(|l| l.split(',').map(str::to_owned).collect());
    let all = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    println!(
        "| mesh | tris | L2 | L∞ | flips | overlaps | charts | util | seams (norm) | vert growth | 1/2/8 identical | uv_hash | t 1 thr (ms) | t {all} thr (ms) | pack {all} thr (ms) |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let corpus = Corpus::workspace();
    for name in NAMES {
        if only.as_ref().is_some_and(|o| !o.iter().any(|n| n == name)) {
            continue;
        }
        let mesh = match corpus.load(name) {
            Ok(m) => m,
            Err(e @ CorpusError::Missing { .. }) => {
                println!("| {name} | skipped: {e} |");
                continue;
            }
            Err(e) => return Err(format!("{name}: {e}").into()),
        };
        report(&mesh, time, all, png)?;
    }
    Ok(())
}

/// Prints one table row and optionally draws the layout.
fn report(mesh: &CorpusMesh, time: bool, all: usize, png: bool) -> Result<()> {
    let runs: Vec<Unwrapped> = [1, 2, 8]
        .iter()
        .map(|&t| run(mesh, t))
        .collect::<Result<_>>()?;
    let hashes: Vec<[u8; 32]> = runs.iter().map(|o| uv_hash(&o.uvs, &o.indices)).collect();
    let identical = hashes.windows(2).all(|w| w[0] == w[1]);
    let out = &runs[0];
    let positions: Vec<[f32; 3]> = out
        .xref
        .iter()
        .map(|&s| mesh.positions[s as usize])
        .collect();
    let m = measure(
        &UvMesh {
            positions: &positions,
            indices: &out.indices,
            uvs: &out.uvs,
        },
        &MetricSettings::default(),
    )
    .map_err(|e| format!("{}: measure: {e}", mesh.name))?;
    let (t1, tn, pack) = if time {
        let (t1, _) = median_ms(mesh, 1)?;
        let (tn, pack) = median_ms(mesh, all)?;
        (t1, tn, pack)
    } else {
        (f64::NAN, f64::NAN, f64::NAN)
    };
    println!(
        "| {} | {} | {:.3} | {:.2} | {} | {} | {} | {:.3} | {:.1} ({:.2}) | {:.2} | {} | {} | {:.1} | {:.1} | {:.1} |",
        mesh.name,
        mesh.indices.len() / 3,
        m.l2_stretch,
        m.linf_stretch,
        m.flips,
        m.overlaps,
        m.charts,
        m.utilisation,
        m.seam_length,
        m.seam_length_normalised,
        out.xref.len() as f64 / mesh.positions.len().max(1) as f64,
        if identical { "yes" } else { "NO" },
        hex8(&hashes[0]),
        t1,
        tn,
        pack,
    );
    if png && DRAWN.contains(&mesh.name) {
        draw(
            out,
            &target_dir().join(format!("m15-layout-{}.png", mesh.name)),
        )?;
    }
    Ok(())
}

/// Unwraps with the default settings on `threads` workers.
fn run(mesh: &CorpusMesh, threads: usize) -> Result<Unwrapped> {
    let jobs = JobSystem::new(NonZeroUsize::new(threads).ok_or("threads must be > 0")?)?;
    let input = UnwrapInput {
        positions: &mesh.positions,
        indices: &mesh.indices,
    };
    Ok(unwrap(&input, &UnwrapSettings::default(), &jobs)
        .map_err(|e| format!("{}: {e}", mesh.name))?)
}

/// Median wall time of five unwraps and of their packing stage, in milliseconds.
fn median_ms(mesh: &CorpusMesh, threads: usize) -> Result<(f64, f64)> {
    let jobs = JobSystem::new(NonZeroUsize::new(threads).ok_or("threads must be > 0")?)?;
    let input = UnwrapInput {
        positions: &mesh.positions,
        indices: &mesh.indices,
    };
    let mut times = Vec::new();
    let mut packs = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let (_, stages) = unwrap_timed(&input, &UnwrapSettings::default(), &jobs)?;
        times.push(start.elapsed().as_secs_f64() * 1e3);
        packs.push(stages.pack.as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    packs.sort_by(f64::total_cmp);
    Ok((times[2], packs[2]))
}

/// The first four hash bytes as hex.
fn hex8(h: &[u8; 32]) -> String {
    h[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// The workspace's `target/` directory.
fn target_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target")
}

/// Draws the layout at 1024²: triangles grey, chart outlines (UV boundary edges) white.
fn draw(out: &Unwrapped, path: &Path) -> Result<()> {
    const N: usize = 1024;
    let mut img = vec![0u8; N * N];
    let px = |uv: [f32; 2]| {
        [
            f64::from(uv[0]) * N as f64,
            (1.0 - f64::from(uv[1])) * N as f64,
        ]
    };
    for t in out.indices.as_chunks::<3>().0 {
        fill(
            &mut img,
            N,
            [
                px(out.uvs[t[0] as usize]),
                px(out.uvs[t[1] as usize]),
                px(out.uvs[t[2] as usize]),
            ],
        );
    }
    let mut edges: Vec<(u32, u32)> = out
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|t| (0..3).map(move |k| (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))))
        .collect();
    edges.sort_unstable();
    for g in edges.chunk_by(|a, b| a == b).filter(|g| g.len() == 1) {
        line(
            &mut img,
            N,
            px(out.uvs[g[0].0 as usize]),
            px(out.uvs[g[0].1 as usize]),
        );
    }
    let file = std::io::BufWriter::new(
        std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?,
    );
    let mut enc = png::Encoder::new(file, N as u32, N as u32);
    enc.set_color(png::ColorType::Grayscale);
    enc.write_header()?.write_image_data(&img)?;
    println!("wrote {}", path.display());
    Ok(())
}

/// Fills a triangle grey (pixel centres inside, either winding).
fn fill(img: &mut [u8], n: usize, [a, b, c]: [[f64; 2]; 3]) {
    let edge = |p: [f64; 2], q: [f64; 2], x: f64, y: f64| {
        (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
    };
    let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
    let x1 = (a[0].max(b[0]).max(c[0]).ceil() as usize).min(n - 1);
    let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
    let y1 = (a[1].max(b[1]).max(c[1]).ceil() as usize).min(n - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
            let w = [edge(a, b, fx, fy), edge(b, c, fx, fy), edge(c, a, fx, fy)];
            if w.iter().all(|&v| v >= 0.0) || w.iter().all(|&v| v <= 0.0) {
                img[y * n + x] = img[y * n + x].max(90);
            }
        }
    }
}

/// Draws a white line by sampling.
fn line(img: &mut [u8], n: usize, a: [f64; 2], b: [f64; 2]) {
    let steps = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil() as usize).max(1);
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let (x, y) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
        if x >= 0.0 && y >= 0.0 && (x as usize) < n && (y as usize) < n {
            img[y as usize * n + x as usize] = 255;
        }
    }
}
