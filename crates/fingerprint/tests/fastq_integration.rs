//! Structural FASTQ acceptance tests.

use fingerprint::fastq::Fastq;
use fingerprint::hasher::Algorithm;
use fingerprint::structural::{Aggregation, ChangeKind, Manifest, Mode};
use std::io::{BufReader, Cursor, Write};

#[test]
fn wrapping_and_optional_separator_title_are_equivalent() {
    let plain = b"@read1 comment\nACGT\n+\n@+!I\n@read2\nTT\n+\n##\n";
    let wrapped = b"@read1 comment\r\nAC\r\nGT\r\n+read1 comment\r\n@\r\n+!I\r\n@read2\r\nT\r\nT\r\n+\r\n#\r\n#";
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
            let expected = Fastq::from_bytes(plain)
                .with_algorithm(algorithm)
                .structural(Mode::Structural, aggregation)
                .unwrap();
            for capacity in [1, 2, 3, 7, 64] {
                let actual =
                    Fastq::from_reader(BufReader::with_capacity(capacity, Cursor::new(wrapped)))
                        .with_algorithm(algorithm)
                        .structural(Mode::Structural, aggregation)
                        .unwrap();
                assert_eq!(expected, actual);
                let mut persisted = Vec::new();
                actual.write(&mut persisted).unwrap();
                assert_eq!(Manifest::read(persisted.as_slice()).unwrap(), expected);
            }
        }
    }
}

#[test]
fn quality_and_sequence_changes_are_individually_identifiable() {
    let old = Fastq::from_bytes("@a\nAC\n+\nII\n@b\nGG\n+\n!!\n")
        .structural(Mode::OrderIndependent, Aggregation::Merkle)
        .unwrap();
    let new = Fastq::from_bytes("@b\nGA\n+\n!!\n@a\nAC\n+\nI!\n")
        .structural(Mode::OrderIndependent, Aggregation::Merkle)
        .unwrap();
    assert_ne!(old.root_digest, new.root_digest);
    let changes = old.compare(&new).unwrap();
    for (read, component, expected) in [
        ("a", "sequence", ChangeKind::Unchanged),
        ("a", "quality", ChangeKind::Modified),
        ("b", "sequence", ChangeKind::Modified),
        ("b", "quality", ChangeKind::Unchanged),
    ] {
        assert!(changes.iter().any(|change| {
            change.kind == expected
                && change
                    .path
                    .iter()
                    .map(|part| part.identity.as_str())
                    .eq([read, component])
        }));
    }
    assert!(changes.iter().any(|change| change.reordered));
}

#[test]
fn read_multiset_preserves_quality_pairing_and_duplicates() {
    for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
        let original = "@a\nAC\n+\nII\n@b\nTT\n+\n!!\n@c\nAC\n+\nII\n";
        let reordered = "@b\nTT\n+\n!!\n@c\nAC\n+\nII\n@a\nAC\n+\nII\n";
        let renamed = "@x\nTT\n+\n!!\n@y\nAC\n+\nII\n@z other\nAC\n+\nII\n";
        let fingerprint = |input: &str, mode| {
            Fastq::from_bytes(input)
                .structural(mode, aggregation)
                .unwrap()
        };
        let multiset = |input: &str| fingerprint(input, Mode::ReadMultiset);
        let old = multiset(original);
        let new = multiset(renamed);
        assert_eq!(old.root_digest, new.root_digest);
        assert!(
            old.compare(&new)
                .unwrap()
                .iter()
                .all(|change| change.kind == ChangeKind::Unchanged)
        );
        assert_ne!(
            fingerprint(original, Mode::Structural).root_digest,
            fingerprint(reordered, Mode::Structural).root_digest
        );
        assert_eq!(
            fingerprint(original, Mode::OrderIndependent).root_digest,
            fingerprint(reordered, Mode::OrderIndependent).root_digest
        );
        assert_ne!(
            fingerprint(original, Mode::OrderIndependent).root_digest,
            fingerprint(renamed, Mode::OrderIndependent).root_digest
        );
        assert_ne!(
            old.root_digest,
            multiset("@x\nTT\n+\nII\n@y\nAC\n+\n!!\n@z\nAC\n+\nII\n").root_digest
        );
        assert_ne!(
            old.root_digest,
            multiset("@x\nTT\n+\n!!\n@y\nAC\n+\nII\n").root_digest
        );
        assert!(
            Fastq::from_bytes(original)
                .structural(Mode::SequenceMultiset, aggregation)
                .is_err()
        );
    }
}

