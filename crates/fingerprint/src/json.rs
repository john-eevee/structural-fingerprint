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

/// JSON digest support
pub struct Json {
    source: Source,
    algorithm: Algorithm,
}

impl Json {
    /// Creates a digest input backed by a file path.
    ///
    /// The file is opened when [`Json::digest`] is called. Gzip-compressed
    /// files are detected by their magic bytes, not their extension.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self {
            source: Source::Path(path.as_ref().to_path_buf()),
            algorithm: Algorithm::Blake3,
        }
    }

    /// Creates a digest input backed by an existing buffered reader.
    /// Use [`Json::from_bytes`] to digest borrowed in-memory data.
    #[must_use]
    pub fn from_reader(reader: impl BufRead + 'static) -> Self {
        Self {
            source: Source::Reader(Box::new(reader)),
            algorithm: Algorithm::Blake3,
        }
    }

    /// Creates a digest input backed by an in-memory byte slice.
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
        let value: serde_json::Value = serde_json::from_reader(buf)?;
        let bytes = serde_json_canonicalizer::to_vec(&value)?;
        hasher.update(&bytes);
        Ok(hasher.finalize())
    }
}
