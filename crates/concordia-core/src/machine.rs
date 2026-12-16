//! What machine this is (M21 21.58): the OS's name and version and the CPU's brand, read through
//! the OS's own files and tools (Unreal's `FPlatformMisc::GetOSVersions` / `GetCPUBrand`).
//! Empty strings are unknown.

/// The OS's name: `macOS`, `Linux`, `Windows`, else Rust's name for it.
pub fn os_name() -> String {
    match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    }
    .to_owned()
}

/// The OS's version: `sw_vers` on macOS, `/etc/os-release` (else the kernel release) on Linux,
/// `ver` on Windows.
pub fn os_version() -> String {
    let version = if cfg!(target_os = "macos") {
        tool("sw_vers", &["-productVersion"])
    } else if cfg!(target_os = "linux") {
        std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|t| parse_os_release(&t))
            .or_else(|| std::fs::read_to_string("/proc/sys/kernel/osrelease").ok())
    } else if cfg!(windows) {
        tool("cmd", &["/C", "ver"])
    } else {
        None
    };
    version.map(|v| v.trim().to_owned()).unwrap_or_default()
}

/// The CPU's brand string: `/proc/cpuinfo` on Linux, `sysctl` on macOS,
/// `PROCESSOR_IDENTIFIER` on Windows.
pub fn cpu_brand() -> String {
    let brand = if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|t| parse_cpuinfo(&t))
    } else if cfg!(target_os = "macos") {
        tool("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else if cfg!(windows) {
        std::env::var("PROCESSOR_IDENTIFIER").ok()
    } else {
        None
    };
    brand.map(|b| b.trim().to_owned()).unwrap_or_default()
}

/// `PRETTY_NAME` (else `NAME` and `VERSION_ID`) of an `os-release` file, unquoted.
pub fn parse_os_release(text: &str) -> Option<String> {
    let field = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .map(|v| v.trim().trim_matches('"').to_owned())
            .filter(|v| !v.is_empty())
    };
    field("PRETTY_NAME").or_else(|| {
        let name = field("NAME")?;
        Some(match field("VERSION_ID") {
            Some(version) => format!("{name} {version}"),
            None => name,
        })
    })
}

/// The first `model name` (else `Hardware`, on some ARM kernels) of `/proc/cpuinfo`.
pub fn parse_cpuinfo(text: &str) -> Option<String> {
    let field = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == key).then(|| v.trim().to_owned())
        })
    };
    field("model name").or_else(|| field("Hardware"))
}

/// A tool's standard output, if it ran and succeeded.
pub fn tool(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
