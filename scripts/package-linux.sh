#!/usr/bin/env bash
# Package the locked CLI for the native Linux runner.
set -euo pipefail
cd "$(dirname "$0")/.."

tag=${1:?expected a release tag}
version=$(cargo metadata --locked --no-deps --format-version 1 |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["packages"][0]["version"])')
if [[ "$tag" != "v$version" || $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
  echo "Expected tag v$version and Linux x86_64" >&2
  exit 1
fi

name="structural-fingerprint-$tag-linux-x86_64"
cargo build --locked --release --bin structural-fingerprint
mkdir -p "dist/$name"
install -m 755 "${CARGO_TARGET_DIR:-target}/release/structural-fingerprint" "dist/$name/"
cp LICENSE README.md "dist/$name/"

cd dist
tar -czf "$name.tar.gz" "$name"
sha256sum "$name.tar.gz" > SHA256SUMS
sha256sum --check SHA256SUMS
tar -xzf "$name.tar.gz"
test "$("./$name/structural-fingerprint" --version)" = "structural-fingerprint $version"
printf '>a\nAA\n' | "./$name/structural-fingerprint" digest -f fasta - |
  grep -Ex '[a-f0-9]{64}'
