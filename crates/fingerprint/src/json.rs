use crate::files::Source;
use crate::hasher::{Algorithm, Blake3Hasher, DigestData, Hasher, Sha512Hasher};
use crate::json_index::Index;
use crate::structural::{Aggregation, Format, Manifest, Mode, Specification, fingerprint_root};
use serde_json::error::Category;
use std::error::Error;
use std::fmt;
use std::io::{self, BufRead};
use std::path::Path;

/// Errors produced while digesting JSON input.
#[derive(Debug)]
pub enum JsonError {
    /// Failed to read the input.
    IOError(io::Error),
    /// The input was not valid JSON or could not be canonicalised.
    InvalidStructure(serde_json::Error),
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IOError(err) => write!(f, "failed to read input: {err}"),
            Self::InvalidStructure(err) => write!(f, "invalid JSON structure: {err}"),
        }
    }
}

impl Error for JsonError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::IOError(err) => Some(err),
            Self::InvalidStructure(err) => Some(err),
        }
    }
}

impl From<io::Error> for JsonError {
    fn from(err: io::Error) -> Self {
        Self::IOError(err)
    }
}

impl From<serde_json::Error> for JsonError {
    fn from(err: serde_json::Error) -> Self {
        match err.classify() {
            Category::Io => Self::IOError(err.into()),
            Category::Syntax | Category::Data | Category::Eof => Self::InvalidStructure(err),
        }
    }
}

/// JSON digest support.
///
/// Input can come from a file path, a reader, or a byte slice. Gzip
/// compression is detected from the input's magic bytes, so a `.gz` path (or a
/// gzip-compressed reader/slice) is decompressed transparently.
///
/// [`Json::digest`] parses and canonicalises the input according to RFC 8785
/// (JSON Canonicalization Scheme), so documents that differ only in
/// whitespace, object member order, or number formatting produce the same
/// canonical digest. The digest uses [`Algorithm::Blake3`] unless changed with
/// [`Json::with_algorithm`].
///
/// # Memory use
///
/// [`Json::digest`] buffers the parsed document and its RFC 8785 canonical
/// bytes. Structural operations use a separate digest index. A path source
/// starts with an in-memory index and migrates to a temporary SQLite index when
/// the number of structural nodes exceeds [`DEFAULT_DISK_INDEX_THRESHOLD`]
/// (configurable through [`Json::with_disk_index_threshold`]). This includes
/// gzip paths and counts decoded JSON values, rather than compressed bytes.
///
/// Use [`Json::structural_digest`] to return only the root fingerprint or
/// [`Json::structural_indexed`] to stream a persisted manifest. Returning a
/// complete [`Manifest`] with [`Json::structural`] still needs memory for its
/// nodes. Reader and byte sources always index in memory. Even with disk
/// indexing, individual strings, object keys and nesting depth affect memory.
pub struct Json {
    source: Source,
    algorithm: Algorithm,
    disk_index_threshold: usize,
}

/// Default maximum number of in-memory JSON structural nodes before spilling.
pub const DEFAULT_DISK_INDEX_THRESHOLD: usize = 50_000;

/// A JSON structural manifest whose index may reside on disk.
///
/// The backing index is private and temporary. Write a manifest to preserve it.
pub struct IndexedJsonManifest {
    index: Index,
    specification: Specification,
    root_digest: DigestData,
}

impl IndexedJsonManifest {
    /// The fingerprint specification used to generate the index.
    #[must_use]
    pub fn specification(&self) -> Specification {
        self.specification
    }

    /// The artifact root fingerprint.
    #[must_use]
    pub fn root_digest(&self) -> &[u8] {
        &self.root_digest
    }

    /// Whether the in-memory node threshold was exceeded and the index spilled to disk.
    #[must_use]
    pub fn is_disk_backed(&self) -> bool {
        self.index.is_disk_backed()
    }

    /// Materialize the complete digest tree in memory for comparison.
    ///
    /// # Errors
    /// Returns errors reading the backing index.
    pub fn into_manifest(self) -> io::Result<Manifest> {
        Ok(Manifest::new(
            self.specification,
            self.index.materialize(0)?,
        ))
    }

    /// Write the standard JSON manifest without materializing the digest tree.
    ///
    /// # Errors
    /// Returns index read or output write errors.
    pub fn write(&self, mut writer: impl io::Write) -> io::Result<()> {
        writer.write_all(b"{\"specification\":")?;
        serde_json::to_writer(&mut writer, &self.specification)?;
        writer.write_all(b",\"root_digest\":")?;
        serde_json::to_writer(&mut writer, &self.root_digest)?;
        writer.write_all(b",\"root\":")?;
        self.index.write_node(0, &mut writer)?;
        writer.write_all(b"}")
    }
}

