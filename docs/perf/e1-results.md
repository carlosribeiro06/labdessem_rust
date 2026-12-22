# E1 results

This document measures the E1 changes (tickets 023 to 038) against the E0 baseline of `docs/perf/e0-baseline.md`, with the
same protocol on the same two named cases, on the same machine in the same session. It records measured values and
reads them; it changes no code, manifest or golden file.

## Environment

- machine: Intel(R) Core(TM) Ultra 7 265U, 14 CPUs, 15.35 GiB, 6.18.58.1-microsoft-standard-WSL2, glibc 2.39, cc 13.3.0, fma yes
- tool versions: `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`
- before: `9dc85a5a82289fc08333c4bce44e2869eb4eb563` (`docs: publish the E0 time and heap baseline`, the ticket-022 commit, the end of E0)
- after: `698f660ecde2841adb21fe9ec364ed67abee078a` (`test(simulation): cap allocations of a network run with flow cuts`, the last E1 commit before this ticket)
- profile: profiling (release + line tables), the `[profile.profiling]` of `Cargo.toml`, identical at both commits
- highs threads: 1 (`--threads 1` on every CLI run; `heap_profile` fixes `threads = 1` itself)
- cpu profiler: none available (perf, valgrind, heaptrack, flamegraph absent)
- heap profiler: dhat 0.3.3, through the `heap_profile` test binary; `max_bytes` is the heap at the global peak
- `Cargo.lock`: the two commits differ by two lines, the `dhat` dev-dependency of `labdessem-network` and `labdessem-solver`; no package version changed and the before tree used its own lock file untouched
- before tree: `git archive` of the before commit extracted outside the checkout, with `crates/labdessem-model/vendor/qhull` copied from the checkout and its own `CARGO_TARGET_DIR`; after tree: the checkout and its `target/`
- cases: `examples/24Barras` (identical at both commits; 2 steps, `cuts=1632`) and the synthetic case of ticket-020 (`seed=2026`, `buses:150,branches:250,thermals:60,hydros:20,submarkets:4,periods:24,factor:4.0`, `cuts=36`), both without slack

## Protocol

Same protocol and commands as `docs/perf/e0-baseline.md` (ticket-022), without change. `<scratch>` is a directory outside the
checkout. `<cli>` and `<heap_profile>` are the binaries of the side being run; the `<heap_profile>` path is the one
`cargo test --no-run` prints on its `Executable tests/heap_profile.rs (...)` line.

```bash
# before (the extracted tree) and after (the checkout) use the same two build commands
git archive 9dc85a5a82289fc08333c4bce44e2869eb4eb563 | tar -x -C <scratch>/e0
cp -r crates/labdessem-model/vendor/qhull <scratch>/e0/crates/labdessem-model/vendor/
CARGO_TARGET_DIR=<scratch>/e0-target cargo build --profile profiling -p labdessem-cli                 # in <scratch>/e0
CARGO_TARGET_DIR=<scratch>/e0-target cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run
cargo build --profile profiling -p labdessem-cli                                                      # in the checkout
cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run

# one copy of examples/24Barras per side (run writes RESULTADOS/ inside the case)
/usr/bin/time -f %e <cli> run <case copy> --threads 1       # 24barras wall, whole process, CSV write included
/usr/bin/time -v <cli> run <case copy> --threads 1         # Maximum resident set size
<heap_profile> 24barras --no-dhat                           # step= lines with phases, wall_s
/usr/bin/time -v <heap_profile> synthetic --no-dhat         # wall_s, Maximum resident set size, step= lines
<heap_profile> 24barras                                     # dhat, once per side
<heap_profile> synthetic                                    # dhat, once per side
```

- Runs: 5 per case and side, interleaved in 5 rounds. In each round the before binary ran first and the after binary second for
  each command above (CLI timed run, CLI `-v` run, `heap_profile 24barras --no-dhat`, `heap_profile synthetic --no-dhat`), so
  both sides share the machine state. The dhat runs came after the 5 rounds, one per side and case, and are not used for time.
  `/usr/bin/time` wrote its output to a file (`-o`) instead of stderr; the format string and the `-v` report are the same.
