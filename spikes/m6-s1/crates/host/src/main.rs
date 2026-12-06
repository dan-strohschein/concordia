//! M6 spike S1 (throwaway): `s1 <wasm-dir> smoke|describe|gate|missing`.
#![allow(missing_docs)]

mod common;
mod policy;
mod shape_a;
mod shape_b;

use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use policy::{Gate, Glob};

const FUEL: u64 = 1 << 40;

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn gates() -> Vec<(&'static str, Gate)> {
    let globs = |ps: &[&str]| ps.iter().map(|p| Glob::new(p)).collect::<Vec<_>>();
    let allow5 = globs(&["scene.*", "asset.*", "material.*", "physics.*", "entity.*"]);
    let deny5 = globs(&["scene.*", "asset.*", "material.*", "physics.*", "terra.*"]);
    vec![
        ("no gate", Gate::Open),
        (
            "boolean, allowed",
            Gate::Boolean {
                read: false,
                mutate: true,
            },
        ),
        (
            "boolean, denied",
            Gate::Boolean {
                read: true,
                mutate: false,
            },
        ),
        (
            "glob x5, allowed (5th matches)",
            Gate::Scoped {
                read: vec![],
                mutate: allow5,
            },
        ),
        (
            "glob x5, denied",
            Gate::Scoped {
                read: vec![],
                mutate: deny5,
            },
        ),
    ]
}

fn smoke(dir: &Path) -> wasmtime::Result<()> {
    let engine = common::engine();
    let plugin: Arc<str> = "hello.wasm".into();
    let gate = Arc::new(Gate::Boolean {
        read: true,
        mutate: false,
    });
    let a = shape_a::load(
        &mut common::linker(&engine),
        &common::compile(&engine, &read(dir, "evolve_s1_hello_a.wasm"))?,
    )?;
    let b = shape_b::load(
        &mut common::linker(&engine),
        &common::compile(&engine, &read(dir, "evolve_s1_hello_b.wasm"))?,
    )?;
    let mut s = common::store(&engine, &plugin, &gate, FUEL);
    println!(
        "A describe: {:?}",
        a.describe(&mut s)?
            .methods
            .iter()
            .map(|m| &m.name)
            .collect::<Vec<_>>()
    );
    println!(
        "A hello.greet (denied): {:?}",
        a.call_method(&mut s, "hello.greet", "{}")?
    );
    println!("B extensions: {:?}", b.extensions());
    println!(
        "B describe: {:?}",
        b.describe(&mut s)?
            .methods
            .iter()
            .map(|m| &m.name)
            .collect::<Vec<_>>()
    );
    println!(
        "B hello.greet (denied): {:?}",
        b.call_method(&mut s, "hello.greet", "{}")?
    );
    Ok(())
}

fn describe(dir: &Path) -> wasmtime::Result<()> {
    let engine = common::engine();
    let plugin: Arc<str> = "hello.wasm".into();
    let gate = Arc::new(Gate::Open);
    for (shape, file) in [
        ("A", "evolve_s1_hello_a.wasm"),
        ("B", "evolve_s1_hello_b.wasm"),
    ] {
        let wasm = read(dir, file);
        let component = common::compile(&engine, &wasm)?;
        let t = Instant::now();
        let mut samples = Vec::new();
        if shape == "A" {
            let pre = shape_a::load(&mut common::linker(&engine), &component)?;
            println!(
                "{shape} load (link + pre + detect): {:.1} us",
                t.elapsed().as_secs_f64() * 1e6
            );
            for i in 0..60 {
                let t = Instant::now();
                let mut s = common::store(&engine, &plugin, &gate, FUEL);
                black_box(pre.describe(&mut s)?);
                if i >= 10 {
                    samples.push(t.elapsed().as_secs_f64() * 1e6);
                }
            }
        } else {
            let pre = shape_b::load(&mut common::linker(&engine), &component)?;
            println!(
                "{shape} load (link + pre + detect): {:.1} us",
                t.elapsed().as_secs_f64() * 1e6
            );
            for i in 0..60 {
                let t = Instant::now();
                let mut s = common::store(&engine, &plugin, &gate, FUEL);
                black_box(pre.describe(&mut s)?);
                if i >= 10 {
                    samples.push(t.elapsed().as_secs_f64() * 1e6);
                }
            }
        }
        println!(
            "{shape}: {} bytes; instantiate+describe median of {} = {:.2} us",
            wasm.len(),
            samples.len(),
            median(samples)
        );
    }
    Ok(())
}

