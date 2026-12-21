# Lean verification of structural fingerprints

[`Fingerprint.lean`](Fingerprint.lean) is a machine-checked mathematical model
of version 2 of the [fingerprint specification](../docs/structural-fingerprints.md).
It uses Lean 4.37.1 and Lean's standard library, with no Mathlib dependency.
The [written proof](../docs/fingerprint-proof.md) explains the construction and
its relationship to the Rust implementation.

## Verify the proof

Install [Elan and Lean](https://lean-lang.org/install/), then run:

```sh
cd proofs
lean -DwarningAsError=true Fingerprint.lean
```

The `lean-toolchain` file pins [Lean 4.37.1](https://github.com/leanprover/lean4/releases/tag/v4.37.1).
The file prints the axiom dependencies of its principal theorems. Warning-as-error
verification rejects unfinished declarations. The proof uses no `sorry`, `admit`,
user-defined axioms, or trusted native computation. The audited theorems depend
at most on Lean's standard logical axioms `propext`, `Classical.choice`, and
`Quot.sound`; the hash-only reducer theorem has no axiom dependencies.

## Mechanically verified claims

| Claim | Main theorem(s) |
| --- | --- |
| The exact 32-bit and 64-bit big-endian encodings and length-prefixed byte framing are injective on representable fields. | `be32_injective`, `be64_injective`, `encodeFields_injective`, `frame_binding` |
| Canonical byte and entry sorting preserves multiplicities, and flat hashes bind their ordered lists or multisets given collision freedom. | `canonicalSort_eq_iff_perm`, `flat_binding` |
| The reference recursive trie and the streaming trie preserve every entry occurrence. The streaming builder succeeds for fixed-width keys with representable split positions. | `Trie.build_flatten`, `Trie.canonicalStreamingTrie_flatten`, `Trie.canonicalStreamingTrie_total` |
| The streaming stack implements recursive right-edge insertion, preserves entries and yields the same digest whether intermediate branches are trees or already-computed hashes. | `Trie.reduceBuckets_eq_extendBuckets`, `Trie.streaming_step_preserves_entries`, `Trie.reduceBuckets_digest` |
| A successfully built trie root commits to all of its entry pairs, including duplicate counts, under the collision assumption. | `Trie.digest_binding`, `Trie.canonicalStreamingTrie_binding` |
| Entry identity, position keys, container kind/count, the aggregate root and the complete artifact specification are bound to their hashes. | `entry_binding`, `position_binding`, `container_binding`, `artifact_binding` |
| Exact normalized FASTA sequence multisets have equal v2 Merkle fingerprints exactly when they are equal as multisets, under the finite collision assumption. Different multisets with equal roots imply a concrete collision. | `sequenceFingerprint_total`, `sequenceFingerprint_equivalent`, `sequenceFingerprint_binding`, `sequenceFingerprint_eq_iff_perm`, `sequenceFingerprint_collision` |
| Exact normalized FASTQ sequence/quality pairs, including duplicate reads, have the analogous complete read-multiset guarantees. Read roles prevent a sequence from matching a quality string. | `readComponent_binding`, `readPair_trie_binding`, `readWitness_exists`, `readMultisetFingerprint_total`, `readMultisetFingerprint_eq_iff_pairPerm`, `readMultisetFingerprint_collision` |
| A sorted permutation of the indexed entries equals the in-memory canonical scan. Mapping and collecting batches in source order equals a serial map. | `sorted_scan_eq`, `ordered_batch_map` |

## Assumptions and scope

The formal model takes the hash function as an argument. A fixed digest-width
hypothesis describes BLAKE3 or SHA-512. Binding theorems use an explicit
collision-freedom hypothesis on the finite computation transcripts. The forward
equivalence results require no such collision hypothesis. Collision-witness
theorems remove that hypothesis and establish existence of distinct hash inputs
with equal outputs when unequal normalized multisets share a fingerprint.

The complete artifact theorems are for FASTA `SequenceMultiset` and FASTQ
`ReadMultiset` using Merkle aggregation. Generic framing, entry, flat, container,
and trie binding theorems supply the components for the other supported modes.
The full normalized-tree equivalence theorem for named and ordered modes and JSON
remains in the written proof.

The streaming construction is modeled explicitly with byte-key sorting, duplicate
buckets, adjacent split indices, and the hash-only reduction. The equality of
that construction with the independently defined recursive partitioning trie for
all sorted inputs is established in the written proof and backed by the Rust
reference test. The Lean reducer has its own machine-checked determinism and
binding theorems, independently of that equality.

Parser normalization, SQLite's actual scan semantics, thread execution, and
refinement of the Lean model by the compiled Rust program remain implementation
obligations. The scan and ordered-batch lemmas verify those abstractions, and the
Rust acceptance tests exercise the concrete implementations. Hash primitive
security and membership-proof verification are outside this model.