#[test]
fn malformed_fastq_is_rejected() {
    for malformed in [
        "",
        ">a\nAC\n+\nII\n",
        "@\nAC\n+\nII\n",
        "@a\nAC\n",
        "@a\n+\n\n",
        "@a\nAC\n+b\nII\n",
        "@a\nAC\n+\nI\n",
        "@a\nAC\n+\nIII\n",
        "@a\nA C\n+\nIII\n",
        "@a\nAC\n+\nI \n",
        "@a\nAC\n+\nI\rI\n",
        "@a\nAC\n+\nII\nextra\n",
        "@a\n\n+\n",
    ] {
        assert!(
            Fastq::from_bytes(malformed)
                .structural(Mode::Structural, Aggregation::Flat)
                .is_err(),
            "accepted {malformed:?}"
        );
    }
    assert!(
        Fastq::from_bytes("@empty\n\n+\n\n")
            .structural(Mode::Structural, Aggregation::Flat)
            .is_ok()
    );
    assert!(
        Fastq::from_bytes([0x1f, 0x8b, 0, 0])
            .structural(Mode::Structural, Aggregation::Flat)
            .is_err()
    );
}

#[test]
fn long_unwrapped_reads_and_gzip_stream_identically() {
    let input = format!(
        "@long\n{}\n+\n{}\n",
        "ACGT".repeat(100_000),
        "@+!I".repeat(100_000)
    );
    let plain = Fastq::from_bytes(&input)
        .structural(Mode::Structural, Aggregation::Merkle)
        .unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(input.as_bytes()).unwrap();
    let compressed = gzip.finish().unwrap();
    let reader = BufReader::with_capacity(7, Cursor::new(compressed));
    let actual = Fastq::from_reader(reader)
        .structural(Mode::Structural, Aggregation::Merkle)
        .unwrap();
    assert_eq!(plain, actual);

    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("reads.fastq");
    std::fs::write(&path, &input).unwrap();
    assert_eq!(
        plain,
        Fastq::from_path(&path)
            .with_disk_index_threshold(0)
            .with_workers(2)
            .structural(Mode::Structural, Aggregation::Merkle)
            .unwrap()
    );

    let mut invalid_manifest = plain.clone();
    invalid_manifest.root.children[0].children.pop();
    let mut encoded = Vec::new();
    invalid_manifest.write(&mut encoded).unwrap();
    assert!(Manifest::read(encoded.as_slice()).is_err());
    assert!(
        fingerprint::fasta::Fasta::from_bytes(">a\nAC\n")
            .structural(Mode::ReadMultiset, Aggregation::Merkle)
            .is_err()
    );
}

#[test]
fn adaptive_index_matches_memory_with_repeated_ids_in_all_modes() {
    // The same identifier can occur with both identical and differing content.
    let input = "@dup\nAC\n+\nII\n@dup\nTT\n+\n!!\n@dup\nAC\n+\nII\n@other\nAC\n+\nII\n";
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("reads.fastq");
    std::fs::write(&path, input).unwrap();
    for mode in [Mode::Structural, Mode::OrderIndependent, Mode::ReadMultiset] {
        let node_count = if mode == Mode::ReadMultiset { 13 } else { 17 };
        for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
            for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
                let expected = Fastq::from_bytes(input)
                    .with_algorithm(algorithm)
                    .structural(mode, aggregation)
                    .unwrap();
                for threshold in [0, 1, 2, 4, 7, node_count - 1, node_count, usize::MAX] {
                    let indexed = Fastq::from_path(&path)
                        .with_algorithm(algorithm)
                        .with_disk_index_threshold(threshold)
                        .structural_indexed(mode, aggregation)
                        .unwrap();
                    assert_eq!(indexed.is_disk_backed(), threshold < node_count);
                    assert_eq!(indexed.root_digest(), expected.root_digest);
                    let mut encoded = Vec::new();
                    indexed.write(&mut encoded).unwrap();
                    assert_eq!(Manifest::read(encoded.as_slice()).unwrap(), expected);
                    assert_eq!(indexed.into_manifest().unwrap(), expected);
                }
                let digest = Fastq::from_path(&path)
                    .with_algorithm(algorithm)
                    .with_disk_index_threshold(0)
                    .structural_digest(mode, aggregation)
                    .unwrap();
                assert_eq!(digest, expected.root_digest);
            }
        }
    }
}

