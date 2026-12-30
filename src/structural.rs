//! Structural digests and artifact comparison.

use crate::aggregation::container_digest;
pub(crate) use crate::aggregation::{container, leaf};
use crate::cancel::{self, CancellationToken};
pub(crate) use crate::framing::StreamHash;
pub use crate::framing::hex_digest;
pub use crate::model::{
    Change, ChangeKind, Format, Kind, Manifest, Mode, Node, PathComponent, Specification,
};
use crate::model::{fingerprint_root, identity_key, path_identity};
pub use crate::structural_index::{DEFAULT_DISK_INDEX_THRESHOLD, IndexedManifest};
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read};

impl Manifest {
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
            self.specification.format,
            self.specification.mode,
            &self.root,
            &other.root,
            &mut Vec::new(),
            &mut changes,
        );
        Ok(changes)
    }
}

/// Hash exact bytes with BLAKE3, including any compression envelope.
///
/// Structural fingerprints use framed node and artifact hashes and therefore
/// have a different encoding.
///
/// # Errors
/// Returns input read errors.
pub fn raw_digest(reader: impl Read) -> io::Result<Vec<u8>> {
    raw_digest_inner(reader, None)
}

/// Hash exact bytes with BLAKE3 while observing a cancellation token.
///
/// Unlike structural fingerprinting, this does not decompress gzip or validate
/// a format.
///
/// # Errors
/// Returns input read errors or a cancellation error when the token is cancelled.
pub fn raw_digest_with_token(reader: impl Read, token: &CancellationToken) -> io::Result<Vec<u8>> {
    raw_digest_inner(reader, Some(token))
}

fn raw_digest_inner(
    mut reader: impl Read,
    token: Option<&CancellationToken>,
) -> io::Result<Vec<u8>> {
    let mut hash = StreamHash::new();
    let mut buffer = [0; 8192];
    loop {
        cancel::check(token)?;
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(hash.finish()),
            Ok(n) => hash.update(&buffer[..n]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

fn validate_node(spec: Specification, node: &Node, parent: Option<Kind>) -> bool {
    let length = 32;
    let valid_kind = match (spec.format, parent) {
        (Format::Fasta | Format::Fastq, None) => node.kind == Kind::Array,
        (Format::Fasta, Some(Kind::Array)) => {
            node.kind == Kind::Record && !node.identity.is_empty()
        }
        (Format::Fastq, Some(Kind::Array)) => node.kind == Kind::Read && !node.identity.is_empty(),
        (Format::Fastq, Some(Kind::Read)) => matches!(
            node.kind,
            Kind::ReadHeader | Kind::ReadSequence | Kind::ReadQuality
        ),
        (Format::Fasta | Format::Fastq, _) => false,
        (
            Format::Json
            | Format::Csv
            | Format::Tsv
            | Format::JsonLines
            | Format::Toml
            | Format::Bed
            | Format::Gff3
            | Format::Gtf
            | Format::Vcf
            | Format::Bcf
            | Format::Npy
            | Format::Npz
            | Format::Yaml
            | Format::Xml
            | Format::GraphMl
            | Format::Newick
            | Format::MatrixMarket
            | Format::Sqlite
            | Format::Tar
            | Format::Zip
            | Format::Arrow
            | Format::Parquet
            | Format::Hdf5
            | Format::Netcdf
            | Format::Sam
            | Format::Bam
            | Format::Cram
            | Format::Genbank
            | Format::Embl,
            _,
        ) => {
            matches!(
                node.kind,
                Kind::Object
                    | Kind::Array
                    | Kind::String
                    | Kind::Number
                    | Kind::Boolean
                    | Kind::Null
            ) || (matches!(spec.format, Format::MatrixMarket | Format::Sqlite)
                && node.kind == Kind::Multiset)
                || (matches!(spec.format, Format::Arrow | Format::Parquet)
                    && node.kind == Kind::Bytes)
        }
    };
    valid_kind
        && node.digest.len() == length
        && if node.kind.container() {
            (!spec.format.is_record_collection() || parent.is_some() || !node.children.is_empty())
                && (node.kind != Kind::Read || valid_read_children(spec.mode, &node.children))
                && (!node.kind.canonical_child_order()
                    || node.children.windows(2).all(|pair| {
                        if node.kind == Kind::Multiset {
                            pair[0].identity <= pair[1].identity
                        } else {
                            pair[0].identity < pair[1].identity
                        }
                    }))
                && (node.kind != Kind::Multiset
                    || node
                        .children
                        .iter()
                        .all(|child| child.identity == hex_digest(&child.digest)))
                && (node.kind != Kind::Array
                    || (parent.is_none() && spec.format.is_record_collection())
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
fn compare_node(
    format: Format,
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
    compare_children(format, mode, old, new, path, changes);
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
    format: Format,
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
            compare_node(format, mode, node, &new.children[j], path, changes);
            changes[index].reordered =
                format.is_record_collection() && old.kind == Kind::Array && old_rank != ranks[j];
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
