//! Native structural parsers for supported data formats.
//!
//! Format-native buffered parsers submit structural nodes directly to the shared
//! hashing and indexing pipeline. Seek-based formats use temporary files for
//! decoded streams.

use crate::files::Source;
use crate::structural::{
    DEFAULT_DISK_INDEX_THRESHOLD, Format, IndexedManifest, Manifest, Mode, Specification,
};
use std::io::{self, BufRead};
use std::path::Path;

/// An input in any supported format.
///
/// ```
/// use structural_fingerprint::formats::Document;
/// use structural_fingerprint::structural::{Format, Mode};
///
/// let digest = Document::from_bytes(Format::Fasta, b">a\nACGT\n")
///     .with_mode(Mode::SequenceMultiset)
///     .structural_digest()?;
/// # Ok::<(), std::io::Error>(())
/// ```
pub struct Document {
    source: Source,
    format: Format,
    mode: Mode,
    parallel_hashing: bool,
    reference: Option<Vec<u8>>,
    disk_index_threshold: usize,
    workers: usize,
}

impl Document {
    /// Open a path when fingerprinting. Gzip is detected by its magic bytes.
    #[must_use]
    pub fn from_path(format: Format, path: impl AsRef<Path>) -> Self {
        Self::new(format, Source::Path(path.as_ref().to_path_buf()))
    }

    /// Read from a buffered stream.
    #[must_use]
    pub fn from_reader(format: Format, reader: impl BufRead + 'static) -> Self {
        Self::new(format, Source::Reader(Box::new(reader)))
    }

    /// Copy an in-memory input.
    #[must_use]
    pub fn from_bytes(format: Format, bytes: impl AsRef<[u8]>) -> Self {
        Self::new(format, Source::Bytes(bytes.as_ref().to_vec()))
    }

    fn new(format: Format, source: Source) -> Self {
        Self {
            source,
            format,
            mode: Mode::Structural,
            parallel_hashing: false,
            reference: None,
            disk_index_threshold: DEFAULT_DISK_INDEX_THRESHOLD,
            workers: 0,
        }
    }

    /// Select the structural equivalence mode. Defaults to [`Mode::Structural`].
    /// Unsupported format/mode combinations return an error when fingerprinting.
    #[must_use]
    pub fn with_mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// Enable parallel BLAKE3 sequence hashing for FASTA inputs.
    /// Uses Rayon's global pool and does not change fingerprints.
    #[must_use]
    pub fn with_parallel_hashing(mut self, enabled: bool) -> Self {
        self.parallel_hashing = enabled;
        self
    }

    /// Set the structural index spill threshold for path inputs.
    #[must_use]
    pub fn with_disk_index_threshold(mut self, nodes: usize) -> Self {
        self.disk_index_threshold = nodes;
        self
    }

    /// Set the structural hashing worker count. Zero or one uses the calling thread.
    #[must_use]
    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers;
        self
    }

    /// Supply a FASTA reference for CRAM files that require an external reference.
    #[must_use]
    pub fn with_reference_fasta(mut self, reference: impl AsRef<[u8]>) -> Self {
        self.reference = Some(reference.as_ref().to_vec());
        self
    }

    /// Return a structural fingerprint.
    ///
    /// # Errors
    /// Returns an error for unsupported formats, invalid input or I/O failures.
    pub fn structural_digest(self) -> io::Result<Vec<u8>> {
        Ok(self.structural_indexed()?.into_digest())
    }

    /// Return a materialized structural manifest.
    ///
    /// # Errors
    /// Returns an error for unsupported formats, invalid input or I/O failures.
    pub fn structural(self) -> io::Result<Manifest> {
        self.structural_indexed()?.into_manifest()
    }

    /// Return an indexed manifest that can be written using the shared API.
    ///
    /// # Errors
    /// Returns an error for unsupported formats, invalid input or I/O failures.
    pub fn structural_indexed(self) -> io::Result<IndexedManifest> {
        let spec = Specification::new(self.format, self.mode);
        spec.validate()?;
        let threshold =
            matches!(&self.source, Source::Path(_)).then_some(self.disk_index_threshold);
        let mut reader = self.source.open()?;
        let index = match self.format {
            Format::Csv => csv_tsv::table(reader, b',', spec, threshold, self.workers)?,
            Format::Tsv => csv_tsv::table(reader, b'\t', spec, threshold, self.workers)?,
            Format::Npy => npy::numpy(reader, spec, threshold, self.workers)?,
            Format::Tar => tar_zip_npz::tar(reader, spec, threshold, self.workers)?,
            Format::Zip | Format::Npz => tar_zip_npz::zip(reader, spec, threshold, self.workers)?,
            Format::Vcf | Format::Bcf => vcf_bcf::variants(reader, spec, threshold, self.workers)?,
            Format::Sam | Format::Bam | Format::Cram => sam_bam_cram::alignments(
                reader,
                spec,
                threshold,
                self.workers,
                self.reference.as_deref(),
            )?,
            Format::Embl => embl::embl(reader, spec, threshold, self.workers)?,
            Format::Bed | Format::Gff3 | Format::Gtf => {
                bed_gff3_gtf::annotation(reader, spec, threshold, self.workers)?
            }
            Format::Genbank => genbank::genbank(reader, spec, threshold, self.workers)?,
            Format::Newick => newick::parse(reader, spec, threshold, self.workers)?,
            Format::MatrixMarket => matrix_market::parse(reader, spec, threshold, self.workers)?,
            Format::Sqlite => sqlite::parse(reader, spec, threshold, self.workers)?,
            Format::Arrow | Format::Parquet => {
                arrow_parquet::columnar(reader, spec, threshold, self.workers)?
            }
            Format::Xml | Format::GraphMl => {
                xml_graphml::parse(reader, spec, threshold, self.workers)?
            }
            Format::Hdf5 => hdf5_netcdf::hdf5(reader, spec, threshold, self.workers)?,
            Format::Netcdf => hdf5_netcdf::netcdf(reader, spec, threshold, self.workers)?,
            Format::Toml => self::toml::parse(reader, spec, threshold, self.workers)?,
            Format::JsonLines => json::parse_lines(reader, spec, threshold, self.workers)?,
            Format::Yaml => yaml::parse(reader, spec, threshold, self.workers)?,
            Format::Fasta => fasta::parse(
                reader.as_mut(),
                spec,
                threshold,
                self.parallel_hashing,
                self.workers,
            )?,
            Format::Fastq => fastq::parse(reader.as_mut(), spec, threshold, self.workers)?,
            Format::Json => json::parse(reader.as_mut(), spec, threshold, self.workers)?,
        };
        index.complete()
    }
}

fn invalid(message: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

mod arrow_parquet;
mod bed_gff3_gtf;
mod csv_tsv;
mod embl;
mod fasta;
mod fastq;
mod genbank;
mod hdf5_netcdf;
mod json;
mod matrix_market;
mod newick;
mod nodes;
mod npy;
mod record_sink;
mod sam_bam_cram;
mod sqlite;
mod tar_zip_npz;
mod toml;
mod vcf_bcf;
mod xml_graphml;
mod yaml;
