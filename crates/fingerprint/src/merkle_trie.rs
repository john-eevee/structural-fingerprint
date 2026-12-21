//! A compressed binary Merkle trie built from sorted identity hashes.

use crate::hasher::{Algorithm, DigestData};
use crate::structural::{Entry, FramedHash, framed_hash};

struct Leaf {
    key: DigestData,
    hash: FramedHash,
}

impl Leaf {
    fn new(algorithm: Algorithm, entry: Entry) -> Self {
        let mut hash = FramedHash::new(algorithm, b"trie-leaf");
        hash.push(&entry.key);
        hash.push(&entry.value);
        Self {
            key: entry.key,
            hash,
        }
    }
}

/// Consumes sorted entries with at most one unresolved branch per key bit.
pub(crate) struct Trie {
    algorithm: Algorithm,
    leaf: Option<Leaf>,
    // Increasing split-bit indices. Left subtree roots await right siblings.
    branches: Vec<(u32, DigestData)>,
}

impl Trie {
    pub(crate) fn new(algorithm: Algorithm) -> Self {
        Self {
            algorithm,
            leaf: None,
            branches: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, entry: Entry) {
        if let Some(mut leaf) = self.leaf.take() {
            if leaf.key == entry.key {
                // Same identity (or a key collision): retain every sorted value,
                // including exact duplicates, in a deterministic bucket.
                leaf.hash.push(&entry.value);
                self.leaf = Some(leaf);
                return;
            }
            let split = common_prefix(&leaf.key, &entry.key);
            let mut left = leaf.hash.finish();
            while self.branches.last().is_some_and(|(bit, _)| *bit >= split) {
                if let Some((bit, sibling)) = self.branches.pop() {
                    left = branch(self.algorithm, bit, &sibling, &left);
                }
            }
            self.branches.push((split, left));
        }
        self.leaf = Some(Leaf::new(self.algorithm, entry));
    }

    pub(crate) fn finish(self) -> DigestData {
        let Some(leaf) = self.leaf else {
            return framed_hash(self.algorithm, b"trie-empty", []);
        };
        self.branches
            .into_iter()
            .rev()
            .fold(leaf.hash.finish(), |right, (bit, left)| {
                branch(self.algorithm, bit, &left, &right)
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

fn branch(algorithm: Algorithm, bit: u32, left: &[u8], right: &[u8]) -> DigestData {
    framed_hash(
        algorithm,
        b"trie-branch",
        [bit.to_be_bytes().as_slice(), left, right],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(algorithm: Algorithm, key: u8, values: &[u8]) -> DigestData {
        let mut hash = FramedHash::new(algorithm, b"trie-leaf");
        hash.push(&[key]);
        for value in values {
            hash.push(&[*value]);
        }
        hash.finish()
    }

    #[test]
    fn inserting_a_key_preserves_unaffected_subtree_and_duplicate_multiplicity() {
        let algorithm = Algorithm::Blake3;
        let compute = |entries: &[(u8, u8)]| {
            let mut trie = Trie::new(algorithm);
            for &(key, value) in entries {
                trie.push(Entry {
                    key: vec![key],
                    value: vec![value],
                });
            }
            trie.finish()
        };
        let right = branch(
            algorithm,
            1,
            &leaf(algorithm, 0x80, &[3]),
            &leaf(algorithm, 0xc0, &[4]),
        );
        let left = leaf(algorithm, 0x00, &[1, 1]);
        let original = compute(&[(0x00, 1), (0x00, 1), (0x80, 3), (0xc0, 4)]);
        assert_eq!(original, branch(algorithm, 0, &left, &right));
        let inserted = compute(&[(0x00, 1), (0x00, 1), (0x40, 2), (0x80, 3), (0xc0, 4)]);
        let new_left = branch(algorithm, 1, &left, &leaf(algorithm, 0x40, &[2]));
        assert_eq!(inserted, branch(algorithm, 0, &new_left, &right));
        assert_ne!(original, compute(&[(0x00, 1), (0x80, 3), (0xc0, 4)]));
    }
    // Direct recursive specification from the proof. This deliberately derives
    // each split from the collection's smallest and largest keys, rather than
    // using the streaming reducer's adjacent-key stack.
    fn reference(algorithm: Algorithm, entries: &[Entry]) -> DigestData {
        let Some(first) = entries.first() else {
            return framed_hash(algorithm, b"trie-empty", []);
        };
        let last = entries.last().unwrap();
        if first.key == last.key {
            return framed_hash(
                algorithm,
                b"trie-leaf",
                std::iter::once(first.key.as_slice())
                    .chain(entries.iter().map(|entry| entry.value.as_slice())),
            );
        }
        let bit = |key: &[u8], index: usize| key[index / 8] & (1 << (7 - index % 8)) != 0;
        let split = (0..first.key.len() * 8)
            .find(|&index| bit(&first.key, index) != bit(&last.key, index))
            .unwrap();
        let boundary = entries.partition_point(|entry| !bit(&entry.key, split));
        let left = reference(algorithm, &entries[..boundary]);
        let right = reference(algorithm, &entries[boundary..]);
        framed_hash(
            algorithm,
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
        for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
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
                    entries.extend(values.iter().map(|&value| Entry {
                        key: key.to_be_bytes().to_vec(),
                        value: vec![value],
                    }));
                }
                let expected = reference(algorithm, &entries);
                let mut trie = Trie::new(algorithm);
                for entry in entries {
                    trie.push(entry);
                }
                assert_eq!(trie.finish(), expected);
            }
        }
    }
}
