use crate::files::Source;
use crate::hasher::{Algorithm, DigestData};
use crate::structural::{
    Aggregation, DEFAULT_DISK_INDEX_THRESHOLD, Format, IndexedManifest, Manifest, Mode,
    Specification,
};
use std::{
    io::{self, BufRead},
    path::Path,
};

/// A FASTQ input backed by a path, buffered reader, or bytes.
///
/// Structural fingerprints preserve sequence and encoded quality pairing.
/// Sequence and quality lines are streamed, including wrapped records. Gzip
/// is detected from its magic bytes, as for FASTA and JSON.
///
/// Path sources automatically spill their structural index to disk above the
/// configured node threshold. Reader and byte sources remain in memory. Use
/// [`Fastq::structural_digest`] for a root or [`Fastq::structural_indexed`] to
/// stream a manifest without materializing all its nodes.
pub struct Fastq {
    source: Source,
    algorithm: Algorithm,
    disk_index_threshold: usize,
    workers: usize,
}

impl Fastq {
    /// Create a path-backed input.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self {
            source: Source::Path(path.as_ref().to_path_buf()),
            algorithm: Algorithm::Blake3,
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
            workers: 0,
        }
    }

    /// Create an input from an owned buffered reader.
    #[must_use]
    pub fn from_reader(reader: impl BufRead + 'static) -> Self {
        Self {
            source: Source::Reader(Box::new(reader)),
            algorithm: Algorithm::Blake3,
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
            workers: 0,
        }
    }

    /// Create an input from a copy of the supplied bytes.
    #[must_use]
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Self {
        Self {
            source: Source::Bytes(bytes.as_ref().to_vec()),
            algorithm: Algorithm::Blake3,
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
            workers: 0,
        }
    }

    /// Select the hashing algorithm.
    #[must_use]
    pub fn with_algorithm(mut self, algorithm: Algorithm) -> Self {
        self.algorithm = algorithm;
        self
    }

    /// Set the maximum number of nodes retained before spilling to disk.
    ///
    /// Applies exclusively to path sources. Zero forces disk indexing.
    /// `usize::MAX` keeps the index in memory.
    #[must_use]
    pub fn with_disk_index_threshold(mut self, nodes: usize) -> Self {
        self.disk_index_threshold = nodes;
        self
    }

    /// Set the number of workers for structural batch hashing.
    ///
    /// Zero or one uses the calling thread. Worker count does not affect fingerprints.
    #[must_use]
    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers;
        self
    }

    /// Generate a structural manifest, using BLAKE3 by default.
    ///
    /// Returning the complete tree requires memory proportional to node count.
    /// Use [`Fastq::structural_indexed`] for disk-backed manifest output.
    ///
    /// # Errors
    /// Returns errors for unsupported modes, malformed FASTQ or input/index failures.
    pub fn structural(self, mode: Mode, aggregation: Aggregation) -> io::Result<Manifest> {
        self.structural_indexed(mode, aggregation)?.into_manifest()
    }

    /// Generate only the structural root fingerprint with adaptive indexing.
    ///
    /// # Errors
    /// Returns errors for unsupported modes, malformed FASTQ or input/index failures.
    pub fn structural_digest(self, mode: Mode, aggregation: Aggregation) -> io::Result<DigestData> {
        Ok(self.structural_indexed(mode, aggregation)?.into_digest())
    }

    /// Produce an adaptive index supporting streaming manifest output.
    ///
    /// [`Mode::ReadMultiset`] ignores read headers and record order while
    /// preserving exact sequence/quality pairs and their multiplicity. Path
    /// sources migrate to a private temporary index when the node threshold
    /// is exceeded. Readers and bytes always retain an in-memory index.
    ///
    /// # Errors
    /// Returns errors for unsupported modes, malformed FASTQ or input/index failures.
    pub fn structural_indexed(
        self,
        mode: Mode,
        aggregation: Aggregation,
    ) -> io::Result<IndexedManifest> {
        let specification = Specification::new(Format::Fastq, self.algorithm, mode, aggregation);
        specification.validate()?;
        let threshold =
            matches!(&self.source, Source::Path(_)).then_some(self.disk_index_threshold);
        crate::structural_fastq::parse(
            self.source.open()?.as_mut(),
            specification,
            threshold,
            self.workers,
        )?
        .complete()
    }
}
