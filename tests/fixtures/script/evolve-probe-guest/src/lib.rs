//! `concordia.probe`: a WASM plugin whose methods probe the Evolve host's sandbox (M6 6.4). It
//! registers no systems, importers or gen providers; `run` answers three unregistered probe
//! processors (`burn`, `spin`, `invoke`) that tests call directly, and `unsupported` otherwise.

use std::io::Read;

use concordia_evolve_api::wasm::{RunCtx, WasmPlugin};
use concordia_evolve_api::{
    HostApi, MethodDesc, Plugin, PluginError, RegisterError, Registrar, export_plugin,
};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A payload-free signal; `burn` also spends fuel per delivered one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "concordia.probe.Poke", default)]
pub struct Poke {}

/// The plugin.
#[derive(Debug, Default)]
pub struct Probe;

/// Any params object.
fn open(desc: MethodDesc) -> MethodDesc {
    MethodDesc {
        params_schema: json!({"type": "object"}),
        ..desc
    }
}

impl Plugin for Probe {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.method(
            open(MethodDesc::new(
                "call",
                "Calls {method, params} through api-invoke.",
            )),
            call,
        )?;
        r.method(
            open(MethodDesc::new("read", "Reads the text file {path}.")),
            read,
        )?;
        r.method(
            open(MethodDesc::new("write", "Writes {text} to {path}.")),
            write,
        )?;
        r.method(open(MethodDesc::new("spin", "Loops forever.")), spin)?;
        r.method(
            open(MethodDesc::new(
                "connect",
                "Opens a TCP connection to {addr}.",
            )),
            connect,
        )?;
        r.method(
            open(MethodDesc::new("udp", "Sends a UDP datagram to {addr}.")),
            udp,
        )?;
        r.method(
            open(MethodDesc::new("resolve", "Looks up host name {host}.")),
            resolve,
        )?;
        r.method(
            open(MethodDesc::new(
                "env",
                "Lists environment variables and args.",
            )),
            env,
        )?;
        r.method(open(MethodDesc::new("stdin", "Reads all of stdin.")), stdin)
    }

    fn run(&self, processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match processor {
            "concordia.probe.burn" => {
                let rows = ctx.ids().len() + ctx.signals::<Poke>()?.len();
                let mut n: u64 = 0;
                for _ in 0..rows as u64 * BURN_PER_ROW {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
                Ok(())
            }
            "concordia.probe.spin" => spin(&Value::Null, &mut NoHost)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            "concordia.probe.invoke" => invoke_from_run(),
            _ => Defaults.run(processor, ctx),
        }
    }
}

/// Loop iterations the `burn` probe spends per batch row and per delivered `Poke`.
const BURN_PER_ROW: u64 = 100_000;

impl WasmPlugin for Probe {}

/// The SDK's defaults, so other processors answer exactly as a plugin without `run` would.
#[derive(Debug, Default)]
struct Defaults;

impl Plugin for Defaults {
    fn register(&self, _: &mut Registrar) -> Result<(), RegisterError> {
        Ok(())
    }
}

impl WasmPlugin for Defaults {}

/// A host for code that has none (`spin` never calls it).
struct NoHost;

impl HostApi for NoHost {
    fn invoke(&mut self, method: &str, _: Value) -> Result<Value, PluginError> {
        Err(PluginError::Failed(format!("no host for {method}")))
    }

    fn log(&mut self, _: &str) {}
}

/// Calls `api-invoke` from a system, which the host refuses.
#[cfg(target_arch = "wasm32")]
fn invoke_from_run() -> Result<(), String> {
    use concordia_evolve_api::wasm::guest::bindings::concordia::evolve::host;
    host::api_invoke("scene.info", "{}")
        .map(|_| ())
        .map_err(|e| PluginError::from_json(&e).to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn invoke_from_run() -> Result<(), String> {
    Err("api-invoke exists only on wasm32".into())
}

fn text(params: &Value, field: &str) -> Result<String, PluginError> {
    params[field]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| PluginError::InvalidParams(format!("{field} must be a string")))
}

fn call(params: &Value, host: &mut dyn HostApi) -> Result<Value, PluginError> {
    host.invoke(&text(params, "method")?, params["params"].clone())
}

fn read(params: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    std::fs::read_to_string(text(params, "path")?)
        .map(|text| json!({"text": text}))
        .map_err(|e| PluginError::Failed(format!("read: {e}")))
}

fn write(params: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    std::fs::write(text(params, "path")?, text(params, "text")?)
        .map(|()| json!({}))
        .map_err(|e| PluginError::Failed(format!("write: {e}")))
}

fn spin(_: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    let mut n: u64 = 0;
    loop {
        n = std::hint::black_box(n.wrapping_add(1));
    }
}

fn connect(params: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    std::net::TcpStream::connect(text(params, "addr")?)
        .map(|_| json!({"connected": true}))
        .map_err(|e| PluginError::Failed(format!("connect: {e}")))
}

fn udp(params: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    let addr = text(params, "addr")?;
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| socket.send_to(b"probe", addr.as_str()))
        .map(|sent| json!({"sent": sent}))
        .map_err(|e| PluginError::Failed(format!("udp: {e}")))
}

fn resolve(params: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    use std::net::ToSocketAddrs;
    (text(params, "host")?.as_str(), 80)
        .to_socket_addrs()
        .map(|addrs| json!({"addrs": addrs.map(|a| a.to_string()).collect::<Vec<_>>()}))
        .map_err(|e| PluginError::Failed(format!("resolve: {e}")))
}

fn env(_: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    let vars: Vec<String> = std::env::vars().map(|(k, _)| k).collect();
    let args: Vec<String> = std::env::args().collect();
    Ok(json!({"vars": vars, "args": args}))
}

fn stdin(_: &Value, _: &mut dyn HostApi) -> Result<Value, PluginError> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map(|n| json!({"bytes": n}))
        .map_err(|e| PluginError::Failed(format!("stdin: {e}")))
}

export_plugin!(Probe);
