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

## E2 measurement

This section measures the E2 changes (tickets 040 to 049b: typed ids instead of names in the model, the conversion, the duals and the flow cuts, and names generated on demand) against the end of E1, with the protocol of `## Measurement` (ticket-022) and of `docs/perf/e1-results.md` (ticket-039), on the same two named cases, on the same machine in the same session. It records measured values and reads them; it changes no code, manifest or golden file.

### Environment

- before: `9a27123886119997c0395a8aca05e9bdbbf95b26` (`feat: complete epic epic-01-ganhos-bit-identicos`), the end of E1 and the direct parent of the first E2 commit `e33a4ad`.
  It differs from `eb34ae8` (`docs(perf): measure the E1 changes against the E0 baseline`, the ticket-039 commit) by the epic-boundary simplifier edits only: two files, `crates/labdessem-network/src/linalg/solve.rs` (an element-by-element loop became `copy_from_slice`) and `crates/labdessem-solver/src/backends/highs.rs` (comments). The dhat numbers of this before tree equal, byte for byte and block for block, those that `e1-results.md` measured at `698f660` (see `### Before and after`).
- after: `5fcd56b67b798ca111ea89dc23f0af1ac3f3c858` (`refactor(uc)!: stop storing a name per variable and constraint, take a unit count`, ticket-049b), the last E2 code commit. The E2 commits between the two: `e33a4ad` (040), `16ffa68` (041), `0233f19` (042), `76e437f` (043), `d1f0d6c` (044), `c1543eb` (045), `4c8d016` (046), `f7c61fd` (047), `cddfea6` (048), `b266d54` (049a), `5fcd56b` (049b).
- machine: Intel(R) Core(TM) Ultra 7 265U, 14 CPUs, 15.35 GiB, 6.18.58.1-microsoft-standard-WSL2, glibc 2.39, cc 13.3.0, fma yes
- tool versions: `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`
- profile: profiling (release + line tables), the `[profile.profiling]` of `Cargo.toml`
- highs threads: 1 (`--threads 1` on every CLI run; `heap_profile` fixes `threads = 1` itself)
- cpu profiler: none available (perf, valgrind, heaptrack, flamegraph, samply absent)
- heap profiler: dhat 0.3.3, through the `heap_profile` test binary; `max_bytes` is the heap at the global peak
- `Cargo.toml`, `Cargo.lock` and `rust-toolchain.toml`: no difference between the two commits (`git diff --stat 9a27123 5fcd56b -- Cargo.toml Cargo.lock rust-toolchain.toml` prints nothing)
- trees: each side is a `git archive` of its commit extracted outside the checkout, with `crates/labdessem-model/vendor/qhull` copied from the checkout and its own `CARGO_TARGET_DIR`; neither side uses the checkout's `target/`
- cases: `examples/24Barras` (identical in the two archives, `diff -r` prints nothing; 2 steps, `cuts=1632`) and the synthetic case of ticket-020 (`seed=2026`, `buses:150,branches:250,thermals:60,hydros:20,submarkets:4,periods:24,factor:4.0`, `cuts=36`), both without slack at both commits; rows and columns of every step are equal before and after

### Protocol

Same commands as `## Measurement` and `docs/perf/e1-results.md`, without change. `<scratch>` is a directory outside the checkout; `<cli>` and `<heap_profile>` are the binaries of the side being run (the `<heap_profile>` path is the one `cargo test --no-run` prints on its `Executable tests/heap_profile.rs (...)` line).

```bash
# one tree per side, built the same way
git archive 9a27123886119997c0395a8aca05e9bdbbf95b26 | tar -x -C <scratch>/before
git archive 5fcd56b67b798ca111ea89dc23f0af1ac3f3c858 | tar -x -C <scratch>/after
cp -r crates/labdessem-model/vendor/qhull <scratch>/before/crates/labdessem-model/vendor/
cp -r crates/labdessem-model/vendor/qhull <scratch>/after/crates/labdessem-model/vendor/
CARGO_TARGET_DIR=<scratch>/target-before cargo build --profile profiling -p labdessem-cli                 # in <scratch>/before
CARGO_TARGET_DIR=<scratch>/target-before cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run
CARGO_TARGET_DIR=<scratch>/target-after cargo build --profile profiling -p labdessem-cli                  # in <scratch>/after
CARGO_TARGET_DIR=<scratch>/target-after cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run

# one copy of examples/24Barras per side (run writes RESULTADOS/ inside the case)
/usr/bin/time -f %e <cli> run <case copy> --threads 1       # 24barras wall, whole process, CSV write included
/usr/bin/time -v <cli> run <case copy> --threads 1         # Maximum resident set size
<heap_profile> 24barras --no-dhat                           # step= lines with phases, wall_s
/usr/bin/time -v <heap_profile> synthetic --no-dhat         # wall_s, Maximum resident set size, step= lines
<heap_profile> 24barras                                     # dhat, once per side
<heap_profile> synthetic                                    # dhat, once per side
```

