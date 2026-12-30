//! Structural fingerprint model, specifications, and entry routing.

use crate::framing::framed_hash;
use serde::{Deserialize, Serialize};
use std::io;

/// Artifact format.
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// FASTA sequence records.
    Fasta,
    /// JSON values.
    Json,
    /// FASTQ sequence and quality records.
    Fastq,
    /// Comma-separated table.
    Csv,
    /// Tab-separated table.
    Tsv,
    /// JSON lines.
    JsonLines,
    /// TOML configuration.
    Toml,
    /// BED intervals.
    Bed,
    /// GFF3 features.
    Gff3,
    /// GTF features.
    Gtf,
    /// Variant Call Format.
    Vcf,
    /// Binary Call Format.
    Bcf,
    /// `NumPy` array.
    Npy,
    /// `NumPy` archive.
    Npz,
    /// YAML configuration.
    Yaml,
    /// XML document.
    Xml,
    /// `GraphML` document.
    #[cfg_attr(feature = "cli", value(name = "graphml"))]
    GraphMl,
    /// Newick tree.
    Newick,
    /// Matrix Market matrix.
    MatrixMarket,
    /// SQLite database.
    Sqlite,
    /// TAR archive.
    Tar,
    /// ZIP archive.
    Zip,
    /// Arrow IPC file or stream.
    Arrow,
    /// Apache Parquet file.
    Parquet,
    /// HDF5 file.
    Hdf5,
    /// `NetCDF` file.
    Netcdf,
    /// SAM alignments.
    Sam,
    /// BAM alignments.
    Bam,
    /// CRAM alignments.
    Cram,
    /// `GenBank` records.
    Genbank,
    /// EMBL records.
    Embl,
}

impl Format {
    pub(crate) fn tag(self) -> &'static [u8] {
        match self {
            Self::Fasta => b"fasta",
            Self::Json => b"json",
            Self::Fastq => b"fastq",
            Self::Csv => b"csv",
            Self::Tsv => b"tsv",
            Self::JsonLines => b"json-lines",
            Self::Toml => b"toml",
            Self::Bed => b"bed",
            Self::Gff3 => b"gff3",
            Self::Gtf => b"gtf",
            Self::Vcf => b"vcf",
            Self::Bcf => b"bcf",
            Self::Npy => b"npy",
            Self::Npz => b"npz",
            Self::Yaml => b"yaml",
            Self::Xml => b"xml",
            Self::GraphMl => b"graphml",
            Self::Newick => b"newick",
            Self::MatrixMarket => b"matrix-market",
            Self::Sqlite => b"sqlite",
            Self::Tar => b"tar",
            Self::Zip => b"zip",
            Self::Arrow => b"arrow",
            Self::Parquet => b"parquet",
            Self::Hdf5 => b"hdf5",
            Self::Netcdf => b"netcdf",
            Self::Sam => b"sam",
            Self::Bam => b"bam",
            Self::Cram => b"cram",
            Self::Genbank => b"genbank",
            Self::Embl => b"embl",
        }
    }

    pub(crate) fn is_record_collection(self) -> bool {
        matches!(self, Self::Fasta | Self::Fastq)
    }
}

/// Equivalence and ordering policy for structural fingerprints.
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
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

impl Mode {
    pub(crate) fn tag(self) -> &'static [u8] {
        match self {
            Self::Structural => b"structural",
            Self::OrderIndependent => b"order-independent",
            Self::SequenceMultiset => b"sequence-multiset",
            Self::ReadMultiset => b"read-multiset",
        }
    }
}

/// Fingerprint specification. Only equal specifications are comparable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Specification {
    /// Artifact format.
    pub format: Format,
    /// Equivalence and ordering policy.
    pub mode: Mode,
}

impl Specification {
    /// Build a specification for the format and mode.
    #[must_use]
    pub fn new(format: Format, mode: Mode) -> Self {
        Self { format, mode }
    }

