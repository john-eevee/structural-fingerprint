# Structural fingerprints (version 2)

The `fingerprint` crate exposes versioned structural manifests for FASTA,
FASTQ and JSON. Use `Fasta::structural`, `Fastq::structural` or
`Json::structural` with either BLAKE3
(default) or SHA-512 and with flat or Merkle trie aggregation. The existing
`digest` methods retain their previous byte normalization and canonicalization
behavior. `structural::raw_digest` hashes the exact bytes supplied, including
any gzip envelope. Structural inputs use the existing transparent gzip reader.
See the [correctness proof](fingerprint-proof.md) for the mathematical
construction, collision assumptions and execution invariants.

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

| Format | Structural mode | Order-independent mode | Content multiset mode |
| --- | --- | --- | --- |
| FASTA | Record order matters. Sequence wrapping and CR/LF bytes are ignored. | Same rules, with record order ignored. | `SequenceMultiset` compares exact sequences independently of header or order. |
| FASTQ | Read order and headers matter. Sequence and quality wrapping and LF/CRLF are ignored. | Same rules, with read order ignored. | `ReadMultiset` compares exact sequence/quality pairs independently of header or order. |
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

### FASTQ structural equivalence

FASTQ records pair a sequence with one encoded quality character per base.
This implementation follows the general FASTQ structure described in
[Cock et al. (2010), Nucleic Acids Research](https://pmc.ncbi.nlm.nih.gov/articles/PMC2847217/).
It accepts conventional four-line records as well as wrapped sequences and
qualities, LF and CRLF, and an optional final newline. A read starts with `@`
and a UTF-8 identifier. The full header is significant in structural and
order-independent modes. The `+` separator may be bare or repeat the complete
header title; its redundant title does not affect the fingerprint.

Sequence symbols are case-sensitive ASCII letters, `*`, `-`, `.`, and `?`.
Quality characters must fall within ASCII 33–126 and the concatenated quality
length must equal the sequence length. Quality bytes may themselves be `@` or
`+`, including at the start of a line. Encoded quality values are significant;
the parser performs no quality offset inference or conversion among FASTQ
variants. At least one sequence line and one quality line are required. Both
can be empty for a zero-length read. Missing, malformed or unequal-length
components, an inconsistent repeated title, lone carriage returns and
unsupported characters cause errors.

`Mode::ReadMultiset` ignores header labels and record order, retaining the
exact sequence and quality pairing and the number of occurrences of each pair.
Swapping quality strings between distinct sequences can change the root even
if the independent sets of sequences and quality strings are identical.
Read identifiers remain visible as informational labels. `SequenceMultiset`
is specific to FASTA.

```rust
use fingerprint::fastq::Fastq;
use fingerprint::structural::{Aggregation, Mode};

let first = Fastq::from_bytes("@read1\nAC\n+\nII\n@read2\nTT\n+\n!!\n")
    .structural(Mode::ReadMultiset, Aggregation::Merkle)?;
let second = Fastq::from_bytes("@renamed2\nTT\n+\n!!\n@renamed1\nAC\n+\nII\n")
    .structural(Mode::ReadMultiset, Aggregation::Merkle)?;
assert_eq!(first.root_digest, second.root_digest);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Each read manifest contains distinct `sequence` and `quality` child digests,
plus a `header` child when headers are significant. Comparing name-sensitive
manifests can identify which component of a matching read changed. In read
multiset mode, changed sequence/quality pairs are reported as removals and
additions. The parser streams sequence and quality bytes, buffering only the header and
optional separator title. Full manifest materialization retains a node for
every read and component. Path sources can instead keep the manifest index
on disk as described below.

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
rules and a distinct fingerprint identity. These format rules do not infer
scientific validity or biological equivalence.

## Encoding and aggregation

`H` is the selected hash algorithm. All framed hashes start with the ASCII
bytes `stemma-structural-v2\0` (with a literal NUL), followed by the tag and
fields. Each tag or field is encoded as an unsigned 64-bit big-endian byte
length followed by its bytes. Tags are `fasta`, `record`, `object`, `array`,
`string`, `number`, `boolean`, `null`, `entry`, `flat`, `trie-identity`,
`trie-position`, `trie-empty`, `trie-leaf`, `trie-branch`, `artifact`,
`fastq`, `fastq-read`, `fastq-header`, `fastq-sequence`, and `fastq-quality`.

- Scalar hashes use their type tag and decoded UTF-8 string, canonical number
  bytes, or a single boolean byte (0 or 1). Null has no fields.
- A record hash frames the header bytes and the sequence hash as two fields.
  In sequence multiset mode, it frames only the sequence hash. The sequence
  hash streams the literal domain prefix
  `stemma-structural-v2\0fasta-sequence\0` followed by normalized sequence bytes.
- A FASTQ read is a container with a header child (except in `ReadMultiset`),
  sequence child and quality child, in that order. Header hashing frames the
  full title bytes. Sequence and quality leaf hashes frame the incremental
  hash of the corresponding concatenated field, prefixed with
  `stemma-structural-v2\0fastq-sequence\0` or
  `stemma-structural-v2\0fastq-quality\0`, respectively.
- An entry hash frames the UTF-8 identity and child digest. In sequence
  or read multiset mode the identity field instead contains the binary record
  or read digest. Flat aggregation sorts entry hashes lexicographically for
  JSON objects and unordered FASTA or FASTQ, preserves entry order otherwise,
  and frames those hashes under `flat`.
- Merkle aggregation uses a compressed binary trie. Route each entry by the
  `trie-identity` hash of its UTF-8 identity (binary record or read digest in
  content multiset modes). Ordered FASTA and FASTQ instead use a
  `trie-position` hash of the zero-based 64-bit big-endian record position.
  Sort entries by their routing hash, then entry hash. All entries sharing a
  routing hash are a single `trie-leaf` bucket framing that routing hash and
  each sorted entry hash, including duplicates. At the first differing bit
  (most-significant bit first), create a `trie-branch` hash framing the
  zero-based 32-bit big-endian bit index and the left and right child hashes.
  Common leading bits are compressed. An empty trie uses `trie-empty`.
- A container hash frames its child count (64-bit big-endian integer) and
  aggregate digest, under its node type tag. The artifact hash frames the
  32-bit big-endian version, format (`fasta`, `fastq` or `json`), mode
  (`structural`, `order-independent`, `sequence-multiset`, or `read-multiset`), aggregation (`flat` or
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
and new occurrence indices where applicable. A FASTA or FASTQ record is marked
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
For JSON objects and order-independent FASTA or FASTQ, routing depends on
identity. For FASTA sequence and FASTQ read multisets, routing depends on
sequence or sequence/quality content. In both
cases, the insertion or removal of a different identity leaves unrelated subtree
hashes unchanged. Repeated identifiers share a bucket containing every content
hash, including duplicates. JSON array indices and ordered FASTA or FASTQ record positions are intentionally significant in their respective specifications.
Reordering those sequences changes their fingerprint. Inserting or removing a
record changes the overall root to reflect the new content and count.

A sorted stream of trie entries can be reduced with a stack of at most one
unresolved branch per routing-key bit. The manifest persists format-level
nodes and their aggregate roots. Individual trie branch hashes are currently
computed during aggregation and are not persisted for partial proofs or
incremental updates. The previous pairwise tree encoding has been superseded
by version 2. Version 1 manifests require regeneration; the root digest and
specification distinguish the encodings.

## Adaptive structural indexing

FASTA, FASTQ and JSON share a structural index for identities, child relationships
and content digests. By default, a **path-based** source begins with an
in-memory index. When inserting the 50,001st structural node, it migrates the
index to a private temporary SQLite database, including any open containers,
and continues parsing in a single transaction. The threshold counts decoded
structural nodes, so gzip paths follow the same policy as uncompressed paths.

- JSON counts each object, array, and scalar as one node.
- FASTA counts the root and one node per record.
- FASTQ counts the root and four nodes per read in structural or
  order-independent modes (read, header, sequence and quality). Read multiset
  mode uses three nodes per read (read, sequence and quality).

Set the threshold using `Fasta::with_disk_index_threshold(nodes)`,
`Json::with_disk_index_threshold(nodes)` or
`Fastq::with_disk_index_threshold(nodes)`. Zero forces disk indexing and
`usize::MAX` disables migration. Readers and byte slices always use memory,
even when the threshold is set to zero.

```rust
use fingerprint::fastq::Fastq;
use fingerprint::structural::{Aggregation, Mode};

let indexed = Fastq::from_path("reads.fastq.gz")
    .with_disk_index_threshold(50_000)
    .structural_indexed(Mode::ReadMultiset, Aggregation::Merkle)?;
let digest = indexed.root_digest();
let on_disk = indexed.is_disk_backed();
indexed.write(std::fs::File::create("reads.manifest.json")?)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`Fasta::structural_indexed` uses the same interface, as does
`Json::structural_indexed(Aggregation::Merkle)` without a mode argument.
All return `structural::IndexedManifest` (the existing
`json::IndexedJsonManifest` name remains available). `structural_digest`
returns the root fingerprint and releases the temporary index.
`structural_indexed` keeps the index available for inspecting the fingerprint
and streaming the standard JSON manifest through `write`. `structural` and
`IndexedManifest::into_manifest` materialize the complete tree for comparison;
their returned manifests require memory proportional to node count.
`Manifest::read` and `Manifest::compare` also operate in memory. Legacy
`Json::digest` continues to buffer the canonicalized document and uses its
existing fingerprint specification.

### Shared implementation

`structural_index` contains the storage implementation and manifest output.
A parser can register shallow nodes and finish a container after its children
have been parsed, as the JSON visitor does. It can also insert a complete
subtree at a known parent and ordinal, as the FASTQ parser does for each read.
Both operations compute each entry's routing key using the same structural
aggregation rules as an in-memory manifest. A format can therefore contribute
its own node types and identity rules without implementing SQLite storage,
threshold migration, aggregation or manifest serialization again.

SQLite orders each container's entries through indexes on parent plus routing
hash, entry hash or ordinal, depending on the selected aggregation. Only the
secondary indexes needed by the format and ordering policy are created. This
avoids reconstructing a wide container in memory after migration. Node IDs and
parent/ordinal positions are unique. Identity lookups are indexed separately:
JSON objects reject duplicate keys, while FASTQ root nodes permit repeated
read identifiers and exact duplicate reads. These rules hold across the
migration boundary. Node kinds are serialized from the shared structural model
so adding a new kind does not require a separate database type mapping.

The SQLite page cache is configured for approximately 4 MiB and temporary
sorting uses disk storage. The database lives in a private OS temporary
directory; its contents are released on drop, including parse and write
errors when the index is dropped. Abrupt process termination may leave
temporary files. Disk space and write permissions in the OS temporary
directory are required.

Memory remains dependent on the current header or scalar, nesting depth,
memory retained before migration and SQLite overhead. The threshold bounds
node count in the memory index. In-memory sources still retain all structural
nodes. The indexed path avoids retaining the whole digest tree in memory
when returning a root or streaming a manifest. The temporary index uses disk
space proportional to the number of nodes, their identities and hashes.

### Shared bounded hashing pipeline

FASTA, FASTQ and JSON submit completed nodes to the shared pipeline.
FASTA and FASTQ stream sequence bytes into content hashes during parsing;
FASTQ also streams quality bytes. JSON emits scalar nodes and opens and closes
containers as its visitor parses them. Completed sibling nodes are batched
before their structural entry hashes are prepared.

Batches contain at most 256 nodes and flush at approximately 1 MiB of retained
node metadata. A single large header or scalar can exceed that threshold.
Opening or closing a container flushes pending nodes first. The pipeline writes
prepared nodes in source order through the shared index, which uses an
in-memory or SQLite storage implementation. Container aggregation consumes
ordered entries from either backend.

Use `Fasta::with_workers(n)`, `Fastq::with_workers(n)` or
`Json::with_workers(n)` to choose the structural hash worker count. Zero or
one uses the calling thread, which is the default. Larger counts use a Rayon
pool for each pipeline. Parsing and index writes remain serial. The worker
count leaves fingerprints unchanged. FASTA's optional
`with_parallel_hashing(true)` independently controls BLAKE3 sequence hashing.

The earlier FASTQ benchmark below measured a different implementation with
overlapped parser, worker and writer threads. Its results do not measure the
shared batch pipeline.

## Memory and performance

FASTA and FASTQ stream sequence bytes (and FASTQ quality bytes). Header
length, record count, identifier length and the retained read components
determine their memory use. The in-memory trie sorts routing and
entry hashes before reduction. Disk-indexed FASTA, JSON and FASTQ stream sorted
entries into the same reducer, keeping the trie stack bounded by digest bit
length. For wide containers or many reads, the backing index and its sorted
scans replace the in-memory sorting buffer. The comparison API still uses in-memory maps of
child identities and digests.

### Benchmark

A local release build before the parallel pipeline, using BLAKE3 and Merkle
tries, measured the following root-generation times and peak process RSS, including launch overhead. JSON
inputs contain one object with generated integer values and distinct keys.
FASTQ inputs contain distinct read names, 150 bases and 150 quality characters
per read, fingerprinted in order-independent mode. These are single
observations.

| Input | Index threshold | Storage | Time | Peak RSS |
| --- | ---: | --- | ---: | ---: |
| E. coli FASTA, 4.72 MB | — | Memory | 8.8 ms | 14,164 KiB |
| 100,000 JSON members, 1.78 MB | 10,000,000 | Memory | 156 ms | 63,316 KiB |
| 100,000 JSON members, 1.78 MB | 50,000 | Adaptive disk | 495 ms | 33,580 KiB |
| 100,000 JSON members, 1.78 MB | 0 | Disk from start | 496 ms | 14,596 KiB |
| 500,000 JSON members, 9.78 MB | 10,000,000 | Memory | 870 ms | 296,348 KiB |
| 500,000 JSON members, 9.78 MB | 50,000 | Adaptive disk | 3.52 s | 32,588 KiB |
| 500,000 JSON members, 9.78 MB | 0 | Disk from start | 3.53 s | 14,596 KiB |
| 50,000 FASTQ reads, 15.79 MB | 10,000,000 | Memory | 355 ms | 241,268 KiB |
| 50,000 FASTQ reads, 15.79 MB | 50,000 | Adaptive disk | 686 ms | 69,836 KiB |
| 50,000 FASTQ reads, 15.79 MB | 0 | Disk from start | 670 ms | 14,596 KiB |
| 150,000 FASTQ reads, 47.44 MB | 10,000,000 | Memory | 1.03 s | 716,420 KiB |
| 150,000 FASTQ reads, 47.44 MB | 50,000 | Adaptive disk | 2.23 s | 70,020 KiB |
| 150,000 FASTQ reads, 47.44 MB | 0 | Disk from start | 2.20 s | 14,596 KiB |

For this FASTQ input, adaptive indexing kept peak memory near 68 MiB as the
number of reads tripled. Forcing a disk index from the start reduced peak
memory further at the cost of building a disk index even for small files.

### Parallel pipeline benchmark

A release build on an AMD Ryzen 9 7900 (24 logical CPUs) fingerprinted
150,000 reads of 150 bases in order-independent Merkle mode. Each configuration
was run three times in shuffled order. Times and peak process RSS below are
medians. The plain 47.44 MB file uses the same generated reads as the serial
storage benchmark; the gzip file uses seeded varied sequences and quality
strings (26.13 MB compressed). All configurations for each input returned
identical root digests.

| Input | Node threshold | Hash workers | Median time | Median peak RSS |
| --- | ---: | ---: | ---: | ---: |
| Plain FASTQ | 0 | 0 (serial) | 2.597 s | 14,704 KiB |
| Plain FASTQ | 0 | 1 | 1.977 s | 14,704 KiB |
| Plain FASTQ | 0 | 2 | 2.207 s | 14,704 KiB |
| Plain FASTQ | 0 | 4 | 2.075 s | 15,364 KiB |
| Plain FASTQ | 0 | 8 | 2.096 s | 18,216 KiB |
| Plain FASTQ | 50,000 | 0 (serial) | 2.489 s | 43,152 KiB |
| Plain FASTQ | 50,000 | 1 | 1.971 s | 44,328 KiB |
| Plain FASTQ | 50,000 | 2 | 1.978 s | 44,260 KiB |
| Plain FASTQ | 50,000 | 4 | 1.986 s | 44,088 KiB |
| Gzip FASTQ | 50,000 | 0 (serial) | 2.771 s | 43,888 KiB |
| Gzip FASTQ | 50,000 | 1 | 2.161 s | 43,408 KiB |
| Gzip FASTQ | 50,000 | 2 | 2.208 s | 44,372 KiB |

One worker reduced median elapsed time by about 21% for the plain input and
22% for the gzip input at the default threshold. Additional hash workers did
not improve the median on these workloads. The results support one worker as
the initial default where enough CPUs are available.

Run the release example to measure root generation and select the index
threshold for path-based FASTA, JSON or FASTQ. It prints whether the disk index was
used and the root digest. The optional final FASTQ argument selects the
number of hash workers.

```sh
cargo build --release -p fingerprint --example structural_benchmark
target/release/examples/structural_benchmark fasta merkle crates/fingerprint/tests/data/ecoli-k12.fasta
target/release/examples/structural_benchmark json merkle experiment.json 50000
target/release/examples/structural_benchmark fastq merkle reads.fastq.gz 50000 0
target/release/examples/structural_benchmark fastq merkle reads.fastq.gz 50000 1
```

The example also accepts input from stdin when the path is omitted. In that
case indexing always stays in memory. Use `flat` to choose flat
aggregation and a process resource usage tool for peak RSS.
