# E0 baseline

This document records the starting point of the memory-efficiency and robustness plan: whether the
workspace passes the epic gate, with which tools, and the proof that the clippy remediation series
did not change any result. Later E0 tickets append their own measurements here.

## Baseline gate

- Evaluated commit: `69c5e15` (tip of `feat/eficiencia-memoria-robustez`; `develop` is at `0efeb69`).
- Tool versions:

```text
rustc 1.100.0 (0ef1bc386 2026-11-09)
cargo 1.100.0 (3acc79c0c 2026-11-05)
clippy 0.1.100 (0ef1bc3860 2026-11-09)
```

- `cargo fmt --all -- --check`: pass (`cargo fmt --all -- --check -l` lists no file).
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: pass (zero warnings).
- `cargo test --workspace`: pass. 565 tests passed, 0 failed, 2 ignored (sum of the 22 `test result:` lines).
- Test count against `develop`: the first measurement on `develop` (`0efeb69`) found 566 passed; the
  one test less is `test_imports_compile`, the temporary test removed with the unused dependencies
  (commit `69c5e15`).
- Style commit files: none.
- Unused dependencies: removed in `69c5e15`; `cargo build --workspace 2>&1 | grep -c 'unused dependency'` prints `0`.
  `Cargo.lock` only lost the `labdessem-solver` edge of `labdessem-io` and the `labdessem-core` edge
  of `labdessem-uc`; no `version` changed.
- git identity: `user.name` is `carlosribeiro06`, `user.email` is set; the operator confirmed the account before the first commit of this ticket.
- gh: absent (`command -v gh` finds nothing, recorded as `NO_GH`). Without `gh`, a pull request is
  delivered as a push, the compare URL and the pull request text in the chat.

## Clippy remediation

Before this ticket, `cargo clippy --workspace --all-targets --all-features -- -D warnings` failed on
`develop` (`0efeb69`) with 126 distinct findings in 38 files of 8 crates, and the first one,
`clippy::module_inception` in `labdessem-core`, blocked the downstream crates. The operator decided to
fix them before E0, in isolated `chore:` commits, one per crate group (tickets 000a to 000f):

| Ticket | Scope | Commit |
|--------|-------|--------|
| 000a | `labdessem-core` | `e00bf99` |
| 000b | `labdessem-uc` | `e7ffe09` |
| 000c | `labdessem-network` | `edacf6c` |
| 000d | `labdessem-model` | `a8805ea` |
| 000e | `labdessem-solver` | `83590dc` |
| 000f | `labdessem-io`, `labdessem-simulation`, `labdessem-cli` | `82b9454` |

The unused-dependency commit `69c5e15` follows the series.

Before/after proof (PAD of the E0 overview):

- Base: `0efeb69` (`develop`), built from `git archive` with its own `CARGO_TARGET_DIR`, release profile.
- After: the branch tip `69c5e15`, release profile.
- Variants compared: `v0` (the official `examples/24Barras`), `l11`, `l11r` and `cong300`
  (the evidence variants of the plan: execution option 2, network 1, UCT 0, UCH 0, EngMax 0).
- Each side ran `labdessem run .` on the four variants and exited with code 0 on all eight runs.
- Compared: the 13 `RESULTADOS/*.csv` files of every variant, byte for byte. Only column 7
  (`TempoResolucaoSeg`) of `resultado_processo_iter.csv` is masked, because it is wall time.
- Result: no DIFF. No FILESET line either: both sides wrote the same 13 files on every variant,
  and no CSV changed, `resultado_cmobar.csv` included.
