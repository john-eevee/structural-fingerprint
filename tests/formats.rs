//! Integration tests for format adapters.

use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{ChangeKind, Format, Manifest};

#[allow(clippy::unwrap_used)]
fn digest(format: Format, input: &[u8]) -> Vec<u8> {
    Document::from_bytes(format, input)
        .structural_digest()
        .unwrap()
}

#[test]
fn tables_preserve_cells_and_ignore_csv_quoting() {
    assert_eq!(
        digest(Format::Csv, b"a,b\n\"hello\",world\n"),
        digest(Format::Csv, b"a,b\r\nhello,world\r\n")
    );
    assert_ne!(
        digest(Format::Csv, b"a,b\nx,y"),
        digest(Format::Csv, b"a,b\ny,x")
    );
    assert_ne!(digest(Format::Csv, b"a\nb"), digest(Format::Tsv, b"a\nb"));
    assert!(
        Document::from_bytes(Format::Csv, b"a,b\nx")
            .structural()
            .is_err()
    );
}

#[test]
fn json_lines_validate_each_line_and_duplicate_keys() {
    assert_eq!(
        digest(Format::JsonLines, b"{\"a\":1,\"b\":2}\n"),
        digest(Format::JsonLines, b"{ \"b\":2, \"a\":1 }\r\n")
    );
    for invalid in [b"{\"a\":1,\"a\":2}\n".as_slice(), b"1,2\n", b"1\n\n"] {
        assert!(
            Document::from_bytes(Format::JsonLines, invalid)
                .structural()
                .is_err()
        );
    }
}

#[test]
fn toml_types_and_order() {
    assert_eq!(
        digest(Format::Toml, b"a=1\nb='x'"),
        digest(Format::Toml, b"b=\"x\"\na=1")
    );
    assert_ne!(digest(Format::Toml, b"a=1"), digest(Format::Toml, b"a=1.0"));
}

#[test]
fn annotation_and_manifest_roundtrip() {
    for (format, input) in [
        (Format::Bed, b"chr1\t1\t10\tname\n".as_slice()),
        (
            Format::Gff3,
            b"##gff-version 3\nchr1\tsrc\tgene\t1\t10\t.\t+\t.\tID=x\n",
        ),
        (
            Format::Gtf,
            b"chr1\tsrc\tgene\t1\t10\t.\t+\t.\tgene_id \"x\";\n",
        ),
    ] {
        let manifest = Document::from_bytes(format, input).structural().unwrap();
        let mut bytes = Vec::new();
        manifest.write(&mut bytes).unwrap();
        let restored = Manifest::read(bytes.as_slice()).unwrap();
        assert!(
            manifest
                .compare(&restored)
                .unwrap()
                .iter()
                .all(|change| change.kind == ChangeKind::Unchanged)
        );
    }
    assert!(
        Document::from_bytes(Format::Bed, b"chr1\t10\t1")
            .structural()
            .is_err()
    );
}

