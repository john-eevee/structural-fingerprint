# Stemma

**Design phase**

> Every experiment has an ancestry.

Stemma is a computational experiment workbench: a tool for reproducible
computational experiments, organised around experiment ancestry. Its former
working title was "Reproducible Computational Experiment Workbench". The name
comes from a _stemma codicum_, the genealogical tree of manuscripts used in
textual scholarship to localise differences between versions — an analogue for
experiment lineage, forks, baseline divergence and execution evidence.

The design is organised around two questions: "Can I tell whether two results
belong together before I spend hours computing the next one?" and "Can I
explain a difference months later, when I've forgotten what I changed?"

## Documentation

- [Goals](docs/goals.md) — the problem, core aims and scope.
- [Design](docs/design.md) — the adopted Phase 1 design, identity and digests,
  modes, verification, fork, proposals and exploratory research.
- [Fingerprint specification](docs/fingerprint-specification.md) — hashing families,
  all 31 format encodings and compatibility rules.
- [Structural fingerprints](docs/structural-fingerprints.md) — format-aware
  digests, comparison, manifests and benchmarks.
- [Fingerprint correctness proof](docs/fingerprint-proof.md) and
  [Lean verification](proofs/README.md) — equivalence, Merkle trie correctness,
  storage and execution invariance.
- [Development](docs/development.md) — setup, tasks, hooks, lint and dependency
  policy.

## Licence

Released under the Free Use, No Resale License (FUNR) v1.0. See
[`LICENSE`](LICENSE).
