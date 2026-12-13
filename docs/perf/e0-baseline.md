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

## Golden stability

Checks that `testdata/golden/` gives the same bits on repeated runs, in the Debug and Release
profiles, and records whether the automatic HiGHS thread count changes them. No golden file was
recaptured and the bless mode was never used.

- Reference commit: `fc74a1c4edcf424befbf6911dc230b3641d14449` (`git rev-parse HEAD`; the tree was clean).
- Header versions (identical in the 11 `bits.golden` files): `labdessem golden v2`,
  `lock=rustc 1.100.0, good_lp 1.15.0, highs 2.0.0, highs-sys 1.12.1`, `profile=debug`, `threads=1`.
- repeat: 3/3 pass
- release: pass
- Scope of each run: 15 tests (the 11 variants, `golden_directories_match_the_variant_table` and 3
  helper tests of the harness), all passed; `git status --porcelain testdata` was empty after every run.
- Threads `auto`: see the table below. A failure there would not be a gate.
- Wall times, from `/usr/bin/time -f %e`:

| Run | Command | Wall (s) | Test binary (s) |
|-----|---------|----------|-----------------|
| repeat 1 | `cargo test -p labdessem-cli --features slow-tests golden` | 66.85 | 61.65 |
| repeat 2 | same | 66.54 | 61.60 |
| repeat 3 | same | 139.26 | 56.29 |
| release | `cargo test --release -p labdessem-cli --features slow-tests golden` | 11.80 | 11.70 |
| threads auto | `LABDESSEM_GOLDEN_THREADS=auto cargo test -p labdessem-cli --features slow-tests -- golden_v0_oficial golden_v2_laco_de_cortes` | 15.50 | 15.43 |

- Repeat 3 is slower because cargo rebuilt `highs-sys`, `highs`, `good_lp` and the three crates above
  them (1m12s) before running; the sources were unchanged, and the cause was not investigated (a
  `rust-analyzer` server of the editor was running in the same workspace). The golden still matched
  after that rebuild.
- The release time excludes the compilation: the same command was first run with `--no-run`
  (79.79 s, a cold `target/release`), then timed. The Debug runs were already compiled, except for
  the rebuild of repeat 3.

Threads `auto` (Debug, `LABDESSEM_GOLDEN_THREADS=auto`, record only):

| Variant | Result | First differing key |
|---------|--------|---------------------|
| `v0_oficial` | pass | none |
| `v2_laco_de_cortes` | pass | none |

CMake build type of HiGHS, from `find target/debug target/release -path '*highs-sys*' -name CMakeCache.txt -exec grep -h '^CMAKE_BUILD_TYPE:' {} + | sort | uniq -c`:

```text
     20 CMAKE_BUILD_TYPE:STRING=Debug
     10 CMAKE_BUILD_TYPE:STRING=Release
```

The 20 `Debug` lines are not HiGHS: they come from the `CMakeFiles/_CMakeLTOTest-C/bin` and
`CMakeFiles/_CMakeLTOTest-CXX/bin` probe projects that CMake creates inside each HiGHS build (2 per
build, 10 builds). Restricted to the cache of the HiGHS build itself,
`find target/debug target/release -path '*highs-sys*' -path '*/out/build/CMakeCache.txt' -exec grep -h '^CMAKE_BUILD_TYPE:' {} + | sort | uniq -c`
prints `10 CMAKE_BUILD_TYPE:STRING=Release`: 9 caches in `target/debug` and 1 in `target/release`,
none `Debug`. HiGHS is built in Release by both cargo profiles (`highs_release` is a default feature
of `highs-sys 1.12.1`), which agrees with the identical bits of the Debug and Release golden runs.

## Conversion diagnostics (Q8)

`labdessem_solver::conversion::conversion_diagnostics` counts what `model_to_lp_template` drops or overwrites
in silence. The golden harness sums it over the models each `Run` variant solved, one per distinct solve mode of its
steps, plus the max swallowing rows when the run has them (`engmax=yes`). `modes` names the first step of each mode.
The lines below are the harness's stderr output (`cargo test -p labdessem-cli --features slow-tests golden -- --nocapture`).

- v0_oficial: modes=MILP,LP-CALC-CMO engmax=yes dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- v4b_sem_rede_lp: modes=MILP,LP-CALC-CMO engmax=no dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- v1_congestao_dois_sentidos: modes=MILP,LP-CALC-CMO engmax=yes dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- v2_laco_de_cortes: modes=LP,MILP,LP-CALC-CMO engmax=yes dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- v3_lp_fixed: modes=LP,MILP,LP-FIXED engmax=yes dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- v4a_sem_rede_modo1: modes=LP,MILP,LP-CALC-CMO engmax=yes dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- r77_engmax0: modes=MILP,LP-CALC-CMO engmax=no dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- r77_fpha_calculada: modes=MILP,LP-CALC-CMO engmax=no dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- r77_uch1: modes=MILP,LP-CALC-CMO engmax=yes dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- g8_familias: modes=MILP,LP-CALC-CMO engmax=yes dropped_terms=0 dropped_objective_terms=0 overwritten_objective_terms=0 duplicate_names=0
- not covered: flow cut rows, network flow slack columns and operational limit slack rows (built by pub(crate) helpers of labdessem-simulation); g6_erro_engolimento (the run ends in an error)
- verdict: zero