#[allow(clippy::unwrap_used)]
fn npy() -> Vec<u8> {
    let mut bytes = b"\x93NUMPY\x01\x00".to_vec();
    let header = b"{'descr': '<i2', 'fortran_order': False, 'shape': (2,), }\n";
    bytes.extend_from_slice(&u16::try_from(header.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(header);
    bytes.extend_from_slice(&[1, 0, 2, 0]);
    bytes
}

#[test]
fn numpy_validates_payload_and_archive() {
    let bytes = npy();
    let original = digest(Format::Npy, &bytes);
    let mut changed = bytes.clone();
    *changed.last_mut().unwrap() = 1;
    assert_ne!(original, digest(Format::Npy, &changed));
    assert!(
        Document::from_bytes(Format::Npy, &bytes[..bytes.len() - 1])
            .structural()
            .is_err()
    );
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    archive
        .start_file("a.npy", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut archive, &bytes).unwrap();
    let archive = archive.finish().unwrap().into_inner();
    assert_eq!(digest(Format::Npz, &archive).len(), 32);
}

#[test]
fn vcf_records_and_invalid_input() {
    let vcf = b"##fileformat=VCFv4.3\n#CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO\nchr1\t1\t.\tA\tC\t.\tPASS\t.\n";
    assert_eq!(digest(Format::Vcf, vcf).len(), 32);
    assert!(
        Document::from_bytes(Format::Vcf, b"invalid")
            .structural()
            .is_err()
    );
}

#[test]
fn real_binary_formats_and_roundtrips() {
    let fixtures = [
        (
            Format::Arrow,
            include_bytes!("data/formats/data.arrow").as_slice(),
        ),
        (
            Format::Parquet,
            include_bytes!("data/formats/data.parquet").as_slice(),
        ),
        (
            Format::Hdf5,
            include_bytes!("data/formats/data.h5").as_slice(),
        ),
        (
            Format::Netcdf,
            include_bytes!("data/formats/data.nc").as_slice(),
        ),
        (
            Format::Netcdf,
            include_bytes!("data/formats/data4.nc").as_slice(),
        ),
        (
            Format::Sam,
            include_bytes!("data/formats/sample.sam").as_slice(),
        ),
        (
            Format::Bam,
            include_bytes!("data/formats/sample.bam").as_slice(),
        ),
        (
            Format::Cram,
            include_bytes!("data/formats/sample.cram").as_slice(),
        ),
        (
            Format::Vcf,
            include_bytes!("data/formats/sample.vcf").as_slice(),
        ),
        (
            Format::Bcf,
            include_bytes!("data/formats/sample.bcf").as_slice(),
        ),
        (
            Format::Genbank,
            include_bytes!("data/formats/sample.gb").as_slice(),
        ),
        (
            Format::Embl,
            include_bytes!("data/formats/sample.embl").as_slice(),
        ),
    ];
    for (format, bytes) in fixtures {
        let manifest = Document::from_bytes(format, bytes)
            .with_reference_fasta(include_bytes!("data/formats/reference.fa"))
            .structural()
            .unwrap_or_else(|err| panic!("{format:?}: {err}"));
        let mut encoded = Vec::new();
        manifest.write(&mut encoded).unwrap();
        let restored = Manifest::read(encoded.as_slice()).unwrap();
        assert_eq!(manifest.root_digest, restored.root_digest, "{format:?}");
    }
}

#[test]
fn text_and_archive_formats() {
    let fixtures = [
        (Format::Yaml, b"a: 1\nb: [x, y]\n".as_slice()),
        (
            Format::Xml,
            b"<root a='1'><child>hello</child></root>".as_slice(),
        ),
        (
            Format::GraphMl,
            b"<graphml><graph id='g'/></graphml>".as_slice(),
        ),
        (Format::Newick, b"(a:1,b:2)root;".as_slice()),
        (
            Format::MatrixMarket,
            b"%%MatrixMarket matrix coordinate real general\n2 2 2\n1 1 1\n2 2 2\n".as_slice(),
        ),
    ];
    for (format, bytes) in fixtures {
        let manifest = Document::from_bytes(format, bytes)
            .structural()
            .unwrap_or_else(|err| panic!("{format:?}: {err}"));
        let mut encoded = Vec::new();
        manifest.write(&mut encoded).unwrap();
        assert!(Manifest::read(encoded.as_slice()).is_ok());
    }
    let mut connection = rusqlite::Connection::open_in_memory().unwrap();
    connection
        .execute_batch(
            "CREATE TABLE sample (id INTEGER, value TEXT); INSERT INTO sample VALUES (1, 'x');",
        )
        .unwrap();
    let data = connection.serialize(rusqlite::MAIN_DB).unwrap();
    assert_eq!(digest(Format::Sqlite, &data).len(), 32);
    let mut archive = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(3);
    header.set_mode(0o644);
    header.set_cksum();
    archive
        .append_data(&mut header, "a.txt", b"abc".as_slice())
        .unwrap();
    assert_eq!(
        digest(Format::Tar, &archive.into_inner().unwrap()).len(),
        32
    );
}

#[test]
fn normalized_annotations_and_indexing() {
    let first = b"chr1\tsrc\tgene\t1\t10\t.\t+\t.\tID=a;Name=hello%20world\n";
    let second = b"chr1\tsrc\tgene\t1\t10\t.\t+\t.\tName=hello world;ID=a\n";
    assert_eq!(digest(Format::Gff3, first), digest(Format::Gff3, second));
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/formats/data.arrow");
    let indexed = Document::from_path(Format::Arrow, path)
        .with_disk_index_threshold(0)
        .with_workers(2)
        .structural_indexed()
        .unwrap();
    assert!(indexed.is_disk_backed());
    assert_eq!(
        indexed.root_digest(),
        digest(Format::Arrow, include_bytes!("data/formats/data.arrow"))
    );
}

#[test]
fn invalid_structured_inputs_fail() {
    for (format, bytes) in [
        (
            Format::Gff3,
            b"chr1\ts\tgene\t1\t2\t.\t+\t.\tID=%xx".as_slice(),
        ),
        (
            Format::Gtf,
            b"chr1\ts\tgene\t1\t2\t.\t+\t.\tgene_id \"x".as_slice(),
        ),
        (Format::Xml, b"<root>".as_slice()),
        (Format::Newick, b"(a,b".as_slice()),
        (
            Format::MatrixMarket,
            b"%%MatrixMarket matrix coordinate real general\n1 1 1\n2 1 1\n".as_slice(),
        ),
        (Format::Hdf5, b"invalid".as_slice()),
        (Format::Netcdf, b"invalid".as_slice()),
        (Format::Arrow, b"invalid".as_slice()),
        (Format::Parquet, b"invalid".as_slice()),
        (Format::Bam, b"invalid".as_slice()),
        (Format::Cram, b"invalid".as_slice()),
    ] {
        assert!(
            Document::from_bytes(format, bytes).structural().is_err(),
            "{format:?}"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One fixture per supported adapter.
fn every_native_adapter_matches_fragmented_reader_and_disk_index() {
    use std::io::{BufReader, Cursor, Read, Write};
    struct Fragmented(Cursor<Vec<u8>>);
    impl Read for Fragmented {
        fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
            let count = output.len().min(3);
            self.0.read(&mut output[..count])
        }
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("payload.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"payload").unwrap();
    let zip = zip.finish().unwrap().into_inner();
    let mut tar = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(7);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, "payload.txt", b"payload".as_slice())
        .unwrap();
    let tar = tar.into_inner().unwrap();
    let mut connection = rusqlite::Connection::open_in_memory().unwrap();
    connection.execute_batch("CREATE TABLE sample (value); INSERT INTO sample VALUES (NULL), (1), (1.0), ('x'), (x'00'), (1);").unwrap();
    let database = connection.serialize(rusqlite::MAIN_DB).unwrap();
    let fixtures: [(Format, &[u8]); 32] = [
        (Format::Fasta, b">id\nACGT\n"),
        (Format::Fastq, b"@id\nACGT\n+\nIIII\n"),
        (Format::Json, b"{\"x\":1}"),
        (Format::Csv, b"a,b\n1,2\n3,4\n"),
        (Format::Tsv, b"a\tb\n1\t2\n"),
        (Format::JsonLines, b"{\"x\":1}\n[1,2]\n"),
        (
            Format::Toml,
            b"a=1\n[[items]]\nname='x'\n[[items]]\nname='y'\n",
        ),
        (Format::Yaml, b"anchor: &value [a, {b: 2}]\nalias: *value\n"),
        (Format::Bed, b"chr1\t1\t2\n"),
        (
            Format::Gff3,
            b"##gff-version 3\nchr1\ts\tgene\t1\t2\t.\t+\t.\tID=x\n##FASTA\n>chr1\nAC\n",
        ),
        (
            Format::Gtf,
            b"chr1\ts\tgene\t1\t2\t.\t+\t.\tgene_id \"x\";\n",
        ),
        (
            Format::Xml,
            b"<p:r xmlns:p='urn:example' p:a='1'>a&amp;b<![CDATA[c]]><child/></p:r>",
        ),
        (Format::GraphMl, b"<graphml><graph id='g'/></graphml>"),
        (Format::Newick, "('α':1,b:2)root;\n(c,d);".as_bytes()),
        (
            Format::MatrixMarket,
            b"%%MatrixMarket matrix coordinate integer general\n2 2 3\n2 2 2\n1 1 1\n1 1 1\n",
        ),
        (Format::Sqlite, &database),
        (Format::Tar, &tar),
        (Format::Zip, &zip),
        (Format::Npy, include_bytes!("data/formats/array.npy")),
        (Format::Npz, include_bytes!("data/formats/arrays.npz")),
        (Format::Arrow, include_bytes!("data/formats/data.arrow")),
        (Format::Parquet, include_bytes!("data/formats/data.parquet")),
        (Format::Hdf5, include_bytes!("data/formats/data.h5")),
        (Format::Netcdf, include_bytes!("data/formats/data.nc")),
        (Format::Netcdf, include_bytes!("data/formats/data4.nc")),
        (Format::Sam, include_bytes!("data/formats/sample.sam")),
        (Format::Bam, include_bytes!("data/formats/sample.bam")),
        (Format::Cram, include_bytes!("data/formats/sample.cram")),
        (Format::Vcf, include_bytes!("data/formats/sample.vcf")),
        (Format::Bcf, include_bytes!("data/formats/sample.bcf")),
        (Format::Genbank, include_bytes!("data/formats/sample.gb")),
        (Format::Embl, include_bytes!("data/formats/sample.embl")),
    ];
    let reference = include_bytes!("data/formats/reference.fa");
    for (format, bytes) in fixtures {
        let mut path = tempfile::NamedTempFile::new().unwrap();
        path.write_all(bytes).unwrap();
        let expected = Document::from_bytes(format, bytes)
            .with_reference_fasta(reference)
            .structural()
            .unwrap_or_else(|error| panic!("{format:?} bytes: {error}"));
        let reader = Document::from_reader(
            format,
            BufReader::with_capacity(1, Fragmented(Cursor::new(bytes.to_vec()))),
        )
        .with_reference_fasta(reference)
        .with_workers(2)
        .structural()
        .unwrap_or_else(|error| panic!("{format:?} reader: {error}"));
        assert_eq!(expected, reader, "{format:?} fragmented reader");
        let disk = Document::from_path(format, path.path())
            .with_reference_fasta(reference)
            .with_disk_index_threshold(0)
            .with_workers(2)
            .structural_indexed()
            .unwrap_or_else(|error| panic!("{format:?} disk: {error}"));
        assert!(disk.is_disk_backed(), "{format:?}");
        assert_eq!(
            expected.root_digest,
            disk.root_digest(),
            "{format:?} disk digest"
        );
        let mut encoded = Vec::new();
        disk.write(&mut encoded).unwrap();
        let restored = Manifest::read(encoded.as_slice())
            .unwrap_or_else(|error| panic!("{format:?} manifest: {error}"));
        assert_eq!(expected, restored, "{format:?} disk tree");
    }
}

#[test]
fn yaml_aliases_and_complex_keys_are_native_and_order_independent() {
    let first = b"a: &item [1, 2]\nb: *item\n? [x, y]\n: !custom true\n";
    let second = b"? [x, y]\n: !custom true\nb: [1, 2]\na: [1, 2]\n";
    assert_eq!(digest(Format::Yaml, first), digest(Format::Yaml, second));
    for invalid in [
        b"a: 1\na: 2\n".as_slice(),
        b"a: &a [*a]\n",
        b"a: *missing\n",
        b"---\na\n---\nb\n",
        b"a: !!seq 1\n",
    ] {
        assert!(
            Document::from_bytes(Format::Yaml, invalid)
                .structural_digest()
                .is_err(),
            "{invalid:?}"
        );
    }
}

#[test]
fn toml_statement_parsing_preserves_table_semantics() {
    let first = b"title = \"hello\"\n[project]\nname = 'viinovi'\n[project.details]\nitems = [\n  1, # comment\n  2,\n]\n[[project.records]]\nname='a'\n[[project.records]]\nname='b'\n";
    let second = b"title='hello'\n[project]\nname='viinovi'\ndetails.items=[1,2]\n[[project.records]]\nname='a'\n[[project.records]]\nname='b'\n";
    assert_eq!(digest(Format::Toml, first), digest(Format::Toml, second));
    assert_eq!(
        digest(Format::Toml, b"a.b=1\n[a.c]\nd=2\n"),
        digest(Format::Toml, b"[a]\nb=1\n[a.c]\nd=2\n")
    );
    assert_eq!(
        digest(Format::Toml, b"s=\"\"\"\nhello\nworld\"\"\"\n"),
        digest(Format::Toml, b"s=\"hello\\nworld\"\n")
    );
    for invalid in [
        b"a=1\na=2\n".as_slice(),
        b"a.b=1\n[a]\n",
        b"[a]\n[a]\n",
        b"a={b=1}\n[a]\n",
        b"a=1\n[a]\n",
        b"a=[1,\n",
        b"[a.b]\n[a]\nb.c=1\n",
    ] {
        assert!(
            Document::from_bytes(Format::Toml, invalid)
                .structural_digest()
                .is_err(),
            "{invalid:?}"
        );
    }
}

#[test]
fn native_multisets_preserve_duplicates_and_ignore_input_order() {
    let original =
        b"%%MatrixMarket matrix coordinate integer general\n2 2 3\n1 1 1\n2 2 2\n1 1 1\n";
    let reordered =
        b"%%MatrixMarket matrix coordinate integer general\n2 2 3\n2 2 2\n1 1 1\n1 1 1\n";
    let fewer = b"%%MatrixMarket matrix coordinate integer general\n2 2 2\n2 2 2\n1 1 1\n";
    assert_eq!(
        digest(Format::MatrixMarket, original),
        digest(Format::MatrixMarket, reordered)
    );
    assert_ne!(
        digest(Format::MatrixMarket, original),
        digest(Format::MatrixMarket, fewer)
    );
    let sqlite = |values: &str| {
        let mut connection = rusqlite::Connection::open_in_memory().unwrap();
        connection
            .execute_batch(&format!(
                "CREATE TABLE t (x); INSERT INTO t VALUES {values};"
            ))
            .unwrap();
        digest(
            Format::Sqlite,
            &connection.serialize(rusqlite::MAIN_DB).unwrap(),
        )
    };
    assert_eq!(sqlite("(1),(1.0),('1'),(1)"), sqlite("('1'),(1),(1),(1.0)"));
    assert_ne!(sqlite("(1),(1.0),('1'),(1)"), sqlite("(1),(1.0),('1')"));
    assert_ne!(sqlite("(1)"), sqlite("(1.0)"));
}

#[test]
fn xml_native_namespaces_and_text_match_and_invalid_inputs_fail() {
    let first = b"<p:r xmlns:p='urn:foo&amp;bar' p:a='x&#x9;y'>a&amp;b<![CDATA[c]]><!--ignored--><p:x/></p:r>";
    let second = b"<q:r xmlns:q='urn:foo&#38;bar' q:a='x&#9;y'>a&#38;bc<q:x></q:x></q:r>";
    assert_eq!(digest(Format::Xml, first), digest(Format::Xml, second));
    for invalid in [
        b"<1root/>".as_slice(),
        b"<root a='<'/>",
        b"<root>\x01</root>",
        b"<root>&#0;</root>",
        b"<root/><other/>",
        b"<p:root/>",
        b"<a xmlns:p='urn:x' xmlns:q='urn:x' p:b='1' q:b='2'/>",
    ] {
        assert!(
            Document::from_bytes(Format::Xml, invalid)
                .structural_digest()
                .is_err(),
            "{invalid:?}"
        );
    }
}

#[test]
fn yaml_streaming_decodes_utf16_and_utf8_boms() {
    let yaml = "name: 😺\nvalues: [1, 2]\n";
    let mut little = vec![0xff, 0xfe];
    let mut big = vec![0xfe, 0xff];
    for unit in yaml.encode_utf16() {
        little.extend_from_slice(&unit.to_le_bytes());
        big.extend_from_slice(&unit.to_be_bytes());
    }
    let mut utf8 = vec![0xef, 0xbb, 0xbf];
    utf8.extend_from_slice(yaml.as_bytes());
    let expected = digest(Format::Yaml, yaml.as_bytes());
    for input in [little, big, utf8] {
        assert_eq!(expected, digest(Format::Yaml, &input));
    }
}

#[test]
fn arrow_rows_have_native_identity_across_batch_boundaries() {
    use arrow_array::{
        Int64Array, RecordBatch, StringArray, builder::StringDictionaryBuilder, types::Int8Type,
    };
    use std::sync::Arc;
    let mut dictionary = StringDictionaryBuilder::<Int8Type>::new();
    dictionary.append("x").unwrap();
    dictionary.append("y").unwrap();
    dictionary.append("x").unwrap();
    let batch = RecordBatch::try_from_iter([
        (
            "number",
            Arc::new(Int64Array::from(vec![Some(i64::MAX), None, Some(i64::MIN)]))
                as arrow_array::ArrayRef,
        ),
        (
            "text",
            Arc::new(StringArray::from(vec![Some(""), None, Some("hello")]))
                as arrow_array::ArrayRef,
        ),
        (
            "dictionary",
            Arc::new(dictionary.finish()) as arrow_array::ArrayRef,
        ),
    ])
    .unwrap();
    let stream = |batches: &[RecordBatch]| {
        let mut output = Vec::new();
        {
            let mut writer =
                arrow_ipc::writer::StreamWriter::try_new(&mut output, &batch.schema()).unwrap();
            for batch in batches {
                writer.write(batch).unwrap();
            }
            writer.finish().unwrap();
        }
        output
    };
    let one = stream(std::slice::from_ref(&batch));
    let split = stream(&[batch.slice(0, 1), batch.slice(1, 2)]);
    assert_eq!(digest(Format::Arrow, &one), digest(Format::Arrow, &split));
    let mut file = Vec::new();
    {
        let mut writer =
            arrow_ipc::writer::FileWriter::try_new(&mut file, &batch.schema()).unwrap();
        writer.write(&batch).unwrap();
        writer.finish().unwrap();
    }
    assert_eq!(digest(Format::Arrow, &one), digest(Format::Arrow, &file));
}
