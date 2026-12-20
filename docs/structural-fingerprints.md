# Structural fingerprints (version 2)

The `fingerprint` crate exposes versioned structural manifests for FASTA and
JSON. Use `Fasta::structural` and `Json::structural` with either BLAKE3
(default) or SHA-512 and with flat or Merkle trie aggregation. The existing
`digest` methods retain their previous byte normalization and canonicalization
behavior. `structural::raw_digest` hashes the exact bytes supplied, including
any gzip envelope. Structural inputs use the existing transparent gzip reader.

```rust
use fingerprint::fasta::Fasta;
use fingerprint::structural::{Aggregation, Manifest, Mode};

let before = Fasta::from_bytes(">a\nACGT\n>b\nTT\n")
    .structural(Mode::OrderIndependent, Aggregation::Merkle)?;
let after = Fasta::from_bytes(">b\nTG\n>a\nACGT\n")
    .structural(Mode::OrderIndependent, Aggregation::Merkle)?;
let mut encoded = Vec::new();
before.write(&mut encoded)?;
let restored = Manifest::read(encoded.as_slice())?;
let changes = restored.compare(&after)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Equivalence rules

| Format | Structural mode | Order-independent mode | Sequence multiset mode |
| --- | --- | --- | --- |
| FASTA | Record order matters. Sequence wrapping and CR/LF bytes are ignored. | Same rules, with record order ignored. | Compare exact sequences regardless of header or record order. Preserve the number of occurrences of each sequence. |
| JSON | Object order and insignificant whitespace are ignored. Array order matters. | Unsupported. | Unsupported. |

A FASTA record's identity is the first ASCII-whitespace-delimited token of
its UTF-8 header. In structural and order-independent modes, its content
digest covers the full header (excluding `>` and its LF or CRLF terminator)
and the sequence. Case, header descriptions and sequence characters are
significant in those modes. Sequence lines may contain ASCII
letters, `*`, `-`, `.`, and `?`; CR and LF are ignored in sequence data.
Blank lines and empty sequences are accepted. Missing headers, empty IDs,
invalid UTF-8 headers, control characters in headers (except tab), and
unsupported sequence bytes are errors. Legacy FASTA normalization flags must
be empty for structural mode. The parser buffers a header, streams sequence
chunks, and retains only the record ID and digest once a record is finished.

### Comparing reads independently of their names

`Mode::SequenceMultiset` compares exact sequence content regardless of
record names, descriptions, wrapping or order. Each sequence has an
independent record digest, so repeated sequences contribute their full
multiplicity and distinct record boundaries remain significant. Sequence
case and characters remain significant. Reverse complements have distinct
fingerprints unless their sequence strings are identical.
Headers are still validated as FASTA and their IDs remain visible in the
manifest as informational labels. The sequence multiset fingerprint does
not authenticate those labels.

```rust
use fingerprint::fasta::Fasta;
use fingerprint::structural::{Aggregation, Mode};

let first = Fasta::from_bytes(">read1\nACGT\n>read2\nTTAA\n>read3\nACGT\n")
    .structural(Mode::SequenceMultiset, Aggregation::Merkle)?;
let second = Fasta::from_bytes(">renamed2\nTTAA\n>renamed3\nACGT\n>renamed1\nACGT\n")
    .structural(Mode::SequenceMultiset, Aggregation::Merkle)?;