- Runs: 5 per case and side, interleaved in 5 rounds; in each round the before binary ran first and the after binary second for each of the four commands (CLI timed run, CLI `-v` run, `heap_profile 24barras --no-dhat`, `heap_profile synthetic --no-dhat`). The dhat runs came after the 5 rounds, one per side and case, and are not used for time. The whole procedure ran twice, **round 1** and **round 2**, because of the dispersion rule below. Both rounds are reported.
- Dispersion rule (ticket-050, Error Handling): a 24barras series whose spread, (max - min) / median, passes 10 % triggers a repeat with the machine idle. In round 1 two 24barras series passed it: the before CLI wall (11.1 %) and the after `heap_profile` wall_s (10.6 %). Round 1 started less than two minutes after the two builds ended, with the 1-minute load average still falling (5.17 shortly before the start); round 2 started with it at 0.42 (the 5-minute average, 7.30, still held the load of the builds) and nothing else running. In round 2 the two CLI series are within 10 % (7.4 % before, 5.8 % after) and the before `heap_profile` series is too (4.9 %); the after `heap_profile` series is at 15.0 % because of one slow run (0.594 s; the other four are 0.516 to 0.528 s). No 24barras total-time claim is made in either round, so that series does not decide anything. No third round was run.
- Median: the 3rd of 5 sorted values. Phases come from the median run by `wall_s` of `heap_profile --no-dhat` (ties by run order), and each phase cell shows that run's value with the min-max of the same phase over the 5 runs in parentheses. `other` = sum of `stage_total` minus the sum of build, template, solver and extract. `stage_total` is the sum over the steps of the median run.
- Every cell has the form `median (min-max)`. `change` is (after - before) / before x 100 on the medians.
- Claim rule (ticket-050, requirement 4): a gain is claimed only where the min-max ranges of the two sides do not overlap, that is, the change is larger than the observed spread of both series; otherwise the claim is `sem diferença mensurável`. The final claim of a metric must hold in both rounds, and a metric whose two rounds disagree is `sem diferença mensurável`. The dhat counts have no spread: the program is single-threaded and both counts were identical in the two rounds, and the before tree reproduces the E1 report's counts exactly, so any change in them is a change of the code, not of the run.
- RSS: the median of the 5 `-v` runs of the CLI (24barras) or of `heap_profile` (synthetic), with the min-max. `e1-results.md` took the first CLI run for 24barras and the largest of the 5 runs for synthetic; those two numbers are in `### RSS runs` for comparison.
- Wall time of the CLI covers the whole process, CSV write included. `wall_s` of `heap_profile` covers reading or generating the case plus the simulation and no CSV write; for synthetic it includes generating the case. dhat sees only memory of the Rust allocator, not HiGHS memory, so `max_bytes` and RSS measure different things and neither replaces the other.
- The numbers belong to these two cases, this machine and `--threads 1`. No claim is made for other cases or sizes. No number of the earlier reports is a before value in the tables below: both sides were measured again in this session. The two comparisons with the E0 baseline in `Reading` are on dhat counts only, which are deterministic.

### Before and after

#### 24barras

`examples/24Barras`, in a copy, `--threads 1`, 2 steps, `cuts=1632 network_slack=0 limit_slack=0` at both commits. The objective of the 20 timed `labdessem run` executions (5 per side and round) is `4497678.4970` for `MILP #01` and for `LP-CALC-CMO #01`, on both sides.

Round 1 (median `heap_profile` run: before run 2, after run 5):

