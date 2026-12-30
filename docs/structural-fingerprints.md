# Structural fingerprints

The `structural-fingerprint` crate exposes structural manifests for 31 formats,
including FASTA, FASTQ and JSON. Use `Document::structural`, `structural_indexed`
or `structural_digest` using BLAKE3 and a compressed Merkle trie; select a supported
equivalence mode with `with_mode`.
`structural::raw_digest` hashes the exact bytes supplied, including any gzip
envelope, while structural inputs use the transparent gzip reader.

The [fingerprint specification](fingerprint-specification.md) defines the exact
hashing-family and format contracts, and the [correctness proof](fingerprint-proof.md)
covers the construction, collision assumptions and execution invariants.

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
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Equivalence rules

| Format | Structural mode | Order-independent mode | Content multiset mode |
| --- | --- | --- | --- |
| FASTA | Record order matters. Sequence wrapping and CR/LF bytes are ignored. | Same rules, with record order ignored. | `SequenceMultiset` compares exact sequences independently of header or order. |
| FASTQ | Read order and headers matter. Sequence and quality wrapping and LF/CRLF are ignored. | Same rules, with read order ignored. | `ReadMultiset` compares exact sequence/quality pairs independently of header or order. |
| JSON | Object order and insignificant whitespace are ignored. Array order matters. | Unsupported. | Unsupported. |

A FASTA record's identity is the first ASCII-whitespace-delimited token of its
UTF-8 header. In structural and order-independent modes, its content digest
covers the full header (excluding `>` and its LF or CRLF terminator) and the
sequence. Case, header descriptions and sequence characters are significant.
Sequence lines may contain ASCII letters, `*`, `-`, `.`, and `?`; CR and LF are
ignored in sequence data. Blank lines and empty sequences are accepted. Missing
headers, empty IDs, invalid UTF-8 headers, control characters in headers
(except tab), and unsupported sequence bytes are errors. The parser buffers a
header, streams sequence chunks, and retains only the record ID and digest once
a record is finished.

### Comparing reads independently of their names

`Mode::SequenceMultiset` compares exact sequence content regardless of record
names, descriptions, wrapping or order. Each sequence has an independent record
digest, so repeated sequences contribute their full multiplicity and distinct
record boundaries remain significant. Sequence case and characters remain
significant; reverse complements have distinct fingerprints unless their
sequence strings are identical. Headers are still validated as FASTA and their
IDs remain visible in the manifest as informational labels. The sequence
multiset fingerprint does not authenticate those labels.

```rust
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{Format, Mode};

let first = Document::from_bytes(Format::Fasta, ">read1\nACGT\n>read2\nTTAA\n>read3\nACGT\n")
    .with_mode(Mode::SequenceMultiset)
    .structural()?;
let second = Document::from_bytes(Format::Fasta, ">renamed2\nTTAA\n>renamed3\nACGT\n>renamed1\nACGT\n")
    .with_mode(Mode::SequenceMultiset)
    .structural()?;
assert_eq!(first.root_digest, second.root_digest);
# Ok::<(), Box<dyn std::error::Error>>(())
```

A changed sequence appears as a removed sequence and an added sequence, while
missing or extra duplicate occurrences appear as removals or additions.
Comparison paths use the lowercase hexadecimal record digest as the sequence
identity and count occurrences of that identity independently of the read names.
Reordering may still be reported as informational evidence.

### FASTQ structural equivalence

FASTQ records pair a sequence with one encoded quality character per base. This
implementation follows the general FASTQ structure described in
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
variants. At least one sequence line and one quality line are required. Both can
be empty for a zero-length read. Missing, malformed or unequal-length
components, an inconsistent repeated title, lone carriage returns and
unsupported characters cause errors.

`Mode::ReadMultiset` ignores header labels and record order, retaining the
exact sequence and quality pairing and the number of occurrences of each pair.
Swapping quality strings between distinct sequences can change the root even if
the independent sets of sequences and quality strings are identical. Read
identifiers remain visible as informational labels. `SequenceMultiset` is
specific to FASTA.

