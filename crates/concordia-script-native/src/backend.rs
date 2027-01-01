//! Loading native module libraries (copy-on-load) and calling their function tables.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use concordia_script::{
    Batch, ModuleDesc, ModuleSource, ModuleStats, RunReport, ScriptBackend, ScriptError,
    ScriptFault, ScriptModule, TestBackend, TickContext,
};
use concordia_script_abi::{
    ABI_VERSION, Buffer, HostV1, ModuleV1, ModuleV2, STATUS_OK, TABLE_SYMBOL, TABLE_V2_SYMBOL,
    TABLE_V2_VERSION, TableFn, TableV2Fn, VERSION_SYMBOL, VersionFn,
};
use concordia_script_guest::Module;
use concordia_script_protocol::codec::{GuestError, decode_reply, encode_call};
use libloading::Library;
use tempfile::TempDir;

/// Distinguishes copies made by different backends in one process.
static NEXT_COPY: AtomicU64 = AtomicU64::new(0);

/// A library copied into a private folder of the backend's copy directory but not loaded yet.
/// Dropping it removes the copy; [`NativeBackend::load_staged`] loads it.
#[derive(Debug)]
pub struct StagedLibrary {
    /// The copy, open since it was created: what [`Self::bytes`] reads.
    file: File,
    copy: PathBuf,
    source: PathBuf,
    /// The private folder, removed with everything in it when dropped.
    dir: TempDir,
}

impl StagedLibrary {
    /// The copy: the file that will be loaded.
    pub fn path(&self) -> &Path {
        &self.copy
    }

    /// The copy's bytes, read from the handle that wrote it and not by its path.
    pub fn bytes(&self) -> std::io::Result<Vec<u8>> {
        let mut file = &self.file;
        file.rewind()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// The native backend: dylib modules, plus modules linked into the engine.
pub struct NativeBackend {
    linked: TestBackend,
    copy_dir: PathBuf,
    /// Every library loaded and its copy's folder, kept until the backend is dropped (play stops).
    /// Unix keeps a mapped library alive after its file is removed; elsewhere removing it may fail
    /// while a module is still in use, which only leaves a stale copy behind.
    libraries: Mutex<Vec<(Arc<Library>, TempDir)>>,
}

impl std::fmt::Debug for NativeBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeBackend")
            .field("copy_dir", &self.copy_dir)
            .field("loaded", &self.loaded_libraries())
            .finish()
    }
}

fn load_error(path: &Path, message: impl std::fmt::Display) -> ScriptError {
    ScriptError::Load(format!("{}: {message}", path.display()))
}

impl NativeBackend {
    /// A backend that copies libraries into `copy_dir` before loading them.
    pub fn new(copy_dir: impl Into<PathBuf>) -> Self {
        Self {
            linked: TestBackend::new(),
            copy_dir: copy_dir.into(),
            libraries: Mutex::default(),
        }
    }

    /// Links module `M` into the engine (the static path, `ModuleSource::Linked`).
    #[must_use]
    pub fn link<M: Module>(mut self) -> Self {
        self.linked = std::mem::take(&mut self.linked).link::<M>();
        self
    }

    /// Links module value `module` under `name` (the static path for plugin objects, M6 6.3).
    #[must_use]
    pub fn link_value(
        mut self,
        name: impl Into<String>,
        module: Arc<dyn concordia_script::LinkedModule>,
    ) -> Self {
        self.linked = std::mem::take(&mut self.linked).link_value(name, module);
        self
    }

    /// Loads the module library at `path`: copies it, checks its ABI version, then reads its
    /// function table.
    pub fn load_library(&self, path: &Path) -> Result<Arc<NativeModule>, ScriptError> {
        self.load_staged(self.stage(path)?)
    }