| Metric | before | after | change | claim |
|--------|--------|-------|--------|-------|
| total time, CLI run (s) | 0.54 (0.53-0.59) | 0.51 (0.50-0.53) | -5.56 % | sem diferença mensurável |
| total time, heap_profile wall_s (s) | 0.546 (0.529-0.547) | 0.520 (0.512-0.567) | -4.76 % | sem diferença mensurável |
| model_build (s) | 0.011882 (0.011257-0.016332) | 0.002075 (0.001911-0.002117) | -82.54 % | gain, ranges do not overlap |
| template (s) | 0.009858 (0.009858-0.011904) | 0.006066 (0.005866-0.006175) | -38.47 % | gain, ranges do not overlap |
| solver (s) | 0.512517 (0.495730-0.513182) | 0.504533 (0.497457-0.552734) | -1.56 % | sem diferença mensurável |
| extraction (s) | 0.000007 (0.000007-0.000009) | 0.000008 (0.000005-0.000008) | +14.29 % | sem diferença mensurável |
| other (s) | 0.000204 (0.000186-0.000228) | 0.000229 (0.000203-0.000291) | +12.25 % | sem diferença mensurável |
| stage_total (s) | 0.534468 (0.517252-0.534953) | 0.512911 (0.505630-0.561091) | -4.03 % | sem diferença mensurável |
| relaxed_resolves | 0 | 0 | +0.00 % | no change |
| RSS max (kB), median of 5 runs | 49760 (49328-49916) | 43108 (42812-43280) | -13.37 % | gain, ranges do not overlap |
| dhat max_bytes | 23091486 | 15893669 | -31.17 % | gain, deterministic count |
| dhat total_blocks | 553434 | 283075 | -48.85 % | gain, deterministic count |

Sorted runs, round 1:

- 24barras CLI wall: before 0.53 0.54 0.54 0.55 0.59 s (spread 11.1% of the median); after 0.5 0.5 0.51 0.53 0.53 s (spread 5.9%)
- 24barras heap_profile wall_s: before 0.529 0.540 0.546 0.546 0.547 s (spread 3.3% of the median); after 0.512 0.515 0.520 0.544 0.567 s (spread 10.6%)

Round 2, machine idle (median `heap_profile` run: before run 5, after run 2):

| Metric | before | after | change | claim |
|--------|--------|-------|--------|-------|
| total time, CLI run (s) | 0.54 (0.53-0.57) | 0.52 (0.51-0.54) | -3.70 % | sem diferença mensurável |
| total time, heap_profile wall_s (s) | 0.533 (0.527-0.553) | 0.519 (0.516-0.594) | -2.63 % | sem diferença mensurável |
| model_build (s) | 0.010725 (0.010603-0.011204) | 0.002020 (0.001898-0.002037) | -81.17 % | gain, ranges do not overlap |
| template (s) | 0.009340 (0.009224-0.009689) | 0.005787 (0.005449-0.005833) | -38.04 % | gain, ranges do not overlap |
| solver (s) | 0.502240 (0.496754-0.521280) | 0.504992 (0.501874-0.580904) | +0.55 % | sem diferença mensurável |
| extraction (s) | 0.000009 (0.000006-0.000009) | 0.000007 (0.000005-0.000007) | -22.22 % | sem diferença mensurável |
| other (s) | 0.000192 (0.000170-0.000193) | 0.000213 (0.000197-0.000215) | +10.94 % | worse, ranges do not overlap |
| stage_total (s) | 0.522506 (0.516761-0.542372) | 0.513019 (0.509648-0.588471) | -1.82 % | sem diferença mensurável |
| relaxed_resolves | 0 | 0 | +0.00 % | no change |
| RSS max (kB), median of 5 runs | 49384 (49180-50240) | 43080 (41816-43280) | -12.77 % | gain, ranges do not overlap |
| dhat max_bytes | 23091486 | 15893669 | -31.17 % | gain, deterministic count |
| dhat total_blocks | 553434 | 283075 | -48.85 % | gain, deterministic count |

Sorted runs, round 2:

- 24barras CLI wall: before 0.53 0.54 0.54 0.55 0.57 s (spread 7.4% of the median); after 0.51 0.51 0.52 0.54 0.54 s (spread 5.8%)
- 24barras heap_profile wall_s: before 0.527 0.531 0.533 0.538 0.553 s (spread 4.9% of the median); after 0.516 0.517 0.519 0.528 0.594 s (spread 15.0%)

Claims over both rounds:

| Metric | change, round 1 | change, round 2 | claim over both rounds |
|--------|-----------------|-----------------|------------------------|
| total time, CLI run (s) | -5.56 % | -3.70 % | sem diferença mensurável |
| total time, heap_profile wall_s (s) | -4.76 % | -2.63 % | sem diferença mensurável |
| model_build (s) | -82.54 % | -81.17 % | gain, ranges do not overlap |
| template (s) | -38.47 % | -38.04 % | gain, ranges do not overlap |
| solver (s) | -1.56 % | +0.55 % | sem diferença mensurável |
| extraction (s) | +14.29 % | -22.22 % | sem diferença mensurável |
| other (s) | +12.25 % | +10.94 % | sem diferença mensurável |
| stage_total (s) | -4.03 % | -1.82 % | sem diferença mensurável |
| RSS max (kB), median of 5 runs | -13.37 % | -12.77 % | gain, ranges do not overlap |
| dhat max_bytes | -31.17 % | -31.17 % | gain, deterministic count |
| dhat total_blocks | -48.85 % | -48.85 % | gain, deterministic count |

