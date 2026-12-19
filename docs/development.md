# Development

`mise` pins the toolchain and exposes every check as a task. Plain
`cargo build` and `cargo test` work without any of the extra tools; only Rust,
`rustfmt` and Clippy are needed to compile and test the crate.

## Workspace layout

The root `Cargo.toml` is a virtual manifest: `members = ["crates/*"]`, with
shared package metadata and lint levels under `[workspace.package]` and
`[workspace.lints]`. `crates/stemma` is the only member so far and inherits
both via `.workspace = true`; new crates go under `crates/` and are picked up
by the glob. There is no root package, so the tasks operate on the workspace.

## Setup

```sh
curl https://mise.run | sh
mise trust          # once per clone; mise.toml carries tool options
mise install        # install the pinned tools
mise run setup      # validate hk.pkl and install the Git hooks
mise run check      # the fast local quality gates
mise run ci         # check plus dependency audit
```

`mise.toml` pins Rust 1.100.1 (minimal profile, `clippy` and `rustfmt`,
`mr_boxington = true`), mr-boxington 1.32.0, hk 2.15.0, Cocogitto 7.0.0,
cargo-deny 0.22.3, cargo-audit 0.23.0, cargo-nextest 0.9.152, cargo-machete
0.10.1 and bacon 3.26.0. `rust-toolchain.toml` pins the same Rust version for
`rustup` users; bump both together.

## Tasks

| Task         | What it does                                                             |
| ------------ | ------------------------------------------------------------------------ |
| `setup`      | Validates `hk.pkl` and installs the hooks with `hk install --mise`.      |
| `fmt`        | Runs `cargo fmt --all`.                                                  |
| `fmt-check`  | Checks formatting without modifying files.                               |
| `clippy`     | Clippy over the workspace, all targets and features, with `-D warnings`. |
| `test`       | Nextest over the workspace, then the doctests Cargo owns.                |
| `unused`     | `cargo machete --with-metadata`.                                         |
| `commits`    | `cog check` over the commit history.                                     |
| `deny`       | `cargo deny --locked check bans licenses sources`.                       |
| `advisories` | `cargo audit` against RustSec.                                           |
| `audit`      | `deny` then `advisories`.                                                |
| `check`      | `fmt-check`, `clippy`, `test` and `unused`.                              |
| `ci`         | `check` then `audit`.                                                    |
| `bacon`      | Runs bacon in the foreground for continuous feedback.                    |

`check` and `ci` use `depends`, so shared prerequisites run once. The
`.config/nextest.toml` `default` profile stops at the first failure; the `ci`
profile does not, and CI selects it with `NEXTEST_PROFILE=ci`.

There is no hosted CI workflow in this repository at present; the mise tasks
above are the gates.

## Git hooks and commit messages

`hk.pkl` defines three hooks: `commit-msg` runs `cog verify` on the commit
message; `pre-commit` runs `mise run check` with `fix = false` and
`stash = "none"`, so a commit never modifies the working tree; and `check` runs
the same gates on demand. There is no `pre-push` hook. `cog.toml` sets
`ignore_merge_commits = true` and `ignore_fixup_commits = true`. Bypass a hook
for one commit with `HK=0 git commit ...`.

## Dependency policy

`mise run deny` checks bans, licences and sources, not advisories; `mise run
advisories` owns RustSec advisories separately so one failure does not hide the
other. `deny.toml` allows MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception,
BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Zlib and MPL-2.0, and denies
wildcard requirements, unknown registries and unknown Git sources;
`multiple-versions` is a warning. Because the workspace manifest sets
`publish = false`, `licenses.private.ignore = true` keeps the repository's own
unpublished crates out of the licence check.

## Lint policy

Lint levels live in the workspace manifest under `[workspace.lints]` and are
inherited by each member: `unsafe_code = "forbid"`, `missing_docs = "warn"`,
Clippy `pedantic = "warn"`, and `unwrap_used`, `expect_used`, `panic`, `todo`,
`unimplemented` and `unreachable` are denied. A failure is returned as an error
rather than aborting the process. `clippy.toml` exempts test code from the
unwrap, expect and panic restrictions. `bacon.toml` provides `check`, `clippy`,
`test` and `doc` jobs.

## Build cache

With mise, `mr_boxington = true` routes `cargo` through `mbx` inside
`mise run` and `mise exec`, sharing compilations across checkouts. `target` is
a symlink into that cache, which is why `.gitignore` lists `/target` without a
trailing slash.
