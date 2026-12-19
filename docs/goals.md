# Goals

Stemma is a computational experiment workbench: a tool for reproducible
computational experiments, organised around experiment ancestry. Its former
working title was "Reproducible Computational Experiment Workbench".

## The problem

Can you tell whether two results belong together before spending hours
computing the next one? Can you explain a difference months later, when you
have forgotten what changed? Stemma is being designed around those two
questions.

The name comes from a _stemma codicum_: the genealogical tree of manuscripts
used in textual scholarship to localise differences between versions — an
analogue for experiment lineage, forks, baseline divergence and execution
evidence.

## Core aims

- **An experiment as a first-class value.** You can inspect its dependencies,
  derive another experiment from it, replay a run and compare results.
- **Two kinds of identity.** Content identity asks whether the same bytes can
  be reused under a compatible contract. Provenance identity records how those
  bytes came to exist. The same bytes from a changed implementation can be
  reused while the new run records the changed history.
- **Explanation, not just detection.** A divergence should name the affected
  step, the output port, the expected and actual digests, and the downstream
  work that depended on it.
- **Lineage over overwriting.** A failed or divergent run is preserved, and
  forking creates a new experiment with its own history and baseline.
- **Evidence in ordinary execution.** Capture provenance while work runs,
  rather than reconstructing it later for publication.

## Vocabulary

| Term       | Meaning                                  |
| ---------- | ---------------------------------------- |
| root       | the original experiment                  |
| lineage    | an experiment's ancestry                 |
| branch     | an independent fork                      |
| divergence | a departure from the baseline           |
| artifact   | preserved computational material         |
| witness    | execution evidence                       |
| EBOM       | inventory of experimental conditions     |

## Scope of Phase 1

Phase 1 covers **local execution** with a DAG executor and strict
reproducibility verification. The GUI, distributed workers and microVM
snapshots remain separate design explorations. Exact checksums are evidence of
byte identity, not proof of scientific validity; equivalence criteria beyond
exact matching are future work.

The research notebook's themes — environment preservation, the Experiment Bill
of Materials (EBOM), and runtime dependency auditing — are exploratory and do
not change the adopted Phase 1 scope.

## Status

Design phase. No Stemma functionality is implemented yet; the repository
currently holds a minimal Rust workspace skeleton (`crates/stemma`) and its
development tooling. See
[design](design.md) for the adopted direction and
[development](development.md) for the tooling.