`phases:` lines of the median CLI run (the "Process" block of stderr, round 2), before (run 4, 0.54 s):

```text
  MILP #01 | obj = 4497678.4970 | violations = 0 | time = 0.491s
    phases: build 0.006s | template 0.005s | solver 0.486s | extract 0.000s | relaxed 0
  LP-CALC-CMO #01 | obj = 4497678.4970 | violations = 0 | time = 0.026s
    phases: build 0.003s | template 0.005s | solver 0.021s | extract 0.000s | relaxed 0
```

and after (run 4, 0.52 s):

```text
  MILP #01 | obj = 4497678.4970 | violations = 0 | time = 0.485s
    phases: build 0.001s | template 0.003s | solver 0.482s | extract 0.000s | relaxed 0
  LP-CALC-CMO #01 | obj = 4497678.4970 | violations = 0 | time = 0.024s
    phases: build 0.001s | template 0.003s | solver 0.021s | extract 0.000s | relaxed 0
```

Steps of the median `heap_profile` run, round 2 (one run each, so no claim is made from this table):

| Step | Rows | Columns | total_s before | total_s after | change |
|------|------|---------|----------------|---------------|--------|
| MILP#01 | 6742 | 2885 | 0.491422 | 0.483513 | -1.61 % |
| LP-CALC-CMO#01 | 6742 | 2885 | 0.031084 | 0.029506 | -5.08 % |

Reading (each statement cites its row; "r1" and "r2" are the rounds):

- Total time: sem diferença mensurável. The CLI run went from 0.54 s to 0.51 s in r1 (-5.56 %) and to 0.52 s in r2 (-3.70 %); `heap_profile` wall_s went -4.76 % and -2.63 %. The ranges overlap in every series, row `total time, CLI run (s)` and row `total time, heap_profile wall_s (s)`. The CLI timer has a resolution of 0.01 s.
- `model_build` fell from 0.011882 s to 0.002075 s in r1 (-82.54 %) and from 0.010725 s to 0.002020 s in r2 (-81.17 %); the ranges do not overlap in either round. In absolute terms it is about 9 to 10 ms of a run of about 520 ms.
- `template` fell -38.47 % (r1) and -38.04 % (r2), ranges not overlapping in either round: about 4 ms.
- `solver`: sem diferença mensurável (-1.56 % in r1, +0.55 % in r2, overlapping ranges). It is about 98 % of `stage_total` after E2 (`### Dominant phase`); `model_build` and `template` together fell by 12 to 14 ms, about 2.5 % of a 520 ms run and below the 5.8 to 11.1 % spread of the CLI series, which is why the total time shows no measurable change.
- `extraction` is a few microseconds on both sides: sem diferença mensurável. `other` is under 0.3 ms on both sides: its ranges overlap in r1 (+12.25 %) and do not in r2 (+10.94 %, 21 microseconds), so no claim is made. `stage_total`: sem diferença mensurável (-4.03 % and -1.82 %).
- Heap: `max_bytes` fell from 23091486 to 15893669 B (-31.17 %, row `dhat max_bytes`) and `total_blocks` from 553434 to 283075 (-48.85 %, row `dhat total_blocks`), identical in both rounds. E1 had left the 24barras heap peak 1.91 % higher than E0; E2 takes it from 23091486 B to 15893669 B, which is also -29.85 % against the E0 baseline of 22658218 B (`## Measurement`; the count is deterministic, so the two sessions are comparable). See `### Heap peak by allocation site`.
- RSS: -13.37 % (r1) and -12.77 % (r2), row `RSS max (kB), median of 5 runs`; the five runs of each side do not overlap in either round (see `### RSS runs`). The fall in RSS (6.3 to 6.7 MB) is of the same order as the fall in the dhat peak (7.2 MB); dhat does not see HiGHS memory, so the two are not the same measurement.

#### synthetic

Named case of ticket-020 (`seed=2026`, `buses:150,branches:250,thermals:60,hydros:20,submarkets:4,periods:24,factor:4.0`), `cuts=36 network_slack=0 limit_slack=0` at both commits.

Round 1 (median `heap_profile` run: before run 3, after run 1):