#[test]
fn adaptive_index_is_path_only_and_handles_compression_and_parse_errors() {
    let input = b"@r\nAC\n+\nII\n@r\nAC\n+\nII\n";
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("reads.fastq.gz");
    let mut gzip = flate2::write::GzEncoder::new(
        std::fs::File::create(&path).unwrap(),
        flate2::Compression::default(),
    );
    gzip.write_all(input).unwrap();
    gzip.finish().unwrap();
    let disk = Fastq::from_path(&path)
        .with_algorithm(Algorithm::SHA512)
        .with_workers(2)
        .with_disk_index_threshold(2)
        .structural_indexed(Mode::ReadMultiset, Aggregation::Merkle)
        .unwrap();
    assert!(disk.is_disk_backed());
    for memory in [
        Fastq::from_bytes(input),
        Fastq::from_reader(Cursor::new(input)),
    ] {
        let manifest = memory
            .with_algorithm(Algorithm::SHA512)
            .with_workers(3)
            .with_disk_index_threshold(0)
            .structural_indexed(Mode::ReadMultiset, Aggregation::Merkle)
            .unwrap();
        assert!(!manifest.is_disk_backed());
        assert_eq!(manifest.root_digest(), disk.root_digest());
    }
    let malformed = directory.path().join("bad.fastq");
    std::fs::write(&malformed, b"@read\nAC\n+\nII\n@broken\nAA\n+\nI\n").unwrap();
    let result = Fastq::from_path(&malformed)
        .with_disk_index_threshold(1)
        .structural_indexed(Mode::ReadMultiset, Aggregation::Merkle);
    assert!(matches!(result, Err(err) if err.kind() == std::io::ErrorKind::InvalidData));
    std::fs::write(&malformed, input).unwrap();
    assert_eq!(
        Fastq::from_path(&malformed)
            .with_algorithm(Algorithm::SHA512)
            .with_workers(2)
            .with_disk_index_threshold(1)
            .structural_digest(Mode::ReadMultiset, Aggregation::Merkle)
            .unwrap(),
        disk.root_digest()
    );
}

#[test]
fn disk_pipeline_preserves_order_and_fingerprints_across_batches() {
    use std::fmt::Write as _;
    let mut input = String::new();
    for i in 0..1100 {
        let id = i % 17;
        let seq = if i % 3 == 0 { "ACGT" } else { "TTAA" };
        let quality = if i % 5 == 0 { "@+!I" } else { "IIII" };
        write!(input, "@read_{id} description_{i}\n{seq}\n+\n{quality}\n").unwrap();
    }
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("reads.fastq");
    std::fs::write(&path, &input).unwrap();
    for mode in [Mode::Structural, Mode::OrderIndependent, Mode::ReadMultiset] {
        for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
            let serial = Fastq::from_path(&path)
                .with_disk_index_threshold(0)
                .with_workers(0)
                .structural(mode, aggregation)
                .unwrap();
            for (threshold, workers) in [(0, 1), (7, 2), (100, 4)] {
                let indexed = Fastq::from_path(&path)
                    .with_disk_index_threshold(threshold)
                    .with_workers(workers)
                    .structural_indexed(mode, aggregation)
                    .unwrap();
                assert!(indexed.is_disk_backed());
                assert_eq!(indexed.root_digest(), serial.root_digest);
                assert_eq!(indexed.into_manifest().unwrap(), serial);
            }
        }
    }
}

#[test]
fn disk_pipeline_handles_parser_failure_after_multiple_batches() {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("reads.fastq");
    let valid = "@read\nAC\n+\nII\n".repeat(1300);
    std::fs::write(&path, format!("{valid}@broken\nAC\n+\nI\n")).unwrap();
    let error = Fastq::from_path(&path)
        .with_disk_index_threshold(0)
        .with_workers(3)
        .structural_indexed(Mode::ReadMultiset, Aggregation::Merkle);
    assert!(matches!(error, Err(err) if err.kind() == std::io::ErrorKind::InvalidData));
    std::fs::write(&path, valid).unwrap();
    let recovered = Fastq::from_path(&path)
        .with_disk_index_threshold(0)
        .with_workers(3)
        .structural_digest(Mode::ReadMultiset, Aggregation::Merkle)
        .unwrap();
    let serial = Fastq::from_path(&path)
        .with_disk_index_threshold(0)
        .with_workers(0)
        .structural_digest(Mode::ReadMultiset, Aggregation::Merkle)
        .unwrap();
    assert_eq!(recovered, serial);
}
