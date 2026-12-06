//! The V2 guest glue (M6 6.3) called exactly as a host calls it: through the exported symbols
//! and the V2 table, with a host callback table, buffers freed by their allocator's `free`.

use std::ffi::c_void;

use concordia_script_abi::guest::HostCalls;
use concordia_script_abi::{
    ABI_VERSION, Buffer, EntryV2, HostV1, ModuleV2, PANICKED_KIND, STATUS_ERROR, STATUS_OK,
    TABLE_V2_VERSION,
};
use concordia_script_protocol::codec::{Call, GuestError, decode_reply, encode_call};
use concordia_script_protocol::{Batch, ModuleDesc, RunOutput, TickContext};
use serde_json::{Value, json};

/// `echo` returns its params; `relay` calls the host's `scene.info` and logs; `boom` panics;
/// `fail` returns an error object.
struct Plugin;

impl EntryV2 for Plugin {
    fn describe() -> Result<String, String> {
        let module = ModuleDesc {
            name: "acme.echo".into(),
            version: 2,
            ..ModuleDesc::default()
        };
        Ok(json!({"id": "acme.echo", "module": module}).to_string())
    }

    fn run(call: &Call, log: &mut dyn FnMut(&str)) -> Result<RunOutput, String> {
        log(&format!("ran {}", call.processor));
        match call.processor.as_str() {
            "boom" => panic!("system exploded"),
            _ => Ok(RunOutput::default()),
        }
    }

