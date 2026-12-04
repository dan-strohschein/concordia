//! Writes `maps/examples.md` from the maps' examples (doc tests compile it).

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let maps = concordia_translate::maps::Maps::builtin()?;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("maps/examples.md");
    std::fs::write(&path, concordia_translate::maps::examples_markdown(&maps))?;
    println!("wrote {}", path.display());
    Ok(())
}
