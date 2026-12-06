//! Non-Rust WASM gameplay modules (ADR-0003's promise that WIT gives every language the same API):
//! each language's `polyglot_<lang>` component implements the conformance module's
//! `conf.integrate` and must behave bit for bit like the Rust module.
//!
//! The fixtures need extra toolchains (`just wasm-polyglot`), so these tests are ignored in the
//! workspace run and run by `just polyglot-test`.
//!
//! The C# module runs with a larger fuel budget: every run instantiates afresh, and .NET's runtime
//! start-up takes about 80M fuel per run against the default 10M (2026-12-06; a known gap,
//! M7 7.0o). The C++ module runs with the defaults.

use std::sync::Arc;

use concordia_script::conformance::Rig;
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule};
use concordia_script_wasm::{Fuel, WasmBackend, WasmConfig};
use serde_json::{Value, json};

/// The backend settings for `name`'s module: the defaults, except C#'s fuel (see the header).
fn config(name: &str) -> WasmConfig {
    let mut config = WasmConfig::default();
    if name == "polyglot_csharp" {
        config.fuel = Some(Fuel {
            per_run: 160_000_000,
            per_row: 50_000,
        });
    }
    config
}

fn load(name: &str) -> Arc<dyn ScriptModule> {
    let path = concordia_tests::wasm_fixture_path(name).unwrap_or_else(|e| panic!("{e}"));
    WasmBackend::new(config(name))
        .expect("engine")
        .load(&ModuleSource::File(path))
        .unwrap_or_else(|e| panic!("{name} loads: {e}"))
}

fn rust() -> Arc<dyn ScriptModule> {
    load("conformance_guest")
}

/// The declared components named `names`, as JSON, in order.
fn components(module: &dyn ScriptModule, names: &[&str]) -> Vec<Value> {
    let desc = module.describe().expect("describe");
    names
        .iter()
        .map(|n| {
            let found = desc
                .components
                .iter()
                .find(|c| c.name == *n)
                .unwrap_or_else(|| panic!("{} declares {n}", desc.name));
            serde_json::to_value(found).unwrap()
        })
        .collect()
}

/// Positions after `ticks` ticks of 200 movers with awkward velocities, as f32 bit patterns.
fn integrate(module: Arc<dyn ScriptModule>, ticks: u32) -> Vec<(u32, u32)> {
    let mut rig = Rig::with_host(module, 1, &[], |_| {});
    let ids: Vec<_> = (0..200)
        .map(|i| {
            let i = i as f32;
            rig.spawn(&[
                ("conf.Position", json!({"x": i * 0.37, "y": -i / 3.0})),
                (
                    "conf.Velocity",
                    json!({"x": 1.0 / (i + 1.0), "y": i.sin() * 1e3}),
                ),
            ])
        })
        .collect();
    rig.step(ticks);
    ids.iter()
        .map(|id| {
            let p = rig.get(*id, "conf.Position").expect("position");
            let bits = |f: &str| (p[f].as_f64().unwrap() as f32).to_bits();
            (bits("x"), bits("y"))
        })
        .collect()
}

fn declares_the_same_types_as_rust(lang: &str) {
    let names = ["conf.Position", "conf.Velocity"];
    let module = load(&format!("polyglot_{lang}"));
    assert_eq!(
        components(module.as_ref(), &names),
        components(rust().as_ref(), &names)
    );
    let desc = module.describe().unwrap();
    let integrate = desc
        .processors
        .iter()
        .find(|p| p.name == "conf.integrate")
        .expect("conf.integrate declared");
    assert_eq!(integrate.reads, ["conf.Velocity"]);
    assert_eq!(integrate.writes, ["conf.Position"]);
}

fn integrates_bit_identically_to_rust(lang: &str) {
    let theirs = integrate(load(&format!("polyglot_{lang}")), 60);
    let ours = integrate(rust(), 60);
    assert_eq!(theirs.len(), 200);
    assert_ne!(
        theirs,
        integrate(load(&format!("polyglot_{lang}")), 0),
        "it moved"
    );
    assert_eq!(theirs, ours, "{lang} positions match Rust's bit for bit");
}

#[test]
#[ignore = "needs `just wasm-polyglot`; run by `just polyglot-test`"]
fn cpp_module_declares_the_same_types_as_rust() {
    declares_the_same_types_as_rust("cpp");
}

#[test]
#[ignore = "needs `just wasm-polyglot`; run by `just polyglot-test`"]
fn cpp_module_integrates_bit_identically_to_rust() {
    integrates_bit_identically_to_rust("cpp");
}

#[test]
#[ignore = "needs `just wasm-polyglot`; run by `just polyglot-test`"]
fn csharp_module_declares_the_same_types_as_rust() {
    declares_the_same_types_as_rust("csharp");
}

#[test]
#[ignore = "needs `just wasm-polyglot`; run by `just polyglot-test`"]
fn csharp_module_integrates_bit_identically_to_rust() {
    integrates_bit_identically_to_rust("csharp");
}
