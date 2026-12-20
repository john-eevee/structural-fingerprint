//! Integration tests for the FASTA digest API.

use fingerprint::fasta::{DigestFlags, Fasta, FastaError};
use fingerprint::hasher::Algorithm;
use std::{
    fmt::Write as _,
    io::Cursor,
    path::{Path, PathBuf},
};
const GENOME_FILE: &str = "ecoli-k12.fasta";
const GENOME_GZ_FILE: &str = "ecoli-k12.fasta.gz";
const GENOME_BLAKE3: &str = "de3d38975bd6cb61e91e788b70f77538f5eb341f1419723802b0e4f83a2d8641";
const GENOME_SHA512: &str = "3355b5ac67ff141a14cdac3e2b70f85052233d2b0b7282146ee91f2a5fb583dea1bdf66aae228fa38c24e99cffc11edbf68208efcd23f3e3c8441d561cc39406";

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
fn digest_bytes(bytes: &[u8], algorithm: Algorithm, flags: DigestFlags) -> Vec<u8> {
    Fasta::from_bytes(bytes)
        .with_algorithm(algorithm)
        .with_flags(flags)
        .digest()
        .expect("hashing in-memory bytes cannot fail")
}

#[test]
fn fixture_matches_known_digests() {
    let genome = fixture_bytes(GENOME_FILE);
    assert_eq!(
        hex(&digest_bytes(
            &genome,
            Algorithm::Blake3,
            DigestFlags::empty()
        )),
        GENOME_BLAKE3
    );
    assert_eq!(
        hex(&digest_bytes(
            &genome,
            Algorithm::SHA512,
            DigestFlags::empty()
        )),
        GENOME_SHA512
    );
}

#[test]
fn path_and_bytes_produce_the_same_digest() {
    let genome = fixture_bytes(GENOME_FILE);
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        let from_path = Fasta::from_path(fixture(GENOME_FILE))
            .with_algorithm(algorithm)
            .digest()
            .expect("fixture path should be readable");
        let from_bytes = digest_bytes(&genome, algorithm, DigestFlags::empty());
        assert_eq!(from_path, from_bytes, "algorithm {algorithm:?}");
    }
}

#[test]
fn gzip_path_matches_plain_path() {
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        let plain = Fasta::from_path(fixture(GENOME_FILE))
            .with_algorithm(algorithm)
            .digest()
            .expect("plain fixture should be readable");
        let gzipped = Fasta::from_path(fixture(GENOME_GZ_FILE))
            .with_algorithm(algorithm)
            .digest()
            .expect("gzip fixture should be readable");
        assert_eq!(gzipped, plain, "algorithm {algorithm:?}");
    }
}

#[test]
fn gzip_bytes_are_detected_by_magic() {
    let genome = fixture_bytes(GENOME_FILE);
    let genome_gz = fixture_bytes(GENOME_GZ_FILE);
    assert_eq!(
        digest_bytes(&genome_gz, Algorithm::Blake3, DigestFlags::empty()),
        digest_bytes(&genome, Algorithm::Blake3, DigestFlags::empty())
    );
}

#[test]
fn reader_and_bytes_produce_the_same_digest() {
    let genome = fixture_bytes(GENOME_FILE);
    let reader = Cursor::new(genome.clone());
    let from_reader = Fasta::from_reader(reader)
        .digest()
        .expect("hashing a Cursor cannot fail");
    let from_bytes = digest_bytes(&genome, Algorithm::Blake3, DigestFlags::empty());
    assert_eq!(from_reader, from_bytes);
}

#[test]
fn flags_apply_to_file_inputs() {
    let genome = fixture_bytes(GENOME_FILE);
    let flags =
        DigestFlags::IGNORE_CASE | DigestFlags::IGNORE_NEWLINES | DigestFlags::IGNORE_HEADERS;
    let from_path = Fasta::from_path(fixture(GENOME_GZ_FILE))
        .with_flags(flags)
        .digest()
        .expect("gzip fixture should be readable");
    let from_bytes = digest_bytes(&genome, Algorithm::Blake3, flags);
    assert_eq!(from_path, from_bytes);
}

#[test]
fn missing_path_is_reported_as_io_error() {
    let result = Fasta::from_path(fixture("does_not_exist.fasta")).digest();
    assert!(matches!(result, Err(FastaError::IOError(_))));
}

#[test]
fn malformed_gzip_is_reported_as_io_error() {
    let result = Fasta::from_bytes([0x1f, 0x8b, 0x00, 0x00]).digest();
    assert!(matches!(result, Err(FastaError::IOError(_))));
}
