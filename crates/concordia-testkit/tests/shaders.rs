//! The test shader compiler: `CachedCompiler` over `slangc` with a DDC shared by test processes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use concordia_shaders::{
    CompileRequest, ShaderCompiler, ShaderError, ShaderModule, SlangToolchain, SlangcCompiler,
    Stage, Target, cache_key,
};
use concordia_testkit::shaders::{
    SHADER_DDC_ENV, cached_compiler, shader_compiler, shader_ddc_dir, shader_ddc_dir_from,
};

/// Counts calls to the real compiler.
struct Counting {
    inner: SlangcCompiler,
    calls: AtomicUsize,
}

impl Counting {
    fn new() -> Self {
        Self {
            inner: SlangcCompiler::new(SlangToolchain::locate().expect("run `just slang-fetch`")),
            calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ShaderCompiler for Counting {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.compile(request)
    }

    fn version(&self) -> &str {
        self.inner.version()
    }
}

/// `fill.slang` importing `tint.slang` (returning `offset`) in `dir`, and a request for it.
fn fixture(dir: &Path, offset: u32) -> CompileRequest {
    std::fs::write(
        dir.join("fill.slang"),
        "import bindless;\nimport tint;\n\nstruct FillPush { uint out; uint count; };\n\n\
         [shader(\"compute\")]\n[numthreads(64, 1, 1)]\n\
         void fill(uint3 id : SV_DispatchThreadID, uniform FillPush push) {\n\
         \x20   if (id.x < push.count) g_buffers.ptr[push.out][id.x] = id.x + tint_offset();\n}\n",
    )
    .unwrap();
    write_tint(dir, offset);
    CompileRequest {
        path: dir.join("fill.slang"),
        entry: "fill".into(),
        stage: Stage::Compute,
        target: Target::SpirV,
        defines: Default::default(),
        include_dirs: vec![concordia_shaders::builtin_dir()],
    }
}

fn write_tint(dir: &Path, offset: u32) {
    std::fs::write(
        dir.join("tint.slang"),
        format!("module tint;\npublic uint tint_offset() {{ return {offset}; }}\n"),
    )
    .unwrap();
}

/// Every file under `dir`, recursively.
fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .flat_map(|e| match e.path().is_dir() {
            true => files(&e.path()),
            false => vec![e.path()],
        })
        .collect()
}

#[test]
fn the_cache_dir_is_under_the_target_dir_unless_overridden() {
    assert_eq!(SHADER_DDC_ENV, "CONCORDIA_TEST_SHADER_DDC");
    let default = shader_ddc_dir_from(None);
    assert!(
        default.ends_with("target/test-shader-ddc"),
        "{}",
        default.display()
    );
    assert_eq!(
        shader_ddc_dir_from(Some("".as_ref())),
        default,
        "empty is unset"
    );
    assert_eq!(
        shader_ddc_dir_from(Some("/elsewhere/ddc".as_ref())),
        PathBuf::from("/elsewhere/ddc")
    );
}

#[test]
fn a_second_compile_is_a_hit_and_skips_slangc() {
    let dir = tempfile::tempdir().unwrap();
    let request = fixture(dir.path(), 0);
    let ddc = dir.path().join("ddc");
    let first = cached_compiler(Counting::new(), ddc.clone());
    let module = first.compile(&request).unwrap();
    assert_eq!(first.compile(&request).unwrap(), module);
    assert_eq!(first.inner().calls(), 1, "the second compile is a hit");
    let other_process = cached_compiler(Counting::new(), ddc);
    assert_eq!(other_process.compile(&request).unwrap(), module);
    assert_eq!(
        other_process.inner().calls(),
        0,
        "a later compiler over the same DDC (another test process) hits too"
    );
}

#[test]
fn changing_an_imported_file_misses_and_recompiles() {
    let dir = tempfile::tempdir().unwrap();
    let request = fixture(dir.path(), 0);
    let compiler = cached_compiler(Counting::new(), dir.path().join("ddc"));
    let before = compiler.compile(&request).unwrap();
    write_tint(dir.path(), 7);
    let after = compiler.compile(&request).unwrap();
    assert_eq!(compiler.inner().calls(), 2, "a new import's contents miss");
    assert_ne!(after, before, "and give the new module, not the stale one");
    write_tint(dir.path(), 0);
    assert_eq!(compiler.compile(&request).unwrap(), before);
    assert_eq!(compiler.inner().calls(), 2, "the old contents hit again");
}

#[test]
fn concurrent_compiles_over_one_ddc_agree_and_leave_no_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    let request = fixture(dir.path(), 3);
    let ddc = dir.path().join("ddc");
    let modules: Vec<ShaderModule> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (request, ddc) = (&request, ddc.clone());
                s.spawn(move || cached_compiler(Counting::new(), ddc).compile(request))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap().unwrap())
            .collect()
    });
    assert!(modules.windows(2).all(|w| w[0] == w[1]), "all agree");
    let stored = files(&ddc);
    assert_eq!(stored.len(), 1, "one entry, no temp files: {stored:?}");
    let reread = cached_compiler(Counting::new(), ddc);
    assert_eq!(reread.compile(&request).unwrap(), modules[0]);
    assert_eq!(reread.inner().calls(), 0, "the entry is whole");
}

#[test]
fn the_shared_compiler_stores_in_the_shared_dir() {
    let dir = tempfile::tempdir().unwrap();
    let request = fixture(dir.path(), 11);
    let compiler = shader_compiler();
    compiler.compile(&request).unwrap();
    let key = cache_key(&request, compiler.version()).unwrap();
    assert!(
        shader_ddc_dir().join(&key[..2]).join(&key).is_file(),
        "DDC layout under {}",
        shader_ddc_dir().display()
    );
}