| Metric | before | after | change | claim |
|--------|--------|-------|--------|-------|
| total time, heap_profile wall_s (s) | 0.597 (0.587-0.666) | 0.473 (0.460-0.478) | -20.77 % | gain, ranges do not overlap |
| model_build (s) | 0.072615 (0.072615-0.092933) | 0.011701 (0.011059-0.012417) | -83.89 % | gain, ranges do not overlap |
| template (s) | 0.067711 (0.067711-0.089348) | 0.050468 (0.050468-0.053229) | -25.47 % | gain, ranges do not overlap |
| solver (s) | 0.416267 (0.403089-0.454815) | 0.404940 (0.388293-0.409344) | -2.72 % | sem diferença mensurável |
| extraction (s) | 0.000024 (0.000024-0.000030) | 0.000025 (0.000024-0.000025) | +4.17 % | sem diferença mensurável |
| other (s) | 0.001652 (0.001639-0.002239) | 0.001704 (0.001704-0.001774) | +3.15 % | sem diferença mensurável |
| stage_total (s) | 0.558269 (0.548643-0.625602) | 0.468838 (0.455733-0.473350) | -16.02 % | gain, ranges do not overlap |
| relaxed_resolves | 0 | 0 | +0.00 % | no change |
| RSS max (kB), median of 5 runs | 243328 (242996-243360) | 162556 (162512-162676) | -33.19 % | gain, ranges do not overlap |
| dhat max_bytes | 125508247 | 61149513 | -51.28 % | gain, deterministic count |
| dhat total_blocks | 2791402 | 1209177 | -56.68 % | gain, deterministic count |

Sorted runs, round 1:

- synthetic heap_profile wall_s: before 0.587 0.592 0.597 0.617 0.666 s (spread 13.2% of the median); after 0.460 0.470 0.473 0.474 0.478 s (spread 3.8%)

Round 2, machine idle (median `heap_profile` run: before run 3, after run 2):

| Metric | before | after | change | claim |
|--------|--------|-------|--------|-------|
| total time, heap_profile wall_s (s) | 0.579 (0.547-0.612) | 0.448 (0.434-0.474) | -22.63 % | gain, ranges do not overlap |
| model_build (s) | 0.069429 (0.069116-0.074401) | 0.010828 (0.010828-0.011979) | -84.40 % | gain, ranges do not overlap |
| template (s) | 0.066123 (0.065458-0.073284) | 0.047654 (0.045875-0.053706) | -27.93 % | gain, ranges do not overlap |
| solver (s) | 0.407607 (0.371545-0.427883) | 0.383066 (0.369939-0.404178) | -6.02 % | sem diferença mensurável |
| extraction (s) | 0.000024 (0.000022-0.000024) | 0.000028 (0.000021-0.000029) | +16.67 % | sem diferença mensurável |
| other (s) | 0.001659 (0.001656-0.001818) | 0.001743 (0.001707-0.002379) | +5.06 % | sem diferença mensurável |
| stage_total (s) | 0.544842 (0.511621-0.577410) | 0.443319 (0.428695-0.466863) | -18.63 % | gain, ranges do not overlap |
| relaxed_resolves | 0 | 0 | +0.00 % | no change |
| RSS max (kB), median of 5 runs | 243272 (243252-243368) | 162612 (162548-162616) | -33.16 % | gain, ranges do not overlap |
| dhat max_bytes | 125508247 | 61149513 | -51.28 % | gain, deterministic count |
| dhat total_blocks | 2791402 | 1209177 | -56.68 % | gain, deterministic count |

Sorted runs, round 2:

- synthetic heap_profile wall_s: before 0.547 0.569 0.579 0.592 0.612 s (spread 11.2% of the median); after 0.434 0.440 0.448 0.466 0.474 s (spread 8.9%)

Claims over both rounds:

| Metric | change, round 1 | change, round 2 | claim over both rounds |
|--------|-----------------|-----------------|------------------------|
| total time, heap_profile wall_s (s) | -20.77 % | -22.63 % | gain, ranges do not overlap |
| model_build (s) | -83.89 % | -84.40 % | gain, ranges do not overlap |
| template (s) | -25.47 % | -27.93 % | gain, ranges do not overlap |
| solver (s) | -2.72 % | -6.02 % | sem diferença mensurável |
| extraction (s) | +4.17 % | +16.67 % | sem diferença mensurável |
| other (s) | +3.15 % | +5.06 % | sem diferença mensurável |
| stage_total (s) | -16.02 % | -18.63 % | gain, ranges do not overlap |
| RSS max (kB), median of 5 runs | -33.19 % | -33.16 % | gain, ranges do not overlap |
| dhat max_bytes | -51.28 % | -51.28 % | gain, deterministic count |
| dhat total_blocks | -56.68 % | -56.68 % | gain, deterministic count |

