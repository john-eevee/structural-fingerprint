//! Versioned structural digests and artifact comparison.

use crate::hasher::{Algorithm, Blake3Hasher, DigestData, Hasher, Sha512Hasher};
pub use crate::structural_index::{DEFAULT_DISK_INDEX_THRESHOLD, IndexedManifest};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read};

/// Version of the structural digest encoding.
pub const VERSION: u32 = 2;

/// Artifact format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// FASTA sequence records.
    Fasta,
    /// JSON values.
    Json,
    /// FASTQ sequence and quality records.
    Fastq,
}

/// Equivalence and ordering policy for structural fingerprints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Preserve format-defined ordering.
    Structural,
    /// Ignore FASTA or FASTQ record ordering.
    OrderIndependent,
    /// Compare exact sequence multisets, ignoring headers and record order.
    /// Supported only for FASTA.
    SequenceMultiset,
    /// Compare exact FASTQ sequence/quality pairs, ignoring headers and record order.
    ReadMultiset,
}

/// Aggregation algorithm for child digests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aggregation {
    /// Hash the framed list of child entry digests without a Merkle trie.
    ///
    /// Flat is still a structural fingerprint. It includes domain tags,
    /// identities and child digests, and the artifact root commits to the
    /// specification. It does not match `sha512sum` on the original file.
    /// Use [`raw_digest`] with [`Algorithm::SHA512`] for that comparison.
    Flat,
    /// Aggregate children in a deterministic, identity-keyed Merkle trie.
    Merkle,
}

/// Fingerprint specification. Only equal specifications are comparable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Specification {
    /// Encoding version.
    pub version: u32,
    /// Artifact format.
    pub format: Format,
    /// Hash function.
    pub algorithm: Algorithm,
    /// Equivalence and ordering policy.
    pub mode: Mode,
    /// Child aggregation algorithm.
    pub aggregation: Aggregation,
}

impl Specification {
    /// Build a specification for the current encoding version.
    #[must_use]
    pub fn new(format: Format, algorithm: Algorithm, mode: Mode, aggregation: Aggregation) -> Self {
        Self {
            version: VERSION,
            format,
            algorithm,
            mode,
            aggregation,
        }
    }

    pub(crate) fn validate(self) -> io::Result<()> {
        let supported = match self.format {
            Format::Fasta => self.mode != Mode::ReadMultiset,
            Format::Fastq => self.mode != Mode::SequenceMultiset,
            Format::Json => self.mode == Mode::Structural,
        };
        if self.version != VERSION || !supported {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unsupported fingerprint specification",
            ));
        }
        Ok(())
    }
}

/// Structural node type, participating in domain separation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// FASTA document.
    Fasta,
    /// FASTA record.
    Record,
    /// JSON object.
    Object,
    /// JSON array.
    Array,
    /// JSON string.
    String,
    /// JSON number.
    Number,
    /// JSON boolean.
    Boolean,
    /// JSON null.
    Null,
    /// FASTQ document.
    Fastq,
    /// FASTQ read with its sequence and quality scores.
    Read,
    /// FASTQ read header.
    ReadHeader,
    /// FASTQ sequence bytes.
    ReadSequence,
    /// FASTQ encoded quality bytes.
    ReadQuality,
}

impl Kind {
    fn tag(self) -> &'static [u8] {
        match self {
            Self::Fasta => b"fasta",
            Self::Record => b"record",
            Self::Object => b"object",
            Self::Array => b"array",
            Self::String => b"string",
            Self::Number => b"number",
            Self::Boolean => b"boolean",
            Self::Null => b"null",
            Self::Fastq => b"fastq",
            Self::Read => b"fastq-read",
            Self::ReadHeader => b"fastq-header",
            Self::ReadSequence => b"fastq-sequence",
            Self::ReadQuality => b"fastq-quality",
        }
    }

    pub(crate) fn container(self) -> bool {
        matches!(
            self,
            Self::Fasta | Self::Fastq | Self::Read | Self::Object | Self::Array
        )
    }

    pub(crate) fn unique_child_identities(self) -> bool {
        self == Self::Object
    }

    pub(crate) fn canonical_child_order(self) -> bool {
        self == Self::Object
    }

    fn record_collection(self) -> bool {
        matches!(self, Self::Fasta | Self::Fastq)
    }
}

