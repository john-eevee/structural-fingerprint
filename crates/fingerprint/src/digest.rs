use bitflags::bitflags;
use sha2::{Digest, Sha512};
use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    io::{self, BufRead},
};
/// Digest bytes produced by a [`Hasher`].
pub type DigestData = Vec<u8>;

/// A streaming hash function.
pub(crate) trait Hasher {
    /// Feeds `data` into the hash state.
    fn update(&mut self, data: &[u8]);

    /// Consumes the state and returns the digest bytes.
    #[must_use]
    fn finalize(self) -> DigestData;
}

/// Adapter that implements [`Hasher`] with BLAKE3.
#[derive(Debug, Default)]
pub(crate) struct Blake3Hasher(blake3::Hasher);

impl Blake3Hasher {
    /// Creates a new BLAKE3 hash state.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self(blake3::Hasher::new())
    }
}

impl Hasher for Blake3Hasher {
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    fn finalize(self) -> DigestData {
        self.0.finalize().as_bytes().to_vec()
    }
}

/// Adapter that implements [`Hasher`] with SHA-512.
#[derive(Debug, Default)]
pub(crate) struct Sha512Hasher(Sha512);

impl Sha512Hasher {
    /// Creates a new SHA-512 hash state.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self(Sha512::new())
    }
}

impl Hasher for Sha512Hasher {
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    fn finalize(self) -> DigestData {
        self.0.finalize().to_vec()
    }
}

/// Hashing algorithm selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// SHA-512.
    SHA512,
    /// BLAKE3.
    Blake3,
}

bitflags! {
    /// Normalisation applied to a stream before it is hashed.
    ///
    /// Every flag changes the byte stream that reaches the hasher, so two
    /// files that differ only in a normalised feature produce the same
    /// digest. The empty set hashes the raw bytes unchanged, which is the
    /// default.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct DigestFlags: u8 {
        /// Fold ASCII letters to lowercase before hashing.
        const IGNORE_CASE = 1 << 0;
        /// Drop every `\n` and `\r` byte before hashing.
        const IGNORE_NEWLINES = 1 << 1;
        /// Skip FASTA header lines: a line starting with `>` is omitted
        /// together with its line ending.
        const IGNORE_HEADERS = 1 << 2;
    }
}

/// Errors produced while digesting input.
#[derive(Debug)]
pub enum DigestError {
    /// Failed to read from the input.
    IOError(io::Error),
}

impl Display for DigestError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IOError(err) => write!(f, "failed to read input: {err}"),
        }
    }
}

impl Error for DigestError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::IOError(err) => Some(err),
        }
    }
}

pub(crate) fn digest_stream<H: Hasher>(
    buf: &mut dyn BufRead,
    mut hasher: H,
    flags: DigestFlags,
) -> Result<DigestData, DigestError> {
    let ignore_headers = flags.contains(DigestFlags::IGNORE_HEADERS);
    let ignore_newlines = flags.contains(DigestFlags::IGNORE_NEWLINES);
    let ignore_case = flags.contains(DigestFlags::IGNORE_CASE);

    let mut at_line_start = true;
    let mut in_header = false;
    let mut out = Vec::new();

    loop {
        let chunk = buf.fill_buf().map_err(DigestError::IOError)?;
        if chunk.is_empty() {
            return Ok(hasher.finalize());
        }
        let n = chunk.len();
        out.clear();
        for &byte in chunk {
            if in_header {
                if byte == b'\n' {
                    in_header = false;
                    at_line_start = true;
                }
                continue;
            }
            if at_line_start && ignore_headers && byte == b'>' {
                in_header = true;
                continue;
            }
            at_line_start = byte == b'\n';
            if ignore_newlines && matches!(byte, b'\n' | b'\r') {
                continue;
            }
            out.push(if ignore_case {
                byte.to_ascii_lowercase()
            } else {
                byte
            });
        }
        hasher.update(&out);
        buf.consume(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write as _;

        bytes.iter().fold(String::new(), |mut out, byte| {
            write!(out, "{byte:02x}").expect("writing to a String cannot fail");
            out
        })
    }
    #[test]
    fn sha512_abc_matches_known_vector() {
        let mut hasher = Sha512Hasher::new();
        hasher.update(b"ab");
        hasher.update(b"c");
        assert_eq!(
            hex(&hasher.finalize()),
            "ddaf35a193617abacc417349ae204131\
             12e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd\
             454d4423643ce80e2a9ac94fa54ca49f"
        );
    }

    #[test]
    fn blake3_abc_matches_known_vector() {
        let mut hasher = Blake3Hasher::new();
        hasher.update(b"ab");
        hasher.update(b"c");
        assert_eq!(
            hex(&hasher.finalize()),
            "6437b3ac38465133ffb63b75273a8db5\
             48c558465d79db03fd359c6cd5bd9d85"
        );
    }

    #[test]
    fn blake3_matches_one_shot() {
        let mut hasher = Blake3Hasher::new();
        hasher.update(b"hello ");
        hasher.update(b"world");
        assert_eq!(
            hasher.finalize(),
            blake3::hash(b"hello world").as_bytes().to_vec()
        );
    }

    #[test]
    fn sha512_matches_one_shot() {
        let mut hasher = Sha512Hasher::new();
        hasher.update(b"hello ");
        hasher.update(b"world");
        assert_eq!(hasher.finalize(), Sha512::digest(b"hello world").to_vec());
    }

    #[test]
    fn default_is_the_empty_flag_set() {
        assert_eq!(DigestFlags::default(), DigestFlags::empty());
    }
}
