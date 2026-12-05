//! Which UV sets an import generated for a mesh part, and how (M15 15.2b, ADR-0321).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// How an import made one UV set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum UvGeneration {
    /// The source had no such set; the import generated one.
    Filled,
    /// The source had the set; the import replaced it.
    Replaced,
}

/// What an import's unwrap did to one mesh part (`None` sets came from the source).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct UvProvenance {
    /// How `uv0` was generated, if it was.
    pub uv0: Option<UvGeneration>,
    /// How `uv1` was generated, if it was.
    pub uv1: Option<UvGeneration>,
    /// Charts in the generated atlas.
    pub charts: u32,
    /// Vertices before the seams split them.
    pub source_vertices: u32,
    /// Vertices after the split.
    pub vertices: u32,
    /// The atlas resolution padding was measured in (`uv_resolution`).
    pub resolution: u32,
}

impl UvProvenance {
    /// Vertices after the split per source vertex (1.0 for an empty source).
    pub fn vertex_growth(&self) -> f64 {
        match self.source_vertices {
            0 => 1.0,
            n => f64::from(self.vertices) / f64::from(n),
        }
    }

    /// One report note per generated set: `"mesh/a/0: uv0 generated (12 charts, 1.34× vertices)"`.
    pub fn notes(&self, sub: &str) -> Vec<String> {
        [("uv0", self.uv0), ("uv1", self.uv1)]
            .into_iter()
            .filter_map(|(set, how)| {
                let verb = match how? {
                    UvGeneration::Filled => "generated",
                    UvGeneration::Replaced => "regenerated",
                };
                Some(format!(
                    "{sub}: {set} {verb} ({} charts, {:.2}× vertices)",
                    self.charts,
                    self.vertex_growth()
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provenance(uv0: Option<UvGeneration>, uv1: Option<UvGeneration>) -> UvProvenance {
        UvProvenance {
            uv0,
            uv1,
            charts: 12,
            source_vertices: 100,
            vertices: 134,
            resolution: 1024,
        }
    }

    #[test]
    fn each_generated_set_gets_a_note() {
        let p = provenance(Some(UvGeneration::Filled), Some(UvGeneration::Replaced));
        assert_eq!(
            p.notes("mesh/a/0"),
            [
                "mesh/a/0: uv0 generated (12 charts, 1.34× vertices)",
                "mesh/a/0: uv1 regenerated (12 charts, 1.34× vertices)",
            ]
        );
        assert!(provenance(None, None).notes("m").is_empty());
    }

    #[test]
    fn growth_of_an_empty_source_is_one() {
        let mut p = provenance(None, None);
        p.source_vertices = 0;
        assert_eq!(p.vertex_growth(), 1.0);
    }
}
