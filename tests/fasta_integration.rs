//! Integration tests for the FASTA digest API.

use std::{
    fmt::Write as _,
    io::Cursor,
    path::{Path, PathBuf},
};
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{Format, raw_digest};

const GENOME_FILE: &str = "ecoli-k12.fasta";
const GENOME_GZ_FILE: &str = "ecoli-k12.fasta.gz";
const GENOME_BLAKE3: &str = "de3d38975bd6cb61e91e788b70f77538f5eb341f1419723802b0e4f83a2d8641";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

#[allow(clippy::expect_used)]
fn fixture_bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).expect("fixture should be readable")
}

#[allow(clippy::expect_used)]
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").expect("writing to a String cannot fail");
        out
    })
}

#[allow(clippy::expect_used)]
fn digest_bytes(bytes: &[u8]) -> Vec<u8> {
    Document::from_bytes(Format::Fasta, bytes)
        .structural_digest()
        .expect("fixture should parse")
}

#[test]
fn fixture_matches_known_blake3_digest() {
    let genome = fixture_bytes(GENOME_FILE);
    assert_eq!(hex(&raw_digest(genome.as_slice()).unwrap()), GENOME_BLAKE3);
}

#[test]
fn path_and_bytes_produce_the_same_digest() {
    let genome = fixture_bytes(GENOME_FILE);
    let from_path = Document::from_path(Format::Fasta, fixture(GENOME_FILE))
        .structural_digest()
        .expect("fixture path should be readable");
    let from_bytes = digest_bytes(&genome);
    assert_eq!(from_path, from_bytes);
}

#[test]
fn gzip_path_matches_plain_path() {
    let plain = Document::from_path(Format::Fasta, fixture(GENOME_FILE))
        .structural_digest()
        .expect("plain fixture should be readable");
    let gzipped = Document::from_path(Format::Fasta, fixture(GENOME_GZ_FILE))
        .structural_digest()
        .expect("gzip fixture should be readable");
    assert_eq!(gzipped, plain);
}

#[test]
fn gzip_bytes_are_detected_by_magic() {
    let genome = fixture_bytes(GENOME_FILE);
    let genome_gz = fixture_bytes(GENOME_GZ_FILE);
    assert_eq!(digest_bytes(&genome_gz), digest_bytes(&genome));
}

#[test]
fn reader_and_bytes_produce_the_same_digest() {
    let genome = fixture_bytes(GENOME_FILE);
    let reader = Cursor::new(genome.clone());
    let from_reader = Document::from_reader(Format::Fasta, reader)
        .structural_digest()
        .expect("hashing a Cursor cannot fail");
    let from_bytes = digest_bytes(&genome);
    assert_eq!(from_reader, from_bytes);
}

#[test]
fn missing_path_is_reported_as_io_error() {
    let result =
        Document::from_path(Format::Fasta, fixture("does_not_exist.fasta")).structural_digest();
    assert!(result.is_err());
}

#[test]
fn malformed_gzip_is_reported_as_io_error() {
    let result = Document::from_bytes(Format::Fasta, [0x1f, 0x8b, 0x00, 0x00]).structural_digest();
    assert!(result.is_err());
}