fn gate(dir: &Path) -> wasmtime::Result<()> {
    let engine = common::engine();
    let plugin: Arc<str> = "hello.wasm".into();
    let component = common::compile(&engine, &read(dir, "evolve_s1_bench_a.wasm"))?;
    let pre = shape_a::load(&mut common::linker(&engine), &component)?;
    const N: u32 = 1000;
    const REPS: usize = 100;
    let arg = format!("{N} entity.spawn");
    for (name, g) in gates() {
        let g = Arc::new(g);
        let mut s = common::store(&engine, &plugin, &g, FUEL);
        let inst = pre.instance(&mut s)?;
        let one = inst.call_call_method(&mut s, "bench", "1 entity.spawn")?;
        let before = s.get_fuel()?;
        inst.call_call_method(&mut s, "bench", &arg)?.ok();
        let fuel = (before - s.get_fuel()?) as f64 / f64::from(N);
        let mut samples = Vec::with_capacity(REPS);
        for _ in 0..REPS {
            let t = Instant::now();
            black_box(inst.call_call_method(&mut s, "bench", &arg)?.ok());
            samples.push(t.elapsed().as_nanos() as f64 / f64::from(N));
        }
        let mut checks = Vec::with_capacity(REPS);
        for _ in 0..REPS {
            let t = Instant::now();
            for _ in 0..N {
                black_box(g.check(black_box(&plugin), black_box("entity.spawn")).ok());
            }
            checks.push(t.elapsed().as_nanos() as f64 / f64::from(N));
        }
        println!(
            "{name:32} guest->host call {:7.1} ns | gate check alone {:6.1} ns | fuel/call {:.0} | result: {:?}",
            median(samples),
            median(checks),
            fuel,
            one
        );
    }
    let read_only = Gate::Scoped {
        read: vec![Glob::new("entity.*")],
        mutate: vec![],
    };
    println!(
        "read denial (scoped): {:?}",
        read_only.check(&plugin, "scene.info")
    );
    Ok(())
}

fn missing(dir: &Path) -> wasmtime::Result<()> {
    let engine = common::engine();
    let plugin: Arc<str> = "hello.wasm".into();
    let gate = Arc::new(Gate::Open);
    let partial = common::compile(&engine, &read(dir, "evolve_s1_partial_a.wasm"))?;
    match shape_a::load(&mut common::linker(&engine), &partial) {
        Ok(_) => println!("A partial: loaded?!"),
        Err(e) => println!("A, component lacking exports, at load: {e:?}"),
    }
    let a = shape_a::load(
        &mut common::linker(&engine),
        &common::compile(&engine, &read(dir, "evolve_s1_hello_a.wasm"))?,
    )?;
    let mut s = common::store(&engine, &plugin, &gate, FUEL);
    println!(
        "A, SDK default for unwritten import-asset: {:?}",
        a.import_asset(&mut s, "x.obj", b"")?
    );
    let b = shape_b::load(
        &mut common::linker(&engine),
        &common::compile(&engine, &read(dir, "evolve_s1_hello_b.wasm"))?,
    )?;
    println!(
        "B, host call to an absent importer: {:?}",
        b.import_asset(&mut s, "x.obj", b"").err()
    );
    match shape_b::load(&mut common::linker(&engine), &partial) {
        Ok(_) => println!("B partial: loaded?!"),
        Err(e) => println!("B, component lacking the core export, at load: {e:?}"),
    }
    Ok(())
}

fn main() -> wasmtime::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(
        args.next()
            .expect("usage: s1 <wasm-dir> smoke|describe|gate|missing"),
    );
    match args.next().as_deref() {
        Some("smoke") => smoke(&dir),
        Some("describe") => describe(&dir),
        Some("gate") => gate(&dir),
        Some("missing") => missing(&dir),
        other => panic!("unknown command {other:?}"),
    }
}
