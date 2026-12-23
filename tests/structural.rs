//! Structural fingerprint acceptance tests.

use std::io::{BufReader, Cursor, Write};
use std::path::{Path, PathBuf};
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{
    ChangeKind, Format, IndexedManifest, Manifest, Mode, raw_digest,
};

const FASTA_MODES: [Mode; 3] = [
    Mode::Structural,
    Mode::OrderIndependent,
    Mode::SequenceMultiset,
];

fn document(format: Format, input: &str) -> Document {
    Document::from_bytes(format, input)
}

#[allow(clippy::unwrap_used)]
fn fasta(input: &str, mode: Mode) -> Manifest {
    document(Format::Fasta, input)
        .with_mode(mode)
        .structural()
        .unwrap()
}

#[allow(clippy::unwrap_used)]
fn temp_file(name: &str, contents: impl AsRef<[u8]>) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join(name);
    std::fs::write(&path, contents).unwrap();
    (directory, path)
}

#[allow(clippy::unwrap_used)]
fn temp_gzip(name: &str, contents: &str) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join(name);
    let mut gzip = flate2::write::GzEncoder::new(
        std::fs::File::create(&path).unwrap(),
        flate2::Compression::default(),
    );
    gzip.write_all(contents.as_bytes()).unwrap();
    gzip.finish().unwrap();
    (directory, path)
}

#[allow(clippy::unwrap_used)]
fn assert_indexed_matches(indexed: IndexedManifest, expected: &Manifest) {
    assert_eq!(indexed.root_digest(), expected.root_digest);
    let mut output = Vec::new();
    indexed.write(&mut output).unwrap();
    assert_eq!(&Manifest::read(output.as_slice()).unwrap(), expected);
    assert_eq!(&indexed.into_manifest().unwrap(), expected);
}

#[allow(clippy::unwrap_used)]
fn indexed_path(format: Format, path: &Path, mode: Mode, threshold: usize) -> IndexedManifest {
    Document::from_path(format, path)
        .with_disk_index_threshold(threshold)
        .with_mode(mode)
        .structural_indexed()
        .unwrap()
}

#[test]
fn fasta_order_wrapping_and_multiplicity() {
    let first = ">a detail\nAC\nGT\n>b\nTT\n>a detail\nACGT\n";
    let second = ">b\r\nTT\r\n>a detail\r\nACGT\r\n>a detail\nACGT";
    let old = fasta(first, Mode::OrderIndependent);
    let new = fasta(second, Mode::OrderIndependent);
    assert_eq!(old.root_digest, new.root_digest);
    assert_ne!(
        old.root_digest,
        fasta(">a detail\nACGT\n>b\nTT\n", Mode::OrderIndependent).root_digest
    );
    assert_ne!(
        fasta(first, Mode::Structural).root_digest,
        fasta(second, Mode::Structural).root_digest
    );
    let changes = old.compare(&new).unwrap();
    assert!(changes.iter().all(|c| c.kind == ChangeKind::Unchanged));
    assert!(changes.iter().any(|c| c.reordered));
    assert_eq!(old.root.children.len(), 3);
}

#[test]
fn fasta_disk_index_matches_memory_across_modes_and_thresholds() {
    let input = ">a description\r\nAC\r\nGT\r\n>b\nTT\n>a description\nACGT";
    let (_directory, path) = temp_gzip("input.fasta.gz", input);
    for mode in FASTA_MODES {
        let expected = document(Format::Fasta, input)
            .with_mode(mode)
            .structural()
            .unwrap();
        for threshold in [0, 1, 2, 3, 4, usize::MAX] {
            let indexed = indexed_path(Format::Fasta, &path, mode, threshold);
            assert_eq!(indexed.is_disk_backed(), threshold < 4);
            assert_indexed_matches(indexed, &expected);
        }
        assert_eq!(
            Document::from_path(Format::Fasta, &path)
                .with_disk_index_threshold(0)
                .with_mode(mode)
                .structural_digest()
                .unwrap(),
            expected.root_digest
        );
    }
    for document in [
        Document::from_bytes(Format::Fasta, input),
        Document::from_reader(Format::Fasta, Cursor::new(input)),
    ] {
        assert!(
            !document
                .with_disk_index_threshold(0)
                .with_mode(Mode::Structural)
                .structural_indexed()
                .unwrap()
                .is_disk_backed()
        );
    }
}

#[test]
fn fasta_disk_index_rejects_invalid_input_after_spill() {
    let (_directory, path) = temp_file("invalid.fasta", ">a\nAC\n>b\nTT\n>bad\nA C\n");
    assert!(
        Document::from_path(Format::Fasta, path)
            .with_disk_index_threshold(1)
            .with_mode(Mode::Structural)
            .structural_digest()
            .is_err()
    );
    assert!(
        document(Format::Fasta, ">a\nAC\n")
            .with_mode(Mode::ReadMultiset)
            .structural_digest()
            .is_err()
    );
}

