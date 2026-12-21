#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
file=data/grch38/GCF_000001405.40_GRCh38.p14_genomic.fna.gz
if [[ ! -f "$file" ]]; then
    echo "Missing $file; run scripts/download-grch38.sh in the Conda environment first." >&2
    exit 1
fi
cargo build --release -p fingerprint --example structural_benchmark
for aggregation in flat merkle; do
    echo "GRCh38.p14 FASTA: $aggregation"
    cargo run --release -p fingerprint --example structural_benchmark -- fasta "$aggregation" "$file"
done