    /// Copies the library at `path` into a fresh private folder of the copy directory without
    /// loading it, so a caller can check the copy's bytes (Evolve's approval) and then load them.
    /// The folder's name can't be guessed and the file is created exclusively, so nothing planted
    /// there (a symbolic link) is ever followed.
    pub fn stage(&self, path: &Path) -> Result<StagedLibrary, ScriptError> {
        let mut library = File::open(path).map_err(|e| load_error(path, e))?;
        let dir = self.private_dir()?;
        let copy = dir.path().join(copy_name(path)?);
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&copy)
            .map_err(|e| load_error(&copy, e))?;
        std::io::copy(&mut library, &mut file).map_err(|e| load_error(path, e))?;
        Ok(StagedLibrary {
            file,
            copy,
            source: path.to_owned(),
            dir,
        })
    }

    /// A new randomly named folder in the copy directory that only this user can open.
    fn private_dir(&self) -> Result<TempDir, ScriptError> {
        std::fs::create_dir_all(&self.copy_dir).map_err(|e| load_error(&self.copy_dir, e))?;
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        builder
            .prefix("copy-")
            .tempdir_in(&self.copy_dir)
            .map_err(|e| load_error(&self.copy_dir, e))
    }

    /// Loads a staged copy: checks its ABI version, then reads its function table.
    pub fn load_staged(&self, staged: StagedLibrary) -> Result<Arc<NativeModule>, ScriptError> {
        let StagedLibrary {
            file,
            copy,
            source,
            dir,
        } = staged;
        // Windows doesn't load a file that is open for writing.
        drop(file);
        let path = source.as_path();
        // SAFETY: loading runs the library's initializers. Module libraries are built from the
        // project's own sources with the guest SDK (the same trust as linking them statically);
        // sandboxed modules use the WASM backend instead.
        let library = unsafe { Library::new(&copy) }.map_err(|e| load_error(path, e))?;
        let library = Arc::new(library);
        let table = read_table(&library, path)?;
        self.libraries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((Arc::clone(&library), dir));
        Ok(Arc::new(NativeModule {
            table,
            _library: library,
            copy,
            calls_in: AtomicU64::new(0),
        }))
    }

    /// Libraries loaded so far (old builds stay loaded until the backend is dropped).
    pub fn loaded_libraries(&self) -> usize {
        self.libraries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// A file name for a copy of the library at `path`, unique in this process.
fn copy_name(path: &Path) -> Result<String, ScriptError> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| load_error(path, "not a library file name"))?;
    let n = NEXT_COPY.fetch_add(1, Ordering::Relaxed);
    Ok(format!("{stem}-{n}.{}", std::env::consts::DLL_EXTENSION))
}

impl ScriptBackend for NativeBackend {
    fn name(&self) -> &'static str {
        "native"
    }

    fn load(&self, source: &ModuleSource) -> Result<Arc<dyn ScriptModule>, ScriptError> {
        match source {
            ModuleSource::Linked(_) => self.linked.load(source),
            ModuleSource::File(path) => Ok(self.load_library(path)?),
            ModuleSource::Bytes(_) => Err(ScriptError::Unsupported {
                backend: self.name(),
                source_kind: "bytes (load a library file)".into(),
            }),
        }
    }
}

/// The table a library was read through.
#[derive(Clone, Copy)]
enum Table {
    V1(ModuleV1),
    V2(ModuleV2),
}

impl Table {
    fn describe(&self) -> concordia_script_abi::DescribeFn {
        match self {
            Self::V1(t) => t.describe,
            Self::V2(t) => t.describe,
        }
    }

    fn run(&self) -> concordia_script_abi::RunFn {
        match self {
            Self::V1(t) => t.run,
            Self::V2(t) => t.run,
        }
    }

    fn free(&self) -> concordia_script_abi::FreeFn {
        match self {
            Self::V1(t) => t.free,
            Self::V2(t) => t.free,
        }
    }
}

/// Checks the ABI version, then reads the V2 table if the library has one, else the V1 table
/// (in that order: a module for another ABI may lay its tables out differently).
fn read_table(library: &Library, path: &Path) -> Result<Table, ScriptError> {
    // SAFETY: the symbol is declared by the ABI as `extern "C" fn() -> u32`.
    let version = unsafe { library.get::<VersionFn>(VERSION_SYMBOL.as_bytes()) }
        .map_err(|e| load_error(path, format!("not a Concordia module library ({e})")))?;
    let found = version();
    if found != ABI_VERSION {
        return Err(load_error(
            path,
            format!(
                "the module speaks native ABI version {found}; this engine speaks version {ABI_VERSION}"
            ),
        ));
    }
    match read_v2(library, path)? {
        Some(table) => Ok(Table::V2(table)),
        None => read_v1(library, path).map(Table::V1),
    }
}

/// The V2 table, if the library exports one.
fn read_v2(library: &Library, path: &Path) -> Result<Option<ModuleV2>, ScriptError> {
    // SAFETY: a V2 library declares this symbol as `extern "C" fn() -> *const ModuleV2`.
    let Ok(table_fn) = (unsafe { library.get::<TableV2Fn>(TABLE_V2_SYMBOL.as_bytes()) }) else {
        return Ok(None);
    };
    let table = table_fn();
    if table.is_null() {
        return Err(load_error(path, "the module returned no V2 function table"));
    }
    // SAFETY: non-null, and a V2 library returns a pointer to its static table.
    let table = unsafe { *table };
    if table.abi_version != TABLE_V2_VERSION {
        return Err(load_error(path, "the V2 table's version is not 2"));
    }
    Ok(Some(table))
}

