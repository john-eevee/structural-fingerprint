//! A compressed binary Merkle trie built from sorted structural entries.
//!
//! Entries must arrive sorted by `(routing_key, entry_digest)`. Equal routing
//! keys share one leaf bucket whose digest includes every entry digest in
//! sorted order, retaining duplicates.

use crate::framing::{FramedHash, framed_hash};
use crate::model::Entry;

struct LeafBucket {
    routing_key: Vec<u8>,
    hasher: FramedHash,
}

impl LeafBucket {
    fn new(entry: Entry) -> Self {
        let mut hasher = FramedHash::new(b"trie-leaf");
        hasher.push(&entry.routing_key);
        hasher.push(&entry.entry_digest);
        Self {
            routing_key: entry.routing_key,
            hasher,
        }
    }
}

/// Consumes sorted entries with at most one unresolved branch per key bit.
pub(crate) struct Trie {
    leaf: Option<LeafBucket>,
    // Increasing split-bit indices. Left subtree roots await right siblings.
    branches: Vec<(u32, Vec<u8>)>,
}

impl Trie {
    pub(crate) fn new() -> Self {
        Self {
            leaf: None,
            branches: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, entry: Entry) {
        if let Some(mut leaf) = self.leaf.take() {
            if leaf.routing_key == entry.routing_key {
                // Same identity (or a key collision): retain every sorted value,
                // including exact duplicates, in a deterministic bucket.
                leaf.hasher.push(&entry.entry_digest);
                self.leaf = Some(leaf);
                return;
            }
            let split = common_prefix(&leaf.routing_key, &entry.routing_key);
            let mut left = leaf.hasher.finish();
            while self.branches.last().is_some_and(|(bit, _)| *bit >= split) {
                if let Some((bit, sibling)) = self.branches.pop() {
                    left = branch(bit, &sibling, &left);
                }
            }
            self.branches.push((split, left));
        }
        self.leaf = Some(LeafBucket::new(entry));
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        let Some(leaf) = self.leaf else {
            return framed_hash(b"trie-empty", []);
        };
        self.branches
            .into_iter()
            .rev()
            .fold(leaf.hasher.finish(), |right, (bit, left)| {
                branch(bit, &left, &right)
            })
    }
}

fn common_prefix(left: &[u8], right: &[u8]) -> u32 {
    let mut prefix = 0;
    for (&a, &b) in left.iter().zip(right) {
        let shared = (a ^ b).leading_zeros();
        prefix += shared;
        if shared < 8 {
            break;
        }
    }
    prefix
}

fn branch(bit: u32, left: &[u8], right: &[u8]) -> Vec<u8> {
    framed_hash(b"trie-branch", [bit.to_be_bytes().as_slice(), left, right])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &[u8], value: &[u8]) -> Entry {
        Entry {
            routing_key: key.to_vec(),
            entry_digest: value.to_vec(),
        }
    }

    fn compute(entries: &[(u8, u8)]) -> Vec<u8> {
        let mut trie = Trie::new();
        for &(key, value) in entries {
            trie.push(entry(&[key], &[value]));
        }
        trie.finish()
    }

    fn leaf_hash(key: u8, values: &[u8]) -> Vec<u8> {
        let mut hash = FramedHash::new(b"trie-leaf");
        hash.push(&[key]);
        for value in values {
            hash.push(&[*value]);
        }
        hash.finish()
    }

    #[test]
    fn inserting_a_key_preserves_unaffected_subtree_and_duplicate_multiplicity() {
        let right = branch(1, &leaf_hash(0x80, &[3]), &leaf_hash(0xc0, &[4]));
        let left = leaf_hash(0x00, &[1, 1]);
        let original = compute(&[(0x00, 1), (0x00, 1), (0x80, 3), (0xc0, 4)]);
        assert_eq!(original, branch(0, &left, &right));
        let inserted = compute(&[(0x00, 1), (0x00, 1), (0x40, 2), (0x80, 3), (0xc0, 4)]);
        let new_left = branch(1, &left, &leaf_hash(0x40, &[2]));
        assert_eq!(inserted, branch(0, &new_left, &right));
        assert_ne!(original, compute(&[(0x00, 1), (0x80, 3), (0xc0, 4)]));
    }

    // Direct recursive specification from the proof. This deliberately derives
    // each split from the collection's smallest and largest keys, rather than
    // using the streaming reducer's adjacent-key stack.
    fn reference(entries: &[Entry]) -> Vec<u8> {
        let Some(first) = entries.first() else {
            return framed_hash(b"trie-empty", []);
        };
        let last = entries.last().unwrap();
        if first.routing_key == last.routing_key {
            return framed_hash(
                b"trie-leaf",
                std::iter::once(first.routing_key.as_slice())
                    .chain(entries.iter().map(|entry| entry.entry_digest.as_slice())),
            );
        }
        let bit = |key: &[u8], index: usize| key[index / 8] & (1 << (7 - index % 8)) != 0;
        let split = (0..first.routing_key.len() * 8)
            .find(|&index| bit(&first.routing_key, index) != bit(&last.routing_key, index))
            .unwrap();
        let boundary = entries.partition_point(|entry| !bit(&entry.routing_key, split));
        let left = reference(&entries[..boundary]);
        let right = reference(&entries[boundary..]);
        framed_hash(
            b"trie-branch",
            [
                u32::try_from(split).unwrap().to_be_bytes().as_slice(),
                left.as_slice(),
                right.as_slice(),
            ],
        )
    }

    #[test]
    fn streaming_trie_matches_recursive_specification() {
        // Keys exercise splits within a byte, across byte boundaries, and at
        // the first and final bit. Enumerate all subsets with three different
        // bucket multiplicities (absent, single, duplicate, or distinct values).
        let keys = [0x0000_u16, 0x0001, 0x00ff, 0x0100, 0x8000, 0xffff];
        for mut states in 0..4_usize.pow(u32::try_from(keys.len()).unwrap()) {
            let mut entries = Vec::new();
            for key in keys {
                let values: &[u8] = match states % 4 {
                    0 => &[],
                    1 => &[1],
                    2 => &[1, 1],
                    _ => &[1, 2],
                };
                states /= 4;
                entries.extend(
                    values
                        .iter()
                        .map(|&value| entry(&key.to_be_bytes(), &[value])),
                );
            }
            let expected = reference(&entries);
            let mut trie = Trie::new();
            for entry in entries {
                trie.push(entry);
            }
            assert_eq!(trie.finish(), expected);
        }
    }
}
