use std::{
    fs::File,
    io::{self, BufRead, BufReader, Cursor, Read},
    path::{Path, PathBuf},
};

use flate2::read::MultiGzDecoder;

use crate::digest::{
    Algorithm, Blake3Hasher, DigestData, DigestError, DigestFlags, Sha512Hasher, digest_stream,
};

/// Gzip magic bytes (`1f 8b`).
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// A FASTA input together with the options used to digest it.
///
/// Input can come from a file path, a reader, or a byte slice. Gzip
/// compression is detected from the input's magic bytes, so a `.gz` path (or a
/// gzip-compressed reader/slice) is decompressed transparently. Plain input is
/// streamed unchanged.
///
/// The digest uses [`Algorithm::Blake3`] with no [`DigestFlags`] unless
/// changed with [`Fasta::with_algorithm`] or [`Fasta::with_flags`].
///
/// The input is read in fixed-size chunks, so memory use is bounded by the
/// reader's buffer no matter how long a line is: a sequence file with no
/// newlines at all never has to sit in memory. Header detection still works
/// across chunk boundaries because the reader tracks whether it is at the
/// start of a line.
///
/// # Examples
///
/// ```
/// use fingerprint::{Algorithm, DigestFlags, fasta::Fasta};
///
/// let digest = Fasta::from_bytes(">seq1\nACGT\n")
///     .with_algorithm(Algorithm::Blake3)
///     .with_flags(DigestFlags::IGNORE_HEADERS)
///     .digest()?;
/// # Ok::<(), fingerprint::DigestError>(())
/// ```
pub struct Fasta {
    source: Source,
    algorithm: Algorithm,
    flags: DigestFlags,
}

enum Source {
    Path(PathBuf),
    Reader(Box<dyn BufRead>),
    Bytes(Vec<u8>),
}

impl Fasta {
    /// Creates a digest input backed by a file path.
    ///
    /// The file is opened when [`Fasta::digest`] is called. Gzip-compressed
    /// files are detected by their magic bytes, not their extension.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self {
            source: Source::Path(path.as_ref().to_path_buf()),
            algorithm: Algorithm::Blake3,
            flags: DigestFlags::empty(),
        }
    }

    /// Creates a digest input backed by an existing buffered reader.
    ///
    /// The `'static` bound means the reader must own its data (or borrow from
    /// `'static` storage), because [`Fasta`] itself has no lifetime parameter
    /// and erases the concrete reader type behind a trait object. Use
    /// [`Fasta::from_bytes`] to digest borrowed in-memory data.
    #[must_use]
    pub fn from_reader(reader: impl BufRead + 'static) -> Self {
        Self {
            source: Source::Reader(Box::new(reader)),
            algorithm: Algorithm::Blake3,
            flags: DigestFlags::empty(),
        }
    }

    /// Creates a digest input backed by an in-memory byte slice.
    #[must_use]
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Self {
        Self {
            source: Source::Bytes(bytes.as_ref().to_vec()),
            algorithm: Algorithm::Blake3,
            flags: DigestFlags::empty(),
        }
    }

    /// Selects the hashing algorithm.
    #[must_use]
    pub fn with_algorithm(mut self, algorithm: Algorithm) -> Self {
        self.algorithm = algorithm;
        self
    }

    /// Selects the normalisation applied to the stream before hashing.
    #[must_use]
    pub fn with_flags(mut self, flags: DigestFlags) -> Self {
        self.flags = flags;
        self
    }

    /// Digests the input with the chosen algorithm and normalisation flags.
    ///
    /// # Errors
    ///
    /// Returns [`DigestError::IOError`] if the file cannot be opened, if the
    /// input cannot be read, or if a gzip stream is malformed.
    pub fn digest(self) -> Result<DigestData, DigestError> {
        let Self {
            source,
            algorithm,
            flags,
        } = self;
        let mut reader = open_source(source)?;
        match algorithm {
            Algorithm::SHA512 => digest_stream(reader.as_mut(), Sha512Hasher::new(), flags),
            Algorithm::Blake3 => digest_stream(reader.as_mut(), Blake3Hasher::new(), flags),
        }
    }
}

