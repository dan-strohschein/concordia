//! The native script module C ABI (ADR-0061): one versioned function table a module library
//! exports, and the guest-side glue that fills it. The host side (loading libraries and
//! calling the table) lives in `concordia-script-native`.
//!
//! A module library exports two symbols: [`VERSION_SYMBOL`] (`extern "C" fn() -> u32`), read
//! first so an incompatible module is refused before its table is touched, and
//! [`TABLE_SYMBOL`] (`extern "C" fn() -> *const ModuleV1`). Data crosses as byte buffers:
//! the description as JSON, runs as `concordia_script_protocol::codec` envelopes. Buffers a
//! module returns are freed by that module's `free`, so each side uses its own allocator.
//!
//! **Version 2** (M6 6.3, Evolve plugins) is a second table symbol, [`TABLE_V2_SYMBOL`], whose
//! [`ModuleV2`] is V1's fields plus [`CallFn`]: a method call with a [`HostV1`] callback table
//! (`invoke`, `log`) for calling back into the engine. Its `describe` returns a plugin
//! descriptor: a JSON object whose `module` key holds the `ModuleDesc`. The version symbol still
//! returns [`ABI_VERSION`] (the buffer and codec conventions); hosts prefer V2 and fall back to
//! V1, so V1 libraries load unchanged.

use concordia_script_protocol::codec::Call;
use concordia_script_protocol::{ModuleDesc, RunOutput};

pub mod guest;

/// The ABI version this crate speaks.
pub const ABI_VERSION: u32 = 1;
/// The exported version function's name.
pub const VERSION_SYMBOL: &str = "concordia_module_abi_version";
/// The exported table function's name.
pub const TABLE_SYMBOL: &str = "concordia_module_v1";

/// The V2 table function's name (Evolve plugins).
pub const TABLE_V2_SYMBOL: &str = "concordia_module_v2";
/// [`ModuleV2::abi_version`]: marks the V2 layout.
pub const TABLE_V2_VERSION: u32 = 2;
/// The `kind` of the error JSON a V2 `call` returns when the guest panicked.
pub const PANICKED_KIND: &str = "panicked";

/// A call succeeded; the buffer holds its result.
pub const STATUS_OK: i32 = 0;
/// A call failed; the buffer holds a UTF-8 message.
pub const STATUS_ERROR: i32 = 1;

/// Bytes owned by the side that allocated them (a `Vec<u8>`'s raw parts).
#[repr(C)]
#[derive(Debug)]
pub struct Buffer {
    /// Start of the bytes (dangling when empty).
    pub ptr: *mut u8,
    /// Bytes in use.
    pub len: usize,
    /// Allocated capacity.
    pub cap: usize,
}

impl Buffer {
    /// An empty buffer that owns nothing.
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null_mut(),
        len: 0,
        cap: 0,
    };

    /// Takes ownership of `bytes`.
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        let mut bytes = std::mem::ManuallyDrop::new(bytes);
        Self {
            ptr: bytes.as_mut_ptr(),
            len: bytes.len(),
            cap: bytes.capacity(),
        }
    }
}

/// Writes a module's description (JSON) into `out`; returns a status.
pub type DescribeFn = unsafe extern "C" fn(out: *mut Buffer) -> i32;
/// Runs one call (`call`, `len` bytes of an encoded `Call`), writing an encoded `Reply` into
/// `out`; returns a status.
pub type RunFn = unsafe extern "C" fn(call: *const u8, len: usize, out: *mut Buffer) -> i32;
/// Frees a buffer this module returned.
pub type FreeFn = unsafe extern "C" fn(buffer: Buffer);
/// The exported version function.
pub type VersionFn = extern "C" fn() -> u32;
/// The exported table function.
pub type TableFn = extern "C" fn() -> *const ModuleV1;

/// The exported V2 table function.
pub type TableV2Fn = extern "C" fn() -> *const ModuleV2;
/// Calls method `method` (UTF-8) with `params` (JSON), calling back through `host`; writes the
/// result JSON (status OK) or an error JSON object with a `kind` (status error) into `out`.
pub type CallFn = unsafe extern "C" fn(
    method: *const u8,
    method_len: usize,
    params: *const u8,
    params_len: usize,
    host: *const HostV1,
    out: *mut Buffer,
) -> i32;
/// Host callback: calls Engine API `method` with `params` (JSON); writes the result JSON (status
/// OK) or an error JSON (status error) into `out`, which the guest frees with [`HostV1::free`].
pub type InvokeFn = unsafe extern "C" fn(
    ctx: *mut std::ffi::c_void,
    method: *const u8,
    method_len: usize,
    params: *const u8,
    params_len: usize,
    out: *mut Buffer,
) -> i32;
/// Host callback: logs one UTF-8 line.
pub type LogFn = unsafe extern "C" fn(ctx: *mut std::ffi::c_void, line: *const u8, len: usize);

