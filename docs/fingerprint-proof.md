# Correctness proof for structural fingerprints (version 2)

The structural fingerprint commits to the normalized, format-specific content
of an artifact under a chosen specification. Equivalent inputs produce equal
fingerprints deterministically. Conversely, if inputs with different normalized
content produce equal fingerprints, a collision occurred in the underlying
hash function during the computation.

This document proves those statements for the construction used by the
[`fingerprint` crate](../crates/fingerprint), including flat aggregation,
compressed Merkle tries, duplicate records, disk-backed indexes and the FASTQ
pipeline. The [format and encoding specification](structural-fingerprints.md)
defines the accepted input formats. The proof reasoning uses mathematical
induction and implementation invariants. A corresponding [Lean model](../proofs/Fingerprint.lean)
machine-checks the core framing, aggregation, streaming-trie and complete FASTA
sequence-multiset and FASTQ read-multiset Merkle theorems. See the [Lean verification
instructions and scope](../proofs/README.md) for the precise mechanized claims.
Refinement of the model by the Rust program and its dependencies remains an
implementation obligation.

## 1. Definitions and assumptions

Let $\mathcal{B}^*$ be the set of finite byte strings. Concatenation is denoted
by $\Vert$. Let $H: \mathcal{B}^* \to \{0,1\}^b$ be the selected deterministic
hash function, with $b=256$ for BLAKE3 and $b=512$ for SHA-512 in this library.

A fingerprint specification is the tuple

$$
\sigma = (v,f,m,a,h),
$$

where $v=2$ is the specification version, $f$ is the format, $m$ is the
comparison mode, $a$ is the aggregation algorithm, and $h$ identifies the hash
function. We consider supported specifications and inputs that the parser
accepts successfully. Assume that lengths, positions, and record counts fit
their integer representations, that input decoding and scalar parsing supply
the normalized fields defined in Section 1.1, and that memory and database
operations implement their documented semantics. The hash interface must
satisfy streaming equivalence: changing the boundaries of successive hash
`update` calls does not change the digest of their concatenated bytes. The
correctness of the fingerprint construction, aggregation, and execution
paths is established below from these assumptions.

**Collision assumption.** When proving the reverse implication, we assume
that no two distinct hash input strings encountered in the executions being
compared have equal outputs under $H$. This is a conditional assumption about
a finite set of hash computations. It is weaker than assuming that $H$ is
injective over all byte strings, which is impossible for a fixed-length output.
No collision assumption is required to prove that equivalent inputs give equal
fingerprints. The proof does not establish collision resistance of either
cryptographic primitive itself.

### 1.1. Normalized artifacts

Write $C_\sigma(x)$ for the normalized content of artifact $x$, before hashing.
Define equivalence by $x\sim_\sigma y$ exactly when
$C_\sigma(x)=C_\sigma(y)$. Equality of a multiset means equality of the
multiplicity of every element. Equality of a list requires equal elements in
the same positions.

| Format | Mode | Normalized content |
| --- | --- | --- |
| FASTA | Structural | List of $(t,s)$ pairs, where $t$ is the full decoded title and $s$ is the sequence with CR and LF bytes removed. |
| FASTA | Order-independent | Multiset of $(t,s)$ pairs. |
| FASTA | Sequence multiset | Multiset of sequence strings $s$. |
| FASTQ | Structural | List of $(t,s,q)$ triples, where $s$ and $q$ are the concatenated sequence and encoded quality strings. |
| FASTQ | Order-independent | Multiset of $(t,s,q)$ triples. |
| FASTQ | Read multiset | Multiset of paired $(s,q)$ strings. |
| JSON | Structural | Typed recursive tree: objects are maps from decoded keys to values, arrays are ordered lists, scalar values have their normalized byte representations. |