```rust
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{Format, Mode};

let first = Document::from_bytes(Format::Fastq, "@read1\nAC\n+\nII\n@read2\nTT\n+\n!!\n")
    .with_mode(Mode::ReadMultiset)
    .structural()?;
let second = Document::from_bytes(Format::Fastq, "@renamed2\nTT\n+\n!!\n@renamed1\nAC\n+\nII\n")
    .with_mode(Mode::ReadMultiset)
    .structural()?;
assert_eq!(first.root_digest, second.root_digest);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Each read manifest contains distinct `sequence` and `quality` child digests,
plus a `header` child when headers are significant. Comparing name-sensitive
manifests can identify which component of a matching read changed. In read
multiset mode, changed sequence/quality pairs are reported as removals and
additions. The parser streams sequence and quality bytes, buffering only the
header and optional separator title.

### JSON structural equivalence

JSON preserves decoded string values, type distinctions, array indices and
object keys. Object keys are sorted for the manifest. Merkle routing orders entries by routing hash and then entry digest. Duplicate
decoded keys are rejected. Numbers follow the existing serde JSON parser and
RFC 8785 canonical numeric encoding (binary64 precision). Numerically equivalent
representations such as `1` and `1.0` match. Decimal precision beyond binary64
is outside the guarantees of this specification; use exact byte fingerprints
where decimal spelling or precision matters. The parser rejects malformed
documents and trailing data, and retains serde_json's default nesting limit. A
visitor hashes each scalar as it is read and indexes child fingerprints.
Individual strings and keys can still require memory proportional to their size.

No domain-specific semantic equivalence mode is defined. It would
require a separate specification with explicitly defined equivalence rules and
a distinct fingerprint identity. These format rules do not infer scientific
validity or biological equivalence.

## Encoding and aggregation

All framed hashes use BLAKE3. Every framed hash starts with a tag and fields
encoded as unsigned 64-bit big-endian byte lengths and bytes. The
[fingerprint specification](fingerprint-specification.md#2-structural-identity-and-encoding) gives the
byte-level definitions for every tag; the main rules are:

- Scalar hashes use their type tag and decoded UTF-8 string, canonical number
  bytes, or a single boolean byte (0 or 1). Null has no fields. `Bytes` carries
  one binary payload field.
- A FASTA record frames the header bytes and sequence hash, or only the sequence
  hash in sequence multiset mode. Sequence hashing streams the domain prefix
  `viinovi-structural-v2\0fasta-sequence\0` followed by normalized sequence bytes.
- A FASTQ read is a `fastq-read` container with header (except in
  `ReadMultiset`), sequence and quality children in that order. Its sequence and
  quality leaf hashes frame incremental hashes prefixed with
  `viinovi-structural-v2\0fastq-sequence\0` or
  `viinovi-structural-v2\0fastq-quality\0`.
- A child entry frames its identity and child digest under `entry`. Content
  multiset modes use the binary record or read digest as the identity field.
- Merkle aggregation routes entries by a compressed binary trie. Identity-routed
  containers use `trie-identity`; ordered FASTA and FASTQ roots use
  `trie-position` over the zero-based 64-bit big-endian record position. Entries
  are sorted by routing hash and then entry digest. Equal routing hashes share
  one `trie-leaf` bucket framing the routing hash and every sorted entry digest,
  including duplicates. At the first differing bit (most-significant bit first),
  a `trie-branch` frames the zero-based 32-bit big-endian bit index and the left
  and right child hashes; common leading bits are compressed. An empty trie uses
  `trie-empty`.
- A container hash frames its 64-bit big-endian child count and aggregate digest
  under its node tag. The artifact hash frames the format tag, mode tag and root
  node digest.

Merkle routing leaves unrelated subtree hashes unchanged when a different
identity is inserted or removed. Repeated identifiers share a bucket containing
every content hash, including duplicates. JSON array indices and ordered
FASTA/FASTQ record positions remain significant, so reordering those sequences
changes their fingerprint. The manifest persists format-level nodes and their
aggregate roots; individual trie branches are computed during aggregation and
are not persisted for partial proofs or incremental updates.

## Manifest and comparison

The JSON manifest records the specification, root digest, and nested nodes with
identities, kinds, digests and children. Each occurrence of a repeated FASTA ID
is represented separately. In sequence multiset mode, the original record ID
remains a label and matching uses the record digest. Array identities are
zero-based decimal indices, except the root array of FASTA or FASTQ records,
whose children use record or read identifiers. Object identities are UTF-8
keys, and object keys must be unique.
Source locations are not retained. Reading rechecks specification compatibility,
digest lengths, node structure and recomputable container/root digests. Leaf
content hashes are evidence supplied by the manifest; authenticating a manifest
or verifying leaf content against the original artifact requires additional
evidence.

Comparisons require identical specifications. Within a parent, match equal
identity and digest first, in occurrence order. Pair the remaining occurrences
of each identity in source order; unpaired old and new nodes are removed and
added respectively. Paired nodes are unchanged or modified, and matching
container types are recursively compared. Each path component includes old and
new occurrence indices where applicable. A FASTA or FASTQ record is marked
reordered when its rank among matched records changes, even in unordered mode;
insertions and removals alone do not mark surviving records reordered. JSON
arrays compare by index because the format declares positions as their
identities, so array reordering appears as changed positions.

For duplicate IDs with differing content, pairing after exact matches is a
deterministic convention and cannot establish which particular physical record
was edited. Adding or removing a container reports its full subtree at that
path rather than expanding every descendant into separate changes.

## Adaptive structural indexing

FASTA, FASTQ and JSON share a structural index for identities, child
relationships and content digests. By default, a **path-based** source begins
with an in-memory index. When inserting the 50,001st structural node, it
migrates the index to a private temporary SQLite database, including any open
containers, and continues parsing in a single transaction. The threshold counts
decoded structural nodes, so gzip paths follow the same policy as uncompressed
paths:

- JSON counts each object, array, and scalar as one node.
- FASTA counts the root and one node per record.
- FASTQ counts the root and four nodes per read in structural or
  order-independent modes (read, header, sequence and quality). Read multiset
  mode uses three nodes per read (read, sequence and quality).

Set the threshold with `Document::with_disk_index_threshold(nodes)`. Zero forces
disk indexing and `usize::MAX` disables migration. Readers and byte slices
always use memory, even when the threshold is set to zero.

```rust
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{Format, Mode};