- Median: 5 values sorted, the 3rd. Phases come from the median run by `wall_s` (ties by run order) of the `step=` lines of
  `heap_profile --no-dhat`: before run 5 (24barras) and run 4 (synthetic), after run 4 and run 1. The CLI
  `phases:` lines of the median CLI run (the 3rd of 5 after `sort -n`) are copied under `### 24barras`; as in E0 the sums and
  `other` come from the `step=` lines because the CLI line carries no `stage_total`.
- `other` = sum of `stage_total` minus the sum of build, template, solver and extract. Percentages are over the sum of `stage_total`.
- RSS: 24barras uses the first of the `/usr/bin/time -v` CLI runs of each side (the E0 protocol takes one run); synthetic uses the
  largest of the 5 `-v` runs of `heap_profile`, as in E0. The `-v` CLI runs of all 5 rounds were recorded: before 50140, 51200, 50884, 50488, 50120 kB;
  after 49372, 50264, 49324, 49480, 49324 kB (run order). Synthetic, 5 runs in run order: before 249040, 249188, 248864, 249112, 248996 kB; after 243200, 243392, 243044, 243328, 243264 kB.
- Sorted runs (spread = (max - min) / median, under 20% on every series, so no `noise` line):
  - 24barras CLI wall: before 1.07 1.08 1.08 1.12 1.13 s (spread 5.6% of the median); after 0.55 0.56 0.56 0.57 0.65 s (spread 17.9%)
  - 24barras heap_profile wall_s: before 1.053 1.104 1.105 1.120 1.136 s (spread 7.5% of the median); after 0.533 0.539 0.560 0.561 0.593 s (spread 10.7%)
  - synthetic heap_profile wall_s: before 5.777 5.945 5.952 5.978 5.994 s (spread 3.6% of the median); after 0.601 0.606 0.608 0.610 0.617 s (spread 2.6%)
- Deviation from the E0 protocol: none. Two things differ from reusing the E0 numbers, both on purpose: the before side is measured again
  in this session instead of copied from the E0 report (E0 published 1.02 s for 24barras and 5.906 s for synthetic; this
  session measured 1.08 s and 5.952 s on the same before code), and the report adds the run-to-run ranges of each phase.
- The before tree reproduces the E0 heap numbers exactly: `max_bytes=22658218` and `total_blocks=601276` on 24barras, `max_bytes=132938075` and `total_blocks=3011094` on synthetic, as in `docs/perf/e0-baseline.md`.
- Wall time of the CLI covers the whole process, CSV write included. `wall_s` of `heap_profile` covers reading or generating the
  case plus the simulation and no CSV write; for synthetic it includes generating the case. dhat sees only memory of the Rust
  allocator, not HiGHS memory, so `max_bytes` and RSS measure different things and neither replaces the other.
- The numbers belong to these two cases, this machine and `--threads 1`. No claim is made for other cases or sizes.

## Before and after

`change %` is (after - before) / before x 100. Every number comes from the raw outputs of the runs described in `## Protocol`.

### 24barras

`examples/24Barras`, in a copy, `--threads 1`, 2 steps, `cuts=1632 network_slack=0 limit_slack=0` at both commits.

| Metric | before | after | change % |
|--------|--------|-------|----------|
| total time, CLI run (s) | 1.08 | 0.56 | -48.15 |
| total time, heap_profile wall_s (s) | 1.105 | 0.560 | -49.32 |
| model_build (s) | 0.012727 | 0.011893 | -6.55 |
| template (s) | 0.010789 | 0.010651 | -1.28 |
| solver (s) | 1.067796 | 0.525184 | -50.82 |
| extraction (s) | 0.000008 | 0.000007 | -12.50 |
| other (s) | 0.000971 | 0.000192 | -80.23 |
| stage_total (s) | 1.092291 | 0.547927 | -49.84 |
| relaxed_resolves | 0 | 0 | +0.00 |
| dhat max_bytes | 22658218 | 23091486 | +1.91 |
| dhat total_blocks | 601276 | 553434 | -7.96 |
| RSS max, CLI run (kB) | 50140 | 49372 | -1.53 |