/// The V1 table.
fn read_v1(library: &Library, path: &Path) -> Result<ModuleV1, ScriptError> {
    // SAFETY: a version-1 library declares this symbol as `extern "C" fn() -> *const ModuleV1`.
    let table_fn = unsafe { library.get::<TableFn>(TABLE_SYMBOL.as_bytes()) }
        .map_err(|e| load_error(path, e))?;
    let table = table_fn();
    if table.is_null() {
        return Err(load_error(path, "the module returned no function table"));
    }
    // SAFETY: non-null, and a version-1 library returns a pointer to its static table.
    let table = unsafe { *table };
    if table.abi_version != ABI_VERSION {
        return Err(load_error(
            path,
            "the table's ABI version disagrees with the library's",
        ));
    }
    Ok(table)
}

/// A V2 description: the plugin descriptor's `module` key (the rest is the plugin host's).
#[derive(serde::Deserialize)]
struct Described {
    module: ModuleDesc,
}

/// A loaded module library.
pub struct NativeModule {
    table: Table,
    /// Keeps the code `table` points into loaded.
    _library: Arc<Library>,
    copy: PathBuf,
    calls_in: AtomicU64,
}

impl NativeModule {
    /// Where the loaded copy lives.
    pub fn copy_path(&self) -> &Path {
        &self.copy
    }

    /// Takes a buffer the module filled, then frees it with the module's `free`.
    fn take(&self, buffer: Buffer) -> Vec<u8> {
        let bytes = if buffer.ptr.is_null() || buffer.len == 0 {
            Vec::new()
        } else {
            // SAFETY: the module wrote `len` initialized bytes at `ptr` (the ABI contract).
            unsafe { std::slice::from_raw_parts(buffer.ptr, buffer.len) }.to_vec()
        };
        // SAFETY: the buffer came from this module and is freed exactly once.
        unsafe { (self.table.free())(buffer) };
        bytes
    }
}

/// The engine as a V2 method call sees it: JSON in, JSON out.
pub trait CallHost {
    /// Calls Engine API `method` with `params` (JSON): the result JSON, or an error JSON.
    fn invoke(&mut self, method: &str, params: &[u8]) -> Result<Vec<u8>, Vec<u8>>;
    /// Logs one line from the module.
    fn log(&mut self, line: &str);
}

/// Why a V2 method call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    /// A V1 library has no `call`.
    #[error("the module library speaks only the V1 table, which has no method calls")]
    NoCall,
    /// The guest's error JSON (an object with a `kind`; `panicked` for a contained panic).
    #[error("the module's method failed: {}", String::from_utf8_lossy(.0))]
    Guest(Vec<u8>),
}

impl NativeModule {
    /// The table this library was read through: 1 or 2.
    pub fn table_version(&self) -> u32 {
        match self.table {
            Table::V1(_) => ABI_VERSION,
            Table::V2(_) => TABLE_V2_VERSION,
        }
    }

    /// The raw description JSON: a `ModuleDesc` (V1) or a plugin descriptor whose `module` key
    /// holds it (V2). A panic in `describe` is a `Trap`.
    pub fn describe_json(&self) -> Result<Vec<u8>, ScriptFault> {
        self.calls_in.fetch_add(1, Ordering::Relaxed);
        let mut out = Buffer::EMPTY;
        // SAFETY: `out` is a valid buffer slot for the call.
        let status = unsafe { (self.table.describe())(&mut out) };
        let bytes = self.take(out);
        if status != STATUS_OK {
            return Err(ScriptFault::Trap(
                String::from_utf8_lossy(&bytes).into_owned(),
            ));
        }
        Ok(bytes)
    }

    /// Calls method `method` with `params` (JSON) through the V2 table, lending `host` for the
    /// call. A guest panic arrives as [`CallError::Guest`] with a `panicked` kind.
    pub fn call(
        &self,
        method: &str,
        params: &[u8],
        host: &mut dyn CallHost,
    ) -> Result<Vec<u8>, CallError> {
        let Table::V2(table) = self.table else {
            return Err(CallError::NoCall);
        };
        self.calls_in.fetch_add(1, Ordering::Relaxed);
        let mut lent: &mut dyn CallHost = host;
        let callbacks = HostV1 {
            ctx: std::ptr::from_mut(&mut lent).cast(),
            invoke: host_invoke,
            log: host_log,
            free: host_free,
        };
        let mut out = Buffer::EMPTY;
        // SAFETY: live slices, a host table valid for this call, and a valid buffer slot.
        let status = unsafe {
            (table.call)(
                method.as_ptr(),
                method.len(),
                params.as_ptr(),
                params.len(),
                &callbacks,
                &mut out,
            )
        };
        let bytes = self.take(out);
        if status == STATUS_OK {
            Ok(bytes)
        } else {
            Err(CallError::Guest(bytes))
        }
    }
}