Steps of the median `heap_profile` run, round 2 (one run each, so no claim is made from this table):

| Step | Rows | Columns | total_s before | total_s after | change |
|------|------|---------|----------------|---------------|--------|
| LP#01 | 2497 | 4244 | 0.009419 | 0.008162 | -13.35 % |
| LP#02 | 2565 | 4244 | 0.009761 | 0.008642 | -11.46 % |
| LP#03 | 2569 | 4244 | 0.009839 | 0.008698 | -11.60 % |
| MILP#01 | 2569 | 4244 | 0.009795 | 0.008763 | -10.54 % |
| LP-CALC-CMO#01 | 14497 | 4244 | 0.506028 | 0.409054 | -19.16 % |

Reading:

- Total time fell from 0.597 s to 0.473 s in r1 (-20.77 %) and from 0.579 s to 0.448 s in r2 (-22.63 %), row `total time, heap_profile wall_s (s)`; the sorted runs of the two sides do not overlap in either round.
- `model_build` fell -83.89 % (r1) and -84.40 % (r2), and `template` fell -25.47 % and -27.93 %; the ranges do not overlap in either round. `stage_total` fell -16.02 % and -18.63 %, ranges not overlapping.
- `solver`: sem diferença mensurável (-2.72 % in r1, -6.02 % in r2, overlapping ranges, row `solver (s)`). The total time gain comes from `model_build` and `template`.
- `extraction` is tens of microseconds and `other` under 2.4 ms on both sides: sem diferença mensurável.
- Heap: `max_bytes` fell from 125508247 to 61149513 B (-51.28 %) and `total_blocks` from 2791402 to 1209177 (-56.68 %), identical in both rounds; against the E0 baseline of `## Measurement` (132938075 B, 3011094 blocks) the after commit is -54.00 % in `max_bytes` and -59.84 % in `total_blocks`.
- RSS: -33.19 % (r1) and -33.16 % (r2); the five runs of each side do not overlap in either round. The RSS is of the `heap_profile` binary with the dhat allocator installed and `--no-dhat`, as in E0.

### RSS runs

`/usr/bin/time -v`, `Maximum resident set size` in kB, in run order.

| Case | Round | before | after |
|------|-------|--------|-------|
| 24barras (CLI) | r1 | 49416 49760 49908 49328 49916 | 42812 43144 43280 43020 43108 |
| 24barras (CLI) | r2 | 49384 49724 49180 50240 49268 | 43080 43172 42656 41816 43280 |
| synthetic (`heap_profile`) | r1 | 243328 243332 243360 242996 243304 | 162556 162676 162580 162552 162512 |
| synthetic (`heap_profile`) | r2 | 243272 243344 243252 243368 243272 | 162612 162548 162612 162616 162616 |

With the E1 convention (first CLI run for 24barras, largest of 5 for synthetic): 24barras 49416 to 42812 kB (r1) and 49384 to 43080 kB (r2); synthetic 243360 to 162676 kB (r1) and 243368 to 162616 kB (r2).

### Heap peak by allocation site

The dhat profile of each run (`target/tmp/dhat-heap-<case>.json` of each side, round 2) gives, per allocation site, the bytes alive at the global peak (the `gb` field of each program point). The table groups those bytes by the innermost stack frame whose path or name contains `labdessem`; the four sites below are the four largest movers of both cases, in the order of the 24barras change, and the groups add up to `max_bytes`. This locates where the peak moved; it does not run any experiment and does not say which ticket moved it.

24barras (`max_bytes` 23091486 to 15893669):

| Allocation site | before (B) | after (B) | change (B) |
|-----------------|------------|-----------|------------|
| `new<&String>` in `labdessem-network/src/types.rs` | 1778748 | 0 | -1778748 |
| `to_vec<LinearTerm>` (`alloc/src/slice.rs`) | 1778748 | 0 | -1778748 |
| `grow_one<NetworkTerm>` (`raw_vec`) | 1628160 | 814080 | -814080 |
| `with_capacity_in<LinearTerm>` (`raw_vec`) | 990720 | 495360 | -495360 |
| all other sites | 16915110 | 14584229 | -2330881 |
| total = `max_bytes` | 23091486 | 15893669 | -7197817 |

synthetic (`max_bytes` 125508247 to 61149513):

