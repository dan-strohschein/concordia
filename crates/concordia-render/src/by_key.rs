//! Lists kept in key order in place of ordered maps rebuilt each frame (M7 7.0d): a frame's draws
//! usually come in order already, so sorting is a check and comparing two frames is one walk.

/// `items` in key order, the last of each key.
pub(crate) fn sorted<K: Ord, T>(mut items: Vec<(K, T)>) -> Vec<(K, T)> {
    if !items.is_sorted_by(|a, b| a.0 < b.0) {
        items.reverse();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        items.dedup_by(|a, b| a.0 == b.0);
    }
    items
}

/// The values of `a` and of `b` (both [`sorted`]) whose key the other lacks or holds differently.
pub(crate) fn differing<'a, K: Ord, T: PartialEq>(a: &'a [(K, T)], b: &'a [(K, T)]) -> Vec<&'a T> {
    let mut out = Vec::new();
    let mut rest = b.iter().peekable();
    for (key, value) in a {
        while let Some((_, gone)) = rest.next_if(|(k, _)| k < key) {
            out.push(gone);
        }
        match rest.next_if(|(k, _)| k == key) {
            Some((_, was)) if was == value => {}
            Some((_, was)) => out.extend([was, value]),
            None => out.push(value),
        }
    }
    out.extend(rest.map(|(_, gone)| gone));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorting_keeps_the_last_of_each_key_as_a_map_does() {
        let items = vec![(3, 'a'), (1, 'b'), (3, 'c'), (2, 'd'), (1, 'e')];
        let map: std::collections::BTreeMap<_, _> = items.iter().copied().collect();
        assert_eq!(sorted(items), map.into_iter().collect::<Vec<_>>());
        assert_eq!(sorted(vec![(1, 'a'), (1, 'b')]), [(1, 'b')]);
    }

    #[test]
    fn what_came_went_or_changed_differs() {
        let before = [(1, 'a'), (2, 'b'), (4, 'd')];
        let now = [(2, 'b'), (3, 'c'), (4, 'e'), (5, 'f')];
        assert_eq!(differing(&now, &before), [&'a', &'c', &'d', &'e', &'f']);
        assert!(differing(&now, &now).is_empty());
    }
}
