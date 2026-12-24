//! Integration tests for cooperative cancellation.

use std::{
    fmt::Write as _,
    io::{self, BufRead, Read},
};
use structural_fingerprint::cancel::CancellationToken;
use structural_fingerprint::formats::Document;
use structural_fingerprint::is_cancelled_error;
use structural_fingerprint::structural::{Format, raw_digest_with_token};

struct CancelAfterReader {
    data: Vec<u8>,
    position: usize,
    cancel_at: usize,
    token: CancellationToken,
}

impl CancelAfterReader {
    fn new(data: Vec<u8>, cancel_at: usize, token: CancellationToken) -> Self {
        Self {
            data,
            position: 0,
            cancel_at,
            token,
        }
    }
}

impl Read for CancelAfterReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let available = self.fill_buf()?;
        let count = available.len().min(buffer.len());
        buffer[..count].copy_from_slice(&available[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl BufRead for CancelAfterReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        Ok(&self.data[self.position..])
    }

    fn consume(&mut self, amount: usize) {
        self.position += amount;
        if self.position >= self.cancel_at {
            self.token.cancel();
        }
    }
}

fn assert_cancelled(format: Format, input: impl AsRef<[u8]>) {
    let token = CancellationToken::new();
    token.cancel();
    let error = Document::from_bytes(format, input)
        .with_cancellation_token(token)
        .structural_digest()
        .unwrap_err();
    assert!(is_cancelled_error(&error), "{format:?}: {error}");
}

#[test]
fn pre_cancelled_tokens_fail_before_parsing_every_format() {
    let formats = [
        Format::Fasta,
        Format::Fastq,
        Format::Json,
        Format::Csv,
        Format::Tsv,
        Format::JsonLines,
        Format::Toml,
        Format::Bed,
        Format::Gff3,
        Format::Gtf,
        Format::Vcf,
        Format::Bcf,
        Format::Npy,
        Format::Npz,
        Format::Yaml,
        Format::Xml,
        Format::GraphMl,
        Format::Newick,
        Format::MatrixMarket,
        Format::Sqlite,
        Format::Tar,
        Format::Zip,
        Format::Arrow,
        Format::Parquet,
        Format::Hdf5,
        Format::Netcdf,
        Format::Sam,
        Format::Bam,
        Format::Cram,
        Format::Genbank,
        Format::Embl,
    ];
    for format in formats {
        assert_cancelled(format, b"intentionally invalid input");
    }
}

#[test]
fn cloned_token_can_cancel_from_another_thread() {
    let token = CancellationToken::new();
    let clone = token.clone();
    let handle = std::thread::spawn(move || clone.cancel());
    handle.join().unwrap();
    assert!(token.is_cancelled());
}

#[test]
fn mid_stream_cancellation_stops_text_formats() {
    let mut sequence_text = String::new();
    let mut quality_text = String::new();
    let mut column_text = String::new();
    let mut json_text = String::from("[");
    for index in 0..10_000 {
        let _ = writeln!(sequence_text, ">read_{index}\nACGTACGTACGT");
        let _ = writeln!(quality_text, "@read_{index}\nACGT\n+\nIIII");
        let _ = writeln!(column_text, "row_{index},value_{index}");
        if index != 0 {
            json_text.push(',');
        }
        let _ = write!(json_text, "{index}");
    }
    json_text.push(']');

    let cases = [
        (Format::Fasta, sequence_text),
        (Format::Fastq, quality_text),
        (Format::Csv, column_text),
        (Format::Json, json_text),
    ];
    for (format, input) in cases {
        let token = CancellationToken::new();
        let reader = CancelAfterReader::new(input.into_bytes(), 16_384, token.clone());
        let error = Document::from_reader(format, reader)
            .with_cancellation_token(token)
            .structural_digest()
            .unwrap_err();
        assert!(is_cancelled_error(&error), "{format:?}: {error}");
    }
}

#[test]
fn mid_stream_cancellation_stops_parallel_fasta_workers() {
    let mut input_text = String::new();
    for index in 0..50_000 {
        let _ = writeln!(input_text, ">read_{index}\nACGTACGTACGT");
    }
    let token = CancellationToken::new();
    let reader = CancelAfterReader::new(input_text.into_bytes(), 65_536, token.clone());
    let error = Document::from_reader(Format::Fasta, reader)
        .with_workers(2)
        .with_parallel_hashing(true)
        .with_cancellation_token(token)
        .structural_digest()
        .unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
}

#[test]
fn mid_stream_cancellation_stops_vcf_records() {
    let mut input =
        String::from("##fileformat=VCFv4.3\n#CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO\n");
    for index in 0..20_000 {
        let _ = writeln!(input, "chr1\t{index}\t.\tA\tC\t.\tPASS\t.");
    }
    let token = CancellationToken::new();
    let reader = CancelAfterReader::new(input.into_bytes(), 32_768, token.clone());
    let error = Document::from_reader(Format::Vcf, reader)
        .with_cancellation_token(token)
        .structural_digest()
        .unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
}

#[test]
fn mid_stream_cancellation_stops_native_format_spooling() {
    let token = CancellationToken::new();
    let data = include_bytes!("data/formats/data.h5").to_vec();
    let reader = CancelAfterReader::new(data, 2048, token.clone());
    let error = Document::from_reader(Format::Hdf5, reader)
        .with_cancellation_token(token)
        .structural_digest()
        .unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
}

#[test]
fn cancellation_after_indexing_blocks_manifest_output_and_materialization() {
    let token = CancellationToken::new();
    let indexed = Document::from_bytes(Format::Fasta, b">a\nACGT\n")
        .with_cancellation_token(token.clone())
        .structural_indexed()
        .unwrap();
    token.cancel();
    let mut output = Vec::new();
    let error = indexed.write(&mut output).unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
    assert_eq!(output, Vec::<u8>::new());
    let error = indexed.into_manifest().unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
}

#[test]
fn cancellation_after_disk_indexing_blocks_manifest_output() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("input.json");
    std::fs::write(&path, r#"{"a":[1,2,3],"b":{"c":4}}"#).unwrap();
    let token = CancellationToken::new();
    let indexed = Document::from_path(Format::Json, &path)
        .with_disk_index_threshold(0)
        .with_cancellation_token(token.clone())
        .structural_indexed()
        .unwrap();
    assert!(indexed.is_disk_backed());
    token.cancel();
    let mut output = Vec::new();
    let error = indexed.write(&mut output).unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
    assert_eq!(output, Vec::<u8>::new());
    let error = indexed.into_manifest().unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
}

#[test]
fn raw_digest_observes_cancellation() {
    let token = CancellationToken::new();
    token.cancel();
    let error = raw_digest_with_token(b"data".as_slice(), &token).unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");

    let token = CancellationToken::new();
    let data = vec![b'x'; 100_000];
    let reader = CancelAfterReader::new(data, 8_000, token.clone());
    let error = raw_digest_with_token(reader, &token).unwrap_err();
    assert!(is_cancelled_error(&error), "{error}");
}

#[test]
fn unrelated_io_errors_are_not_cancellation() {
    struct FailingReader;
    impl Read for FailingReader {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("different failure"))
        }
    }
    let error = raw_digest_with_token(FailingReader, &CancellationToken::new()).unwrap_err();
    assert!(!is_cancelled_error(&error));
}
