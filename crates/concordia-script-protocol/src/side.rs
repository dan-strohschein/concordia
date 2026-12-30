//! Which side of a networked session runs a processor (M22 22.3-pre-c, ADR-0460): Unreal's
//! `HasAuthority` checks and client-only components, stated once instead of tested every run.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{ProcessorDesc, ProtocolError, TraitDesc};

/// The trait name the WIT binding carries processors' sides under (its docs are the side, its
/// `requires` the processors).
pub const NET_SIDE_TRAIT: &str = "concordia:net-side";

/// Where a processor runs in a networked session (mirrors Terra's `NetSide`). Standalone play
/// runs every processor.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum NetSide {
    /// On the server and on clients (the default).
    #[default]
    Both,
    /// On the server, never on clients: it decides an outcome.
    Server,
    /// On clients, never on the server: local presentation and input.
    Client,
    /// On the server; on a client only in its prediction pass, over the entities it predicts
    /// (M22 22.3a).
    Predicted,
}

impl NetSide {
    /// True for the default, which descriptions leave out.
    pub fn is_both(&self) -> bool {
        *self == Self::Both
    }

    /// The side's name in the WIT binding.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Server => "server",
            Self::Client => "client",
            Self::Predicted => "predicted",
        }
    }

    /// The side named `name` (see [`Self::as_str`]).
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Both, Self::Server, Self::Client, Self::Predicted]
            .into_iter()
            .find(|side| side.as_str() == name)
    }
}

/// The sides `processors` state as the traits the WIT binding carries them in (one per side;
/// none when every processor runs on both).
pub fn sides_as_traits(processors: &[ProcessorDesc]) -> Vec<TraitDesc> {
    let mut by_side: BTreeMap<NetSide, Vec<String>> = BTreeMap::new();
    for p in processors.iter().filter(|p| !p.side.is_both()) {
        by_side.entry(p.side).or_default().push(p.name.clone());
    }
    by_side
        .into_iter()
        .map(|(side, requires)| TraitDesc {
            name: NET_SIDE_TRAIT.to_owned(),
            docs: side.as_str().to_owned(),
            components: Vec::new(),
            requires,
        })
        .collect()
}

/// Takes the binding's side traits out of `traits`, setting the sides of the `processors` they
/// name; returns the rest. An unknown side or processor is an error.
pub fn take_side_traits(
    traits: Vec<TraitDesc>,
    processors: &mut [ProcessorDesc],
) -> Result<Vec<TraitDesc>, ProtocolError> {
    let (sides, kept): (Vec<_>, Vec<_>) =
        traits.into_iter().partition(|t| t.name == NET_SIDE_TRAIT);
    for t in sides {
        let side = NetSide::parse(&t.docs).ok_or_else(|| {
            ProtocolError::InvalidDesc(format!(
                "unknown network side {:?}; use server, client, predicted or both",
                t.docs
            ))
        })?;
        for name in &t.requires {
            let processor = processors
                .iter_mut()
                .find(|p| p.name == *name)
                .ok_or_else(|| {
                    ProtocolError::InvalidDesc(format!(
                        "{} names {name}, which is not one of the module's processors",
                        NET_SIDE_TRAIT
                    ))
                })?;
            processor.side = side;
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn processor(name: &str, side: NetSide) -> ProcessorDesc {
        ProcessorDesc {
            name: name.into(),
            side,
            ..ProcessorDesc::default()
        }
    }

    #[test]
    fn sides_cross_the_binding_as_traits_and_come_back() {
        let stated = vec![
            processor("m.any", NetSide::Both),
            processor("m.rules", NetSide::Server),
            processor("m.sparks", NetSide::Client),
            processor("m.walk", NetSide::Predicted),
        ];
        let real = TraitDesc {
            name: "m.T".into(),
            components: vec!["C".into()],
            ..TraitDesc::default()
        };
        let mut traits = vec![real.clone()];
        traits.extend(sides_as_traits(&stated));
        assert_eq!(traits.len(), 4, "one per stated side");
        let mut back: Vec<_> = stated
            .iter()
            .map(|p| processor(&p.name, NetSide::Both))
            .collect();
        assert_eq!(take_side_traits(traits, &mut back).unwrap(), [real]);
        assert_eq!(back, stated);
        assert!(sides_as_traits(&stated[..1]).is_empty());
    }

    #[test]
    fn a_side_trait_naming_an_unknown_side_or_processor_is_refused() {
        for (docs, name, word) in [
            ("nowhere", "m.any", "nowhere"),
            ("server", "m.gone", "m.gone"),
        ] {
            let bad = TraitDesc {
                name: NET_SIDE_TRAIT.into(),
                docs: docs.into(),
                components: Vec::new(),
                requires: vec![name.into()],
            };
            let mut processors = [processor("m.any", NetSide::Both)];
            let e = take_side_traits(vec![bad], &mut processors).unwrap_err();
            assert!(e.to_string().contains(word), "{e}");
        }
    }

    #[test]
    fn an_old_descriptor_without_a_side_still_loads() {
        let json = r#"{"name":"m.p","phase":"PostPhysics","reads":[],"writes":[],"with":[],"without":[],"receives":[],"after":[],"before":[]}"#;
        let old: ProcessorDesc = serde_json::from_str(json).unwrap();
        assert_eq!(old.side, NetSide::Both);
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            json,
            "same fingerprint"
        );
    }
}