| Allocation site | before (B) | after (B) | change (B) |
|-----------------|------------|-----------|------------|
| `new<&String>` in `labdessem-network/src/types.rs` | 21897837 | 0 | -21897837 |
| `to_vec<LinearTerm>` (`alloc/src/slice.rs`) | 21897837 | 0 | -21897837 |
| `grow_one<NetworkTerm>` (`raw_vec`) | 22539264 | 11269632 | -11269632 |
| `with_capacity_in<LinearTerm>` (`raw_vec`) | 14606592 | 7303296 | -7303296 |
| all other sites | 44566717 | 42576585 | -1990132 |
| total = `max_bytes` | 125508247 | 61149513 | -64358734 |

- The four sites hold 4866936 of the 7197817 B that the 24barras peak lost, and 62368602 of the 64358734 B that the synthetic peak lost. At the before commit `NetworkTerm` (`labdessem-network/src/types.rs`) carries a `variable_name: String`, and `NetworkTerm::new` is the `new<&String>` site; at the after commit that site holds 0 B and the `NetworkTerm` list holds half the bytes. `to_vec<LinearTerm>` holds the same bytes as `new<&String>` in both cases: it is the `String` name cloned together with each `LinearTerm` (the `variable` field at the before commit), not a vector buffer, and it is 0 B after. `with_capacity_in<LinearTerm>` is the `LinearTerm` vector-buffer site. The dhat table names allocation sites; it does not attribute them to tickets.
- The stacks through `load_from_csc` in `row_storage.rs` (the site that `e1-results.md` found at the 24barras peak) hold 1370296 B at the 24barras peak and 14956824 B at the synthetic peak on both sides: no change between the two commits.

### Dominant phase

Computed as in requirement 5 of ticket-022: each phase summed over the steps of the median run, plus `other`; the dominant phase is the one with the largest sum, as a percentage of the sum of `stage_total`.

#### 24barras

Round 2:

| Phase | before (s) | before % | after (s) | after % |
|-------|------------|----------|-----------|---------|
| model_build | 0.010725 | 2.05 | 0.002020 | 0.39 |
| template | 0.009340 | 1.79 | 0.005787 | 1.13 |
| solver | 0.502240 | 96.12 | 0.504992 | 98.44 |
| extraction | 0.000009 | 0.00 | 0.000007 | 0.00 |
| other | 0.000192 | 0.04 | 0.000213 | 0.04 |
| stage_total | 0.522506 | 100.00 | 0.513019 | 100.00 |

- dominant phase before: solver (96.12 % in r2, 95.89 % in r1); after: solver (98.44 % in r2, 98.37 % in r1).

#### synthetic

Round 2:

| Phase | before (s) | before % | after (s) | after % |
|-------|------------|----------|-----------|---------|
| model_build | 0.069429 | 12.74 | 0.010828 | 2.44 |
| template | 0.066123 | 12.14 | 0.047654 | 10.75 |
| solver | 0.407607 | 74.81 | 0.383066 | 86.41 |
| extraction | 0.000024 | 0.00 | 0.000028 | 0.01 |
| other | 0.001659 | 0.30 | 0.001743 | 0.39 |
| stage_total | 0.544842 | 100.00 | 0.443319 | 100.00 |

- dominant phase before: solver (74.81 % in r2, 74.56 % in r1); after: solver (86.41 % in r2, 86.37 % in r1).

The `solver` phase covers `load_model` plus `solve`: the row copy of `HighsSolver`, good_lp building the HiGHS problem, and the HiGHS solve. This measurement does not separate good_lp from HiGHS, as in E1. After E2 `solver` is still the dominant phase on both cases, and its share rose (24barras 96.12 to 98.44 %, synthetic 74.81 to 86.41 %, round 2) because `model_build` and `template` shrank while the `solver` sum did not change measurably.

- E1 recommendation for ticket-051 (`docs/perf/e1-results.md`, `## Dominant phase`): reopen.
- ticket-051 recommendation after E2: reopen — the E2 numbers do not change it. `solver` still dominates (98.4 % of `stage_total` on 24barras and 86.4 % on synthetic, in both rounds), and its sum showed no measurable change, so the question of E1 stays open: ticket-051 must first separate the good_lp model assembly from the HiGHS solve, which this measurement still cannot do without a CPU profiler (none is installed).

### ColumnOffsets pending

