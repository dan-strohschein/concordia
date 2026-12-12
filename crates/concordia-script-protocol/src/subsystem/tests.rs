use concordia_core::id::{DeterministicIdGen, IdSource};

use super::*;

fn ids(n: usize) -> Vec<EntityId> {
    let mut source = DeterministicIdGen::new(3);
    (0..n).map(|_| source.next_id().unwrap()).collect()
}

#[test]
fn access_names_parse_to_their_kind() {
    assert_eq!(Access::parse("Health"), Access::Component("Health"));
    assert_eq!(Access::parse("SaveCache"), Access::SaveCache);
    assert_eq!(
        Access::parse(&subsystem_access("game.State")),
        Access::Subsystem("game.State")
    );
    assert_eq!(
        Access::parse(&lookup_access("Health")),
        Access::Lookup("Health")
    );
    assert!(!Access::Component("A").is_side());
    assert!(Access::Lookup("A").is_side());
}

#[test]
fn side_rows_round_trip_and_bad_bytes_are_refused() {
    for n in [0, 1, 7] {
        let ids = ids(n);
        let column = vec![9u8; n * 4];
        let packed = pack_rows(&ids, &column);
        let (back, data) = unpack_rows(&packed).unwrap();
        assert_eq!(back, ids);
        assert_eq!(data, column.as_slice());
    }
    assert!(unpack_rows(&[1, 0]).is_err());
    assert!(unpack_rows(&[2, 0, 0, 0, 1, 2, 3]).is_err());
    assert!(unpack_rows(&[0xff, 0xff, 0xff, 0xff]).is_err());
}

#[test]
fn subsystems_cross_the_binding_as_traits_and_come_back() {
    let subsystems = vec![
        SubsystemDesc {
            component: "A".into(),
            scope: SubsystemScope::GameInstance,
        },
        SubsystemDesc {
            component: "B".into(),
            scope: SubsystemScope::World,
        },
    ];
    let real = TraitDesc {
        name: "m.T".into(),
        components: vec!["C".into()],
        ..TraitDesc::default()
    };
    let mut traits = vec![real.clone()];
    traits.extend(subsystems_as_traits(&subsystems));
    let (kept, mut back) = split_subsystem_traits(traits).unwrap();
    back.sort_by(|a, b| a.component.cmp(&b.component));
    assert_eq!(kept, vec![real]);
    assert_eq!(back, subsystems);
    let bad = TraitDesc {
        name: SUBSYSTEM_TRAIT.into(),
        docs: "forever".into(),
        components: vec!["A".into()],
        requires: Vec::new(),
    };
    assert!(split_subsystem_traits(vec![bad]).is_err());
}

#[test]
fn an_old_description_without_subsystems_still_parses() {
    let json = r#"{"name":"m","version":1,"types":[],"components":[],"signals":[],"traits":[],"processors":[]}"#;
    let desc: crate::ModuleDesc = serde_json::from_str(json).unwrap();
    assert!(desc.subsystems.is_empty());
}
