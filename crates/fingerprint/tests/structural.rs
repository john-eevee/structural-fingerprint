//! Structural fingerprint acceptance tests.

use fingerprint::fasta::Fasta;
use fingerprint::hasher::Algorithm;
use fingerprint::json::Json;
use fingerprint::structural::{Aggregation, ChangeKind, Manifest, Mode, raw_digest};
use std::io::{BufReader, Cursor};

#[allow(clippy::unwrap_used)]
fn fasta(input: &str, mode: Mode, aggregation: Aggregation) -> Manifest {
    Fasta::from_bytes(input)
        .structural(mode, aggregation)
        .unwrap()
}

#[test]
fn fasta_order_wrapping_and_multiplicity() {
    for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
        let first = ">a detail\nAC\nGT\n>b\nTT\n>a detail\nACGT\n";
        let second = ">b\r\nTT\r\n>a detail\r\nACGT\r\n>a detail\nACGT";
        let old = fasta(first, Mode::OrderIndependent, aggregation);
        let new = fasta(second, Mode::OrderIndependent, aggregation);
        assert_eq!(old.root_digest, new.root_digest);
        assert_ne!(
            old.root_digest,
            fasta(
                ">a detail\nACGT\n>b\nTT\n",
                Mode::OrderIndependent,
                aggregation
            )
            .root_digest
        );
        assert_ne!(
            fasta(first, Mode::Structural, aggregation).root_digest,
            fasta(second, Mode::Structural, aggregation).root_digest
        );
        let changes = old.compare(&new).unwrap();
        assert!(changes.iter().all(|c| c.kind == ChangeKind::Unchanged));
        assert!(changes.iter().any(|c| c.reordered));
        assert_eq!(old.root.children.len(), 3);
    }
}

#[test]
fn fasta_disk_index_matches_memory_across_modes_and_thresholds() {
    use std::io::Write as _;
    let input = ">a description\r\nAC\r\nGT\r\n>b\nTT\n>a description\nACGT";
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("input.fasta.gz");
    let mut gzip = flate2::write::GzEncoder::new(
        std::fs::File::create(&path).unwrap(),
        flate2::Compression::default(),
    );
    gzip.write_all(input.as_bytes()).unwrap();
    gzip.finish().unwrap();
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        for mode in [
            Mode::Structural,
            Mode::OrderIndependent,
            Mode::SequenceMultiset,
        ] {
            for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
                let expected = Fasta::from_bytes(input)
                    .with_algorithm(algorithm)
                    .structural(mode, aggregation)
                    .unwrap();
                for threshold in [0, 1, 2, 3, 4, usize::MAX] {
                    let indexed = Fasta::from_path(&path)
                        .with_algorithm(algorithm)
                        .with_disk_index_threshold(threshold)
                        .structural_indexed(mode, aggregation)
                        .unwrap();
                    assert_eq!(indexed.is_disk_backed(), threshold < 4);
                    assert_eq!(indexed.root_digest(), expected.root_digest);
                    let mut output = Vec::new();
                    indexed.write(&mut output).unwrap();
                    assert_eq!(Manifest::read(output.as_slice()).unwrap(), expected);
                    assert_eq!(indexed.into_manifest().unwrap(), expected);
                }
                assert_eq!(
                    Fasta::from_path(&path)
                        .with_algorithm(algorithm)
                        .with_disk_index_threshold(0)
                        .structural_digest(mode, aggregation)
                        .unwrap(),
                    expected.root_digest
                );
            }
        }
    }
    assert!(
        !Fasta::from_bytes(input)
            .with_disk_index_threshold(0)
            .structural_indexed(Mode::Structural, Aggregation::Flat)
            .unwrap()
            .is_disk_backed()
    );
    assert!(
        !Fasta::from_reader(Cursor::new(input))
            .with_disk_index_threshold(0)
            .structural_indexed(Mode::Structural, Aggregation::Flat)
            .unwrap()
            .is_disk_backed()
    );
}