    fn call(method: &str, params: &[u8], host: &mut HostCalls<'_>) -> Result<Vec<u8>, Vec<u8>> {
        match method {
            "echo.echo" => Ok(params.to_vec()),
            "echo.relay" => {
                host.log("relaying");
                let answer = host.invoke("scene.info", br#"{"x":1}"#);
                let (ok, bytes) = match answer {
                    Ok(b) => (true, b),
                    Err(b) => (false, b),
                };
                let value: Value = serde_json::from_slice(&bytes).unwrap();
                Ok(json!({"ok": ok, "host": value}).to_string().into_bytes())
            }
            "echo.boom" => panic!("method exploded"),
            _ => Err(json!({"kind": "failed", "message": method})
                .to_string()
                .into_bytes()),
        }
    }
}

concordia_script_abi::export_entry_v2!(Plugin);

fn table() -> ModuleV2 {
    assert_eq!(concordia_module_abi_version(), ABI_VERSION);
    // SAFETY: the exported table function returns a pointer to a static.
    unsafe { *concordia_module_v2() }
}

fn take(table: &ModuleV2, buffer: Buffer) -> Vec<u8> {
    let bytes = match buffer.len {
        0 => Vec::new(),
        // SAFETY: the module filled `buffer` with `len` initialized bytes.
        len => unsafe { std::slice::from_raw_parts(buffer.ptr, len) }.to_vec(),
    };
    // SAFETY: the buffer came from this module.
    unsafe { (table.free)(buffer) };
    bytes
}

/// The host's side of the callbacks: records them, answers `scene.info`, refuses the rest.
#[derive(Default)]
struct Recorder {
    invoked: Vec<(String, String)>,
    logs: Vec<String>,
}

/// # Safety
/// `ctx` is a `Recorder`; the slices are valid; `out` is writable.
unsafe extern "C" fn invoke(
    ctx: *mut c_void,
    method: *const u8,
    method_len: usize,
    params: *const u8,
    params_len: usize,
    out: *mut Buffer,
) -> i32 {
    // SAFETY: the test passes a live `Recorder` and valid slices.
    let (rec, method, params) = unsafe {
        (
            &mut *ctx.cast::<Recorder>(),
            std::slice::from_raw_parts(method, method_len),
            std::slice::from_raw_parts(params, params_len),
        )
    };
    let method = String::from_utf8(method.to_vec()).unwrap();
    rec.invoked
        .push((method.clone(), String::from_utf8(params.to_vec()).unwrap()));
    let (status, reply) = if method == "scene.info" {
        (STATUS_OK, json!({"name": "Test"}))
    } else {
        (STATUS_ERROR, json!({"kind": "host", "code": -32601}))
    };
    // SAFETY: `out` is writable.
    unsafe { out.write(Buffer::from_vec(reply.to_string().into_bytes())) };
    status
}

/// # Safety
/// `ctx` is a `Recorder`; the line is valid UTF-8 of `len` bytes.
unsafe extern "C" fn log(ctx: *mut c_void, line: *const u8, len: usize) {
    // SAFETY: as documented.
    let (rec, line) = unsafe {
        (
            &mut *ctx.cast::<Recorder>(),
            std::slice::from_raw_parts(line, len),
        )
    };
    rec.logs.push(String::from_utf8(line.to_vec()).unwrap());
}

/// # Safety
/// `buffer` came from `invoke`.
unsafe extern "C" fn host_free(buffer: Buffer) {
    if !buffer.ptr.is_null() {
        // SAFETY: the raw parts of a `Vec<u8>` this test allocated.
        drop(unsafe { Vec::from_raw_parts(buffer.ptr, buffer.len, buffer.cap) });
    }
}

fn call(table: &ModuleV2, method: &str, params: &str, rec: &mut Recorder) -> (i32, Value) {
    let host = HostV1 {
        ctx: std::ptr::from_mut(rec).cast(),
        invoke,
        log,
        free: host_free,
    };
    let mut out = Buffer::EMPTY;
    // SAFETY: live slices, a live host table and a valid buffer slot.
    let status = unsafe {
        (table.call)(
            method.as_ptr(),
            method.len(),
            params.as_ptr(),
            params.len(),
            &host,
            &mut out,
        )
    };
    let bytes = take(table, out);
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[test]
fn v2_table_describes_the_plugin_with_its_module() {
    let table = table();
    assert_eq!(table.abi_version, TABLE_V2_VERSION);
    let mut out = Buffer::EMPTY;
    // SAFETY: `out` is a valid buffer slot.
    let status = unsafe { (table.describe)(&mut out) };
    let json: Value = serde_json::from_slice(&take(&table, out)).unwrap();
    assert_eq!(status, STATUS_OK);
    assert_eq!(json["id"], "acme.echo");
    assert_eq!(json["module"]["name"], "acme.echo");
}

#[test]
fn v2_table_runs_systems_like_v1() {
    let table = table();
    let call = encode_call("acme.echo.tick", &TickContext::default(), &Batch::default());
    let mut out = Buffer::EMPTY;
    // SAFETY: a live slice and a valid buffer slot.
    let status = unsafe { (table.run)(call.as_ptr(), call.len(), &mut out) };
    let reply = decode_reply(&take(&table, out)).unwrap();
    assert_eq!(status, STATUS_OK);
    assert_eq!(reply.logs, ["ran acme.echo.tick"]);
    let boom = encode_call("boom", &TickContext::default(), &Batch::default());
    let mut out = Buffer::EMPTY;
    // SAFETY: as above.
    let status = unsafe { (table.run)(boom.as_ptr(), boom.len(), &mut out) };
    let reply = decode_reply(&take(&table, out)).unwrap();
    assert_eq!(status, STATUS_OK, "a panic never unwinds across the ABI");
    assert!(
        matches!(&reply.outcome, Err(GuestError::Panicked(m)) if m.contains("system exploded")),
        "{reply:?}"
    );
}

#[test]
fn v2_call_returns_results_and_calls_back_into_the_host() {
    let table = table();
    let mut rec = Recorder::default();
    let (status, echoed) = call(&table, "echo.echo", r#"{"n":3}"#, &mut rec);
    assert_eq!((status, echoed), (STATUS_OK, json!({"n": 3})));

    let (status, relayed) = call(&table, "echo.relay", "{}", &mut rec);
    assert_eq!(status, STATUS_OK);
    assert_eq!(relayed, json!({"ok": true, "host": {"name": "Test"}}));
    assert_eq!(
        rec.invoked,
        [("scene.info".to_owned(), r#"{"x":1}"#.to_owned())]
    );
    assert_eq!(rec.logs, ["relaying"]);

    let (status, error) = call(&table, "echo.nope", "{}", &mut rec);
    assert_eq!(status, STATUS_ERROR);
    assert_eq!(error, json!({"kind": "failed", "message": "echo.nope"}));
}

#[test]
fn v2_call_panic_becomes_an_error_status_with_a_panicked_reply() {
    let table = table();
    let mut rec = Recorder::default();
    let (status, error) = call(&table, "echo.boom", "{}", &mut rec);
    assert_eq!(status, STATUS_ERROR, "a panic never unwinds across the ABI");
    assert_eq!(error["kind"], PANICKED_KIND);
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|m| m.contains("method exploded")),
        "{error}"
    );
    // A method name that isn't UTF-8 is refused, not a crash.
    let host = HostV1 {
        ctx: std::ptr::from_mut(&mut rec).cast(),
        invoke,
        log,
        free: host_free,
    };
    let bad = [0xff_u8, 0xfe];
    let mut out = Buffer::EMPTY;
    // SAFETY: live slices, a live host table and a valid buffer slot.
    let status = unsafe { (table.call)(bad.as_ptr(), 2, std::ptr::null(), 0, &host, &mut out) };
    let error: Value = serde_json::from_slice(&take(&table, out)).unwrap();
    assert_eq!(status, STATUS_ERROR);
    assert_eq!(error["kind"], "bad_call", "{error}");
}
