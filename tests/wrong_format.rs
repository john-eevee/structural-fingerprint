//! Behavior when input bytes do not match the declared format.

use std::io;
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::Format;

fn fingerprint(format: Format, bytes: &[u8]) -> io::Result<Vec<u8>> {
    Document::from_bytes(format, bytes)
        .with_reference_fasta(include_bytes!("data/formats/reference.fa"))
        .structural_digest()
}

#[test]
fn mismatched_text_formats_are_rejected() {
    let cases: &[(Format, &[u8])] = &[
        (Format::Json, b">a\nACGT\n"),
        (Format::Fastq, b">a\nACGT\n"),
        (Format::Toml, b">a\nACGT\n"),
        (Format::Xml, b">a\nACGT\n"),
        (Format::Newick, b">a\nACGT\n"),
        (Format::MatrixMarket, b">a\nACGT\n"),
        (Format::Genbank, b">a\nACGT\n"),
        (Format::Embl, b">a\nACGT\n"),
        (Format::Vcf, b">a\nACGT\n"),
        (Format::Sam, b">a\nACGT\n"),
        (Format::Fasta, b"{\"a\":1}"),
        (Format::Fastq, b"{\"a\":1}"),
        (Format::Json, b"@a\nACGT\n+\nIIII\n"),
        (Format::Fasta, b"@a\nACGT\n+\nIIII\n"),
        (Format::Xml, b"a,b\n1,2\n"),
        (Format::Json, b"a,b\n1,2\n"),
        (Format::Toml, b"a,b\n1,2\n"),
        (Format::Fasta, b"a = 1\n"),
        (Format::Json, b"a = 1\n"),
        (Format::Xml, b"a = 1\n"),
        (Format::Json, b"<root><a>1</a></root>"),
        (Format::Fasta, b"<root><a>1</a></root>"),
        (Format::Json, b"a: 1\n"),
        (Format::Toml, b"a: 1\n"),
    ];
    for &(format, bytes) in cases {
        assert!(
            fingerprint(format, bytes).is_err(),
            "accepted {bytes:?} as {format:?}"
        );
    }
}

#[test]
fn mismatched_binary_formats_are_rejected() {
    let arrow: &[u8] = include_bytes!("data/formats/data.arrow");
    let parquet: &[u8] = include_bytes!("data/formats/data.parquet");
    let hdf5: &[u8] = include_bytes!("data/formats/data.h5");
    let netcdf: &[u8] = include_bytes!("data/formats/data.nc");
    let sqlite_header: &[u8] = b"SQLite format 3\0";
    let cases: &[(Format, &[u8])] = &[
        (Format::Fasta, arrow),
        (Format::Fastq, arrow),
        (Format::Json, arrow),
        (Format::Npy, arrow),
        (Format::Hdf5, arrow),
        (Format::Parquet, arrow),
        (Format::Sqlite, arrow),
        (Format::Arrow, parquet),
        (Format::Json, parquet),
        (Format::Hdf5, parquet),
        (Format::Netcdf, parquet),
        (Format::Tar, parquet),
        (Format::Zip, parquet),
        (Format::Json, hdf5),
        (Format::Arrow, hdf5),
        (Format::Parquet, hdf5),
        (Format::Sqlite, hdf5),
        (Format::Tar, hdf5),
        (Format::Zip, hdf5),
        (Format::Hdf5, netcdf),
        (Format::Json, netcdf),
        (Format::Arrow, netcdf),
        (Format::Fasta, sqlite_header),
        (Format::Json, sqlite_header),
        (Format::Hdf5, sqlite_header),
        (Format::Npy, sqlite_header),
    ];
    for &(format, bytes) in cases {
        assert!(
            fingerprint(format, bytes).is_err(),
            "accepted binary input as {format:?}"
        );
    }
}

#[test]
fn syntactically_overlapping_formats_are_accepted() {
    let cases: &[(Format, &[u8])] = &[
        // A single JSON value is also one JSON Lines record.
        (Format::JsonLines, b"{\"a\":1}"),
        // JSON is a subset of YAML, and TOML mappings are valid YAML.
        (Format::Yaml, b"{\"a\":1}"),
        (Format::Yaml, b"a = 1\n"),
        // Arbitrary one-column text is valid CSV/TSV input.
        (Format::Csv, b">a\nACGT\n"),
        (Format::Tsv, b">a\nACGT\n"),
        // The NetCDF reader accepts the HDF5 container fixture.
        (Format::Netcdf, include_bytes!("data/formats/data.h5")),
    ];
    for &(format, bytes) in cases {
        assert!(
            fingerprint(format, bytes).is_ok(),
            "rejected overlapping but valid input as {format:?}"
        );
    }
}

#[test]
fn wrong_format_paths_match_bytes_and_ignore_extensions() {
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = directory.path().join("mislabelled.json");
    std::fs::write(&path, b">a\nACGT\n").unwrap();

    let via_path = Document::from_path(Format::Json, &path).structural_digest();
    let via_bytes = Document::from_bytes(Format::Json, b">a\nACGT\n").structural_digest();
    assert!(via_path.is_err());
    assert!(via_bytes.is_err());

    // The explicit format argument, not the extension, selects the parser.
    let as_fasta_path = Document::from_path(Format::Fasta, &path)
        .structural_digest()
        .unwrap();
    let as_fasta_bytes = Document::from_bytes(Format::Fasta, b">a\nACGT\n")
        .structural_digest()
        .unwrap();
    assert_eq!(as_fasta_path, as_fasta_bytes);
}
