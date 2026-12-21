# GRCh38 FASTA benchmark

Download the NCBI RefSeq GRCh38.p14 genomic FASTA (assembly
GCF_000001405.40) using a Conda environment. The compressed file and its
checksum are stored under the Git-ignored `data/grch38/` directory.
Allow about 1 GB for the download. The benchmark reads the gzip file directly.

```bash
conda env create -f scripts/genome-environment.yml
conda run -n stemma-genome bash scripts/download-grch38.sh
bash scripts/benchmark-grch38.sh
```

The downloader checks the file against NCBI's published MD5 checksum and
reuses a verified local copy on subsequent runs. The benchmark builds the
Rust example in release mode and reports elapsed structural fingerprinting
time and record count for flat and Merkle aggregation. Each run includes
gzip decompression and FASTA parsing. Results depend on hardware and filesystem
cache state.

Source: [NCBI RefSeq GRCh38.p14](https://www.ncbi.nlm.nih.gov/datasets/genome/GCF_000001405.40/).

## Local measurement

One release-mode run on the development machine produced 705 records in
11.08 seconds with flat aggregation and 11.09 seconds with Merkle aggregation.
These are single-run elapsed times, including decompression and parsing.

## Adaptive index comparison

Using the checksum-verified local GRCh38.p14 gzip archive, release-mode
order-independent fingerprints produced the following single-run measurements.
Wall time and peak RSS were collected with Python's `os.wait4`.

| Aggregation | Threshold | Index | Wall time | Peak RSS |
| --- | ---: | --- | ---: | ---: |
| Flat | 0 | SQLite | 10.881 s | 5,640 KiB |
| Merkle | 0 | SQLite | 10.858 s | 5,652 KiB |
| Flat | 50,000 | Memory | 10.875 s | 5,528 KiB |
| Merkle | 50,000 | Memory | 10.861 s | 5,476 KiB |

For each aggregation the disk and memory root digests matched. The default
threshold did not spill on this genome. These single runs do not establish
a meaningful speed difference.

## Structural comparison

The table above measures order-independent root generation only. A separate
structural-mode Merkle run generated and materialized two disk-backed manifests
from the same genome, then validated and compared them in memory.
Each generation took 10.858 s and 10.863 s respectively. Validation and
comparison took 1.451 ms for 705 records, with zero changes. Total wall time
was 21.725 s and peak RSS was 5,596 KiB. This measures an identical-input
comparison, so it does not characterize change detection workloads.

```bash
cargo run --release -p fingerprint --example structural_match_benchmark -- \
  data/grch38/GCF_000001405.40_GRCh38.p14_genomic.fna.gz \
  data/grch38/GCF_000001405.40_GRCh38.p14_genomic.fna.gz merkle 0
```

## Parallel BLAKE3 experiment

After batching FASTA sequence updates into 1 MiB chunks, a release-mode
forced-disk Merkle run took 9.047 s with serial hashing and 9.122 s with
four Rayon threads. Both produced the same root. Earlier unbatched serial
runs took about 10.86 s. Parallel runs with 1, 2, 4 and 8 threads ranged
from 8.93 to 9.13 s. These are single runs per configuration.

Parallel hashing is opt-in through `Fasta::with_parallel_hashing(true)`.
Set `RAYON_NUM_THREADS` to control the thread pool. The benchmark accepts
0 or 1 as the final FASTA argument.

```bash
RAYON_NUM_THREADS=4 cargo run --release -p fingerprint --example structural_benchmark -- \
  fasta merkle data/grch38/GCF_000001405.40_GRCh38.p14_genomic.fna.gz 0 1
```

To force disk indexing:

```bash
cargo run --release -p fingerprint --example structural_benchmark -- \
  fasta merkle data/grch38/GCF_000001405.40_GRCh38.p14_genomic.fna.gz 0
```
