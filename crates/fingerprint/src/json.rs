use crate::files::Source;
use crate::hasher::{Algorithm, Blake3Hasher, DigestData, Hasher, Sha512Hasher};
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
/// The input is parsed and canonicalised according to RFC 8785 (JSON
/// Canonicalization Scheme) before hashing, so documents that differ only in
/// whitespace, object member order, or number formatting produce the same
/// digest. The digest uses [`Algorithm::Blake3`] unless changed with
/// [`Json::with_algorithm`].
///
/// # Memory use
///
/// Unlike [`crate::fasta::Fasta`], which hashes the input in fixed-size
/// chunks, a JSON digest does **not** run in constant memory, even when the
/// input is a [`std::io::BufRead`]. The whole document is parsed into a
/// `serde_json::Value`, then serialised into a canonical `Vec<u8>`, and only
/// then hashed. Peak memory therefore grows with the size of the document
/// (on the order of the parsed value plus the canonical byte buffer).
///
/// The reason is the JSON data model itself: object members are unordered, so
/// the canonical form must sort every object's keys. A stable hash of that
/// form cannot be produced until all members of an object (and any nested
/// objects) have been seen and reordered, so streaming the input straight
/// into the hasher is impossible. Accepting a reader only avoids holding the
/// source bytes in memory up front; it does not make the digest bounded.
pub struct Json {
    source: Source,
    algorithm: Algorithm,
}

impl Json {
    /// Creates a digest input backed by a file path.
    ///
    /// The file is opened when [`Json::digest`] is called. Gzip-compressed
    /// files are detected by their magic bytes, not their extension.
    ///
    /// The path is not streamed into the hasher: see the type-level memory
    /// note for why the whole document is buffered in memory.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self {
            source: Source::Path(path.as_ref().to_path_buf()),
            algorithm: Algorithm::Blake3,
        }
    }

    /// Creates a digest input backed by an existing buffered reader.
    /// Use [`Json::from_bytes`] to digest borrowed in-memory data.
    ///
    /// The reader supplies the input incrementally, but [`Json::digest`] still
    /// buffers the entire parsed document in memory: see the type-level memory
    /// note. Passing a `BufRead` does not make the digest constant-memory.
    #[must_use]
    pub fn from_reader(reader: impl BufRead + 'static) -> Self {
        Self {
            source: Source::Reader(Box::new(reader)),
            algorithm: Algorithm::Blake3,
        }
    }

    /// Creates a digest input backed by an in-memory byte slice.
    ///
    /// The bytes are copied into the digest input, and [`Json::digest`] then
    /// buffers the parsed document as well (see the type-level memory note).
    #[must_use]
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Self {
        Self {
            source: Source::Bytes(bytes.as_ref().to_vec()),
            algorithm: Algorithm::Blake3,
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
    /// the whole document is held in memory instead of being streamed; see the
    /// type-level memory note for why key reordering makes that unavoidable.
    ///
    /// # Errors
    ///
    /// Returns [`JsonError::IOError`] if the file cannot be opened or the
    /// input cannot be read, and [`JsonError::InvalidStructure`] if the input
    /// is not valid JSON or cannot be canonicalised.
    pub fn digest(self) -> Result<DigestData, JsonError> {
        let Self { source, algorithm } = self;
        let mut reader = source.open()?;
        match algorithm {
            Algorithm::SHA512 => Self::canonicalize(reader.as_mut(), Sha512Hasher::new()),
            Algorithm::Blake3 => Self::canonicalize(reader.as_mut(), Blake3Hasher::new()),
        }
    }

    fn canonicalize<H: Hasher>(
        buf: &mut dyn BufRead,
        mut hasher: H,
    ) -> Result<DigestData, JsonError> {
        // Canonicalisation sorts object keys, so the full document must be
        // materialised before we can emit bytes in canonical order. That is
        // why this cannot feed the hasher incrementally like FASTA does.
        let value: serde_json::Value = serde_json::from_reader(buf)?;
        let bytes = serde_json_canonicalizer::to_vec(&value)?;
        hasher.update(&bytes);
        Ok(hasher.finalize())
    }
}