fn open_source(source: Source) -> Result<Box<dyn BufRead>, DigestError> {
    match source {
        Source::Path(path) => {
            let file = File::open(path).map_err(DigestError::IOError)?;
            decoded(file)
        }
        Source::Reader(reader) => decoded(reader),
        Source::Bytes(bytes) => decoded(Cursor::new(bytes)),
    }
}

fn decoded(mut reader: impl Read + 'static) -> Result<Box<dyn BufRead>, DigestError> {
    let mut prefix = [0u8; 2];
    let mut filled = 0;
    while filled < prefix.len() {
        match reader.read(&mut prefix[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(DigestError::IOError(err)),
        }
    }
    let prefix = prefix[..filled].to_vec();
    let is_gzip = prefix.starts_with(&GZIP_MAGIC);
    let replay = Cursor::new(prefix).chain(reader);
    if is_gzip {
        Ok(Box::new(BufReader::new(MultiGzDecoder::new(replay))))
    } else {
        Ok(Box::new(BufReader::new(replay)))
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha512};

    use crate::{
        digest::{Algorithm, DigestData, DigestFlags},
        fasta::Fasta,
    };

    #[test]
    fn empty_flags_hash_the_raw_bytes() {
        let fasta = b">seq1\nACGT\n>seq2\nTGCA\n";
        for flags in [DigestFlags::empty(), DigestFlags::default()] {
            assert_eq!(
                blake3_of(fasta, flags),
                blake3::hash(fasta).as_bytes().to_vec()
            );
            assert_eq!(sha512_of(fasta, flags), Sha512::digest(fasta).to_vec());
        }
    }

    #[test]
    fn ignore_case_folds_ascii_and_keeps_other_bytes() {
        let fasta = b">Seq1\nACGTacgt\n";
        let folded = blake3_of(fasta, DigestFlags::IGNORE_CASE);
        assert_eq!(
            folded,
            blake3_of(b">seq1\nacgtacgt\n", DigestFlags::IGNORE_CASE)
        );
        assert_eq!(
            folded,
            blake3::hash(b">seq1\nacgtacgt\n").as_bytes().to_vec()
        );
        assert_ne!(folded, blake3_of(fasta, DigestFlags::empty()));
    }

    #[test]
    fn ignore_newlines_makes_wrapping_irrelevant() {
        let wrapped = b">seq1\nACGT\nTGCA\n";
        let joined = blake3_of(wrapped, DigestFlags::IGNORE_NEWLINES);
        assert_eq!(joined, blake3::hash(b">seq1ACGTTGCA").as_bytes().to_vec());
        assert_eq!(
            joined,
            blake3_of(b">seq1ACGTTGCA\n", DigestFlags::IGNORE_NEWLINES)
        );
    }

    #[test]
    fn ignore_newlines_also_drops_carriage_returns() {
        let crlf = b">seq1\r\nACGT\r\n";
        let lf = b">seq1\nACGT\n";
        assert_eq!(
            blake3_of(crlf, DigestFlags::IGNORE_NEWLINES),
            blake3_of(lf, DigestFlags::IGNORE_NEWLINES)
        );
        assert_ne!(
            blake3_of(crlf, DigestFlags::empty()),
            blake3_of(lf, DigestFlags::empty())
        );
    }

    #[test]
    fn ignore_headers_leaves_only_sequence_lines() {
        let fasta = b">seq1\nACGT\n>seq2\nTGCA\n";
        let body_only = b"ACGT\nTGCA\n";
        let flag = DigestFlags::IGNORE_HEADERS;
        assert_eq!(blake3_of(fasta, flag), blake3_of(body_only, flag));
        assert_ne!(
            blake3_of(fasta, flag),
            blake3_of(b"ACGTTGCA\n", flag),
            "header newlines must be skipped along with their header line"
        );
        assert_ne!(
            blake3_of(fasta, flag),
            blake3_of(fasta, DigestFlags::empty())
        );
    }

    #[test]
    fn header_without_trailing_newline_is_skipped() {
        let fasta = b">seq1\nACGT\n>last";
        assert_eq!(
            blake3_of(fasta, DigestFlags::IGNORE_HEADERS),
            blake3_of(b"ACGT\n", DigestFlags::IGNORE_HEADERS)
        );
    }

    #[test]
    fn single_line_genome_is_hashed_in_bounded_chunks() {
        // No newline anywhere: a line-based reader would buffer all of it.
        let genome: Vec<u8> = b"ACGT".iter().copied().cycle().take(1 << 16).collect();
        let expected = blake3::hash(&genome).as_bytes().to_vec();
        let reader = std::io::BufReader::with_capacity(64, std::io::Cursor::new(genome.clone()));
        assert_eq!(
            Fasta::from_reader(reader)
                .digest()
                .expect("hashing an in-memory slice cannot fail"),
            expected
        );

        let folded: Vec<u8> = genome
            .iter()
            .map(|&byte| byte.to_ascii_lowercase())
            .collect();
        let reader = std::io::BufReader::with_capacity(64, std::io::Cursor::new(genome));
        assert_eq!(
            Fasta::from_reader(reader)
                .with_flags(DigestFlags::IGNORE_CASE)
                .digest()
                .expect("hashing an in-memory slice cannot fail"),
            blake3::hash(&folded).as_bytes().to_vec()
        );
    }
    #[test]
    fn flags_combine() {
        let a = b">Header One\nACgt\nACGT\n";
        let b = b">Another header\nacgtacgt\n";
        let flags =
            DigestFlags::IGNORE_CASE | DigestFlags::IGNORE_NEWLINES | DigestFlags::IGNORE_HEADERS;
        assert_eq!(blake3_of(a, flags), blake3_of(b, flags));
        assert_eq!(
            blake3_of(a, flags),
            blake3::hash(b"acgtacgt").as_bytes().to_vec()
        );
        assert_ne!(blake3_of(a, flags), blake3_of(a, DigestFlags::IGNORE_CASE));
    }

    #[test]
    fn leftover_byte_without_newline_is_still_hashed() {
        let fasta = b">seq1\nACGT";
        assert_eq!(
            blake3_of(fasta, DigestFlags::IGNORE_HEADERS),
            blake3_of(b"ACGT", DigestFlags::IGNORE_HEADERS)
        );
    }

    #[test]
    fn results_are_independent_of_buffer_capacity() {
        let fasta = b">seq one\r\nACgt\r\nACGT\r\n>seq two\nTTTT\n";
        let all =
            DigestFlags::IGNORE_CASE | DigestFlags::IGNORE_NEWLINES | DigestFlags::IGNORE_HEADERS;
        for flags in [
            DigestFlags::empty(),
            DigestFlags::IGNORE_CASE,
            DigestFlags::IGNORE_NEWLINES,
            DigestFlags::IGNORE_HEADERS,
            all,
        ] {
            let expected = blake3_of(fasta, flags);
            for capacity in 1..fasta.len() {
                assert_eq!(
                    blake3_chunked(fasta, flags, capacity),
                    expected,
                    "capacity {capacity}, flags {flags:?}"
                );
            }
        }
    }

    fn blake3_of(bytes: &[u8], flags: DigestFlags) -> DigestData {
        Fasta::from_bytes(bytes)
            .with_algorithm(Algorithm::Blake3)
            .with_flags(flags)
            .digest()
            .expect("hashing an in-memory slice cannot fail")
    }

    fn sha512_of(bytes: &[u8], flags: DigestFlags) -> DigestData {
        Fasta::from_bytes(bytes)
            .with_algorithm(Algorithm::SHA512)
            .with_flags(flags)
            .digest()
            .expect("hashing an in-memory slice cannot fail")
    }

    fn blake3_chunked(bytes: &[u8], flags: DigestFlags, capacity: usize) -> DigestData {
        let reader =
            std::io::BufReader::with_capacity(capacity, std::io::Cursor::new(bytes.to_vec()));
        Fasta::from_reader(reader)
            .with_algorithm(Algorithm::Blake3)
            .with_flags(flags)
            .digest()
            .expect("hashing an in-memory slice cannot fail")
    }
}
