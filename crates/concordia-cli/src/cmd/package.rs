//! `concordia package`: build the game for this machine's platform and print the report
//! (M19 19.9). `package.build` and the editor's Export run the same packager.

use std::fmt::Write as _;
use std::path::PathBuf;

use concordia_package::{
    DEFAULT_OUT, KindSize, PACKAGE_REPORT_FILE, PackageReport, PackageRequest,
};

use crate::Failure;

/// `concordia package` arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// Project root.
    #[arg(long, default_value = ".")]
    project: PathBuf,
    /// The folder for the bundle, its archive and the report (default: the project's `dist`).
    #[arg(long)]
    out: Option<PathBuf>,
    /// The game's version (default: `[package] version`, else 0.1.0).
    #[arg(long, value_name = "VERSION")]
    game_version: Option<String>,
    /// A dev build: it serves the Engine API on localhost. Never hand one to players.
    #[arg(long)]
    dev: bool,
    /// Package the dedicated server instead of the game (on Linux; needs `[net]`).
    #[arg(long, conflicts_with = "dev")]
    server: bool,
    /// Write the pack as a folder of files, for debugging.
    #[arg(long)]
    loose: bool,
    /// The stock player, or server with `--server`, to ship (default: the one installed with the engine).
    #[arg(long)]
    player: Option<PathBuf>,
    /// Print the report as JSON.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(args: &Args) -> Result<(), Failure> {
    let mut packager = concordia_app::packager(&args.project);
    if let Some(player) = &args.player {
        packager = packager.with_player(player);
    }
    let out = args
        .out
        .clone()
        .unwrap_or_else(|| args.project.join(DEFAULT_OUT));
    eprintln!("Packaging into {} (this can take minutes)", out.display());
    let request = PackageRequest {
        out: out.clone(),
        version: args.game_version.clone(),
        dev: args.dev,
        server: args.server,
        loose: args.loose,
        warnings: Vec::new(),
    };
    let report = packager
        .build(&request)
        .map_err(|e| Failure::usage(e.to_string()))?;
    match args.json {
        true => {
            let json =
                serde_json::to_string_pretty(&report).map_err(|e| Failure::usage(e.to_string()))?;
            println!("{json}");
        }
        false => print!("{}", describe(&report)),
    }
    eprintln!("Report: {}", out.join(PACKAGE_REPORT_FILE).display());
    match report.error {
        None => Ok(()),
        Some(error) => Err(Failure::usage(error)),
    }
}

/// The report for a terminal; the error itself is the command's.
fn describe(report: &PackageReport) -> String {
    let mut out = String::new();
    if let (Some(bundle), Some(archive)) = (&report.bundle, &report.archive) {
        let kind = match (report.dev, report.server) {
            (true, _) => " (dev build)",
            (_, true) => " (server)",
            _ => "",
        };
        let _ = writeln!(out, "{} {}{kind}", report.game, report.version);
        let _ = writeln!(out, "  bundle   {bundle}");
        let _ = writeln!(out, "  archive  {archive} ({})", size(report.archive_bytes));
        let _ = writeln!(out, "  player   {}", size(report.player_bytes));
        out.extend(report.sizes.iter().map(size_line));
    }
    let missing = report.missing_variants.iter();
    let missing = missing.map(|m| format!("{}: {}", m.variant, m.reason));
    list(&mut out, "Missing shader variants", missing);
    list(&mut out, "Warnings", report.warnings.iter().cloned());
    list(
        &mut out,
        "Native code, linked into the player (packaging it needs Rust; playing it doesn't)",
        report.native_code.iter().cloned(),
    );
    out
}

fn size_line(kind: &KindSize) -> String {
    format!(
        "  {:<10}{} packed, {} raw, {} entries\n",
        kind.kind,
        size(kind.packed_bytes),
        size(kind.bytes),
        kind.entries
    )
}

/// `title` and its `items`, when there are any.
fn list(out: &mut String, title: &str, items: impl Iterator<Item = String>) {
    let lines: String = items.map(|item| format!("  - {item}\n")).collect();
    if !lines.is_empty() {
        let _ = write!(out, "{title}:\n{lines}");
    }
}

/// `bytes` in the largest unit that keeps it at least 1.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_reads_well_in_a_terminal() {
        let report = PackageReport {
            ok: true,
            game: "Lamp".into(),
            version: "1.0.0".into(),
            bundle: Some("lamp-1.0.0-linux-x86_64".into()),
            archive: Some("lamp-1.0.0-linux-x86_64.tar.gz".into()),
            archive_bytes: 12_340_000,
            sizes: vec![KindSize {
                kind: "shaders".into(),
                entries: 165,
                bytes: 2_000,
                packed_bytes: 999,
            }],
            warnings: vec!["a module is not built".into()],
            native_code: vec!["build/fog".into()],
            ..PackageReport::default()
        };
        let text = describe(&report);
        for part in [
            "Lamp 1.0.0\n",
            "12.3 MB",
            "shaders   999 B packed, 2.0 KB raw, 165 entries",
            "Warnings:\n  - a module is not built",
            "needs Rust",
        ] {
            assert!(text.contains(part), "{part:?} in {text}");
        }
        assert!(!text.contains("Missing"), "{text}");
    }
}
