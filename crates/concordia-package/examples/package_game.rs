//! Bundles a project for this machine's platform, for the `package` workflow until
//! `concordia package` exists (M19 19.9):
//!
//! `cargo run -p concordia-package --example package_game -- --project <dir> --player <binary>
//! --out <dir> [--version <v>]`
//!
//! Prints the archive's path; warnings go to stderr.

use std::error::Error;
use std::path::PathBuf;

use clap::Parser;
use concordia_package::{BundleOptions, Layout, NativeCode, PackageOptions, bundle_project};

#[derive(Debug, Parser)]
struct Args {
    /// The project folder.
    #[arg(long)]
    project: PathBuf,
    /// The built `concordia-player` binary.
    #[arg(long)]
    player: PathBuf,
    /// Where the bundle and its archive go.
    #[arg(long)]
    out: PathBuf,
    /// The game's version.
    #[arg(long, default_value = "0.1.0")]
    version: String,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let project = concordia_app::Project::load(&args.project)?;
    let mut db = project.asset_db()?.ok_or("the project has no [assets]")?;
    let options = BundleOptions {
        package: PackageOptions {
            player: args.player,
            native: NativeCode::default(),
            backend: None,
            version: args.version,
            layout: Layout::Packed,
            compiler: None,
        },
        icon: None,
        identifier: None,
    };
    let bundle = bundle_project(&args.project, &mut db, &args.out, &options)?;
    for warning in &bundle.warnings {
        eprintln!("warning: {warning}");
    }
    println!("{}", bundle.archive.display());
    Ok(())
}
