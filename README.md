# structural-fingerprint

**Structural fingerprints for viinovi.** Format-aware BLAKE3
fingerprints, Merkle manifests and change comparison for experiments and data.

## What it does

`structural-fingerprint` turns an artifact into a deterministic structural
manifest using native, streaming parsers and BLAKE3:

- **Format-aware fingerprints** for 31 formats, including FASTA, FASTQ, JSON,
  CSV/TSV, JSON Lines, TOML, YAML, XML/GraphML, Newick, BED/GFF3/GTF,
  VCF/BCF, SAM/BAM/CRAM, GenBank/EMBL, Matrix Market, NPY/NPZ,
  SQLite, TAR/ZIP, HDF5/NetCDF, Arrow and Parquet.
- **Equivalence modes**: format-defined ordering (`Mode::Structural`), and for
  record collections, order-independent fingerprints plus content multiset
  modes (`SequenceMultiset` for FASTA, `ReadMultiset` for FASTQ). JSON ignores
  object key order and insignificant whitespace while preserving array order.
- **Merkle manifests**: nested `Manifest` trees carrying a `Specification`,
  root digest and per-node identities, kinds, digests and children, with
  compressed binary Merkle tries for container aggregation.
- **Comparison**: `Manifest::compare` recursively classifies added, removed,
  modified and unchanged units, disambiguating repeated identities by
  occurrence and reporting record reordering.
- **Adaptive indexing**: path-based inputs stay in memory, then spill to a
  private temporary SQLite index at 50,000 structural nodes by default.
  `structural_indexed` exposes the index for streaming JSON manifests without
  materializing the whole tree.
- **Transparent gzip**: gzip inputs are detected by magic bytes and decoded
  automatically. `structural::raw_digest` hashes exact bytes, including any
  compression envelope.
- **Cooperative cancellation**: attach a thread-safe `CancellationToken` with
  `with_cancellation_token`; cancelled work returns an `io::Error` containing
  `Cancelled` and releases temporary files and indexes.

## Command line