assert_eq!(first.root_digest, second.root_digest);
# Ok::<(), Box<dyn std::error::Error>>(())
```

A changed sequence appears as a removed sequence and an added sequence,
while missing or extra duplicate occurrences appear as removals or additions.
Comparison paths use the lowercase hexadecimal record digest as the sequence
identity and count occurrences of that identity independently of the read
names. Reordering may still be reported as informational evidence.

### JSON structural equivalence

JSON preserves decoded string values, type distinctions, array indices and
object keys. Object keys are sorted for the manifest. Aggregation orders
entries by digest or trie routing hash, depending on the selected method.
Duplicate decoded keys are rejected. Numbers follow the existing serde JSON parser and RFC 8785 canonical numeric encoding
(binary64 precision). Numerically equivalent representations such as `1`
and `1.0` match. Decimal precision beyond binary64 is outside the guarantees
of this specification. Use exact byte fingerprints where decimal spelling or
precision matters. The parser rejects malformed documents and trailing data,
and retains serde_json's default nesting limit. A visitor hashes each scalar
as it is read and indexes child fingerprints. Individual strings and keys can
still require memory proportional to their size.

No domain-specific semantic equivalence mode is defined in version 2. It
would require a separate specification with explicitly defined equivalence
rules and a distinct fingerprint identity. Neither format infers scientific
validity or biological equivalence.

## Encoding and aggregation

`H` is the selected hash algorithm. All framed hashes start with the ASCII
bytes `stemma-structural-v2\0` (with a literal NUL), followed by the tag and
fields. Each tag or field is encoded as an unsigned 64-bit big-endian byte
length followed by its bytes. Tags are `fasta`, `record`, `object`, `array`,
`string`, `number`, `boolean`, `null`, `entry`, `flat`, `trie-identity`,
`trie-position`, `trie-empty`, `trie-leaf`, `trie-branch`, and `artifact`.

- Scalar hashes use their type tag and decoded UTF-8 string, canonical number
  bytes, or a single boolean byte (0 or 1). Null has no fields.
- A record hash frames the header bytes and the sequence hash as two fields.
  In sequence multiset mode, it frames only the sequence hash. The sequence
  hash streams the literal domain prefix
  `stemma-structural-v2\0fasta-sequence\0` followed by normalized sequence bytes.
- An entry hash frames the UTF-8 identity and child digest. In sequence
  multiset mode the identity field instead contains the binary record digest.
  Flat aggregation sorts entry hashes lexicographically for JSON objects and unordered FASTA,
  preserves entry order otherwise, and frames those hashes under `flat`.
- Merkle aggregation uses a compressed binary trie. Route each entry by the
  `trie-identity` hash of its UTF-8 identity (binary record digest in
  sequence multiset mode). Ordered FASTA instead uses a
  `trie-position` hash of its zero-based 64-bit big-endian record position.
  Sort entries by their routing hash, then entry hash. All entries sharing a
  routing hash are a single `trie-leaf` bucket framing that routing hash and
  each sorted entry hash, including duplicates. At the first differing bit
  (most-significant bit first), create a `trie-branch` hash framing the
  zero-based 32-bit big-endian bit index and the left and right child hashes.
  Common leading bits are compressed. An empty trie uses `trie-empty`.
- A container hash frames its child count (64-bit big-endian integer) and
  aggregate digest, under its node type tag. The artifact hash frames the
  32-bit big-endian version, format (`fasta` or `json`), mode (`structural`,
  `order-independent`, or `sequence-multiset`), aggregation (`flat` or
  `merkle-trie`), algorithm (`blake3` or `sha512`), and root node digest.

## Manifest and comparison

The JSON manifest records the specification, root digest, and nested nodes
with identities, kinds, digests and children. Each occurrence of a repeated
FASTA ID is represented separately. In sequence multiset mode, the original
record ID remains a label and matching uses the record digest. Array
identities are zero-based decimal indices. Object identities are decoded property names. Source locations are
not retained. Reading rechecks specification compatibility, digest lengths,
node structure and recomputable container/root digests. Leaf content hashes
are evidence supplied by the manifest; authenticating a manifest or verifying
leaf content against the original artifact requires additional evidence.

Comparisons require identical specifications. Within a parent, match equal
identity and digest first, in occurrence order. Pair the remaining occurrences
of each identity in source order. Unpaired old and new nodes are removed and
added respectively. Paired nodes are unchanged or modified, and matching
container types are recursively compared. Each path component includes old
and new occurrence indices where applicable. A FASTA record is marked
reordered when its rank among matched records changes, even in unordered
mode. Insertions and removals alone do not mark surviving records reordered.
JSON arrays compare by index, because the format declares positions as their
identities. Array reordering consequently appears as changed positions.

For duplicate IDs with differing content, pairing after exact matches is a
deterministic convention. It cannot establish which particular physical record
was edited. Adding or removing a container reports its full subtree at that
path, rather than expanding every descendant into separate changes.

## Merkle trie aggregation

The `Aggregation::Merkle` option now uses a compressed binary Merkle trie.
For JSON objects and order-independent FASTA, routing depends on identity.
For FASTA sequence multisets, routing depends on sequence content. In both
cases, the insertion or removal of a different identity leaves unrelated subtree
hashes unchanged. Repeated identifiers share a bucket containing every content
hash, including duplicates. JSON array indices and ordered FASTA record
positions are intentionally significant in their respective specifications.
Reordering those sequences changes their fingerprint. Inserting or removing a
record changes the overall root to reflect the new content and count.

A sorted stream of trie entries can be reduced with a stack of at most one
unresolved branch per routing-key bit. The manifest persists format-level
nodes and their aggregate roots. Individual trie branch hashes are currently
computed during aggregation and are not persisted for partial proofs or
incremental updates. The previous pairwise tree encoding has been superseded
by version 2. Version 1 manifests require regeneration; the root digest and
specification distinguish the encodings.

## Adaptive JSON indexing

JSON structural parsing uses an index of identities, child relationships and
content digests. By default, a **path-based** source begins with an in-memory
index. When inserting the 50,001st structural node, it migrates the index to a
private temporary SQLite database, including any open containers, and continues
parsing in a single transaction. Each object, array and scalar contributes one
node. This threshold measures the amount of structure retained and works with
gzip paths based on decoded content. Set it with
`Json::with_disk_index_threshold(nodes)`: zero forces disk indexing and
`usize::MAX` disables migration. Readers and byte slices always use memory,
even when the threshold is set to zero.

```rust
use fingerprint::json::Json;
use fingerprint::structural::Aggregation;