In FASTA and FASTQ, $t$ excludes the leading record marker and the line ending.
FASTQ removes LF or CRLF line endings from sequence and quality fields, and
a valid repeated separator title is redundant. The record identifier is the
first ASCII-whitespace-delimited token of $t$. It is a deterministic function
of the title when names are significant and an informational label otherwise.
Decoded sequence and encoded quality characters are case-sensitive and retain
their order within each read. FASTQ requires $|s|=|q|$.

For JSON, object keys and string values are decoded to UTF-8 bytes. Boolean
values have byte representations `0x00` and `0x01`. Null has no payload. The numeric
normalization $N(x)$ is the exact byte string produced by the current
`serde_json` visitor and `serde_json_canonicalizer` for a parsed numeric value.
Two numbers are equivalent under this specification when their $N$ values
match. This definition deliberately incorporates the parser's numeric precision
and canonicalization behavior. It does not assert exact mathematical equality
for arbitrary decimal inputs. Duplicate decoded object keys are rejected.

Structural input sources decompress gzip automatically. The normalized artifact
is therefore defined on decoded content. Raw fingerprinting is a separate
operation over the input bytes, including any compression envelope.

The FASTA parser tracks whether it is at a line start and whether it is reading
a title. A title ends at LF; the sequence hasher receives only sequence chunks
with CR/LF excluded. The FASTQ parser detects its separator only in the
sequence phase. Its line reader carries a pending CR across buffer boundaries,
and the quality phase begins with a remaining-byte count of $|s|$, decreasing
that count by the length of every quality chunk. Successful completion
requires a zero count exactly at a line boundary. Thus neither field wrapping
nor buffer partitioning determines the sequence/quality pairing. The JSON
visitor uses decoded property keys and successive array ordinals from the
parser. These are the points at which the implementation produces the
normalized fields and identities used in the proof. A full verification of the
parsers against all malformed input grammars is outside this construction
proof.

## 2. Unambiguous hash framing