let indexed = Document::from_path(Format::Fastq, "reads.fastq.gz")
    .with_disk_index_threshold(50_000)
    .with_mode(Mode::ReadMultiset)
    .structural_indexed()?;
let digest = indexed.root_digest();
let on_disk = indexed.is_disk_backed();
indexed.write(std::fs::File::create("reads.manifest.json")?)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Every format returns `structural::IndexedManifest` through
`Document::structural_indexed`. `structural_digest` returns the root fingerprint
and releases the temporary index. `structural_indexed` keeps the index available
for inspecting the fingerprint and streaming the standard JSON manifest through
`write`. `structural` and `IndexedManifest::into_manifest` materialize the
complete tree for comparison; their returned manifests require memory
proportional to node count. `Manifest::read` and `Manifest::compare` also
operate in memory. Full manifest materialization retains a node for every
parsed unit, while path-based indexed output avoids retaining the whole digest
tree in memory.

### Storage implementation

`structural_index` contains the storage implementation and manifest output. A
parser registers shallow nodes and finishes a container after its children have
been parsed, as the JSON visitor does, or inserts a complete subtree at a known
parent and ordinal, as the FASTQ parser does for each read. Both operations
compute each entry's routing key using the same structural aggregation rules as
an in-memory manifest, so a format can contribute its own node types and identity
rules without implementing SQLite storage, threshold migration, aggregation or
manifest serialization again.

SQLite orders each container's entries through indexes on parent plus routing
hash, entry hash or ordinal, depending on the selected aggregation. Only the
secondary indexes needed by the format and ordering policy are created; this
avoids reconstructing a wide container in memory after migration. Node IDs and
parent/ordinal positions are unique. Identity lookups are indexed separately:
JSON objects reject duplicate keys, while FASTQ root nodes permit repeated read
identifiers and exact duplicate reads. These rules hold across the migration
boundary. Node kinds are serialized from the shared structural model so adding a
new kind does not require a separate database type mapping.

The SQLite page cache is configured for approximately 4 MiB and temporary
sorting uses disk storage. The database lives in a private OS temporary
directory and its contents are released on drop, including parse and write
errors when the index is dropped. Abrupt process termination may leave temporary
files. Disk space and write permissions in the OS temporary directory are
required.

