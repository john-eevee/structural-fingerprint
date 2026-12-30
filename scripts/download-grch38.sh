#!/usr/bin/env bash
set -euo pipefail

# Run inside the viinovi-genome Conda environment.
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
dir="$root/data/grch38"
name=GCF_000001405.40_GRCh38.p14_genomic.fna.gz
base=https://ftp.ncbi.nlm.nih.gov/genomes/all/GCF/000/001/405/GCF_000001405.40_GRCh38.p14
mkdir -p "$dir"
cd "$dir"

if [[ -f "$name" && -f "$name.md5" ]]; then
    md5sum --check "$name.md5"
    echo "Already downloaded and verified: $dir/$name"
    exit 0
fi

# NCBI publishes checksums for the files in the assembly directory.
curl --fail --location --retry 4 --output md5checksums.txt.part "$base/md5checksums.txt"
awk -v name="./$name" '$2 == name { print $1 "  " substr(name, 3); found=1 } END { if (!found) exit 1 }' \
    md5checksums.txt.part > "$name.md5.part"
curl --fail --location --retry 4 --output "$name.part" "$base/$name"
expected=$(cut -d ' ' -f 1 "$name.md5.part")
actual=$(md5sum "$name.part")
if [[ "${actual%% *}" != "$expected" ]]; then
    echo "Checksum mismatch for $name" >&2
    exit 1
fi
mv "$name.part" "$name"
mv "$name.md5.part" "$name.md5"
mv md5checksums.txt.part md5checksums.txt
echo "Downloaded and verified: $dir/$name"