let indexed = Json::from_path("experiment.json")
    .with_disk_index_threshold(50_000)
    .structural_indexed(Aggregation::Merkle)?;
let digest = indexed.root_digest();
let on_disk = indexed.is_disk_backed();
indexed.write(std::fs::File::create("experiment.manifest.json")?)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`structural_digest` returns the root fingerprint and releases the temporary
index. `structural_indexed` keeps the index available for inspecting the
fingerprint and streaming the standard JSON manifest through `write`.
`structural` and `IndexedJsonManifest::into_manifest` materialize the complete
tree for comparison; their returned manifests require memory proportional to
node count. `Manifest::read` and `Manifest::compare` also operate in memory.
Legacy `Json::digest` continues to buffer the canonicalized document and uses
its existing fingerprint specification.

SQLite orders each container's entries through indexes on parent plus routing
hash, entry hash or ordinal, depending on the selected aggregation. This
avoids reconstructing a wide container in memory after migration. A separate
unique index detects duplicate object keys across the spill boundary. The
SQLite page cache is configured for approximately 4 MiB and temporary sorting
uses disk storage. The database lives in a private OS temporary directory;
its contents are released on drop, including parse and write errors when the
index is dropped. Abrupt process termination may leave temporary files. Disk
space and write permissions in the OS temporary directory are required.

Memory remains dependent on individual strings and keys, nesting depth,
memory retained before migration and SQLite overhead. The threshold bounds
node count in the memory index, not bytes. In-memory sources still retain
all structural nodes. The indexed path avoids retaining the whole digest tree
in memory when returning a root or streaming a manifest. The temporary index
uses disk space proportional to the number of nodes, their identities and
hashes.

## Memory and performance

FASTA streams sequence bytes; header length, record count and identifier
length determine its retained memory. The in-memory trie sorts routing and
entry hashes before reduction. Disk-indexed JSON streams sorted entries into
the same reducer, keeping the trie stack bounded by digest bit length. For
wide JSON containers, the backing index and its sorted scans replace the
in-memory sorting buffer. The comparison API still uses in-memory maps of
child identities and digests.

### Benchmark

A local release build using BLAKE3 and Merkle tries measured the following
root-generation times and peak process RSS, including launch overhead. The
JSON examples contain one object with generated integer values and distinct
keys (`key_0`, `key_1`, etc.). These are single observations.

| Input | Index threshold | Storage | Time | Peak RSS |
| --- | ---: | --- | ---: | ---: |
| E. coli FASTA, 4.72 MB | — | Memory | 8.7 ms | 14,312 KiB |
| 100,000 JSON members, 1.78 MB | 10,000,000 | Memory | 159 ms | 64,032 KiB |
| 100,000 JSON members, 1.78 MB | 50,000 | Adaptive disk | 484 ms | 31,996 KiB |
| 100,000 JSON members, 1.78 MB | 0 | Disk from start | 508 ms | 14,700 KiB |
| 500,000 JSON members, 9.78 MB | 10,000,000 | Memory | 862 ms | 296,608 KiB |
| 500,000 JSON members, 9.78 MB | 50,000 | Adaptive disk | 3.49 s | 33,040 KiB |
| 500,000 JSON members, 9.78 MB | 0 | Disk from start | 3.49 s | 14,700 KiB |

Run the release example to measure root generation and select the index
threshold for path-based JSON. It prints whether the disk index was used.

```sh
cargo build --release -p fingerprint --example structural_benchmark
target/release/examples/structural_benchmark fasta merkle crates/fingerprint/tests/data/ecoli-k12.fasta
target/release/examples/structural_benchmark json merkle experiment.json 50000
```

The example also accepts input from stdin when the path is omitted. In that
case JSON indexing always stays in memory. Use `flat` to choose flat
aggregation and a process resource usage tool for peak RSS.