/// A structural unit, retaining identity separately from content digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    /// Identifier relative to the parent (record ID, object key or array index).
    pub identity: String,
    /// Structural type.
    pub kind: Kind,
    /// Content digest.
    pub digest: DigestData,
    /// Children in source order, except JSON objects which are sorted by key.
    pub children: Vec<Node>,
}

/// Persistable digest tree, including duplicates as separate child nodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Fingerprint specification.
    pub specification: Specification,
    /// Root fingerprint, including the specification.
    pub root_digest: DigestData,
    /// Root structural node.
    pub root: Node,
}

impl Manifest {
    pub(crate) fn new(specification: Specification, root: Node) -> Self {
        let root_digest = fingerprint_root(specification, &root);
        Self {
            specification,
            root_digest,
            root,
        }
    }

    /// Serialize a manifest as JSON.
    ///
    /// # Errors
    /// Returns serialization or output errors.
    pub fn write(&self, writer: impl io::Write) -> Result<(), serde_json::Error> {
        serde_json::to_writer(writer, self)
    }

    /// Deserialize a manifest and verify its internal digest consistency.
    ///
    /// # Errors
    /// Returns an error for invalid JSON, unsupported specifications or inconsistent trees.
    pub fn read(reader: impl Read) -> io::Result<Self> {
        let manifest: Self = serde_json::from_reader(reader)?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> io::Result<()> {
        self.specification.validate()?;
        if self.root.identity.is_empty()
            && validate_node(self.specification, &self.root, None)
            && self.root_digest == fingerprint_root(self.specification, &self.root)
        {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "inconsistent structural manifest",
            ))
        }
    }

    /// Compare two compatible manifests, recursively reporting changed units.
    ///
    /// # Errors
    /// Returns an error if either manifest is invalid or specifications differ.
    pub fn compare(&self, other: &Self) -> io::Result<Vec<Change>> {
        self.validate()?;
        other.validate()?;
        if self.specification != other.specification {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "incompatible fingerprint specifications",
            ));
        }
        let mut changes = Vec::new();
        compare_node(
            self.specification.mode,
            &self.root,
            &other.root,
            &mut Vec::new(),
            &mut changes,
        );
        Ok(changes)
    }
}

/// A comparison result for a structural unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// Present only in the new artifact.
    Added,
    /// Present only in the old artifact.
    Removed,
    /// Matched identity with different content.
    Modified,
    /// Matched identity and content.
    Unchanged,
}

/// A path component. Occurrences disambiguate repeated record or sequence identities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathComponent {
    /// Identity within the parent (hexadecimal record digest in content multiset modes).
    pub identity: String,
    /// Zero-based occurrence in the old artifact, if present.
    pub old_occurrence: Option<usize>,
    /// Zero-based occurrence in the new artifact, if present.
    pub new_occurrence: Option<usize>,
}

/// A structural difference or matching unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Path of the affected unit (empty for the root).
    pub path: Vec<PathComponent>,
    /// Content change classification.
    pub kind: ChangeKind,
    /// Relative ordering of matched FASTA records changed.
    pub reordered: bool,
}

pub(crate) enum StreamHash {
    Blake3(Box<Blake3Hasher>),
    Sha512(Sha512Hasher),
}

impl StreamHash {
    pub(crate) fn new(algorithm: Algorithm) -> Self {
        match algorithm {
            Algorithm::Blake3 => Self::Blake3(Box::new(Blake3Hasher::new())),
            Algorithm::SHA512 => Self::Sha512(Sha512Hasher::new()),
        }
    }
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Blake3(h) => h.update(bytes),
            Self::Sha512(h) => h.update(bytes),
        }
    }
    pub(crate) fn update_parallel(&mut self, bytes: &[u8]) {
        match self {
            Self::Blake3(h) => h.update_parallel(bytes),
            Self::Sha512(h) => h.update(bytes),
        }
    }
    pub(crate) fn finish(self) -> DigestData {
        match self {
            Self::Blake3(h) => h.finalize(),
            Self::Sha512(h) => h.finalize(),
        }
    }
}

