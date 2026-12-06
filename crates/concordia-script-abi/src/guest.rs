//! The guest side of the table: decode calls, run the module, catch panics, encode replies.
//! Nothing unwinds across the ABI: a panic becomes a `Panicked` reply (or an error status from
//! `describe`).

use std::panic::{AssertUnwindSafe, catch_unwind};

use concordia_script_protocol::RunOutput;
use concordia_script_protocol::codec::{Call, GuestError, Reply, decode_call, encode_reply};

use crate::{Buffer, Entry, ModuleV1, STATUS_ERROR, STATUS_OK};

/// The function table for `E`.
pub const fn table<E: Entry>() -> ModuleV1 {
    ModuleV1 {
        abi_version: crate::ABI_VERSION,
        describe: describe::<E>,
        run: run::<E>,
        free,
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_owned())
}

/// Hands `bytes` to the host through `out`.
///
/// # Safety
/// `out` must be valid for writes.
unsafe fn hand_over(out: *mut Buffer, bytes: Vec<u8>) {
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { out.write(Buffer::from_vec(bytes)) };
}

/// # Safety
/// `out` must be valid for writes.
unsafe extern "C" fn describe<E: Entry>(out: *mut Buffer) -> i32 {
    let described = catch_unwind(|| serde_json::to_vec(&E::describe()));
    let (status, bytes) = match described {
        Ok(Ok(json)) => (STATUS_OK, json),
        Ok(Err(e)) => (STATUS_ERROR, e.to_string().into_bytes()),
        Err(p) => (STATUS_ERROR, panic_message(p.as_ref()).into_bytes()),
    };
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { hand_over(out, bytes) };
    status
}

/// # Safety
/// `call` must point to `len` readable bytes (or be anything when `len` is 0) and `out` must
/// be valid for writes.
unsafe extern "C" fn run<E: Entry>(call: *const u8, len: usize, out: *mut Buffer) -> i32 {
    // SAFETY: the caller's guarantees, passed on.
    let bytes = unsafe { slice(call, len) };
    let reply = reply_with(bytes, E::run);
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { hand_over(out, encode_reply(&reply)) };
    STATUS_OK
}

/// `len` bytes at `ptr`, or nothing when `len` is 0 (any pointer then).
///
/// # Safety
/// `ptr` must point to `len` readable bytes when `len` is not 0.
unsafe fn slice<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 || ptr.is_null() {
        &[]
    } else {
        // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}

/// A module's run function, as `Entry` and `EntryV2` both provide it.
type RunEntry = fn(&Call, &mut dyn FnMut(&str)) -> Result<RunOutput, String>;

/// Decodes and runs one call with `run`, keeping log lines whatever happens.
fn reply_with(bytes: &[u8], run: RunEntry) -> Reply {
    let mut logs = Vec::new();
    let outcome = match decode_call(bytes) {
        Err(e) => Err(GuestError::BadCall(e.to_string())),
        Ok(call) => {
            let mut sink = |line: &str| logs.push(line.to_owned());
            match catch_unwind(AssertUnwindSafe(|| run(&call, &mut sink))) {
                Ok(Ok(output)) => Ok(output),
                Ok(Err(message)) => Err(GuestError::Returned(message)),
                Err(p) => Err(GuestError::Panicked(panic_message(p.as_ref()))),
            }
        }
    };
    Reply { logs, outcome }
}

/// # Safety
/// `buffer` must have come from this library's `describe` or `run`, and be freed once.
unsafe extern "C" fn free(buffer: Buffer) {
    if buffer.ptr.is_null() {
        return;
    }
    // SAFETY: the buffer is the raw parts of a `Vec<u8>` this library allocated.
    drop(unsafe { Vec::from_raw_parts(buffer.ptr, buffer.len, buffer.cap) });
}

/// The host's callbacks during one V2 `call`, as safe calls.
pub struct HostCalls<'a> {
    host: &'a crate::HostV1,
}

impl std::fmt::Debug for HostCalls<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostCalls").finish_non_exhaustive()
    }
}