`phases:` lines of the median CLI run (the "Process" block), before (run 3, 1.08 s):

```text
  MILP #01 | obj = 4497678.4970 | violations = 0 | time = 0.768s
    phases: build 0.006s | template 0.006s | solver 0.762s | extract 0.000s | relaxed 0
  LP-CALC-CMO #01 | obj = 4497678.4970 | violations = 0 | time = 0.289s
    phases: build 0.004s | template 0.005s | solver 0.284s | extract 0.000s | relaxed 0
```

and after (run 3, 0.56 s):

```text
  MILP #01 | obj = 4497678.4970 | violations = 0 | time = 0.508s
    phases: build 0.006s | template 0.005s | solver 0.502s | extract 0.000s | relaxed 0
  LP-CALC-CMO #01 | obj = 4497678.4970 | violations = 0 | time = 0.028s
    phases: build 0.004s | template 0.005s | solver 0.023s | extract 0.000s | relaxed 0
```

Steps of the median `heap_profile` run (rows and columns are equal before and after at every step):

| Step | Rows | Columns | total_s before | total_s after | change % |
|------|------|---------|----------------|---------------|----------|
| MILP#01 | 6742 | 2885 | 0.790377 | 0.515906 | -34.73 |
| LP-CALC-CMO#01 | 6742 | 2885 | 0.301914 | 0.032021 | -89.39 |

Run-to-run range of each phase sum over the 5 `heap_profile --no-dhat` runs of each side:

| Phase (s) | before min-max | after min-max |
|-----------|----------------|---------------|
| model_build | 0.011449 - 0.014089 | 0.011515 - 0.012104 |
| template | 0.010197 - 0.011263 | 0.009434 - 0.010651 |
| solver | 1.017296 - 1.096542 | 0.500905 - 0.558767 |
| extraction | 0.000007 - 0.000010 | 0.000007 - 0.000009 |
| other | 0.000709 - 0.001050 | 0.000161 - 0.000263 |
| stage_total | 1.040813 - 1.122787 | 0.522344 - 0.581187 |

Reading (each statement cites its row):

- Total time fell from 1.08 s to 0.56 s in the CLI (-48.15 %, row `total time, CLI run (s)`) and from 1.105 s to 0.560 s in `heap_profile` (-49.32 %, row `total time, heap_profile wall_s (s)`); the sorted runs of the two sides do not overlap in either series (slowest after CLI run 0.65 s, fastest before CLI run 1.07 s; slowest after `heap_profile` run 0.593 s, fastest before run 1.053 s).
- The reduction sits in the `solver` phase: 1.067796 s to 0.525184 s (-50.82 %, row `solver (s)`), and the ranges of that row do not overlap. By step it is 0.301914 s to 0.032021 s for `LP-CALC-CMO#01` (-89.39 %) and 0.790377 s to 0.515906 s for `MILP#01` (-34.73 %), rows `LP-CALC-CMO#01` and `MILP#01` of the step table (one run each).
- `model_build` (-6.55 %) and `template` (-1.28 %): the before and after ranges overlap, so no change is claimed.
- `other` fell from 0.000971 s to 0.000192 s (-80.23 %, row `other (s)`), under 1 ms on both sides. `extraction` is a few microseconds on both sides (row `extraction (s)`) and is not a measurable change.
- Heap blocks fell from 601276 to 553434 (-7.96 %, row `dhat total_blocks`).
- The heap peak did not improve: `max_bytes` rose from 22658218 to 23091486 B (+1.91 %, row `dhat max_bytes`), below the 5 % limit of the ticket. No memory gain is claimed for 24barras. See `### Heap peak by allocation site`.
- RSS: the first `-v` run gives 50140 kB to 49372 kB (-1.53 %, row `RSS max, CLI run (kB)`), but the five runs of each side vary by about 1 MB (50120-51200 kB before, 49324-50264 kB after), so no RSS change is claimed for 24barras.