impl Json {
    /// Creates a digest input backed by a file path.
    ///
    /// The file is opened when [`Json::digest`] is called. Gzip-compressed
    /// files are detected by their magic bytes, not their extension.
    ///
    /// Structural operations can spill their index to disk. See the type-level
    /// memory notes for the canonical digest and structural APIs.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self {
            source: Source::Path(path.as_ref().to_path_buf()),
            algorithm: Algorithm::Blake3,
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
        }
    }

    /// Creates a digest input backed by an existing buffered reader.
    /// Use [`Json::from_bytes`] to digest borrowed in-memory data.
    ///
    /// The reader supplies the input incrementally. Canonical digests buffer
    /// the parsed document and structural digests retain an in-memory index.
    /// Automatic disk indexing applies only to path sources.
    #[must_use]
    pub fn from_reader(reader: impl BufRead + 'static) -> Self {
        Self {
            source: Source::Reader(Box::new(reader)),
            algorithm: Algorithm::Blake3,
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
        }
    }

    /// Creates a digest input backed by an in-memory byte slice.
    ///
    /// The bytes are copied into the digest input, and [`Json::digest`] then
    /// buffers the parsed document as well. Structural operations retain an
    /// in-memory index for byte sources.
    #[must_use]
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Self {
        Self {
            source: Source::Bytes(bytes.as_ref().to_vec()),
            algorithm: Algorithm::Blake3,
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
        }
    }

    /// Selects the hashing algorithm.
    #[must_use]
    pub fn with_algorithm(mut self, algorithm: Algorithm) -> Self {
        self.algorithm = algorithm;
        self
    }

    /// Digest the canonicalised JSON with the chosen algorithm.
    ///
    /// The input is parsed in full, canonicalised (RFC 8785), and hashed. The
    /// hash therefore covers the canonical bytes, not the original layout, and
    /// the whole document is held in memory. Use the structural APIs for an
    /// alternative fingerprint specification with adaptive indexing.
    ///
    /// # Errors
    ///
    /// Returns [`JsonError::IOError`] if the file cannot be opened or the
    /// input cannot be read, and [`JsonError::InvalidStructure`] if the input
    /// is not valid JSON or cannot be canonicalised.
    pub fn digest(self) -> Result<DigestData, JsonError> {
        let Self {
            source, algorithm, ..
        } = self;
        let mut reader = source.open()?;
        match algorithm {
            Algorithm::SHA512 => Self::canonicalize(reader.as_mut(), Sha512Hasher::new()),
            Algorithm::Blake3 => Self::canonicalize(reader.as_mut(), Blake3Hasher::new()),
        }
    }

    /// Set the number of structural nodes retained before spilling to disk.
    ///
    /// Applies exclusively to path sources and structural operations. Zero
    /// forces a disk index, and `usize::MAX` keeps the index in memory.
    #[must_use]
    pub fn with_disk_index_threshold(mut self, nodes: usize) -> Self {
        self.disk_index_threshold = nodes;
        self
    }

    /// Produce a hierarchical structural manifest with sorted object members.
    ///
    /// Path inputs spill their parsing index when the configured threshold is
    /// exceeded. Returning the complete manifest still requires memory for all
    /// nodes. Use [`Json::structural_indexed`] for disk-backed output.
    ///
    /// # Errors
    /// Returns input, index, or malformed JSON errors.
    pub fn structural(self, aggregation: Aggregation) -> Result<Manifest, JsonError> {
        Ok(self.structural_indexed(aggregation)?.into_manifest()?)
    }

    /// Generate only the structural root fingerprint, using adaptive indexing.
    ///
    /// # Errors
    /// Returns input, index, or malformed JSON errors.
    pub fn structural_digest(self, aggregation: Aggregation) -> Result<DigestData, JsonError> {
        Ok(self.structural_indexed(aggregation)?.root_digest)
    }

    /// Produce an adaptive index supporting streaming manifest output.
    ///
    /// Path inputs migrate to a private temporary disk index when the node
    /// threshold is exceeded, including gzip-compressed paths. Byte slices and
    /// readers always use memory. The index is removed on drop or parse failure.
    ///
    /// # Errors
    /// Returns input, index, or malformed JSON errors (including duplicate keys).
    pub fn structural_indexed(
        self,
        aggregation: Aggregation,
    ) -> Result<IndexedJsonManifest, JsonError> {
        let spec = Specification::new(Format::Json, self.algorithm, Mode::Structural, aggregation);
        let threshold =
            matches!(&self.source, Source::Path(_)).then_some(self.disk_index_threshold);
        let index = crate::structural_json::parse(self.source.open()?.as_mut(), spec, threshold)?;
        let root_digest = fingerprint_root(spec, &index.node(0)?);
        Ok(IndexedJsonManifest {
            index,
            specification: spec,
            root_digest,
        })
    }

    fn canonicalize<H: Hasher>(
        buf: &mut dyn BufRead,
        mut hasher: H,
    ) -> Result<DigestData, JsonError> {
        // The legacy canonicalizer takes a parsed value and produces a
        // canonical byte buffer. Structural indexing uses a separate encoding.
        let value: serde_json::Value = serde_json::from_reader(buf)?;
        let bytes = serde_json_canonicalizer::to_vec(&value)?;
        hasher.update(&bytes);
        Ok(hasher.finalize())
    }
}
