# structural-fingerprint

**A stemma for computational artifacts.** Structural, format-aware BLAKE3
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

## Quick start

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