### synthetic

Named case of ticket-020 (`seed=2026`, `buses:150,branches:250,thermals:60,hydros:20,submarkets:4,periods:24,factor:4.0`),
`cuts=36 network_slack=0 limit_slack=0` at both commits.

| Metric | before | after | change % |
|--------|--------|-------|----------|
| total time, heap_profile wall_s (s) | 5.952 | 0.608 | -89.78 |
| model_build (s) | 0.093354 | 0.079468 | -14.87 |
| template (s) | 0.073434 | 0.074321 | +1.21 |
| solver (s) | 5.592381 | 0.413256 | -92.61 |
| extraction (s) | 0.000019 | 0.000025 | +31.58 |
| other (s) | 0.009819 | 0.001794 | -81.73 |
| stage_total (s) | 5.769007 | 0.568864 | -90.14 |
| relaxed_resolves | 0 | 0 | +0.00 |
| dhat max_bytes | 132938075 | 125508247 | -5.59 |
| dhat total_blocks | 3011094 | 2791402 | -7.30 |
| RSS max, largest of 5 runs (kB) | 249188 | 243392 | -2.33 |

Steps of the median `heap_profile` run (rows and columns are equal before and after at every step):

| Step | Rows | Columns | total_s before | total_s after | change % |
|------|------|---------|----------------|---------------|----------|
| LP#01 | 2497 | 4244 | 0.021644 | 0.010282 | -52.49 |
| LP#02 | 2565 | 4244 | 0.028433 | 0.010770 | -62.12 |
| LP#03 | 2569 | 4244 | 0.029862 | 0.010701 | -64.17 |
| MILP#01 | 2569 | 4244 | 0.029934 | 0.010714 | -64.21 |
| LP-CALC-CMO#01 | 14497 | 4244 | 5.659134 | 0.526397 | -90.70 |

Run-to-run range of each phase sum over the 5 `heap_profile --no-dhat` runs of each side:

| Phase (s) | before min-max | after min-max |
|-----------|----------------|---------------|
| model_build | 0.091895 - 0.100133 | 0.074174 - 0.079468 |
| template | 0.073434 - 0.078334 | 0.072669 - 0.075125 |
| solver | 5.403312 - 5.615087 | 0.409746 - 0.424420 |
| extraction | 0.000018 - 0.000020 | 0.000025 - 0.000026 |
| other | 0.009819 - 0.010978 | 0.001719 - 0.001805 |
| stage_total | 5.583079 - 5.793008 | 0.564636 - 0.577795 |

Reading (each statement cites its row):

- Total time fell from 5.952 s to 0.608 s (-89.78 %, row `total time, heap_profile wall_s (s)`); the sorted runs do not overlap (5.777 s is the fastest before run, 0.617 s the slowest after run).
- The reduction sits mostly in the `solver` phase: 5.592381 s to 0.413256 s (-92.61 %, row `solver (s)`), non-overlapping ranges. `LP-CALC-CMO#01` went from 5.659134 s to 0.526397 s (-90.70 %, row `LP-CALC-CMO#01` of the step table, one run).
- `model_build` fell from 0.093354 s to 0.079468 s (-14.87 %, row `model_build (s)`); the ranges do not overlap.
- `template` (+1.21 %, row `template (s)`): the ranges overlap, so no change is claimed.
- `extraction` did not improve: 0.000019 s to 0.000025 s (+31.58 %, row `extraction (s)`), a difference of microseconds, negligible against `stage_total`.
- `other` fell from 0.009819 s to 0.001794 s (-81.73 %, row `other (s)`).
- Heap blocks fell from 3011094 to 2791402 (-7.30 %, row `dhat total_blocks`) and the heap peak from 132938075 to 125508247 B (-5.59 %, row `dhat max_bytes`).
- RSS fell from 249188 kB to 243392 kB (-2.33 %, row `RSS max, largest of 5 runs (kB)`); the 5 runs of each side do not overlap (248864-249188 kB before, 243044-243392 kB after). The RSS is of the `heap_profile` binary with the dhat allocator installed and `--no-dhat`, as in E0.