/// The lent host behind a callback's `ctx`.
///
/// # Safety
/// `ctx` must be the `&mut &mut dyn CallHost` [`NativeModule::call`] lent, still in that call.
unsafe fn lent<'a>(ctx: *mut std::ffi::c_void) -> &'a mut dyn CallHost {
    // SAFETY: the caller's guarantee.
    unsafe { &mut **ctx.cast::<&mut dyn CallHost>() }
}

/// # Safety
/// The slices must be readable for their lengths (anything when 0).
unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if ptr.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: the caller's guarantee.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}

/// An error JSON for a callback that failed before reaching the host.
fn callback_error(message: &str) -> Vec<u8> {
    serde_json::json!({ "kind": "failed", "message": message })
        .to_string()
        .into_bytes()
}

/// # Safety
/// Called by a module during [`NativeModule::call`], with that call's `ctx`, live slices and a
/// writable `out`.
unsafe extern "C" fn host_invoke(
    ctx: *mut std::ffi::c_void,
    method: *const u8,
    method_len: usize,
    params: *const u8,
    params_len: usize,
    out: *mut Buffer,
) -> i32 {
    // SAFETY: the caller's guarantees.
    let (host, method, params) = unsafe {
        (
            lent(ctx),
            bytes(method, method_len),
            bytes(params, params_len),
        )
    };
    let outcome = match std::str::from_utf8(method) {
        Err(e) => Err(callback_error(&format!("method name: {e}"))),
        Ok(method) => {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.invoke(method, params)))
                .unwrap_or_else(|_| Err(callback_error("the host panicked")))
        }
    };
    let (status, reply) = match outcome {
        Ok(reply) => (STATUS_OK, reply),
        Err(reply) => (concordia_script_abi::STATUS_ERROR, reply),
    };
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { out.write(Buffer::from_vec(reply)) };
    status
}

/// # Safety
/// As [`host_invoke`].
unsafe extern "C" fn host_log(ctx: *mut std::ffi::c_void, line: *const u8, len: usize) {
    // SAFETY: the caller's guarantees.
    let (host, line) = unsafe { (lent(ctx), bytes(line, len)) };
    let line = String::from_utf8_lossy(line);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.log(&line)));
}

/// # Safety
/// `buffer` must have come from [`host_invoke`], and be freed once.
unsafe extern "C" fn host_free(buffer: Buffer) {
    if !buffer.ptr.is_null() {
        // SAFETY: the raw parts of a `Vec<u8>` this host allocated.
        drop(unsafe { Vec::from_raw_parts(buffer.ptr, buffer.len, buffer.cap) });
    }
}

impl ScriptModule for NativeModule {
    fn describe(&self) -> Result<ModuleDesc, ScriptFault> {
        let bytes = self.describe_json()?;
        let parsed = match self.table {
            Table::V1(_) => serde_json::from_slice(&bytes),
            Table::V2(_) => serde_json::from_slice::<Described>(&bytes).map(|d| d.module),
        };
        parsed.map_err(|e| ScriptFault::Protocol(format!("description: {e}")))
    }

    fn run(&self, processor: &str, ctx: &TickContext, batch: &Batch) -> RunReport {
        self.calls_in.fetch_add(1, Ordering::Relaxed);
        let call = encode_call(processor, ctx, batch);
        let mut out = Buffer::EMPTY;
        // SAFETY: `call` is a live slice of `call.len()` bytes and `out` a valid buffer slot.
        let status = unsafe { (self.table.run())(call.as_ptr(), call.len(), &mut out) };
        let bytes = self.take(out);
        if status != STATUS_OK {
            let message = String::from_utf8_lossy(&bytes).into_owned();
            return RunReport {
                result: Err(ScriptFault::Protocol(message)),
                logs: Vec::new(),
                fuel: None,
            };
        }
        match decode_reply(&bytes) {
            Ok(reply) => RunReport {
                result: reply.outcome.map_err(|e| match e {
                    GuestError::Returned(m) => ScriptFault::Returned(m),
                    GuestError::Panicked(m) => ScriptFault::Trap(m),
                    GuestError::BadCall(m) => ScriptFault::Protocol(m),
                }),
                logs: reply.logs,
                fuel: None,
            },
            Err(e) => RunReport {
                result: Err(ScriptFault::Protocol(e.to_string())),
                logs: Vec::new(),
                fuel: None,
            },
        }
    }

    fn stats(&self) -> ModuleStats {
        ModuleStats {
            calls_in: self.calls_in.load(Ordering::Relaxed),
            calls_out: 0,
        }
    }
}