Requirement 5 of ticket-050. E2 left the hand-computed column offsets on purpose (`00-epic-overview.md`, `## Fora do épico`): the readers that remain read only families that come before the slack blocks, whose start does not depend on the UC flags, and the golden checks those values. Ticket-075 (`plans/eficiencia-memoria-robustez/epic-06-robustez/ticket-075-remover-offsets-de-coluna-calculados-a-mao.md`, E6) replaces them with the `ColumnLayout` of ticket-041.

List taken with `git grep -n compute_column_offsets 5fcd56b -- 'crates/*.rs'` and `git grep -n -w ColumnOffsets 5fcd56b -- 'crates/*.rs'` on the after commit; the checkout is at the same commit with a clean tree. Production means before the first `#[cfg(test)]` of the file. The overview said "about 12 calls"; at `5fcd56b` there are 21 calls of `compute_column_offsets` (6 in production code, 15 in test modules) plus its definition.

- `ColumnOffsets` struct: `crates/labdessem-core/src/offsets.rs:8`, re-exported at `crates/labdessem-core/src/lib.rs:15` and `crates/labdessem-model/src/indexing.rs:3`; built by `Indexing::compute_column_offsets` (`crates/labdessem-model/src/indexing.rs:182`, struct literal at line 241).
- `compute_column_offsets` calls in production code (6):
  - `crates/labdessem-simulation/src/stages/orchestration.rs:161`
  - `crates/labdessem-simulation/src/stages/orchestration.rs:259`
  - `crates/labdessem-simulation/src/stages/orchestration.rs:345`
  - `crates/labdessem-simulation/src/stages/solve.rs:254`
  - `crates/labdessem-simulation/src/stages/solve.rs:424`
  - `crates/labdessem-solver/src/accessor.rs:27`
- `compute_column_offsets` calls in test modules (15): `crates/labdessem-model/src/indexing.rs:331`, `:352`; `crates/labdessem-simulation/src/max_swallowing.rs:676`, `:856`, `:909`; `crates/labdessem-simulation/src/stages/solve.rs:648`, `:853`, `:872`, `:903`, `:1212`; `crates/labdessem-solver/src/accessor.rs:325`, `:341`, `:368`, `:456`, `:467`.
- `ColumnOffsets` as a parameter or field type in production code: `crates/labdessem-network/src/flow/computation.rs:16`, `:55`; `crates/labdessem-network/src/flow/violation.rs:21`; `crates/labdessem-simulation/src/stages/solve.rs:66`, `:94`; `crates/labdessem-solver/src/accessor.rs:14`, `:65`. In tests: `crates/labdessem-network/src/flow/violation.rs:55`, `:80`, `:163`, `:196`, `:207`, `:291`, `:296` and `crates/labdessem-network/tests/no_alloc.rs:12`, `:31`, `:85`, `:90`.

### Allocation ceiling

`cargo test -p labdessem-simulation --features slow-tests --test alloc_ceiling -- --nocapture` on `5fcd56b` (the checkout, clean tree), exit code 0. The line it prints:

```text
alloc_ceiling: 86956 blocks (ceiling 86956), 90 flow cuts
```

The count equals `ALLOC_BLOCK_CEILING` and the test printed no `lower ALLOC_BLOCK_CEILING` message, so the ratchet asks for no change and `crates/labdessem-simulation/tests/alloc_ceiling.rs` is not part of this commit. At the after commit the count equals the constant, so no E2 ticket left the constant stale.

History of `ALLOC_BLOCK_CEILING`, from `git log -p -- crates/labdessem-simulation/tests/alloc_ceiling.rs` (the file was created at the E1 end, with the value of `e1-results.md`):

| Commit | Ticket | Constant after the commit | Change |
|--------|--------|---------------------------|--------|
| `698f660` | E1 end | 166753 | created |
| `16ffa68` | 041 | 166735 | -18 |
| `76e437f` | 043 | 103177 | -63558 |
| `c1543eb` | 045 | 103166 | -11 |
| `f7c61fd` | 047 | 97906 | -5260 |
| `b266d54` | 049a | 86956 | -10950 |

The history shows no edit of the constant in the commits of tickets 040, 042, 044, 046, 048 and 049b. From the E1 end to the after commit the count went from 166753 to 86956 blocks (-47.85 %), with 90 flow cuts in both runs.

### Golden

- command: `cargo test -p labdessem-cli --features slow-tests golden`
- commit: `5fcd56b67b798ca111ea89dc23f0af1ac3f3c858` (the checkout, clean tree before and after the run)
- exit code: 0
- result: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 61 filtered out; finished in 8.88s`
- no golden file was recaptured, the bless mode was not used, and `git status --porcelain` was empty after the run.
