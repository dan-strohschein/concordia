//! Entity ids packed as 16 big-endian UUID bytes each (the WIT `list<u8>` form).

use concordia_core::id::{EntityId, name_based};

use crate::ProtocolError;

/// Bytes per packed id.
pub const ID_BYTES: usize = 16;

/// Packs `ids` back to back.
pub fn ids_to_bytes(ids: &[EntityId]) -> Vec<u8> {
    ids.iter().flat_map(|id| *id.as_uuid().as_bytes()).collect()
}

/// The id a script run's `n`-th spawn reserves (M21 21.38, ADR-0453; Unreal's `SpawnActor`
/// returning the actor): the name-based id of the run's seed and `n`, so a replay reserves the
/// same ids and the guest and the host agree without asking each other.
pub fn spawn_id(seed: u64, n: u32) -> EntityId {
    let mut name = [0u8; 12];
    name[..8].copy_from_slice(&seed.to_be_bytes());
    name[8..].copy_from_slice(&n.to_be_bytes());
    name_based(SPAWN_NAMESPACE, &name).expect("a name-based UUID is a valid entity id")
}

/// The namespace of spawn ids (keeps them apart from other name-based ids).
const SPAWN_NAMESPACE: uuid::Uuid =
    uuid::Uuid::from_u128(0x7a3c_51e2_9d04_4b8f_a6e1_53b0_c2d9_8f17);

/// Unpacks ids; the length must be a multiple of 16 and every id a valid entity id.
pub fn ids_from_bytes(bytes: &[u8]) -> Result<Vec<EntityId>, ProtocolError> {
    if !bytes.len().is_multiple_of(ID_BYTES) {
        return Err(ProtocolError::InvalidIds(format!(
            "{} bytes is not a whole number of {ID_BYTES}-byte ids",
            bytes.len()
        )));
    }
    bytes
        .as_chunks::<ID_BYTES>()
        .0
        .iter()
        .map(|chunk| {
            let uuid = uuid::Uuid::from_bytes(*chunk);
            EntityId::try_from(uuid).map_err(|e| ProtocolError::InvalidIds(format!("{uuid}: {e}")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::id::{DeterministicIdGen, IdSource};

    fn some_ids(n: usize) -> Vec<EntityId> {
        let mut ids = DeterministicIdGen::new(7);
        (0..n).map(|_| ids.next_id().unwrap()).collect()
    }

    #[test]
    fn packed_ids_roundtrip_as_big_endian_uuid_bytes() {
        let ids = some_ids(3);
        let bytes = ids_to_bytes(&ids);
        assert_eq!(bytes.len(), 3 * ID_BYTES);
        assert_eq!(&bytes[..16], ids[0].as_uuid().as_bytes());
        assert_eq!(ids_from_bytes(&bytes).unwrap(), ids);
    }

    #[test]
    fn spawn_ids_are_stable_distinct_and_valid() {
        let a = spawn_id(42, 0);
        assert_eq!(
            a,
            spawn_id(42, 0),
            "the same seed and n reserve the same id"
        );
        assert_eq!(a.as_uuid().get_version_num(), 5);
        assert_eq!(EntityId::try_from(a.as_uuid()), Ok(a));
        let mut all: Vec<EntityId> = (0..64)
            .flat_map(|n| [spawn_id(42, n), spawn_id(43, n)])
            .collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 128, "distinct across n and seeds");
    }

    #[test]
    fn packed_ids_reject_ragged_or_invalid_input() {
        assert!(ids_from_bytes(&[0; 15]).is_err());
        assert!(
            ids_from_bytes(&[0; 16]).is_err(),
            "the nil UUID is not an entity id"
        );
    }
}