#[test]
fn fasta_disk_index_rejects_invalid_input_after_spill() {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("invalid.fasta");
    std::fs::write(&path, ">a\nAC\n>b\nTT\n>bad\nA C\n").unwrap();
    assert!(
        Fasta::from_path(path)
            .with_disk_index_threshold(1)
            .structural_digest(Mode::Structural, Aggregation::Merkle)
            .is_err()
    );
    assert!(
        Fasta::from_bytes(">a\nAC\n")
            .with_flags(fingerprint::fasta::DigestFlags::IGNORE_CASE)
            .structural_digest(Mode::Structural, Aggregation::Flat)
            .is_err()
    );
    assert!(
        Fasta::from_bytes(">a\nAC\n")
            .structural_digest(Mode::ReadMultiset, Aggregation::Flat)
            .is_err()
    );
}

#[test]
fn parallel_fasta_hashing_preserves_fingerprints() {
    let input = format!(">long\n{}\n>short\nACGT\n", "ACGT".repeat(600_001));
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        for mode in [
            Mode::Structural,
            Mode::OrderIndependent,
            Mode::SequenceMultiset,
        ] {
            for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
                let digest = |parallel| {
                    Fasta::from_bytes(&input)
                        .with_algorithm(algorithm)
                        .with_parallel_hashing(parallel)
                        .structural_digest(mode, aggregation)
                        .unwrap()
                };
                assert_eq!(digest(false), digest(true));
            }
        }
    }
}

