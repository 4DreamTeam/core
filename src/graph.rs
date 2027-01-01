//! Common ordering for completion propagation and offline integrity checks.
use std::collections::BTreeMap;

pub(crate) struct Topology<T> {
    pub order: Vec<T>,
    pub next: BTreeMap<T, Vec<T>>,
}

impl<T: Ord + Clone> Topology<T> {
    /// Include isolated vertices (e.g. a former parent that lost its last child).
    pub fn build(edges: Vec<(T, T)>, isolated: impl IntoIterator<Item = T>) -> Option<Self> {
        let mut next = BTreeMap::<T, Vec<T>>::new();
        let mut incoming = BTreeMap::<T, usize>::new();
        for i in isolated {
            incoming.insert(i, 0);
        }
        for (a, b) in edges {
            next.entry(a.clone()).or_default().push(b.clone());
            incoming.entry(a).or_default();
            *incoming.entry(b).or_default() += 1;
        }
        let mut ready: Vec<_> = incoming
            .iter()
            .filter(|(_, v)| **v == 0)
            .map(|(k, _)| k.clone())
            .collect();
        let mut order = Vec::with_capacity(incoming.len());
        while let Some(k) = ready.pop() {
            for child in next.get(&k).into_iter().flatten() {
                let n = incoming.get_mut(child)?;
                *n -= 1;
                if *n == 0 {
                    ready.push(child.clone());
                }
            }
            order.push(k);
        }
        (order.len() == incoming.len()).then_some(Self { order, next })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orders_diamond_and_rejects_cycle() {
        let edges = [(1, 2), (1, 3), (2, 4), (3, 4)];
        let g = Topology::build(edges.to_vec(), [5]).unwrap();
        let mut vertices = g.order.clone();
        vertices.sort_unstable();
        assert_eq!(vertices, [1, 2, 3, 4, 5]);
        for (parent, child) in edges {
            let index = g.order.iter().position(|v| *v == parent).unwrap();
            assert!(g.order[index + 1..].contains(&child));
            assert!(g.next[&parent].contains(&child));
        }
        assert!(Topology::build(vec![(1, 2), (2, 3), (3, 1)], []).is_none());
    }
}
