//! Child-entry aggregation for Merkle structural digests.

use crate::framing::framed_hash;
use crate::merkle_trie::Trie;
use crate::model::{Entry, Kind, Node, Specification, child_entry};

pub(crate) fn leaf(_spec: Specification, kind: Kind, fields: &[&[u8]]) -> Node {
    Node {
        identity: String::new(),
        kind,
        digest: framed_hash(kind.tag(), fields.iter().copied()),
        children: Vec::new(),
    }
}

pub(crate) fn container(spec: Specification, kind: Kind, children: Vec<Node>) -> Node {
    let digest = container_digest(spec, kind, &children);
    Node {
        identity: String::new(),
        kind,
        digest,
        children,
    }
}

pub(crate) fn container_digest(spec: Specification, kind: Kind, children: &[Node]) -> Vec<u8> {
    let mut entries: Vec<_> = children
        .iter()
        .enumerate()
        .map(|(index, node)| child_entry(spec, kind, index, node))
        .collect();
    entries.sort_unstable();
    let mut aggregate = Aggregate::new();
    for entry in entries {
        aggregate.push(entry);
    }
    aggregate.finish(kind)
}

pub(crate) struct Aggregate {
    count: u64,
    trie: Trie,
}

impl Aggregate {
    pub(crate) fn new() -> Self {
        Self {
            count: 0,
            trie: Trie::new(),
        }
    }

    // Entries must be sorted by routing key and entry digest.
    pub(crate) fn push(&mut self, entry: Entry) {
        self.count += 1;
        self.trie.push(entry);
    }

    pub(crate) fn finish(self, kind: Kind) -> Vec<u8> {
        let digest = self.trie.finish();
        framed_hash(
            kind.tag(),
            [self.count.to_be_bytes().as_slice(), digest.as_slice()],
        )
    }
}