#[test]
fn shared_batches_preserve_order_and_errors_across_formats() {
    use fingerprint::fastq::Fastq;
    use std::fmt::Write as _;
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let fasta_path = directory.path().join("input.fasta");
    let fastq_path = directory.path().join("input.fastq");
    let json_path = directory.path().join("input.json");
    let mut genome_text = String::new();
    let mut reads_text = String::new();
    for i in 0..700 {
        writeln!(genome_text, ">id{}\nACGT", i % 19).unwrap();
        writeln!(reads_text, "@id{}\nACGT\n+\nIIII", i % 19).unwrap();
    }
    let json = format!(
        "{{\"values\":[{}],\"tail\":{{\"a\":1}}}}",
        (0..700)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    std::fs::write(&fasta_path, &genome_text).unwrap();
    std::fs::write(&fastq_path, &reads_text).unwrap();
    std::fs::write(&json_path, &json).unwrap();
    for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
        for workers in [0, 2, 4] {
            let genome_index = Fasta::from_path(&fasta_path)
                .with_workers(workers)
                .with_disk_index_threshold(0)
                .structural_indexed(Mode::Structural, aggregation)
                .unwrap();
            assert!(genome_index.is_disk_backed());
            assert_eq!(
                genome_index.into_manifest().unwrap(),
                Fasta::from_bytes(&genome_text)
                    .structural(Mode::Structural, aggregation)
                    .unwrap()
            );
            let reads_index = Fastq::from_path(&fastq_path)
                .with_workers(workers)
                .with_disk_index_threshold(0)
                .structural_indexed(Mode::ReadMultiset, aggregation)
                .unwrap();
            assert!(reads_index.is_disk_backed());
            assert_eq!(
                reads_index.into_manifest().unwrap(),
                Fastq::from_bytes(&reads_text)
                    .structural(Mode::ReadMultiset, aggregation)
                    .unwrap()
            );
            let json_index = Json::from_path(&json_path)
                .with_workers(workers)
                .with_disk_index_threshold(0)
                .structural_indexed(aggregation)
                .unwrap();
            assert!(json_index.is_disk_backed());
            assert_eq!(
                json_index.into_manifest().unwrap(),
                Json::from_bytes(&json).structural(aggregation).unwrap()
            );
        }
    }
    let duplicate = format!(
        "{{{},\"k0\":1}}",
        (0..300)
            .map(|i| format!("\"k{i}\":{i}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    std::fs::write(&json_path, duplicate).unwrap();
    assert!(
        Json::from_path(json_path)
            .with_workers(4)
            .with_disk_index_threshold(0)
            .structural_digest(Aggregation::Merkle)
            .is_err()
    );
}

#[test]
fn duplicate_ids_match_equal_content_before_modified_records() {
    let old = fasta(
        ">a\nAA\n>a\nCC\n>a\nGG\n>b\nTT\n",
        Mode::Structural,
        Aggregation::Merkle,
    );
    let new = fasta(
        ">a\nCC\n>a\nAT\n>c\nAC\n",
        Mode::Structural,
        Aggregation::Merkle,
    );
    let mut encoded = Vec::new();
    old.write(&mut encoded).unwrap();
    let restored = Manifest::read(encoded.as_slice()).unwrap();
    assert_eq!(old, restored);
    let changes = restored.compare(&new).unwrap();
    let leaf_changes: Vec<_> = changes.iter().filter(|c| c.path.len() == 1).collect();
    assert_eq!(
        leaf_changes.iter().map(|c| c.kind).collect::<Vec<_>>(),
        [
            ChangeKind::Modified,
            ChangeKind::Unchanged,
            ChangeKind::Removed,
            ChangeKind::Removed,
            ChangeKind::Added
        ]
    );
    assert_eq!(leaf_changes[1].path[0].old_occurrence, Some(1));
    assert_eq!(leaf_changes[1].path[0].new_occurrence, Some(0));
    let mut bad = old.clone();
    bad.root.children.pop();
    assert!(bad.compare(&new).is_err());
    assert!(
        old.compare(&fasta(">a\nAA\n", Mode::Structural, Aggregation::Flat))
            .is_err()
    );
}

#[test]
fn fasta_streaming_boundaries_and_errors() {
    let input = format!(
        ">abc some description\r\n{}\n>two\nTT",
        "ACTG".repeat(200_000)
    );
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        let expected = Fasta::from_bytes(&input)
            .with_algorithm(algorithm)
            .structural(Mode::Structural, Aggregation::Flat)
            .unwrap();
        for capacity in [1, 7, 64, 8192] {
            let reader = BufReader::with_capacity(capacity, Cursor::new(input.clone()));
            let actual = Fasta::from_reader(reader)
                .with_algorithm(algorithm)
                .structural(Mode::Structural, Aggregation::Flat)
                .unwrap();
            assert_eq!(expected, actual);
        }
    }
    for malformed in ["", "ACGT", ">\nAC", ">a\nA C", ">a\nA>G"] {
        assert!(
            Fasta::from_bytes(malformed)
                .structural(Mode::Structural, Aggregation::Flat)
                .is_err()
        );
    }
    assert!(
        Fasta::from_bytes([0x1f, 0x8b, 0, 0])
            .structural(Mode::Structural, Aggregation::Flat)
            .is_err()
    );
}

#[test]
fn json_hierarchy_order_and_types() {
    for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
        let digest = |input: &str| Json::from_bytes(input).structural(aggregation).unwrap();
        let old = digest(r#"{"experiment":{"seed":1,"name":"test"},"samples":[1,2]}"#);
        let same = digest(r#"{"samples":[1.0,2],"experiment":{"name":"test","seed":1e0}}"#);
        assert_eq!(old.root_digest, same.root_digest);
        let new = digest(r#"{"experiment":{"seed":2,"name":"test"},"samples":[2,1,3]}"#);
        assert_ne!(old.root_digest, new.root_digest);
        let changes = old.compare(&new).unwrap();
        assert!(changes.iter().any(|c| {
            c.kind == ChangeKind::Modified
                && c.path
                    .iter()
                    .map(|p| p.identity.as_str())
                    .eq(["experiment", "seed"])
        }));
        assert!(changes.iter().any(|c| {
            c.kind == ChangeKind::Added
                && c.path
                    .iter()
                    .map(|p| p.identity.as_str())
                    .eq(["samples", "2"])
        }));
        assert_ne!(digest("1").root_digest, digest("\"1\"").root_digest);
        assert_ne!(digest("[]").root_digest, digest("{}").root_digest);
    }
    for malformed in [r#"{"a":1,"\u0061":2}"#, "[1,]", "true false", ""] {
        assert!(
            Json::from_bytes(malformed)
                .structural(Aggregation::Flat)
                .is_err()
        );
    }
}

#[test]
fn raw_digest_is_byte_identity() {
    let bytes = b">a\nAA\n";
    assert_eq!(
        raw_digest(bytes.as_slice(), Algorithm::Blake3).unwrap(),
        blake3::hash(bytes).as_bytes()
    );
    assert_ne!(
        raw_digest(bytes.as_slice(), Algorithm::Blake3).unwrap(),
        fasta(">a\nAA\n", Mode::Structural, Aggregation::Flat).root_digest
    );
}

#[test]
fn structural_encoding_matches_independent_sha512_vector() {
    use std::fmt::Write as _;
    let manifest = Fasta::from_bytes(">a\nAA\n")
        .with_algorithm(Algorithm::SHA512)
        .structural(Mode::Structural, Aggregation::Flat)
        .unwrap();
    let mut hex = String::new();
    for byte in manifest.root_digest {
        write!(hex, "{byte:02x}").unwrap();
    }
    assert_eq!(
        hex,
        "9f63f1ab88690a23a7653549ec34601d46a49177d89e10554ac620b30267bdd46a5e5b4143ee2b394e4a731aac65a4792cc734bd64d7dc3f2068d90d5c9b8050"
    );
}

#[test]
fn gzip_structural_manifest_matches_plain_fasta() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let plain = Fasta::from_path(directory.join("ecoli-k12.fasta"))
        .structural(Mode::Structural, Aggregation::Merkle)
        .unwrap();
    let gzip = Fasta::from_path(directory.join("ecoli-k12.fasta.gz"))
        .structural(Mode::Structural, Aggregation::Merkle)
        .unwrap();
    assert_eq!(plain, gzip);
}

#[test]
fn json_disk_index_is_identical_to_memory_across_spill_boundaries() {
    let input = r#"{"z":[1,{"a":true,"b":null},[],["",{}]],"a":{"z":2,"a":1},"\u0000":"zero","é":"unicode"}"#;
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("input.json");
    std::fs::write(&path, input).unwrap();
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
            let expected = Json::from_bytes(input)
                .with_algorithm(algorithm)
                .structural(aggregation)
                .unwrap();
            for threshold in [0, 1, 3, 7, 15, usize::MAX] {
                let indexed = Json::from_path(&path)
                    .with_algorithm(algorithm)
                    .with_disk_index_threshold(threshold)
                    .structural_indexed(aggregation)
                    .unwrap();
                assert_eq!(indexed.is_disk_backed(), threshold < 15);
                assert_eq!(indexed.root_digest(), expected.root_digest);
                let mut manifest = Vec::new();
                indexed.write(&mut manifest).unwrap();
                assert_eq!(Manifest::read(manifest.as_slice()).unwrap(), expected);
                assert_eq!(indexed.into_manifest().unwrap(), expected);
            }
            let eager = Json::from_path(&path)
                .with_algorithm(algorithm)
                .with_disk_index_threshold(0)
                .structural(aggregation)
                .unwrap();
            assert_eq!(eager, expected);
            let digest = Json::from_path(&path)
                .with_algorithm(algorithm)
                .with_disk_index_threshold(0)
                .structural_digest(aggregation)
                .unwrap();
            assert_eq!(digest, expected.root_digest);
        }
    }
}

#[test]
fn json_index_threshold_only_applies_to_paths_including_gzip() {
    use std::io::Write as _;
    let input = b"[0,1,2]";
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("compressed.json");
    let mut gzip = flate2::write::GzEncoder::new(
        std::fs::File::create(&path).unwrap(),
        flate2::Compression::default(),
    );
    gzip.write_all(input).unwrap();
    gzip.finish().unwrap();
    let small = Json::from_path(&path)
        .with_disk_index_threshold(4)
        .structural_indexed(Aggregation::Merkle)
        .unwrap();
    assert!(!small.is_disk_backed());
    let large = Json::from_path(&path)
        .with_disk_index_threshold(3)
        .structural_indexed(Aggregation::Merkle)
        .unwrap();
    assert!(large.is_disk_backed());
    assert_eq!(small.root_digest(), large.root_digest());
    let bytes = Json::from_bytes(input)
        .with_disk_index_threshold(0)
        .structural_indexed(Aggregation::Merkle)
        .unwrap();
    let reader = Json::from_reader(Cursor::new(input))
        .with_disk_index_threshold(0)
        .structural_indexed(Aggregation::Merkle)
        .unwrap();
    assert!(!bytes.is_disk_backed());
    assert!(!reader.is_disk_backed());
    assert_eq!(large.root_digest(), bytes.root_digest());
    assert_eq!(large.root_digest(), reader.root_digest());
}

#[test]
fn json_disk_index_rejects_duplicate_keys_and_malformed_input_after_spill() {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("invalid.json");
    for invalid in [
        r#"{"a":1,"b":[2,3],"\u0061":4}"#,
        r#"{"a":[1,2,]}"#,
        "[1,2] null",
    ] {
        std::fs::write(&path, invalid).unwrap();
        assert!(matches!(
            Json::from_path(&path)
                .with_disk_index_threshold(2)
                .structural_indexed(Aggregation::Merkle),
            Err(fingerprint::json::JsonError::InvalidStructure(_))
        ));
    }
    std::fs::write(&path, "{\"a\":1}").unwrap();
    assert!(
        Json::from_path(&path)
            .with_disk_index_threshold(0)
            .structural_indexed(Aggregation::Merkle)
            .is_ok()
    );
}

#[test]
fn fasta_sequence_multiset_ignores_renaming_and_reordering() {
    let original = ">read_1 original description\nAC\nGT\n>read_2\nTTAA\n>read_3\nACGT\n";
    let renamed =
        ">different_2\r\nTTAA\r\n>different_3 other description\r\nACGT\r\n>different_1\nACGT";
    for algorithm in [Algorithm::Blake3, Algorithm::SHA512] {
        for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
            let old = Fasta::from_bytes(original)
                .with_algorithm(algorithm)
                .structural(Mode::SequenceMultiset, aggregation)
                .unwrap();
            let new = Fasta::from_reader(BufReader::with_capacity(1, Cursor::new(renamed)))
                .with_algorithm(algorithm)
                .structural(Mode::SequenceMultiset, aggregation)
                .unwrap();
            assert_eq!(old.root_digest, new.root_digest);
            assert_eq!(old.root.children[0].identity, "read_1");
            assert_eq!(new.root.children[0].identity, "different_2");
            let mut persisted = Vec::new();
            old.write(&mut persisted).unwrap();
            let restored = Manifest::read(persisted.as_slice()).unwrap();
            let changes = restored.compare(&new).unwrap();
            assert_eq!(changes.len(), 4);
            assert!(
                changes
                    .iter()
                    .all(|change| change.kind == ChangeKind::Unchanged)
            );
            assert!(changes.iter().any(|change| change.reordered));
            assert_eq!(changes[1].path[0].identity, changes[3].path[0].identity);
            assert_eq!(changes[1].path[0].old_occurrence, Some(0));
            assert_eq!(changes[3].path[0].old_occurrence, Some(1));
            let name_sensitive = Fasta::from_bytes(original)
                .with_algorithm(algorithm)
                .structural(Mode::OrderIndependent, aggregation)
                .unwrap();
            let renamed_sensitive = Fasta::from_bytes(renamed)
                .with_algorithm(algorithm)
                .structural(Mode::OrderIndependent, aggregation)
                .unwrap();
            assert_ne!(name_sensitive.root_digest, renamed_sensitive.root_digest);
            assert!(old.compare(&name_sensitive).is_err());
        }
    }
}