    pub(crate) fn validate(self) -> io::Result<()> {
        let supported = match self.format {
            Format::Fasta => self.mode != Mode::ReadMultiset,
            Format::Fastq => self.mode != Mode::SequenceMultiset,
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
            | Format::Embl => self.mode == Mode::Structural,
        };
        if !supported {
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
    /// FASTA record.
    Record,
    /// JSON object.
    Object,
    /// JSON array.
    Array,
    /// Unordered collection retaining duplicate content.
    Multiset,
    /// Native binary value.
    Bytes,
    /// JSON string.
    String,
    /// JSON number.
    Number,
    /// JSON boolean.
    Boolean,
    /// JSON null.
    Null,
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
    pub(crate) fn tag(self) -> &'static [u8] {
        match self {
            Self::Record => b"record",
            Self::Object => b"object",
            Self::Array => b"array",
            Self::Multiset => b"multiset",
            Self::Bytes => b"bytes",
            Self::String => b"string",
            Self::Number => b"number",
            Self::Boolean => b"boolean",
            Self::Null => b"null",
            Self::Read => b"fastq-read",
            Self::ReadHeader => b"fastq-header",
            Self::ReadSequence => b"fastq-sequence",
            Self::ReadQuality => b"fastq-quality",
        }
    }

    pub(crate) fn container(self) -> bool {
        matches!(
            self,
            Self::Read | Self::Object | Self::Array | Self::Multiset
        )
    }

    pub(crate) fn unique_child_identities(self) -> bool {
        self == Self::Object
    }

    pub(crate) fn canonical_child_order(self) -> bool {
        matches!(self, Self::Object | Self::Multiset)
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
    pub digest: Vec<u8>,
    /// Children in source order, except JSON objects which are sorted by key.
    pub children: Vec<Node>,
}

/// Persistable digest tree, including duplicates as separate child nodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Fingerprint specification.
    pub specification: Specification,
    /// Root fingerprint, including the specification.
    pub root_digest: Vec<u8>,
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
}

/// A comparison result for a structural unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PathComponent {
    /// Identity within the parent (hexadecimal record digest in content multiset modes).
    pub identity: String,
    /// Zero-based occurrence in the old artifact, if present.
    pub old_occurrence: Option<usize>,
    /// Zero-based occurrence in the new artifact, if present.
    pub new_occurrence: Option<usize>,
}

/// A structural difference or matching unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// Path of the affected unit (empty for the root).
    pub path: Vec<PathComponent>,
    /// Content change classification.
    pub kind: ChangeKind,
    /// Relative ordering of matched FASTA records changed.
    pub reordered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Entry {
    pub(crate) routing_key: Vec<u8>,
    pub(crate) entry_digest: Vec<u8>,
}

pub(crate) fn entry(position: Option<usize>, identity: &[u8], digest: &[u8]) -> Entry {
    let routing_key = if let Some(index) = position {
        framed_hash(b"trie-position", [&(index as u64).to_be_bytes()[..]])
    } else {
        framed_hash(b"trie-identity", [identity])
    };
    let entry_digest = framed_hash(b"entry", [identity, digest]);
    Entry {
        routing_key,
        entry_digest,
    }
}

pub(crate) fn child_entry(
    spec: Specification,
    parent_kind: Kind,
    index: usize,
    node: &Node,
) -> Entry {
    let position = (parent_kind == Kind::Array
        && spec.format.is_record_collection()
        && spec.mode == Mode::Structural)
        .then_some(index);
    entry(position, identity_key(spec.mode, node), &node.digest)
}
pub(crate) fn fingerprint_root(spec: Specification, root: &Node) -> Vec<u8> {
    framed_hash(
        b"artifact",
        [spec.format.tag(), spec.mode.tag(), root.digest.as_slice()],
    )
}
fn content_identity(mode: Mode, kind: Kind) -> bool {
    matches!(
        (mode, kind),
        (Mode::SequenceMultiset, Kind::Record) | (Mode::ReadMultiset, Kind::Read)
    )
}

pub(crate) fn identity_key(mode: Mode, node: &Node) -> &[u8] {
    if content_identity(mode, node.kind) {
        &node.digest
    } else {
        node.identity.as_bytes()
    }
}

pub(crate) fn path_identity(mode: Mode, node: &Node) -> String {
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
