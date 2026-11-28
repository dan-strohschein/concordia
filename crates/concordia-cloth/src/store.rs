//! A garment's derived data in the DDC: its simulation mesh and the render mesh's embedding,
//! keyed by the simulation spec, the render mesh's bytes and the cloth version; rebuilt when
//! missing. Maps don't change it.

use concordia_assets::{AssetDb, AssetRef, MeshData, decode, encode};
use concordia_core::ddc::{Ddc, DdcKey};
use serde::{Deserialize, Serialize};

use crate::{ClothError, Embedding, Garment, embed, sim_mesh};

/// Bumped when the simulation mesh or embedding a spec derives changes (part of the key).
pub const CLOTH_VERSION: u32 = 1;

/// What a garment derives from its render mesh.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Derived {
    /// The simulation mesh.
    pub sim: MeshData,
    /// The render mesh on it.
    pub embedding: Embedding,
}

/// Derived data and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    /// The data.
    pub derived: Derived,
    /// Its DDC key (hex).
    pub key: String,
    /// It was read from the DDC rather than built.
    pub cached: bool,
}

/// `garment`'s derived data: from `ddc` if there, otherwise built from its render mesh and cached.
pub fn derived(garment: &Garment, db: &mut AssetDb, ddc: &Ddc) -> Result<Stored, ClothError> {
    let render = load_render(garment, db)?;
    let key = derived_key(garment, &render)?;
    let io = |e: concordia_core::ddc::DdcError| ClothError::Mesh(e.to_string());
    if let Some(bytes) = ddc.get(&key).map_err(io)?
        && let Ok(derived) = decode::<Derived>(&bytes)
    {
        return Ok(Stored {
            derived,
            key: key.to_string(),
            cached: true,
        });
    }
    let sim = sim_mesh(&render, &garment.simulation)?;
    let embedding = embed(&render, &sim)?;
    let derived = Derived { sim, embedding };
    let bytes = encode(&derived).map_err(|e| ClothError::Mesh(e.to_string()))?;
    ddc.put(&key, &bytes).map_err(io)?;
    Ok(Stored {
        derived,
        key: key.to_string(),
        cached: false,
    })
}

/// The DDC key of what `garment` derives from `render`.
pub fn derived_key(garment: &Garment, render: &MeshData) -> Result<DdcKey, ClothError> {
    let spec = concordia_scene::write_document(&garment.simulation)
        .map_err(|e| ClothError::Invalid(e.to_string()))?;
    let mesh = encode(render).map_err(|e| ClothError::Mesh(e.to_string()))?;
    Ok(DdcKey::of(&[
        b"concordia-cloth",
        &CLOTH_VERSION.to_le_bytes(),
        spec.as_bytes(),
        blake3::hash(&mesh).as_bytes(),
    ]))
}

/// The garment's render mesh, through the asset database.
fn load_render(garment: &Garment, db: &mut AssetDb) -> Result<MeshData, ClothError> {
    let reference: AssetRef = garment
        .source
        .parse()
        .map_err(|e| ClothError::Mesh(format!("{}: {e}", garment.source)))?;
    db.load_mesh(&reference)
        .map_err(|e| ClothError::Mesh(format!("{}: {e}", garment.source)))
}