### Heap peak by allocation site

The dhat profile of each run (`target/tmp/dhat-heap-<case>.json`) gives, per allocation site, the bytes alive at the global
peak. The tables below group those bytes by the functions in the allocation stack; the groups are exclusive, tested in this
order, and add up to `max_bytes`. This locates where the peak moved; it does not run any experiment.

24barras (`max_bytes` 22658218 to 23091486):

| Stacks containing | before (B) | after (B) | change (B) |
|-------------------|------------|-----------|------------|
| `load_model` | 1238449 | 1470392 | +231943 |
| `model_to_lp_template` (and not `load_model`) | 5352485 | 5532482 | +179997 |
| PTDF and linear algebra | 7072 | 6256 | -816 |
| all other stacks | 16060212 | 16082356 | +22144 |
| total = `max_bytes` | 22658218 | 23091486 | +433268 |

synthetic (`max_bytes` 132938075 to 125508247):

| Stacks containing | before (B) | after (B) | change (B) |
|-------------------|------------|-----------|------------|
| `load_model` | 11582560 | 15140704 | +3558144 |
| `model_to_lp_template` (and not `load_model`) | 11398680 | 338052 | -11060628 |
| PTDF and linear algebra | 304000 | 298000 | -6000 |
| all other stacks | 109652835 | 109731491 | +78656 |
| total = `max_bytes` | 132938075 | 125508247 | -7429828 |

- 24barras: the rise of 433268 B is in two groups, +231943 B in `load_model` stacks and +179997 B in `model_to_lp_template` stacks; the PTDF and linear algebra group changes by -816 B and all other stacks by +22144 B. Inside the `load_model` group, the site `load_from_csc` in `row_storage.rs` (a file added by `8d9f9b9`, `perf(solver): transpose the CSC matrix once in load_model`) holds 1370296 B at the after peak and has no counterpart before. The measurement does not show why the `model_to_lp_template` buffers weigh more at the 24barras peak; that part is not attributed.
- synthetic: the `load_model` stacks hold 15140704 B after against 11582560 B before (14956824 B of it in `load_from_csc`), while the `model_to_lp_template` stacks drop from 11398680 B to 338052 B. The sum of those two groups falls by 7502484 B; the other two groups together change by +72656 B, which leaves the fall of the peak, 7429828 B.
- `invert_matrix` (one Gauss-Jordan pass since `8085d85`) does not explain the 24barras rise: stacks through the PTDF and linear algebra hold 7072 B before and 6256 B after on 24barras, and 304000 B before and 298000 B after on synthetic.

## Dominant phase

Computed as in requirement 5 of ticket-022: each phase summed over the steps of the median run, plus `other`; the dominant phase is the one with the largest sum, as a percentage of the sum of `stage_total`.

### 24barras

| Phase | before (s) | before % | after (s) | after % |
|-------|------------|----------|-----------|---------|
| model_build | 0.012727 | 1.17 | 0.011893 | 2.17 |
| template | 0.010789 | 0.99 | 0.010651 | 1.94 |
| solver | 1.067796 | 97.76 | 0.525184 | 95.85 |
| extraction | 0.000008 | 0.00 | 0.000007 | 0.00 |
| other | 0.000971 | 0.09 | 0.000192 | 0.04 |
| stage_total | 1.092291 | 100.00 | 0.547927 | 100.00 |

- dominant phase before: solver (97.76 %); after: solver (95.85 %).

### synthetic

| Phase | before (s) | before % | after (s) | after % |
|-------|------------|----------|-----------|---------|
| model_build | 0.093354 | 1.62 | 0.079468 | 13.97 |
| template | 0.073434 | 1.27 | 0.074321 | 13.06 |
| solver | 5.592381 | 96.94 | 0.413256 | 72.65 |
| extraction | 0.000019 | 0.00 | 0.000025 | 0.00 |
| other | 0.009819 | 0.17 | 0.001794 | 0.32 |
| stage_total | 5.769007 | 100.00 | 0.568864 | 100.00 |

