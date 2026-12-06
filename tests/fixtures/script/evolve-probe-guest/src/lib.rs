//! `concordia.probe`: a WASM plugin whose methods probe the Evolve host's sandbox (M6 6.4). It
//! provides no systems, importers or gen providers, so those exports answer `unsupported`.

use concordia_evolve_api::wasm::WasmPlugin;
use concordia_evolve_api::{
    HostApi, MethodDesc, Plugin, PluginError, RegisterError, Registrar, export_plugin,
};
use serde_json::{Value, json};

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
        )
    }
}

impl WasmPlugin for Probe {}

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

export_plugin!(Probe);