#[test]
fn fasta_sequence_multiset_detects_multiplicity_content_and_record_boundaries() {
    for aggregation in [Aggregation::Flat, Aggregation::Merkle] {
        let digest = |input: &str| fasta(input, Mode::SequenceMultiset, aggregation);
        let old = digest(">a\nAA\n>a\nAA\n>b\nCC\n");
        let lost_duplicate = digest(">x\nAA\n>y\nCC\n");
        let replacement = digest(">x\nAA\n>y\nCC\n>z\nGG\n");
        assert_ne!(old.root_digest, lost_duplicate.root_digest);
        assert_ne!(old.root_digest, replacement.root_digest);
        let lost = old.compare(&lost_duplicate).unwrap();
        assert_eq!(
            lost.iter()
                .filter(|change| change.kind == ChangeKind::Removed)
                .count(),
            1
        );
        let changed = old.compare(&replacement).unwrap();
        assert_eq!(
            changed
                .iter()
                .filter(|change| change.kind == ChangeKind::Removed)
                .count(),
            1
        );
        assert_eq!(
            changed
                .iter()
                .filter(|change| change.kind == ChangeKind::Added)
                .count(),
            1
        );
        assert_ne!(
            digest(">a\nA\n>b\nACC\n").root_digest,
            digest(">a\nAA\n>b\nCC\n").root_digest
        );
        assert_ne!(
            digest(">a\nAA\n").root_digest,
            digest(">a\naa\n").root_digest
        );
        assert_ne!(
            digest(">a\nAC\n").root_digest,
            digest(">a\nGT\n").root_digest
        );
        assert!(
            Fasta::from_bytes(">\nAA\n")
                .structural(Mode::SequenceMultiset, aggregation)
                .is_err()
        );
    }
}