/// What the host lends a V2 `call`: callbacks into the engine, valid for that call only.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct HostV1 {
    /// The host's state, passed back to every callback.
    pub ctx: *mut std::ffi::c_void,
    /// See [`InvokeFn`].
    pub invoke: InvokeFn,
    /// See [`LogFn`].
    pub log: LogFn,
    /// Frees a buffer `invoke` returned (the host's allocator).
    pub free: FreeFn,
}

/// The version 1 function table.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ModuleV1 {
    /// Always [`ABI_VERSION`] for this layout.
    pub abi_version: u32,
    /// See [`DescribeFn`].
    pub describe: DescribeFn,
    /// See [`RunFn`].
    pub run: RunFn,
    /// See [`FreeFn`].
    pub free: FreeFn,
}

/// The version 2 function table: V1's fields, then [`CallFn`].
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ModuleV2 {
    /// Always [`TABLE_V2_VERSION`] for this layout.
    pub abi_version: u32,
    /// Writes the plugin descriptor JSON (its `module` key is the `ModuleDesc`).
    pub describe: DescribeFn,
    /// As [`ModuleV1::run`].
    pub run: RunFn,
    /// As [`ModuleV1::free`].
    pub free: FreeFn,
    /// See [`CallFn`].
    pub call: CallFn,
}

/// What a module provides to the guest glue (the SDK implements it for every `Module`).
/// Panics are caught by the glue.
pub trait Entry {
    /// The module's description.
    fn describe() -> ModuleDesc;
    /// Runs one call; log lines go to `log`.
    fn run(call: &Call, log: &mut dyn FnMut(&str)) -> Result<RunOutput, String>;
}

/// What a V2 module (an Evolve plugin) provides to the guest glue. Panics are caught by the glue.
pub trait EntryV2 {
    /// The plugin descriptor as JSON; its `module` key holds the `ModuleDesc`.
    fn describe() -> Result<String, String>;
    /// Runs one call; log lines go to `log`.
    fn run(call: &Call, log: &mut dyn FnMut(&str)) -> Result<RunOutput, String>;
    /// Calls method `method` with `params` (JSON); the error is a JSON object with a `kind`.
    fn call(
        method: &str,
        params: &[u8],
        host: &mut guest::HostCalls<'_>,
    ) -> Result<Vec<u8>, Vec<u8>>;
}

/// Exports `$entry` (an [`Entry`]) as this library's native module: the version and table
/// symbols. Use it once per library (the SDK's `export_module!` does, behind a `dylib`
/// feature).
#[macro_export]
macro_rules! export_entry {
    ($entry:ty) => {
        /// The native module ABI version (read first by the host).
        #[unsafe(no_mangle)]
        pub extern "C" fn concordia_module_abi_version() -> u32 {
            $crate::ABI_VERSION
        }

        /// The native module function table.
        #[unsafe(no_mangle)]
        pub extern "C" fn concordia_module_v1() -> *const $crate::ModuleV1 {
            static TABLE: $crate::ModuleV1 = $crate::guest::table::<$entry>();
            &TABLE
        }
    };
}

/// Exports `$entry` (an [`EntryV2`]) as this library's V2 module: the version and V2 table
/// symbols. Use it once per library (`concordia-evolve-api`'s `export_plugin!` does, behind a
/// `dylib` feature).
#[macro_export]
macro_rules! export_entry_v2 {
    ($entry:ty) => {
        /// The native module ABI version (read first by the host).
        #[unsafe(no_mangle)]
        pub extern "C" fn concordia_module_abi_version() -> u32 {
            $crate::ABI_VERSION
        }

        $crate::export_table_v2!($entry);
    };
}

/// Exports only the V2 table symbol for `$entry`, beside a V1 export that already provides the
/// version symbol (a library that speaks both tables).
#[macro_export]
macro_rules! export_table_v2 {
    ($entry:ty) => {
        /// The V2 native module function table.
        #[unsafe(no_mangle)]
        pub extern "C" fn concordia_module_v2() -> *const $crate::ModuleV2 {
            static TABLE: $crate::ModuleV2 = $crate::guest::table_v2::<$entry>();
            &TABLE
        }
    };
}