Memory remains dependent on the current header or scalar, nesting depth, memory
retained before migration and SQLite overhead. The threshold bounds node count in
the memory index. In-memory sources still retain all structural nodes. The
indexed path uses disk space proportional to the number of nodes, their
identities and hashes.

### Shared bounded hashing pipeline

FASTA, FASTQ, JSON and the other format adapters submit completed nodes to the
shared pipeline in `index_pipeline`. FASTA and FASTQ stream sequence bytes into
content hashes during parsing; FASTQ also streams quality bytes. JSON emits
scalar nodes and opens and closes containers as its visitor parses them.
Completed sibling nodes of one parent are batched before their structural entry
hashes are prepared.

Batches contain at most 256 nodes and flush at approximately 1 MiB of retained
node metadata; a single large header or scalar can exceed that threshold.
Opening or closing a container flushes pending nodes first. The pipeline writes
prepared nodes in source order through the shared index, which uses an in-memory
or SQLite storage implementation. Container aggregation consumes ordered entries
from either backend.

Use `Document::with_workers(n)` to choose the structural hash worker count. Zero
or one uses the calling thread, which is the default. Larger counts use a
dedicated Rayon pool for each pipeline. Parsing and index writes remain serial,
and the worker count leaves fingerprints unchanged. FASTA's optional
`with_parallel_hashing(true)` independently controls BLAKE3 sequence hashing.

## Cancellation

Attach a `CancellationToken` with `Document::with_cancellation_token` to stop a
fingerprinting operation from another thread. Tokens are cheaply cloneable,
sticky and idempotent; cancellation does not change successful fingerprints.

```rust
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::Format;
use structural_fingerprint::{CancellationToken, is_cancelled_error};

let token = CancellationToken::new();
let worker_token = token.clone();
// Call worker_token.cancel() from another thread or a UI event.
worker_token.cancel();
let error = Document::from_bytes(Format::Fasta, b">a
ACGT
")
    .with_cancellation_token(token)
    .structural_digest()
    .unwrap_err();
assert!(is_cancelled_error(&error));
# Ok::<(), Box<dyn std::error::Error>>(())
```

Cancellation is checked at input reads, records, batches, format slabs and
manifest output boundaries, so a cancelled operation returns an `io::Error`
containing `Cancelled` after at most roughly one buffer, record, batch or slab
of work. Temporary files, spooled inputs and private SQLite indices are released
when the error unwinds; no partial `IndexedManifest` is returned. A token
attached to `Document` is also retained by `IndexedManifest`, so cancelling it
causes `write` and `into_manifest` to return the cancellation error. A cancelled
`write` checks before emitting anything when already cancelled; cancelling
during the write may leave partial output for the caller to discard.

`raw_digest_with_token` provides the same cooperative cancellation for raw byte
hashing without changing `raw_digest` or decompressing input.

## Memory and performance

FASTA and FASTQ stream sequence bytes (and FASTQ quality bytes). Header length,
record count, identifier length and retained read components determine their
memory use. The in-memory trie sorts routing and entry hashes before reduction.
Disk-indexed FASTA, JSON and FASTQ stream sorted entries into the same reducer,
keeping the trie stack bounded by digest bit length. For wide containers or many
reads, the backing index and its sorted scans replace the in-memory sorting
buffer. The comparison API still uses in-memory maps of child identities and
digests.

### Storage benchmark

These local release-build observations used BLAKE3, Merkle tries and the serial
pipeline, and include process launch overhead. JSON inputs contain one object
with generated integer values and distinct keys. FASTQ inputs contain distinct
read names, 150 bases and 150 quality characters per read, fingerprinted in
order-independent mode as single observations.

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

Adaptive indexing kept peak memory near 68 MiB as the FASTQ read count tripled.
Forcing a disk index from the start reduced peak memory further at the cost of
building a disk index even for small files.

### Parallel pipeline benchmark

A release build on an AMD Ryzen 9 7900 (24 logical CPUs) fingerprinted 150,000
reads of 150 bases in order-independent Merkle mode. Each configuration was run
three times in shuffled order; times and peak process RSS are medians. The plain
47.44 MB file uses the same generated reads as the storage benchmark; the gzip
file uses seeded varied sequences and quality strings (26.13 MB compressed). All
configurations for each input returned identical root digests.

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