- dominant phase before: solver (96.94 %); after: solver (72.65 %). After the E1 changes `model_build` (13.97 %) and `template` (13.06 %) are no longer negligible, but `solver` is still the largest phase.

The `solver` phase covers `load_model` plus `solve`: the row assembly of `HighsSolver` (labdessem code), good_lp building the HiGHS problem, and the HiGHS solve. The F1 scan that the E0 report named is not in the after code: commit `8d9f9b9` replaced the per-solve scan of every non-zero for each row (rows x nnz) with a row-wise copy built when the template is loaded. The after `solver` number is therefore the row copy plus good_lp building the problem plus HiGHS, and this measurement does not separate good_lp from HiGHS.

- ticket-051 recommendation: reopen — `solver` still dominates after the E1 changes (95.85 % of stage_total on 24barras and 72.65 % on synthetic), so ADR-001 cannot be kept on these numbers; ticket-051 must first separate the good_lp model assembly from the HiGHS solve, which this measurement cannot do without a CPU profiler (none is installed).

## Allocation

Counts of the three allocation binaries at the after commit, printed lines copied literally. All three exit with code 0. They run in the test profile (`cargo test`, with `debug_assertions`) on their own small cases, not on the two cases above.

`cargo test -p labdessem-solver --test no_alloc -- --nocapture` (exit code 0):

```text
canary_counts_one_allocation: 1 block
load_model_no_alloc: 0 blocks over 2 loads
```

`cargo test -p labdessem-network --test no_alloc -- --nocapture` (exit code 0):

```text
canary_counts_one_allocation: 1 block
line_flow_no_alloc: 0 blocks over 1080 flows
flow_violation_no_alloc: 1080 blocks for 1080 violations
constant_load_shift_no_alloc: 0 blocks over 1080 calls
```

`cargo test -p labdessem-simulation --features slow-tests --test alloc_ceiling -- --nocapture` (exit code 0); the simulation's own progress lines are part of the output and are kept:

```text
canary_counts_one_allocation: 1 block
Resolvendo LP #01...
LP #01 concluido | objective = 10615066.4568 | flow violations = 80 | solve time = 0.102 s
Resolvendo LP #02...
LP #02 concluido | objective = 16282219.1597 | flow violations = 8 | solve time = 0.127 s
Resolvendo LP #03...
LP #03 concluido | objective = 16751416.2773 | flow violations = 2 | solve time = 0.149 s
Resolvendo LP #04...
LP #04 concluido | objective = 16758300.9204 | flow violations = 0 | solve time = 0.130 s
Resolvendo MILP #01...
MILP #01 concluido | objective = 16758300.9204 | flow violations = 0 | solve time = 0.129 s
Resolvendo LP-CALC-CMO #01...
LP-CALC-CMO #01 concluido | objective = 16758300.9204 | flow violations = 0 | solve time = 0.668 s
alloc_ceiling: 166753 blocks (ceiling 166753), 90 flow cuts
```

- Ceiling and count: the run allocated 166753 blocks and `ALLOC_BLOCK_CEILING` is 166753, with 90 flow cuts. The check passes (count equal to the ceiling, no `lower ALLOC_BLOCK_CEILING` message), the same value ticket-038 measured.
- `load_model` allocates 0 blocks over 2 loads, and the network kernels allocate 0 blocks over 1080 flows, `constant_load_shift` over 1080 calls. `flow_violation_no_alloc` prints 1080 blocks for 1080 violations: one block per violation, as pinned by ticket-037.
- The ceiling is not zero because `good_lp`'s `HighsSolver` rebuilds the problem on every solve and allocates doing so (`crates/labdessem-simulation/tests/alloc_ceiling.rs`, ADR-007).

## Golden

- command: `cargo test -p labdessem-cli --features slow-tests golden`
- commit: `698f660ecde2841adb21fe9ec364ed67abee078a` (clean working tree; the golden run happened before any build for the measurement)
- exit code: 0
- result: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 59 filtered out; finished in 8.98s`
- no golden file was recaptured, the bless mode was not used, and `git status --porcelain` was empty after the run.