#[test]
fn parallel_fasta_hashing_preserves_fingerprints() {
    let input = format!(">long\n{}\n>short\nACGT\n", "ACGT".repeat(600_001));
    for mode in FASTA_MODES {
        let digest = |parallel| {
            document(Format::Fasta, &input)
                .with_parallel_hashing(parallel)
                .with_mode(mode)
                .structural_digest()
                .unwrap()
        };
        assert_eq!(digest(false), digest(true));
    }
}

#[test]
fn shared_batches_preserve_order_and_errors_across_formats() {
    use std::fmt::Write as _;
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
    let (_directory, fasta_path) = temp_file("input.fasta", &genome_text);
    let (_reads_directory, fastq_path) = temp_file("input.fastq", &reads_text);
    let (_json_directory, json_path) = temp_file("input.json", &json);
    let case = |format, path: &Path, input: &str, mode: Mode| {
        for workers in [0, 2, 4] {
            let indexed = Document::from_path(format, path)
                .with_workers(workers)
                .with_disk_index_threshold(0)
                .with_mode(mode)
                .structural_indexed()
                .unwrap();
            assert!(indexed.is_disk_backed());
            assert_eq!(
                indexed.into_manifest().unwrap(),
                document(format, input)
                    .with_mode(mode)
                    .structural()
                    .unwrap()
            );
        }
    };
    case(Format::Fasta, &fasta_path, &genome_text, Mode::Structural);
    case(Format::Fastq, &fastq_path, &reads_text, Mode::ReadMultiset);
    case(Format::Json, &json_path, &json, Mode::Structural);
    let duplicate = format!(
        "{{{},\"k0\":1}}",
        (0..300)
            .map(|i| format!("\"k{i}\":{i}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let (_duplicate_directory, duplicate_path) = temp_file("duplicate.json", duplicate);
    assert!(
        Document::from_path(Format::Json, duplicate_path)
            .with_workers(4)
            .with_disk_index_threshold(0)
            .structural_digest()
            .is_err()
    );
}

#[test]
fn duplicate_ids_match_equal_content_before_modified_records() {
    let old = fasta(">a\nAA\n>a\nCC\n>a\nGG\n>b\nTT\n", Mode::Structural);
    let new = fasta(">a\nCC\n>a\nAT\n>c\nAC\n", Mode::Structural);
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
        old.compare(&fasta(">a\nAA\n", Mode::OrderIndependent))
            .is_err()
    );
}

#[test]
fn fasta_streaming_boundaries_and_errors() {
    let input = format!(
        ">abc some description\r\n{}\n>two\nTT",
        "ACTG".repeat(200_000)
    );
    let expected = document(Format::Fasta, &input)
        .with_mode(Mode::Structural)
        .structural()
        .unwrap();
    for capacity in [1, 7, 64, 8192] {
        let reader = BufReader::with_capacity(capacity, Cursor::new(input.clone()));
        let actual = Document::from_reader(Format::Fasta, reader)
            .with_mode(Mode::Structural)
            .structural()
            .unwrap();
        assert_eq!(expected, actual);
    }
    for malformed in ["", "ACGT", ">\nAC", ">a\nA C", ">a\nA>G"] {
        assert!(
            document(Format::Fasta, malformed)
                .with_mode(Mode::Structural)
                .structural()
                .is_err()
        );
    }
    assert!(
        Document::from_bytes(Format::Fasta, [0x1f, 0x8b, 0, 0])
            .with_mode(Mode::Structural)
            .structural()
            .is_err()
    );
}

#[test]
fn json_hierarchy_order_and_types() {
    let digest = |input: &str| document(Format::Json, input).structural().unwrap();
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
    for malformed in [r#"{"a":1,"\u0061":2}"#, "[1,]", "true false", ""] {
        assert!(document(Format::Json, malformed).structural().is_err());
    }
}

#[test]
fn raw_digest_is_byte_identity() {
    let bytes = b">a\nAA\n";
    assert_eq!(
        raw_digest(bytes.as_slice()).unwrap(),
        blake3::hash(bytes).as_bytes()
    );
    assert_ne!(
        raw_digest(bytes.as_slice()).unwrap(),
        fasta(">a\nAA\n", Mode::Structural).root_digest
    );
}

#[test]
fn structural_encoding_matches_independent_blake3_vector() {
    use std::fmt::Write as _;
    let manifest = document(Format::Fasta, ">a\nAA\n")
        .with_mode(Mode::Structural)
        .structural()
        .unwrap();
    let mut hex = String::new();
    for byte in manifest.root_digest {
        write!(hex, "{byte:02x}").unwrap();
    }
    assert_eq!(
        hex,
        "10beb03ff99cc3b8f024b3509ef09ed44f44062e6980cacc1e5457d0b0f1b556"
    );
}

#[test]
fn gzip_structural_manifest_matches_plain_fasta() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let manifest = |name: &str| {
        Document::from_path(Format::Fasta, directory.join(name))
            .with_mode(Mode::Structural)
            .structural()
            .unwrap()
    };
    assert_eq!(manifest("ecoli-k12.fasta"), manifest("ecoli-k12.fasta.gz"));
}

#[test]
fn json_disk_index_is_identical_to_memory_across_spill_boundaries() {
    let input = r#"{"z":[1,{"a":true,"b":null},[],["",{}]],"a":{"z":2,"a":1},"\u0000":"zero","é":"unicode"}"#;
    let (_directory, path) = temp_file("input.json", input);
    let expected = document(Format::Json, input).structural().unwrap();
    for threshold in [0, 1, 3, 7, 15, usize::MAX] {
        let indexed = indexed_path(Format::Json, &path, Mode::Structural, threshold);
        assert_eq!(indexed.is_disk_backed(), threshold < 15);
        assert_indexed_matches(indexed, &expected);
    }
    let eager = Document::from_path(Format::Json, &path)
        .with_disk_index_threshold(0)
        .structural()
        .unwrap();
    assert_eq!(eager, expected);
    let digest = Document::from_path(Format::Json, &path)
        .with_disk_index_threshold(0)
        .structural_digest()
        .unwrap();
    assert_eq!(digest, expected.root_digest);
}

#[test]
fn json_index_threshold_only_applies_to_paths_including_gzip() {
    let input = "[0,1,2]";
    let (_directory, path) = temp_gzip("compressed.json", input);
    let small = Document::from_path(Format::Json, &path)
        .with_disk_index_threshold(4)
        .structural_indexed()
        .unwrap();
    assert!(!small.is_disk_backed());
    let large = Document::from_path(Format::Json, &path)
        .with_disk_index_threshold(3)
        .structural_indexed()
        .unwrap();
    assert!(large.is_disk_backed());
    assert_eq!(small.root_digest(), large.root_digest());
    let bytes = document(Format::Json, input)
        .with_disk_index_threshold(0)
        .structural_indexed()
        .unwrap();
    let reader = Document::from_reader(Format::Json, Cursor::new(input))
        .with_disk_index_threshold(0)
        .structural_indexed()
        .unwrap();
    assert!(!bytes.is_disk_backed());
    assert!(!reader.is_disk_backed());
    assert_eq!(large.root_digest(), bytes.root_digest());
    assert_eq!(large.root_digest(), reader.root_digest());
}

#[test]
fn json_disk_index_rejects_duplicate_keys_and_malformed_input_after_spill() {
    let (_directory, path) = temp_file("invalid.json", "");
    for invalid in [
        r#"{"a":1,"b":[2,3],"\u0061":4}"#,
        r#"{"a":[1,2,]}"#,
        "[1,2] null",
    ] {
        std::fs::write(&path, invalid).unwrap();
        assert!(matches!(
            Document::from_path(Format::Json, &path)
                .with_disk_index_threshold(2)
                .structural_indexed(),
            Err(ref error) if error.kind() == std::io::ErrorKind::InvalidData
        ));
    }
    std::fs::write(&path, "{\"a\":1}").unwrap();
    assert!(
        Document::from_path(Format::Json, &path)
            .with_disk_index_threshold(0)
            .structural_indexed()
            .is_ok()
    );
}

#[test]
fn fasta_sequence_multiset_ignores_renaming_and_reordering() {
    let original = ">read_1 original description\nAC\nGT\n>read_2\nTTAA\n>read_3\nACGT\n";
    let renamed =
        ">different_2\r\nTTAA\r\n>different_3 other description\r\nACGT\r\n>different_1\nACGT";
    let old = document(Format::Fasta, original)
        .with_mode(Mode::SequenceMultiset)
        .structural()
        .unwrap();
    let new = Document::from_reader(
        Format::Fasta,
        BufReader::with_capacity(1, Cursor::new(renamed)),
    )
    .with_mode(Mode::SequenceMultiset)
    .structural()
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
    let name_sensitive = document(Format::Fasta, original)
        .with_mode(Mode::OrderIndependent)
        .structural()
        .unwrap();
    let renamed_sensitive = document(Format::Fasta, renamed)
        .with_mode(Mode::OrderIndependent)
        .structural()
        .unwrap();
    assert_ne!(name_sensitive.root_digest, renamed_sensitive.root_digest);
    assert!(old.compare(&name_sensitive).is_err());
}

#[test]
fn fasta_sequence_multiset_detects_multiplicity_content_and_record_boundaries() {
    let digest = |input: &str| fasta(input, Mode::SequenceMultiset);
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
        document(Format::Fasta, ">\nAA\n")
            .with_mode(Mode::SequenceMultiset)
            .structural()
            .is_err()
    );
}
