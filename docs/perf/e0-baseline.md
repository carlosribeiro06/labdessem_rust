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

## Measurement

The "before" numbers that E1 to E4 cite. The section records measured values of the unchanged
code and nothing else.

- machine: Intel(R) Core(TM) Ultra 7 265U, 14 CPUs, 15.35 GiB, 6.18.58.1-microsoft-standard-WSL2, glibc 2.39, cc 13.3.0, fma yes
- commit: 2c281842e23815bc48245f00140adc3faeb59e9a (the library, solver and CLI code measured; the only code change on top of it is the six phase fields that `heap_profile.rs` prints on each `step=` line, committed with this section)
- profile: profiling (release + line tables)
- highs threads: 1
- cpu profiler: none available (perf, valgrind, heaptrack, flamegraph absent)
- heap profiler: dhat 0.3.3, through the `heap_profile` test binary; `max_bytes` is the heap at the global peak
- 24barras: wall_median_s=1.02 max_rss_kb=50636 dhat_max_bytes=22658218 dhat_total_blocks=601276 dominant_phase=solver (97.81%)
- synthetic: wall_median_s=5.906 max_rss_kb=249796 dhat_max_bytes=132938075 dhat_total_blocks=3011094 dominant_phase=solver (96.79%)
- runs (sorted, 5 each, spread under 20% of the median, so no `noise` line): 24barras 1.01 1.02 1.02 1.03 1.09 s; synthetic 5.688 5.699 5.906 6.094 6.194 s
- solver phase: includes the F1 row assembly scan in HighsSolver::build_and_solve (O(rows x nnz)); the ticket-051 recommendation is read from the post-F1 numbers of ticket-039

What each number measures:

| Number | 24barras | synthetic |
|--------|----------|-----------|
| `wall_median_s` | `/usr/bin/time -f %e` of `labdessem run <copy> --threads 1`: the whole process, CSV write included | `wall_s` of `heap_profile synthetic --no-dhat`: generating the case plus the simulation |
| `max_rss_kb` | `Maximum resident set size` of one `/usr/bin/time -v` run of the CLI | largest `Maximum resident set size` of the 5 `/usr/bin/time -v` runs of the `heap_profile` binary |
| `dhat_*` | `heap_profile 24barras`: reading and simulation only, no CSV write | `heap_profile synthetic`, one run under dhat |
| phases | `step=` lines of `heap_profile 24barras --no-dhat` | `step=` lines of `heap_profile synthetic --no-dhat` |

- Wall time comes only from runs without dhat. The dhat runs took `wall_s=2.103` (24barras) and `wall_s=12.060` (synthetic) and are not used for time.
- The heap peak (`dhat_max_bytes`) and the RSS (`max_rss_kb`) measure different things; neither replaces the other.
- The CLI `phases:` line carries no `stage_total`, so the sums and `other` of both cases come from the
  `step=` lines of `heap_profile`, which print the six fields of `PhaseTimes`. For 24barras the run is the median of 5
  `--no-dhat` runs by `wall_s` (1.068 1.075 1.119 1.137 1.140 s; the 3rd is used). The synthetic run is the
  median run of the 5 above (run 4, `wall_s=5.906`).
- `other` = sum of `stage_total` minus the sum of build, template, solver and extract. Percentages are over the sum of `stage_total`.
- The `solver` phase covers `load_model` plus `solve`: the row assembly of `HighsSolver::build_and_solve`
  (labdessem code), good_lp building the HiGHS problem, and the HiGHS solve. It does not separate good_lp from HiGHS.

### 24barras

`examples/24Barras`, in a copy (`run` writes `RESULTADOS/` inside the case), `--threads 1`, 2 steps, `cuts=1632 network_slack=0 limit_slack=0`.

`phases:` lines of the median CLI run (the 3rd of 5 after `sort -n`, run 5, 1.02 s):

```text
  MILP #01 | obj = 4497678.4970 | violations = 0 | time = 0.724s
    phases: build 0.006s | template 0.005s | solver 0.718s | extract 0.000s | relaxed 0
  LP-CALC-CMO #01 | obj = 4497678.4970 | violations = 0 | time = 0.277s
    phases: build 0.004s | template 0.005s | solver 0.271s | extract 0.000s | relaxed 0
```

Phases summed over the steps (from the `heap_profile 24barras --no-dhat` median run):

| Phase | Sum (s) | % of stage_total |
|-------|---------|------------------|
| model_build | 0.012152 | 1.10 |
| template | 0.011208 | 1.01 |
| solver | 1.083171 | 97.81 |
| extraction | 0.000010 | 0.00 |
| other | 0.000862 | 0.08 |
| stage_total | 1.107403 | 100.00 |

| Step | Rows | Columns | total_s |
|------|------|---------|---------|
| MILP#01 | 6742 | 2885 | 0.799406 |
| LP-CALC-CMO#01 | 6742 | 2885 | 0.307997 |

dhat: `max_bytes=22658218 max_blocks=97248 total_bytes=126275222 total_blocks=601276`.

### synthetic

Named case of ticket-020, copied from the `heap_profile case=` line:
`heap_profile case=synthetic seed=2026 dims=buses:150,branches:250,thermals:60,hydros:20,submarkets:4,periods:24,factor:4.0`.
Result of the run: `cuts=36 network_slack=0 limit_slack=0`, so the case solves without slack, as ticket-020 fixed.

The dimensions are smaller than the 300 buses, 500 branches and 48 periods of the ticket texts: at that size
one `LP-CALC-CMO` solve (52993 rows x 8468 columns) took 217-230 s and a run took 240-387 s without dhat
(commit `a47f07e` records the factor search at both sizes).

RSS of the 5 runs (kB, in run order): 249632 249796 249604 249768 249640.

Phases summed over the steps (median run, run 4):

| Phase | Sum (s) | % of stage_total |
|-------|---------|------------------|
| model_build | 0.094484 | 1.66 |
| template | 0.078723 | 1.38 |
| solver | 5.522231 | 96.79 |
| extraction | 0.000027 | 0.00 |
| other | 0.009820 | 0.17 |
| stage_total | 5.705285 | 100.00 |

| Step | Rows | Columns | total_s |
|------|------|---------|---------|
| LP#01 | 2497 | 4244 | 0.023597 |
| LP#02 | 2565 | 4244 | 0.030899 |
| LP#03 | 2569 | 4244 | 0.031923 |
| MILP#01 | 2569 | 4244 | 0.031859 |
| LP-CALC-CMO#01 | 14497 | 4244 | 5.587007 |

dhat: `max_bytes=132938075 max_blocks=965719 total_bytes=571741153 total_blocks=3011094`.

### Reproduce

`<heap_profile>` is the path `cargo test --no-run` prints on the `Executable tests/heap_profile.rs (...)` line.
With cargo 1.100 it is `target/profiling/build/labdessem-simulation/<hash>/out/heap_profile-<hash>`, not under `target/profiling/deps/`.

```bash
cargo build --profile profiling -p labdessem-cli
cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run
W=$(mktemp -d); cp -r examples/24Barras "$W/c"
/usr/bin/time -f %e target/profiling/labdessem run "$W/c" --threads 1    # 5 runs, median is the 3rd after sort -n
/usr/bin/time -v target/profiling/labdessem run "$W/c" --threads 1      # Maximum resident set size
<heap_profile> 24barras                                                   # dhat
<heap_profile> 24barras --no-dhat                                         # step= lines with phases
/usr/bin/time -v <heap_profile> synthetic --no-dhat                       # 5 runs
<heap_profile> synthetic                                                  # dhat
```
