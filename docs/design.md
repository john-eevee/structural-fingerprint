# Design

The adopted direction is **"04 · Phase 1 — Local DAG executor and
reproducibility"** (Stage: Adopted; Area: Runtime). Phase 1 covers local
execution only. None of it is implemented in this repository yet.

An experiment is a first-class value: you can inspect its dependencies, derive
another experiment from it, replay a run, compare results. The pipeline runs:

```text
Document -> Parse -> Validate -> Plan -> Execute locally -> artifact store + run manifest -> Compare runs
```

The boundaries in that pipeline are `DocumentParser`, `WorkflowValidator`,
`Planner`, `Executor`, `Runtime`, `ObjectStore`, `ChecksumStrategy`,
`RunRepository` and `ReproducibilityVerifier`.

## Identity and digests

The design separates two identities: **content** identity (whether the same
bytes can be reused under a compatible contract) and **provenance** identity
(how those bytes came to exist).

Digests form a Merkle DAG, with canonical hashing and explicit field
boundaries:

```text
definition     = H(script, parameters, inputContracts, outputContracts)
inputs         = H(inputPort -> artifactDigest)
environment    = H(runtime, executables, relevantVariables, platform)
outputs        = H(outputPort -> artifactDigest)
executionKey   = H(definition, inputs, environment)
resultIdentity = H(executionKey, outputs)
nodeDigest     = H(resultIdentity, namedUpstreamNodeDigests)
workflowDigest = H(workflowDefinition, namedTerminalNodeDigests)
```

The execution key indexes candidate results; the result identity requires
actual outputs. Worker assignment, timestamps and completion order live in the
run log, not in the digest.

## Six modes

| Mode        | Behaviour                                                                        |
| ----------- | -------------------------------------------------------------------------------- |
| **Plan**    | Validate and explain predicted execution and reuse without running.              |
| **Run**     | Execute with verified cache reuse.                                               |
| **Replay**  | Execute every step with reuse disabled.                                          |
| **Verify**  | No reuse; compare against the baseline and stop at the first mismatch.           |
| **Resume**  | Recover completed work from an interrupted run and retry unfinished local steps. |
| **Compare** | Inspect two existing records without executing.                                  |

## Verification and failure

**FailFast** is the only Phase 1 verification policy. Verify disables result
reuse and compares each step against the immutable baseline before releasing
its dependents. On the first checksum mismatch, the run is marked `Diverged`
and work stops graph-wide in one scheduler decision; running siblings are
requested to cancel. Divergent artifacts are retained out of the trusted cache,
the baseline is left unchanged, and the expected and actual digests plus the
fingerprint are recorded. A process failure marks the run `Failed`; user
cancellation marks it `Cancelled`; a checksum mismatch marks it `Diverged`.

## Fork

Fork creates an entirely new experiment. The parent's verification stays
`Diverged`, while the child gets a fresh experiment ID, its own run history,
and a baseline only after its first successful run. The record includes the
parent experiment ID, originating run ID, divergence evidence and adopted
artifact references. An open choice is whether to freeze the observed output
of a divergent step (B) as child input or recompute B against the adopted
digest; whichever claim the child makes is recorded.

## Local persistence

The design's local layout is:

- `.workbench/objects/sha256/<prefix>/<digest>` — immutable artifacts;
- `.workbench/runs/<run-id>/` — `workflow.json`, `manifest.json` and
  `steps/<step-id>/`;
- `.workbench/cache/index.sqlite` — rebuildable cache index;
- `.workbench/work/temporary/` — temporary working data.

Immutable artifacts and run records are independent of the cache index, and an
interrupted write must never become a cache hit.

## Worked example and acceptance tests

A worked example (`Dataset -> A, B -> C -> Report`) has Compare report B as
the first unexplained difference and C as downstream of B. The evidence table
maps "definition differs", "input differs", "environment differs", "only
output differs", "only upstream provenance differs" and "all match" to their
interpretations.

Proposed acceptance tests include: swapping the completion order of A and B
leaves the workflow digest unchanged; swapping artifacts between named ports
changes the input digest; changing B's output under identical conditions makes
Verify record both digests, end `Diverged` and never start C; sibling
cancellation; divergent bytes are inspectable, the baseline is unchanged and
they are excluded from the trusted cache; changing A's script while preserving
its output keeps C reusable while changing provenance; a missing cached object
makes Run reject an incomplete hit; interrupting C and resuming keeps only
validated results; incompatible reference identities are blocked by validation
before any process starts.

## Other proposals (not adopted)

Three earlier design studies are **proposals only**, not adopted:

- **01 · Inspect a dependency and compare runs** (Proposed) — an interface
  study named "Atlas" using fictional data: a dependency edge showing required
  versus supplied reference, comparing runs and a selectable result delta.
- **02 · What makes a connection valid?** (Proposed) — typed ports carrying a
  reference identity `R`. The same verified reference and coordinate convention
  is allowed; different identities show both sources and block the affected
  task; an unknown identity keeps the plan unresolved and asks for evidence;
  the same reference with incompatible coordinate conventions requires an
  explicit conversion with its own history. As the design notes: "A digest
  identifies bytes; it cannot establish that someone assigned the right
  reference to a file."
- **03 · Reuse, replay and recovery** (Proposed) — four intents: reuse a
  result, replay a run, recover an interruption and change an experiment.

An illustrative CLI appears on the project page, but it is **not final and not
implemented**; none of these commands exist yet:

```sh
viinovi run experiment.pkl
viinovi verify experiment.pkl
viinovi inspect artifact
viinovi trace artifact
viinovi audit experiment
viinovi fork experiment
viinovi lineage experiment
viinovi export experiment
```

## Exploratory research

The research notebook is exploratory and does not change Phase 1. It collects
reproducibility problems and opportunities, with hypotheses around microVM
snapshots, the EBOM (Experiment Bill of Materials) and its component formats
(SPDX/CycloneDX, machine, RO-Crate/GA4GH refget, W3C PROV / Workflow Run
RO-Crate, BioCompute Objects, randomness, runtime evidence), guest-kernel eBPF
observation of dependencies in a microVM, and reconciling declared against
observed dependencies: Confirmed = D ∩ O, Undeclared = O − D, Unused = D − O,
with Discover, Audit and Strict policies.

Two experiments in the notebook reported findings relevant to evidence design:
identical output checksums can coexist with observed undeclared file accesses;
and detailed eBPF event streams can lose events under saturation — reported
loss of 13,630 of 300,027 hook events at 1 perf-buffer page per CPU and 105,981
at 64 pages per CPU — while kernel-side aggregate counts still matched an
independent 100,000-open control. The implication recorded there is that
aggregate ledgers and detailed witness streams should be separate evidence
artifacts.