impl HostCalls<'_> {
    /// Calls Engine API `method` with `params` (JSON): the result JSON, or the error JSON.
    pub fn invoke(&mut self, method: &str, params: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
        let mut out = Buffer::EMPTY;
        // SAFETY: the host lent this table for the current call; the slices are live.
        let status = unsafe {
            (self.host.invoke)(
                self.host.ctx,
                method.as_ptr(),
                method.len(),
                params.as_ptr(),
                params.len(),
                &mut out,
            )
        };
        let bytes = if out.ptr.is_null() || out.len == 0 {
            Vec::new()
        } else {
            // SAFETY: the host wrote `len` initialized bytes at `ptr`.
            unsafe { std::slice::from_raw_parts(out.ptr, out.len) }.to_vec()
        };
        // SAFETY: the buffer came from the host's `invoke`; freed once, by the host.
        unsafe { (self.host.free)(out) };
        if status == STATUS_OK {
            Ok(bytes)
        } else {
            Err(bytes)
        }
    }

    /// Logs one line.
    pub fn log(&mut self, line: &str) {
        // SAFETY: the host lent this table for the current call; the line is live.
        unsafe { (self.host.log)(self.host.ctx, line.as_ptr(), line.len()) };
    }
}

/// The V2 function table for `E`.
pub const fn table_v2<E: crate::EntryV2>() -> crate::ModuleV2 {
    crate::ModuleV2 {
        abi_version: crate::TABLE_V2_VERSION,
        describe: describe_v2::<E>,
        run: run_v2::<E>,
        free,
        call: call_v2::<E>,
    }
}

/// # Safety
/// `out` must be valid for writes.
unsafe extern "C" fn describe_v2<E: crate::EntryV2>(out: *mut Buffer) -> i32 {
    let (status, bytes) = match catch_unwind(E::describe) {
        Ok(Ok(json)) => (STATUS_OK, json.into_bytes()),
        Ok(Err(e)) => (STATUS_ERROR, e.into_bytes()),
        Err(p) => (STATUS_ERROR, panic_message(p.as_ref()).into_bytes()),
    };
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { hand_over(out, bytes) };
    status
}

/// # Safety
/// As [`run`].
unsafe extern "C" fn run_v2<E: crate::EntryV2>(
    call: *const u8,
    len: usize,
    out: *mut Buffer,
) -> i32 {
    // SAFETY: the caller's guarantees, passed on.
    let bytes = unsafe { slice(call, len) };
    let reply = reply_with(bytes, E::run);
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { hand_over(out, encode_reply(&reply)) };
    STATUS_OK
}

/// An error object with `kind` and `message`.
fn error_object(kind: &str, message: &str) -> Vec<u8> {
    serde_json::json!({ "kind": kind, "message": message })
        .to_string()
        .into_bytes()
}

/// # Safety
/// `method`/`params` must point to their lengths' readable bytes (anything when 0), `host` to a
/// table valid for the call, and `out` must be valid for writes.
unsafe extern "C" fn call_v2<E: crate::EntryV2>(
    method: *const u8,
    method_len: usize,
    params: *const u8,
    params_len: usize,
    host: *const crate::HostV1,
    out: *mut Buffer,
) -> i32 {
    // SAFETY: the caller's guarantees, passed on.
    let (method, params) = unsafe { (slice(method, method_len), slice(params, params_len)) };
    let outcome = match (std::str::from_utf8(method), host.is_null()) {
        (Err(e), _) => Err(error_object("bad_call", &format!("method name: {e}"))),
        (_, true) => Err(error_object("bad_call", "no host table")),
        (Ok(method), false) => {
            // SAFETY: non-null, and valid for this call (the caller's guarantee).
            let mut calls = HostCalls {
                host: unsafe { &*host },
            };
            match catch_unwind(AssertUnwindSafe(|| E::call(method, params, &mut calls))) {
                Ok(result) => result,
                Err(p) => Err(error_object(
                    crate::PANICKED_KIND,
                    &panic_message(p.as_ref()),
                )),
            }
        }
    };
    let (status, bytes) = match outcome {
        Ok(bytes) => (STATUS_OK, bytes),
        Err(bytes) => (STATUS_ERROR, bytes),
    };
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { hand_over(out, bytes) };
    status
}