/// Hash exact bytes, including any compression envelope.
///
/// With [`Algorithm::SHA512`], this matches `sha512sum` on the same bytes.
/// Structural fingerprints, including [`Aggregation::Flat`], use framed
/// node and artifact hashes and therefore have a different encoding.
///
/// # Errors
/// Returns input read errors.
pub fn raw_digest(mut reader: impl Read, algorithm: Algorithm) -> io::Result<DigestData> {
    let mut hash = StreamHash::new(algorithm);
    let mut buffer = [0; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(hash.finish()),
            Ok(n) => hash.update(&buffer[..n]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

pub(crate) struct FramedHash(StreamHash);

impl FramedHash {
    pub(crate) fn new(algorithm: Algorithm, tag: &[u8]) -> Self {
        let mut hash = Self(StreamHash::new(algorithm));
        hash.0.update(b"stemma-structural-v2\0");
        hash.push(tag);
        hash
    }

    pub(crate) fn push(&mut self, field: &[u8]) {
        self.0.update(&(field.len() as u64).to_be_bytes());
        self.0.update(field);
    }

    pub(crate) fn finish(self) -> DigestData {
        self.0.finish()
    }
}

pub(crate) fn framed_hash<'a>(
    algorithm: Algorithm,
    tag: &[u8],
    fields: impl IntoIterator<Item = &'a [u8]>,
) -> DigestData {
    let mut hash = FramedHash::new(algorithm, tag);
    for field in fields {
        hash.push(field);
    }
    hash.finish()
}

pub(crate) fn leaf(spec: Specification, kind: Kind, fields: &[&[u8]]) -> Node {
    Node {
        identity: String::new(),
        kind,
        digest: framed_hash(spec.algorithm, kind.tag(), fields.iter().copied()),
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

pub(crate) fn unordered(spec: Specification, kind: Kind) -> bool {
    kind == Kind::Object || (kind.record_collection() && spec.mode != Mode::Structural)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Entry {
    pub(crate) key: DigestData,
    pub(crate) value: DigestData,
}

pub(crate) fn entry(
    spec: Specification,
    position: Option<usize>,
    identity: &[u8],
    digest: &[u8],
) -> Entry {
    let key = if let Some(index) = position {
        framed_hash(
            spec.algorithm,
            b"trie-position",
            [&(index as u64).to_be_bytes()[..]],
        )
    } else {
        framed_hash(spec.algorithm, b"trie-identity", [identity])
    };
    let value = framed_hash(spec.algorithm, b"entry", [identity, digest]);
    Entry { key, value }
}

pub(crate) fn child_entry(
    spec: Specification,
    parent_kind: Kind,
    index: usize,
    node: &Node,
) -> Entry {
    let position =
        (parent_kind.record_collection() && spec.mode == Mode::Structural).then_some(index);
    entry(spec, position, identity_key(spec.mode, node), &node.digest)
}

fn container_digest(spec: Specification, kind: Kind, children: &[Node]) -> DigestData {
    let mut entries: Vec<_> = children
        .iter()
        .enumerate()
        .map(|(index, node)| child_entry(spec, kind, index, node))
        .collect();
    sort_entries(spec, kind, &mut entries);
    let mut aggregate = Aggregate::new(spec);
    for entry in entries {
        aggregate.push(entry);
    }
    aggregate.finish(kind)
}

pub(crate) fn sort_entries(spec: Specification, kind: Kind, entries: &mut [Entry]) {
    match spec.aggregation {
        Aggregation::Merkle => entries.sort_unstable(),
        Aggregation::Flat if unordered(spec, kind) => {
            entries.sort_unstable_by(|a, b| a.value.cmp(&b.value));
        }
        Aggregation::Flat => {}
    }
}

pub(crate) struct Aggregate {
    spec: Specification,
    count: u64,
    state: AggregateState,
}

enum AggregateState {
    Flat(FramedHash),
    Trie(crate::merkle_trie::Trie),
}

impl Aggregate {
    pub(crate) fn new(spec: Specification) -> Self {
        let state = match spec.aggregation {
            Aggregation::Flat => AggregateState::Flat(FramedHash::new(spec.algorithm, b"flat")),
            Aggregation::Merkle => {
                AggregateState::Trie(crate::merkle_trie::Trie::new(spec.algorithm))
            }
        };
        Self {
            spec,
            count: 0,
            state,
        }
    }

    // Entries must be sorted according to the aggregation and ordering policy.
    pub(crate) fn push(&mut self, entry: Entry) {
        self.count += 1;
        match &mut self.state {
            AggregateState::Flat(hash) => hash.push(&entry.value),
            AggregateState::Trie(trie) => trie.push(entry),
        }
    }

    pub(crate) fn finish(self, kind: Kind) -> DigestData {
        let digest = match self.state {
            AggregateState::Flat(hash) => hash.finish(),
            AggregateState::Trie(trie) => trie.finish(),
        };
        framed_hash(
            self.spec.algorithm,
            kind.tag(),
            [self.count.to_be_bytes().as_slice(), digest.as_slice()],
        )
    }
}

pub(crate) fn fingerprint_root(spec: Specification, root: &Node) -> DigestData {
    let format = match spec.format {
        Format::Fasta => b"fasta".as_slice(),
        Format::Json => b"json",
        Format::Fastq => b"fastq",
    };
    let mode = match spec.mode {
        Mode::Structural => b"structural".as_slice(),
        Mode::OrderIndependent => b"order-independent",
        Mode::SequenceMultiset => b"sequence-multiset",
        Mode::ReadMultiset => b"read-multiset",
    };
    let aggregation = match spec.aggregation {
        Aggregation::Flat => b"flat".as_slice(),
        Aggregation::Merkle => b"merkle-trie",
    };
    let algorithm = match spec.algorithm {
        Algorithm::Blake3 => b"blake3".as_slice(),
        Algorithm::SHA512 => b"sha512",
    };
    framed_hash(
        spec.algorithm,
        b"artifact",
        [
            spec.version.to_be_bytes().as_slice(),
            format,
            mode,
            aggregation,
            algorithm,
            root.digest.as_slice(),
        ],
    )
}

fn validate_node(spec: Specification, node: &Node, parent: Option<Kind>) -> bool {
    let length = match spec.algorithm {
        Algorithm::Blake3 => 32,
        Algorithm::SHA512 => 64,
    };
    let valid_kind = match (spec.format, parent) {
        (Format::Fasta, None) => node.kind == Kind::Fasta,
        (Format::Fasta, Some(Kind::Fasta)) => {
            node.kind == Kind::Record && !node.identity.is_empty()
        }
        (Format::Fastq, None) => node.kind == Kind::Fastq,
        (Format::Fastq, Some(Kind::Fastq)) => node.kind == Kind::Read && !node.identity.is_empty(),
        (Format::Fastq, Some(Kind::Read)) => matches!(
            node.kind,
            Kind::ReadHeader | Kind::ReadSequence | Kind::ReadQuality
        ),
        (Format::Fasta | Format::Fastq, _) => false,
        (Format::Json, _) => matches!(
            node.kind,
            Kind::Object | Kind::Array | Kind::String | Kind::Number | Kind::Boolean | Kind::Null
        ),
    };
    valid_kind
        && node.digest.len() == length
        && if node.kind.container() {
            (!node.kind.record_collection() || !node.children.is_empty())
                && (node.kind != Kind::Read || valid_read_children(spec.mode, &node.children))
                && (!node.kind.canonical_child_order()
                    || node
                        .children
                        .windows(2)
                        .all(|pair| pair[0].identity < pair[1].identity))
                && (node.kind != Kind::Array
                    || node
                        .children
                        .iter()
                        .enumerate()
                        .all(|(i, child)| child.identity == i.to_string()))
                && node
                    .children
                    .iter()
                    .all(|child| validate_node(spec, child, Some(node.kind)))
                && node.digest == container_digest(spec, node.kind, &node.children)
        } else {
            node.children.is_empty()
        }
}

fn valid_read_children(mode: Mode, children: &[Node]) -> bool {
    let expected = match mode {
        Mode::ReadMultiset => &[
            (Kind::ReadSequence, "sequence"),
            (Kind::ReadQuality, "quality"),
        ][..],
        _ => &[
            (Kind::ReadHeader, "header"),
            (Kind::ReadSequence, "sequence"),
            (Kind::ReadQuality, "quality"),
        ],
    };
    children
        .iter()
        .map(|child| (child.kind, child.identity.as_str()))
        .eq(expected.iter().copied())
}

fn content_identity(mode: Mode, kind: Kind) -> bool {
    matches!(
        (mode, kind),
        (Mode::SequenceMultiset, Kind::Record) | (Mode::ReadMultiset, Kind::Read)
    )
}

fn identity_key(mode: Mode, node: &Node) -> &[u8] {
    if content_identity(mode, node.kind) {
        &node.digest
    } else {
        node.identity.as_bytes()
    }
}

fn path_identity(mode: Mode, node: &Node) -> String {
    if content_identity(mode, node.kind) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut identity = String::with_capacity(node.digest.len() * 2);
        for &byte in &node.digest {
            identity.push(char::from(HEX[usize::from(byte >> 4)]));
            identity.push(char::from(HEX[usize::from(byte & 15)]));
        }
        identity
    } else {
        node.identity.clone()
    }
}

fn compare_node(
    mode: Mode,
    old: &Node,
    new: &Node,
    path: &mut Vec<PathComponent>,
    changes: &mut Vec<Change>,
) {
    changes.push(Change {
        path: path.clone(),
        kind: if old.digest == new.digest && old.kind == new.kind {
            ChangeKind::Unchanged
        } else {
            ChangeKind::Modified
        },
        reordered: false,
    });
    if old.kind != new.kind || !old.kind.container() {
        return;
    }
    compare_children(mode, old, new, path, changes);
}

fn occurrences(mode: Mode, nodes: &[Node]) -> Vec<usize> {
    let mut counts = BTreeMap::new();
    nodes
        .iter()
        .map(|node| {
            let count = counts.entry(identity_key(mode, node)).or_insert(0);
            let occurrence = *count;
            *count += 1;
            occurrence
        })
        .collect()
}

fn compare_children(
    mode: Mode,
    old: &Node,
    new: &Node,
    path: &mut Vec<PathComponent>,
    changes: &mut Vec<Change>,
) {
    let old_occurrences = occurrences(mode, &old.children);
    let new_occurrences = occurrences(mode, &new.children);
    let mut exact = BTreeMap::<_, VecDeque<_>>::new();
    for (i, node) in new.children.iter().enumerate() {
        exact
            .entry((identity_key(mode, node), &node.digest))
            .or_default()
            .push_back(i);
    }
    let mut matches = vec![None; old.children.len()];
    let mut used = vec![false; new.children.len()];
    for (i, node) in old.children.iter().enumerate() {
        if let Some(j) = exact
            .get_mut(&(identity_key(mode, node), &node.digest))
            .and_then(VecDeque::pop_front)
        {
            matches[i] = Some(j);
            used[j] = true;
        }
    }
    let mut remaining = BTreeMap::<_, VecDeque<_>>::new();
    for (j, node) in new.children.iter().enumerate() {
        if !used[j] {
            remaining
                .entry(identity_key(mode, node))
                .or_default()
                .push_back(j);
        }
    }
    for (i, node) in old.children.iter().enumerate() {
        if matches[i].is_none()
            && let Some(j) = remaining
                .get_mut(identity_key(mode, node))
                .and_then(VecDeque::pop_front)
        {
            matches[i] = Some(j);
            used[j] = true;
        }
    }
    let mut ranks = vec![0; used.len()];
    for (rank, (j, _)) in used
        .iter()
        .enumerate()
        .filter(|(_, used)| **used)
        .enumerate()
    {
        ranks[j] = rank;
    }
    let mut old_rank = 0;
    for (i, node) in old.children.iter().enumerate() {
        let new_index = matches[i];
        path.push(PathComponent {
            identity: path_identity(mode, node),
            old_occurrence: Some(old_occurrences[i]),
            new_occurrence: new_index.map(|j| new_occurrences[j]),
        });
        if let Some(j) = new_index {
            let index = changes.len();
            compare_node(mode, node, &new.children[j], path, changes);
            changes[index].reordered = old.kind.record_collection() && old_rank != ranks[j];
            old_rank += 1;
        } else {
            changes.push(Change {
                path: path.clone(),
                kind: ChangeKind::Removed,
                reordered: false,
            });
        }
        path.pop();
    }
    for (j, node) in new.children.iter().enumerate() {
        if !used[j] {
            path.push(PathComponent {
                identity: path_identity(mode, node),
                old_occurrence: None,
                new_occurrence: Some(new_occurrences[j]),
            });
            changes.push(Change {
                path: path.clone(),
                kind: ChangeKind::Added,
                reordered: false,
            });
            path.pop();
        }
    }
}
