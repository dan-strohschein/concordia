//! Ordering a batch of type descriptions so each comes after the ones it refers to, the way
//! Unreal's header tool gathers every reflected type before it resolves references: the order a
//! module declares its types in never matters.

use std::collections::BTreeMap;

use crate::desc::TypeDesc;
use crate::registry::RegistryError;

/// `descs` ordered so every type comes after the types of the batch it names; ties keep the given
/// order, and names outside the batch are left for registration to resolve. Types that refer to
/// each other in a cycle are an error naming the cycle.
pub fn dependency_order<'a>(descs: &[&'a TypeDesc]) -> Result<Vec<&'a TypeDesc>, RegistryError> {
    let index: BTreeMap<&str, usize> = descs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.name.as_str(), i))
        .collect();
    let deps: Vec<Vec<usize>> = descs
        .iter()
        .map(|d| {
            d.named_refs()
                .iter()
                .filter_map(|name| index.get(name.as_str()).copied())
                .collect()
        })
        .collect();
    let mut placed = vec![false; descs.len()];
    let mut out = Vec::with_capacity(descs.len());
    while out.len() < descs.len() {
        let next = (0..descs.len()).find(|&i| !placed[i] && deps[i].iter().all(|&d| placed[d]));
        match next {
            Some(i) => {
                placed[i] = true;
                out.push(descs[i]);
            }
            None => return Err(cycle(descs, &deps, &placed)),
        }
    }
    Ok(out)
}

/// The cycle reached by following unplaced references from the first unplaced type.
fn cycle(descs: &[&TypeDesc], deps: &[Vec<usize>], placed: &[bool]) -> RegistryError {
    let mut path: Vec<usize> = Vec::new();
    let mut at = placed.iter().position(|p| !p).unwrap_or(0);
    while !path.contains(&at) {
        path.push(at);
        at = deps[at].iter().copied().find(|&d| !placed[d]).unwrap_or(at);
    }
    let start = path.iter().position(|&i| i == at).unwrap_or(0);
    let mut names: Vec<String> = path[start..]
        .iter()
        .map(|&i| descs[i].name.clone())
        .collect();
    names.push(descs[at].name.clone());
    RegistryError::Cycle { cycle: names }
}
