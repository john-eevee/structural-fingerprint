use crate::files::Source;
use crate::hasher::{Algorithm, Blake3Hasher, DigestData, Hasher, Sha512Hasher};
use crate::structural::{
    Aggregation, DEFAULT_DISK_INDEX_THRESHOLD, Format, IndexedManifest, Manifest, Mode,
    Specification,
};
use bitflags::bitflags;
use std::{error::Error, fmt, io, io::BufRead, path::Path};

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

/// Errors produced while digesting FASTA input.
#[derive(Debug)]
pub enum FastaError {
    /// Failed to read the input.
    IOError(io::Error),
}

impl fmt::Display for FastaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IOError(err) => write!(f, "failed to read input: {err}"),
        }
    }
}

impl Error for FastaError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::IOError(err) => Some(err),
        }
    }
}

impl From<io::Error> for FastaError {
    fn from(err: io::Error) -> Self {
        Self::IOError(err)
    }
}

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
/// use fingerprint::fasta::{DigestFlags, Fasta};
/// use fingerprint::hasher::Algorithm;
///
/// let digest = Fasta::from_bytes(">seq1\nACGT\n")
///     .with_algorithm(Algorithm::Blake3)
///     .with_flags(DigestFlags::IGNORE_HEADERS)
///     .digest()?;
/// # Ok::<(), fingerprint::fasta::FastaError>(())
/// ```
pub struct Fasta {
    source: Source,
    algorithm: Algorithm,
    flags: DigestFlags,
    disk_index_threshold: usize,
    parallel_hashing: bool,
    workers: usize,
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
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
            parallel_hashing: false,
            workers: 0,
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
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
            parallel_hashing: false,
            workers: 0,
        }
    }

    /// Creates a digest input backed by an in-memory byte slice.
    #[must_use]
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Self {
        Self {
            source: Source::Bytes(bytes.as_ref().to_vec()),
            algorithm: Algorithm::Blake3,
            flags: DigestFlags::empty(),
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
            parallel_hashing: false,
            workers: 0,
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

    /// Set the structural node threshold for path inputs before spilling to disk.
    /// Zero forces disk indexing; `usize::MAX` keeps the index in memory.
    #[must_use]
    pub fn with_disk_index_threshold(mut self, nodes: usize) -> Self {
        self.disk_index_threshold = nodes;
        self
    }

    /// Enable parallel BLAKE3 sequence hashing for structural fingerprints.
    ///
    /// Uses Rayon's global thread pool and buffers up to 1 MiB per record.
    /// SHA-512 and legacy byte digests remain serial. Fingerprints are unchanged.
    #[must_use]
    pub fn with_parallel_hashing(mut self, enabled: bool) -> Self {
        self.parallel_hashing = enabled;
        self
    }

    /// Set the number of workers for structural batch hashing.
    /// Zero or one uses the calling thread.
    #[must_use]
    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers;
        self
    }

    /// Digests the input with the chosen algorithm and normalisation flags.
    ///
    /// # Errors
    ///
    /// Returns [`FastaError::IOError`] if the file cannot be opened, if the
    /// input cannot be read, or if a gzip stream is malformed.
    pub fn digest(self) -> Result<DigestData, FastaError> {
        let Self {
            source,
            algorithm,
            flags,
            ..
        } = self;
        let mut reader = source.open()?;
        match algorithm {
            Algorithm::SHA512 => Self::digest_stream(reader.as_mut(), Sha512Hasher::new(), flags),
            Algorithm::Blake3 => Self::digest_stream(reader.as_mut(), Blake3Hasher::new(), flags),
        }
    }

    /// Produce a structural manifest using the selected algorithm.
    ///
    /// [`crate::structural::Mode::SequenceMultiset`] compares exact sequences
    /// independent of header names and record order, retaining multiplicity.
    ///
    /// # Errors
    /// Returns errors for invalid FASTA, read failures, or legacy normalization flags.
    pub fn structural(self, mode: Mode, aggregation: Aggregation) -> Result<Manifest, FastaError> {
        Ok(self
            .structural_indexed(mode, aggregation)?
            .into_manifest()?)
    }

    /// Generate the structural root using an adaptive index.
    ///
    /// # Errors
    /// Returns errors for invalid FASTA, input or index failures, or legacy flags.
    pub fn structural_digest(
        self,
        mode: Mode,
        aggregation: Aggregation,
    ) -> Result<DigestData, FastaError> {
        Ok(self.structural_indexed(mode, aggregation)?.into_digest())
    }

    /// Produce an index supporting streaming manifest output.
    ///
    /// Path inputs spill to a private temporary database at the configured
    /// threshold. Readers and byte slices always retain the index in memory.
    ///
    /// # Errors
    /// Returns errors for invalid FASTA, input or index failures, or legacy flags.
    pub fn structural_indexed(
        self,
        mode: Mode,
        aggregation: Aggregation,
    ) -> Result<IndexedManifest, FastaError> {
        if !self.flags.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "legacy digest flags are unsupported for structural fingerprints",
            )
            .into());
        }
        let spec = Specification::new(Format::Fasta, self.algorithm, mode, aggregation);
        spec.validate()?;
        let threshold =
            matches!(&self.source, Source::Path(_)).then_some(self.disk_index_threshold);
        Ok(crate::structural_fasta::parse(
            self.source.open()?.as_mut(),
            spec,
            threshold,
            self.parallel_hashing && self.algorithm == Algorithm::Blake3,
            self.workers,
        )?
        .complete()?)
    }

    fn digest_stream<H: Hasher>(
        buf: &mut dyn BufRead,
        mut hasher: H,
        flags: DigestFlags,
    ) -> Result<DigestData, FastaError> {
        let ignore_headers = flags.contains(DigestFlags::IGNORE_HEADERS);
        let ignore_newlines = flags.contains(DigestFlags::IGNORE_NEWLINES);
        let ignore_case = flags.contains(DigestFlags::IGNORE_CASE);

        let mut at_line_start = true;
        let mut in_header = false;
        let mut out = Vec::new();

        loop {
            let chunk = buf.fill_buf().map_err(FastaError::IOError)?;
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
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha512};

    use crate::{
        fasta::{DigestFlags, Fasta},
        hasher::{Algorithm, DigestData},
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