One worker reduced median elapsed time by about 21% for the plain input and 22%
for the gzip input at the default threshold. Additional hash workers did not
improve the median on these workloads. The results support one worker as the
initial default where enough CPUs are available.

Run the release example to measure root generation and select the index
threshold for path-based FASTA, JSON or FASTQ. It prints whether the disk index
was used and the root digest. The optional final FASTQ argument selects the
number of hash workers.

```sh
cargo build --release -p structural-fingerprint --example structural_benchmark
target/release/examples/structural_benchmark fasta tests/data/ecoli-k12.fasta
target/release/examples/structural_benchmark json experiment.json 50000
target/release/examples/structural_benchmark fastq reads.fastq.gz 50000 0
target/release/examples/structural_benchmark fastq reads.fastq.gz 50000 1
```

The example also accepts input from stdin when the path is omitted; in that case
indexing always stays in memory. Use a process resource usage tool for peak RSS.

## Additional format adapters

`formats::Document` accepts a `structural::Format` and uses the shared manifest,
hashing, comparison and indexing APIs for all 31 formats.

```rust
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::Format;

let manifest = Document::from_bytes(Format::Csv, b"name,value\nx,1\n")
    .structural()?;
# Ok::<(), std::io::Error>(())
```

All other formats use structural ordering by default and support only
`Mode::Structural`. Each format has its own artifact identity; cross-format
comparisons require a separately defined conversion contract.

| Formats | Normalized structure |
| --- | --- |
| CSV, TSV | Ordered rows and cells, including the first row. Quoting and line endings are decoded. Rows must have consistent widths. |
| JSON Lines | Ordered JSON values, one per line. Duplicate keys and blank lines are rejected. |
| TOML, YAML | Typed values, mappings and ordered sequences. Mapping order is ignored. YAML tags and non-string keys are retained. |
| BED, GFF3, GTF | Ordered features with named columns and directives. GFF3 and GTF attributes are decoded into mappings. GFF3 embedded FASTA is fingerprinted using the FASTA structural specification. |
| VCF, BCF | Parsed headers and ordered variant fields through the VCF reader and writer. |
| SAM, BAM, CRAM | Parsed headers and ordered alignment fields through the SAM writer. Supply a CRAM reference with `with_reference_fasta` when required. |
| GenBank, EMBL | Ordered records, metadata and sequence content hashes. GenBank uses parsed features. EMBL retains section lines and normalizes sequence case and wrapping. |
| Newick | Ordered rooted trees with labels, branch lengths and comments. |
| XML, GraphML | Expanded element and attribute names, text and ordered children. GraphML uses XML structure. |
| Matrix Market | Matrix dimensions, storage and values. Coordinate entries form an unordered multiset with duplicates retained. Symmetric array storage follows Matrix Market column-major ordering. |
| NPY, NPZ | Dtype, shape, storage order and logical payload bytes in 4 KiB hash chunks. NPZ members are keyed by name. Pickled object arrays are rejected. |
| Arrow, Parquet | Schema and ordered rows. Arrow IPC files and streams are accepted. Non-finite floating-point values and duplicate field names are rejected. |
| HDF5, NetCDF | Groups, attributes, datasets or variables, dimensions and content chunks. Unsupported variable-length or user-defined types return errors where applicable. |
| SQLite | Schema and typed table rows, sorted as a multiset. SQL definitions remain significant. |
| TAR, ZIP | Members keyed by name, with member type and content hashes. Duplicate names are rejected. Archives are never extracted. |

All format adapters emit native structural nodes from buffered input. Seek-based
ZIP, NPZ, Arrow IPC files, Parquet, SQLite, HDF5 and NetCDF use temporary files
when reading decoded streams. Arrow and Parquet process record batches, HDF5 and
NetCDF numeric payloads use bounded hyperslabs, and text formats consume records,
statements or parser events. Parser buffers may retain an individual record,
scalar, chunk, metadata set or TOML table definition. For path inputs,
`with_disk_index_threshold` controls spilling of the shared structural index and
`with_workers` controls structural batch hashing. Use `structural_indexed` to
stream the resulting manifest.

YAML, Matrix Market, SQLite, Arrow, Parquet and GenBank use native structural
encodings rather than generic JSON-normalized nodes. Incompatible
specifications require regeneration before comparison.

Payload chunk hashes use BLAKE3. Array byte order and storage order remain
significant.