Let $P$ be the literal byte prefix `stemma-structural-v2\0`, with a NUL rather
than the two characters `\` and `0`. Let $L(x)$ concatenate an unsigned
64-bit big-endian byte length and the string $x$:

$$
L(x)=\operatorname{u64be}(|x|)\Vert x.
$$

The framed hash implemented in [`structural.rs`](../crates/fingerprint/src/structural.rs)
is

$$
F_t(x_1,\ldots,x_n)=H(P\Vert L(t)\Vert L(x_1)\Vert\cdots\Vert L(x_n)),
$$

where $t$ is a domain tag. The empty field list has zero fields, distinct from
a list containing one empty field.

**Lemma 1 (unambiguous encoding).** Two framed hash inputs are equal if and
only if their tags are equal and their field lists are equal, including list
length and field boundaries.

**Proof.** Remove the common prefix. Read the next eight bytes as a length,
then read exactly that many bytes. Repeat until the input ends. Because each
length consumes exactly eight bytes, including for an empty field, this
recovers the tag and every field uniquely. Therefore the framing is injective
on tagged field lists. ∎

The raw streaming digests of sequence and quality content have an additional
literal domain prefix and a single unframed variable-length payload:

$$
S_t(x)=H(P\Vert t\Vert\mathtt{NUL}\Vert x),
$$

where $t$ is `fasta-sequence`, `fastq-sequence`, or `fastq-quality`. These
streaming prefixes are mutually distinct and end with a NUL. They are disjoint
from framed hash inputs because the streaming prefix begins with a nonzero
ASCII character immediately after $P$, whereas the 64-bit length of each
specified tag begins with a zero byte. Within a streaming domain, equality
of inputs implies equality of the concatenated payload. The normalizing
parser feeds exactly this payload to the streaming hasher in chunks.

Under the collision assumption, equality of framed hash outputs implies
identity of the tags and fields by Lemma 1, and equality of streaming outputs
implies identical domain and payload.

## 3. Structural construction

Every committed node has a kind tag and a digest $d$. Identities belong to
edges from a parent to its children. In ordinary modes a child has identity
$i$ given by the record identifier, object key, decimal array index, or FASTQ
component name. In FASTA sequence multiset and FASTQ read multiset modes the
identity of a record or read is its own digest, so the original identifier is
irrelevant to the commitment.

Leaves use $F_t$ under their kind tag. A FASTA record is

$$
\begin{aligned}
D_{\mathrm{named}}(t,s) &= F_{\texttt{record}}(t,S_{\texttt{fasta-sequence}}(s)),\\
D_{\mathrm{sequence}}(s) &= F_{\texttt{record}}(S_{\texttt{fasta-sequence}}(s)).
\end{aligned}
$$

A FASTQ read contains child nodes with identities `header`, `sequence`, and
`quality`, in that order, omitting `header` in read multiset mode. Their
digests are respectively

$$
\begin{aligned}
d_t &= F_{\texttt{fastq-header}}(t),\\
d_s &= F_{\texttt{fastq-sequence}}(S_{\texttt{fastq-sequence}}(s)),\\
d_q &= F_{\texttt{fastq-quality}}(S_{\texttt{fastq-quality}}(q)).
\end{aligned}
$$

These children are combined under the container tag `fastq-read`. JSON scalar
nodes frame their normalized values under `string`, `number`, `boolean`, or
`null`. JSON objects and arrays are recursive containers.

### 3.1. Child entries

For a child at ordinal $j$ with identity $i$ and digest $d$, define its entry
value $e$ and routing key $k$:

$$
\begin{aligned}
e &= F_{\texttt{entry}}(i,d),\\
k &= \begin{cases}
F_{\texttt{trie-position}}(\operatorname{u64be}(j)), &
    \text{ordered FASTA or FASTQ root},\\
F_{\texttt{trie-identity}}(i), & \text{otherwise}.
\end{cases}
\end{aligned}
$$

JSON arrays already have unique positional identities: the decimal indices
`0`, `1`, and so on. JSON objects use their decoded property keys, and FASTQ
read components have fixed, distinct role names. In name-independent record
modes, $i=d$ for each record or read. This construction binds a child's identity
to its digest while choosing the appropriate routing scheme.

### 3.2. Flat aggregation

For $n$ child entries, let $E=(e_1,\ldots,e_n)$ in source order for an ordered
container and in unsigned-byte lexicographic order for an unordered container
(JSON object or order-independent/content-multiset FASTA or FASTQ root).

$$
A_{\mathrm{flat}}(E)=F_{\texttt{flat}}(e_1,\ldots,e_n).
$$

Sorting retains repeated values. The empty collection is $F_{\texttt{flat}}()$.

**Lemma 2 (flat binding).** Equal ordered entry lists, or equal entry multisets
for an unordered container, produce equal flat aggregates. Under the collision
assumption, the converse holds.

**Proof.** Sorting is deterministic and maps equal multisets to identical lists
while preserving multiplicities. For ordered collections no sorting occurs.
Equal resulting lists give identical hash inputs. In the reverse direction,
Lemma 1 and the collision assumption recover the complete list from equality
of aggregate outputs. Equality of the sorted lists implies equality of the
underlying multisets. ∎

## 4. Canonical compressed Merkle trie

The Merkle aggregator receives the multiset of pairs $(k,e)$, sorted by $k$
and then by $e$, with each occurrence retained. Consider the distinct routing
keys as fixed-width bit strings ordered lexicographically, most significant bit
first. The following recursive definition gives the reference trie digest
$T(M)$ of an entry multiset $M$.

1. For $M=\varnothing$, define $T(M)=F_{\texttt{trie-empty}}()$.
2. If all entries have the same key $k$, their sorted values are
   $(e_1,\ldots,e_r)$, with $r\geq 1$. Define
   $T(M)=F_{\texttt{trie-leaf}}(k,e_1,\ldots,e_r)$.
3. Otherwise, let $p$ be the length of the longest common bit prefix of all
   distinct keys in $M$. Partition $M$ into the nonempty multisets $M_0$ and
   $M_1$ of entries whose keys have bit $p$ equal to zero and one, respectively.
   Define

   $$
   T(M)=F_{\texttt{trie-branch}}(\operatorname{u32be}(p),T(M_0),T(M_1)).
   $$

The split index is an absolute, zero-based bit index. A compressed trie omits
unary branches. A leaf bucket preserves every occurrence, including repeated
keys and equal key/value pairs.

**Lemma 3 (canonicality and binding).** $T(M)$ is determined uniquely by $M$,
independent of input order. Under the collision assumption, $T(M)=T(M')$
implies $M=M'$.

**Proof.** Induct on the number of distinct keys. The empty case has a single
specified digest. For one key the sorted value list is uniquely determined by
its multiset. For multiple keys the first differing bit and the two resulting
partitions are uniquely determined by the set of keys. Each partition has
fewer distinct keys, so its digest is determined by induction. This proves
canonicality.

For binding, equal outputs imply identical framing inputs under the collision
assumption. The empty, leaf and branch tags are distinct, so two equal roots
must have the same kind. Equal empty roots correspond to empty multisets. Equal
leaf roots imply equal keys and equal sorted value lists by Lemma 1, including
multiplicity. Equal branch roots imply equal split indices and equal left and
right child digests. Apply the same argument recursively to the finite child
tries. Both partitions are equal, so their multiset union is equal. ∎

### 4.1. Equivalence of the streaming trie algorithm

[`merkle_trie.rs`](../crates/fingerprint/src/merkle_trie.rs) computes $T(M)$
using a streaming stack rather than allocating the full tree. It maintains one
open leaf bucket and a stack of pending branches, each containing a split bit
index and a completed left subtree digest.

**Lemma 4 (streaming reducer).** Given entries sorted by $(k,e)$, the
implementation's stack algorithm returns the reference digest $T(M)$.

**Proof.** Entries with equal keys are consecutive. The reducer initializes one
leaf hash with the key and appends every subsequent equal-key value in sorted
order. It therefore produces exactly the reference leaf digest.

Consider the distinct keys seen so far as a sorted prefix of the final key
sequence. Maintain the invariant that the open leaf and the stack describe the
rightmost path of the canonical trie for that prefix. Every stored left
subtree has already been finalized and equals its reference digest. Branch
split indices strictly increase along this path. The invariant holds for a
single initial leaf and an empty stack.

When a new distinct key $z$ follows the previous key $y$, let
$p=\operatorname{lcp}(y,z)$, the length of their longest common prefix. Since
$y<z$, they share all bits before $p$ and have respective bits zero and one
at $p$. In a binary trie all keys sharing a particular prefix occupy a
contiguous interval in sorted order. Every pending branch with split index
greater than $p$ belongs to the interval on the left of the new split. No
future key can enter that interval. The reducer therefore pops these branches,
combining each saved left digest with the accumulated right digest under its
recorded split index. By the invariant, this produces exactly the canonical
completed left subtree at $p$.

An existing pending branch with split index equal to $p$ would already have
entered its right partition, so $y$ would have bit one at $p$; a later sorted
key cannot diverge there with bit zero. Thus for a correctly sorted stream
popping indices greater than or equal to $p$, as the implementation does,
closes precisely the required branches. All shallower pending branches remain
open. The reducer pushes the new split $p$ with the completed left digest and
starts the new right leaf at $z$. The new rightmost path is exactly the reference
trie path, restoring the invariant.

At end of input, all remaining pending right subtrees are complete. Popping
the stack from deepest to shallowest combines them in reference-trie order.
The final digest is $T(M)$. The no-entry case uses the explicit empty tag. ∎

Because every pending split index is between zero and $b-1$ and the indices are
strictly increasing, the stack contains at most $b$ entries. The current leaf
hash has a streaming state whose size is independent of the number of entries
in its duplicate bucket. Accordingly, the reducer needs $O(b)$ stored subtree
digests after the entries are sorted. Obtaining that sorted stream has a
separate storage cost.

**Corollary (subtree stability).** The digest of a fixed prefix's induced trie
is a function of that prefix's entry multiset alone. Inserting or removing an
entry outside that multiset cannot change its digest; compressed branches may
be reparented, and ancestors on the modified path can change. Changing a
routing key itself, such as shifting ordinal positions in an ordered FASTA or
FASTQ file, can change the affected paths. This is why stable record identities
are used for unordered modes.

## 5. Artifact fingerprint theorem

For a container of kind $t$ with $n$ children, the implementation computes

$$
D_t=F_t(\operatorname{u64be}(n), A),
$$

where $A$ is the flat aggregate or Merkle trie root of its child entries.
The final root fingerprint is

$$
F_\sigma(x)=F_{\texttt{artifact}}(
\operatorname{u32be}(v), f,m,a,h,D_{\mathrm{root}}(x)).
$$

The fields $f,m,a,h$ above denote the literal format, mode, aggregation and
algorithm tags defined in the [encoding specification](structural-fingerprints.md).

**Theorem 1 (equivalence and determinism).** For supported $\sigma$ and
successfully processed artifacts $x,y$,

$$
C_\sigma(x)=C_\sigma(y)\implies F_\sigma(x)=F_\sigma(y).
$$

This implication holds without a collision-resistance assumption.

**Proof.** Induct on the finite normalized artifact tree, starting with leaf
values. Equal normalized leaves feed identical domain tags and byte fields to
their hash computations. Sequence and quality streaming hash updates are
identical after concatenation, regardless of how the parser divided them into
chunks. Their digests are therefore equal.

For a container, equality of its normalized children gives equal child
digests by induction. Named identities are determined by normalized data;
content identities are determined by the child digests; indices and component
names are determined by the container structure. Ordered containers therefore
have identical entries at the same positions. Unordered containers have equal
entry multisets including multiplicity. Lemma 2 (flat) or Lemma 3 (Merkle)
gives equal aggregate digests. The child counts and kind tags are equal, so
the container digests are equal. The same reasoning applies recursively to the
root. Since $\sigma$ is fixed, its final framing fields and root digest are
identical. ∎

**Theorem 2 (conditional soundness).** If $F_\sigma(x)=F_\sigma(y)$ but
$C_\sigma(x)\ne C_\sigma(y)$, at least one collision in $H$ occurred among
hash computations performed for $x$ and $y$.

**Proof.** Prove the contrapositive under the collision assumption. Equal
artifact fingerprints imply equal root digest fields by Lemma 1. At a
container, equality of the digests implies equal kind tags, counts and
aggregates. In the flat case, Lemma 2 provides the equal ordered entry lists or
unordered entry multisets. In the Merkle case, Lemma 3 provides equal
multisets of key/value pairs.

Recover the required matching of child entries as follows.

- For flat ordered aggregation, match by list position.
- For ordered FASTA or FASTQ trie aggregation, the distinct ordinals
  $0,\ldots,n-1$ generate distinct position keys under the collision
  assumption. Equal pair multisets therefore match equal ordinals.
- For JSON arrays, the canonical decimal index identities recover positions.
- For JSON objects and FASTQ read containers, identities recover property keys
  or fixed component roles. FASTQ component order is fixed by the format.
- For other unordered record collections, match as multisets, preserving the
  number of occurrences of each entry.

In every case equality of matched entry values implies equality of their
framed identities and child digests. Induct down the finite tree. At leaves,
Lemma 1 plus the streaming domain argument implies equal normalized semantic
payloads. This also applies to the FASTA record construction and to the
sequence/quality children of FASTQ reads. The recovered container matching
is precisely the list, map or multiset equality defined by $C_\sigma$. It
follows that $C_\sigma(x)=C_\sigma(y)$. ∎

The proof is expressed as a collision witness guarantee. Unequal normalized
content with an equal root would force two distinct actual hash inputs to
have the same output somewhere in the computations. No conclusion about
arbitrary biological equivalence follows from structural equivalence.

**Corollaries.** Under the collision assumption:

- Renamed and reordered FASTA sequences match in `SequenceMultiset` mode, and
  renamed and reordered FASTQ reads match in `ReadMultiset` mode.
- Adding or removing one duplicate changes the multiset and the child count,
  hence changes the root. Duplicates are never reduced to a set.
- Swapping FASTQ quality strings between distinct sequences changes the read
  multiset whenever the resulting multiset of pairs differs. Quality strings
  and sequences are never aggregated independently across reads.
- JSON object key order is immaterial. JSON array swaps change the root
  whenever they change the normalized value at a position.
- Ordered FASTA and FASTQ swaps change the root whenever they change the list
  of normalized records.
- Different specifications with the same hash algorithm have distinct artifact
  framing inputs, so they cannot share a root without a collision. Algorithms
  with different digest widths also produce different-width outputs. The API
  compares only equal specifications.

The raw digest is $H(x)$ on the original byte sequence. The same determinism
and conditional soundness hold for byte equality without normalization. Raw
and structural digests are distinct API contracts; a raw input may happen to
be one of the structural construction's hash input strings, so their digest
bytes alone do not establish the contract under which they were generated.

## 6. Storage and execution invariance

Disk thresholds, reader buffer sizes and worker counts are implementation
parameters. They do not appear in $\sigma$ or its root framing.

### 6.1. Adaptive index

[`structural_index.rs`](../crates/fingerprint/src/structural_index.rs) stores
nodes with parent, ordinal, identity, kind, digest and optional aggregation
entry. An unfinished container is assigned its digest only after its children
are available. The invariant for a successfully constructed index is that
these rows describe the same logical tree as an in-memory manifest and every
finished child entry equals the definition in Section 3.1.

**Lemma 5 (storage invariance).** Switching between the in-memory and SQLite
indexes, at any supported threshold, does not change a completed artifact's
fingerprint or logical manifest.

**Proof.** Initially the empty index satisfies the invariant. Each shallow
insertion or complete-subtree insertion records the same identity, ordinal,
kind and digest irrespective of storage backend. Both use the shared
`child_entry` function. Complete subtrees contain already computed digests;
unfinished containers calculate their digest from completed child entries.
Both enforce duplicate JSON object key rejection while allowing repeated
record identities. Every child occurrence gets its own row and position.

A spill copies each existing row, preserving IDs, parent relationships,
ordinals, identities, kinds, digests and entries. It does not normalize or
rehash nodes. Consequently the invariant survives migration, even during
an unfinished container or a partially inserted subtree.

When finishing a container, in-memory aggregation sorts entry bytes according
to the policy in Section 3. SQLite scans ordered BLOB columns `(trie_key,
entry_digest)` for Merkle, `entry_digest` for unordered flat, and `ordinal`
for ordered flat. SQLite BLOB ordering and Rust byte-vector ordering both
compare fixed-width byte sequences lexicographically. All indexed digest
fields have fixed width. See SQLite's [sort-order rules](https://www.sqlite.org/datatype3.html#sort_order). Equal entries may have arbitrary relative order but are indistinguishable
as aggregation inputs, and every occurrence is emitted. The resulting streams
are identical. Both pass those streams to the same reducer and count each
entry. Their finished container digests therefore match, preserving the
invariant. By induction over insertions, migrations and container completions,
the final root and specification are equal.

For manifest materialization, both backends enumerate object children in
binary UTF-8 key order and other children by source ordinal. The temporary
SQLite database uses the default BINARY collation, documented in its
[collation rules](https://www.sqlite.org/datatype3.html#collatingseq). This
gives the same logical tree, including metadata and repeated identities, for the same input.
Streaming manifest serialization emits the same fields from those rows. ∎

This argument is conditional on successful storage operations and the stated
byte-order semantics. I/O failures are errors; a partially constructed index
is not returned as a successful artifact fingerprint.

### 6.2. Shared bounded batch pipeline

[The pipeline](../crates/fingerprint/src/index_pipeline.rs) accepts completed
nodes from the FASTA, FASTQ and JSON parsers. Raw sequence and quality hashes
are computed while reading. The pipeline batches completed siblings, flushing
before opening or closing containers. It prepares entry hashes serially or
with an indexed parallel iterator and inserts the collected results in source
order. Both memory and SQLite storage expose ordered entry scans to the same
aggregation code.

**Lemma 6 (schedule invariance).** Changing the structural hash worker count
cannot change a successfully completed fingerprint or logical manifest.

**Proof.** Each batch is a consecutive source-order list of nodes with their
ordinals and a common parent. Preparation is a deterministic function of each
node, its ordinal, the parent kind and the specification. Indexed parallel
collection preserves input order, so the collected batch equals the serial
map of preparation over that list. Insertion consumes this list once in order.
Flushing before container boundaries preserves the same open and close
ordering as serial insertion. Induction over batches and container closes
therefore gives the same logical index and root by Lemma 5. The ordered-batch
model in Lean captures the map-and-collect property.

The pipeline retains one bounded batch of metadata at a time, with a single
node allowed to exceed the byte target. Raw content is streamed separately.
The trie reduction and index writes remain serial. Peak memory also includes
parser state, the pre-spill index and database overhead.

## 7. Comparison and verification limits

When comparing valid manifests under the same specification, the matching
algorithm first consumes equal identity/digest occurrences, in occurrence
order, then pairs the remaining occurrences of each identity. Every match
removes one occurrence from each side. Any unmatched old occurrence is a
removal and any unmatched new occurrence is an addition. Therefore the number
of matched plus removed occurrences equals the old child count, and the number
of matched plus added occurrences equals the new child count. A matched pair is classified as unchanged when its kind and digest agree.
Otherwise the pair is classified as modified. The process recurses into
matched containers of the same kind. The pairing is deterministic but cannot
recover a unique edit history for repeated identities with different content.
Reordering is reported by changes in rank among matched records.

A persisted digest manifest can be checked for internal consistency by
recomputing container and root digests from its supplied leaves. The leaf
payloads themselves are absent from the manifest, so that check cannot
independently establish that a claimed leaf digest was calculated from a
particular original value or that its metadata is truthful. The supplied
leaf digest and its committed identity are bound by the trusted artifact
root. Metadata excluded by the selected equivalence mode, such as read names
and source order in read multiset mode, need not be authenticated by that root.

Merkle inclusion/exclusion proofs would require a proof format containing a
leaf bucket, split indices and sibling digests (and the enclosing container
path). The present implementation calculates trie branch hashes during
aggregation and persists container roots, so this document establishes the
fingerprint construction's properties, not an existing membership-proof API.

## 8. Executable checks

The proofs describe the construction and its implementation invariants. The
following tests supply concrete checks of those invariants in addition to
the reasoning above:

- [`merkle_trie.rs`](../crates/fingerprint/src/merkle_trie.rs) checks subtree
  stability and duplicate multiplicity, and compares the streaming reduction
  with an independent recursive trie definition over all $4^6$ combinations
  of six two-byte keys and four bucket states, for both hash algorithms
  (8,192 cases).
- [`structural.rs` integration tests](../crates/fingerprint/tests/structural.rs)
  check known encoding vectors, structural equivalence, duplicate counts,
  hierarchical comparison and JSON memory/disk parity.
- [`fastq_integration.rs`](../crates/fingerprint/tests/fastq_integration.rs)
  checks wrapping, quality pairing, content modes, memory/disk parity, worker
  count independence, source order and malformed-input handling.

Those tests exercise particular inputs and execution paths. They complement
rather than replace the conditional correctness proofs above.