Build the CLI with `cargo build --locked --release --bin structural-fingerprint`
or download a Linux archive from [Releases](https://github.com/john-eevee/structural-fingerprint/releases).
The binary is in `target/release` when built locally. Examples with the binary on your PATH:

```sh
structural-fingerprint digest --format fasta --mode order-independent reads.fa.gz
structural-fingerprint raw reads.fa.gz
printf '{"a":1}\n' | structural-fingerprint manifest --format json - > before.json
structural-fingerprint manifest -f json data.json > after.json
structural-fingerprint compare before.json after.json
```

Both digest commands print one lowercase BLAKE3 hex string. `raw` includes
compression bytes. `digest` and `manifest` accept the 31 formats listed by
`digest --help`, default to structural mode and decode gzip automatically.
Use `--reference-fasta reference.fa` for CRAM inputs requiring a reference.
Use `-` for standard input with `raw`, `digest` or `manifest`.

`compare` validates both manifests and requires matching specifications.
It prints a JSON array of changes including reordered records, with paths
and occurrence numbers for duplicates. Exit status is 0 for equality, 1
for differences and 2 for invalid usage, input or I/O errors. Comparison
loads both manifests into memory.

### Linux releases

Each `v<version>` tag matching the crate version runs CI and publishes a
Linux x86-64 archive with its SHA-256 checksum. Download the archive and
`SHA256SUMS` from the same release, then verify before extracting.

```sh
sha256sum --check SHA256SUMS
tar -xzf structural-fingerprint-v0.1.0-linux-x86_64.tar.gz
./structural-fingerprint-v0.1.0-linux-x86_64/structural-fingerprint --version
```

## Rust quick start

```rust
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{Format, Manifest, Mode};

let before = Document::from_bytes(Format::Fasta, ">a\nACGT\n>b\nTT\n")
    .with_mode(Mode::OrderIndependent)
    .structural()?;
let after = Document::from_bytes(Format::Fasta, ">b\nTG\n>a\nACGT\n")
    .with_mode(Mode::OrderIndependent)
    .structural()?;

let mut encoded = Vec::new();
before.write(&mut encoded)?;
let restored = Manifest::read(encoded.as_slice())?;
let changes = restored.compare(&after)?;
assert!(changes.iter().any(|c| c.reordered));

// Root fingerprint only, with adaptive disk indexing for path inputs.
let digest = Document::from_path(Format::Fastq, "reads.fastq.gz")
    .with_mode(Mode::ReadMultiset)
    .structural_digest()?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Inputs can come from `Document::from_path`, `Document::from_reader` or
`Document::from_bytes`. Tuning hooks include `with_disk_index_threshold`,
`with_workers`, FASTA `with_parallel_hashing`, `with_reference_fasta` for
CRAM files that need an external reference, and `with_cancellation_token` for
cooperative cancellation. `raw_digest_with_token` offers the same cancellation
control for raw byte hashing.

## Documentation

- [Structural fingerprints](docs/structural-fingerprints.md) — API guide,
  format equivalence rules, adaptive indexing, storage and benchmarks.
- [Fingerprint specification](docs/fingerprint-specification.md) — hashing
  families, all 31 format encodings and compatibility rules.
- [Fingerprint correctness proof](docs/fingerprint-proof.md) and
  [Lean verification](proofs/README.md) — equivalence, Merkle trie correctness,
  storage and execution invariance.
- [GRCh38 benchmark](docs/grch38-benchmark.md) — genome-scale FASTA
  measurement.

## Swift / C FFI

The crate also builds a static C ABI library and ships a header for Swift:

- Header: [`include/structural_fingerprint.h`](include/structural_fingerprint.h)
- Swift module map: [`include/module.modulemap`](include/module.modulemap)
- Static archive after `cargo build --release --lib`:
  `target/release/libstructural_fingerprint.a`

Add the archive to the Swift target and import the header through a bridging
header or add `include` to the header search path and `import
StructuralFingerprint`. The exported API fingerprints bytes or paths, returns a
32-byte digest, produces a streaming JSON manifest buffer, and exposes an
opaque cancellation token.

```swift
import Foundation
import StructuralFingerprint // or expose the header via a bridging header

let data = Data(">a\nACGT\n".utf8)
let options = SfOptions(
    format: Int32(SF_FORMAT_FASTA),
    mode: Int32(SF_MODE_STRUCTURAL),
    cancel_token: nil,
    reference_fasta: nil,
    reference_fasta_len: 0
)
var digest = [UInt8](repeating: 0, count: 32)
var error = [CChar](repeating: 0, count: 256)
let status = data.withUnsafeBytes { bytes in
    withUnsafePointer(to: options) { optionsPointer in
        digest.withUnsafeMutableBufferPointer { digestBuffer in
            error.withUnsafeMutableBufferPointer { errorBuffer in
                sf_fingerprint_bytes(
                    bytes.bindMemory(to: UInt8.self).baseAddress,
                    data.count,
                    optionsPointer,
                    digestBuffer.baseAddress,
                    errorBuffer.baseAddress,
                    errorBuffer.count
                )
            }
        }
    }
}
guard status == SF_STATUS_OK else {
    let message = error.withUnsafeBufferPointer { buffer in
        String(cString: buffer.baseAddress!)
    }
    fatalError("fingerprint failed (\(status)): \(message)")
}
```

For cancellation, create a token with `sf_cancel_token_new()`, pass its pointer
in `SfOptions.cancel_token`, call `sf_cancel_token_cancel(token)` from another
thread when needed, and release it with `sf_cancel_token_free(token)`. Manifest
buffers returned in `SfBuffer` must be released with `sf_buffer_free(buffer)`.

## Development

`mise` pins the toolchain and exposes the checks; plain `cargo build` and
`cargo test` work with Rust alone.

```sh
mise install
mise run setup   # validate hk.pkl and install Git hooks
mise run check   # fmt-check, clippy, test, unused dependencies
mise run ci      # check plus cargo-deny and cargo-audit
```

Benchmark examples live in `examples/`:

```sh
cargo build --release --example structural_benchmark
target/release/examples/structural_benchmark fasta tests/data/ecoli-k12.fasta
```

## Licence

Released under the Free Use, No Resale License (FUNR) v1.0. See
[`LICENSE`](LICENSE).
