# Profiling procedure

This document says which tool measures what, on which named case, with which command, and what a reported number carries. Every command runs from the root of the checkout. Each `bash` block outside `CPU profiling on WSL2` runs on its own with `bash -eo pipefail`, writes only under `target/` or under a `mktemp -d` directory, and honors `CARGO_TARGET_DIR`. The `labdessem` binary of those blocks is `"${CARGO_TARGET_DIR:-target}/profiling/labdessem"`.

## Named cases

A measurement cites a case by name. The four synthetic cases are the constants `SYNTHETIC`, `SYNTHETIC_SMALL`, `SYNTHETIC_LARGE` and `SYNTHETIC_LOW_INJECTION` of `labdessem_core::test_support::synthetic` (`crates/labdessem-core/src/test_support/synthetic.rs`). The same seed and dimensions give the same `System` on every machine. `24barras` is the case in `examples/24Barras`, read from its files.

| Case | Seed | Buses | Branches | Thermals | Hydros | Submarkets | Periods | Line capacity factor | Used by |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `synthetic` | 2026 | 150 | 250 | 60 | 20 | 4 | 24 | 4.0 | benches, `heap_profile` |
| `synthetic-small` | 19 | 30 | 45 | 10 | 4 | 2 | 24 | 2.0 | `alloc_ceiling`, `heap_profile` |
| `synthetic-large` | 2026 | 250 | 400 | 120 | 40 | 4 | 48 | 4.0 | `heap_profile` |
| `synthetic-low-injection` | 2026 | 200 | 400 | 15 | 5 | 4 | 24 | 4.0 | `heap_profile` |
| `24barras` | - | from `examples/24Barras` | | | | | | | `heap_profile`, the phase timers and the RSS of `labdessem run` |
| `24barras-fpha` | - | from `examples/24Barras` | | | | | | | the FPHA fit (section `FPHA fit`) |

`Thermals` counts the drawn plants; one slack thermal per submarket is added on top. Changing the seed or a dimension of a constant changes the `System` and invalidates every number already measured on that case.

`24barras-fpha` is `24barras` with `FPHA` set to `"computed"` and `EngMax` set to `0` in the `study_config.json` of a copy, the same edits as the golden variant `r77_fpha_calculada`. The synthetic cases have no geometry and never fit the FPHA.

The rule: every claim of time or memory names the case (`performance.md` section 8, `memory.md` section 8). A "faster" with no case is not a claim.

## Build profile

`Cargo.toml` defines the profile every measurement of a binary uses:

```toml
[profile.profiling]
inherits = "release"
debug = "line-tables-only"
```

It exists to measure release code generation with line tables, so that dhat and the CPU profilers attribute time and allocations to source lines. It generates the same code as `release`.

Never add `-C target-cpu=native` or a fast floating-point flag (`-ffast-math`, `-ffp-contract=fast`) to this profile, to `.cargo/config.toml` or to a build script: they can change floating-point results between machines, and bit-identity is part of the result contract (`performance.md` section 7).

```bash
cargo build --profile profiling -p labdessem-cli
ls -l "${CARGO_TARGET_DIR:-target}/profiling/labdessem"
```

## Phase timers

`PhaseTimes` (`crates/labdessem-simulation/src/results.rs`) holds the wall time of the phases of one stage solve, summed over the solves of the stage, the relaxed re-solve included:

| Field | What it sums |
| --- | --- |
| `model_build` | Assembling the stage model with its flow cuts, or the relaxed model with its slacks. On the resident model: patching the max-swallowing rows, in the model and in the solver, and adding the new flow cuts. |
| `template` | `model_to_lp_template` of a model loaded whole, or `rows_to_row_batch` of the appended rows. |
| `solver` | `load_model`, the commitment fixings and `solve` for a model loaded whole, or `add_rows` and `solve` for appended rows. |
| `extraction` | `SolutionView::copy_into` the caller's buffer. |
| `stage_total` | The `solve_stage` body, from entry to the `IterationReport` push. |
| `relaxed_resolves` | The number of re-solves on the relaxed (slack) model. A count, not a time. |

The four times add up to at most `stage_total`. The rest of the stage body, such as the flow violation check, is in none of them.

They appear in two places:

- the `phases:` lines of the `Process` block that `labdessem run` prints on stderr, one per step, with `build`, `template`, `solver`, `extract` and `relaxed` (no `stage_total`);
- the fields `build_s=`, `template_s=`, `solver_s=`, `extract_s=`, `total_s=` and `relaxed=` of the `step=` lines of `heap_profile`.

What stays outside them: reading the input, the FPHA fit and writing the output. The FPHA fit (`fpha_integration::compute_fpha`) runs before the simulation, and only when the case computes FPHA, so neither these timers nor `heap_profile` see it. Section `FPHA fit` times it.

```bash
cargo build --profile profiling -p labdessem-cli
CASE=$(mktemp -d)/24Barras
cp -r examples/24Barras "$CASE"
"${CARGO_TARGET_DIR:-target}/profiling/labdessem" run "$CASE" 2>&1 | grep 'phases:'
```

`labdessem run` writes `RESULTADOS` inside the case directory, so run it on a copy.

## FPHA fit

`compute_fpha` (`crates/labdessem-cli/src/fpha_integration.rs`) calls `fit_system` (`crates/labdessem-model/src/production/assembly.rs`), which fits the planes plant by plant, in sequence, before the simulation. It runs only when the case computes FPHA, and no timer in the code covers it.

The block below times it from outside. It stamps each stderr line of `labdessem run` with `$EPOCHREALTIME` as the line arrives (`LC_ALL=C` keeps the decimal point):

- the fit is the interval between `Computing FPHA planes from geometry data` and `FPHA computation complete`;
- the run is the interval between the first and the last stderr line;
- both intervals leave out the start and the end of the process, so the share is an upper bound.

```bash
export LC_ALL=C
cargo build --profile profiling -p labdessem-cli
BIN="${CARGO_TARGET_DIR:-target}/profiling/labdessem"
WORK=$(mktemp -d)
for run in 1 2 3 4 5; do
  CASE="$WORK/run$run"
  cp -r examples/24Barras "$CASE"
  sed -i -e 's/"FPHA": "constant_productivity"/"FPHA": "computed"/' -e 's/"EngMax": 1/"EngMax": 0/' "$CASE/study_config.json"
  grep -q '"FPHA": "computed"' "$CASE/study_config.json"
  grep -q '"EngMax": 0' "$CASE/study_config.json"
  "$BIN" run "$CASE" 2>&1 >/dev/null \
    | while IFS= read -r line; do printf '%s %s\n' "$EPOCHREALTIME" "$line"; done \
    | awk 'NR == 1 {first = $1} /^[0-9.]+ Computing FPHA planes from geometry data/ {fit_start = $1} /^[0-9.]+ FPHA computation complete/ {fit_end = $1} {last = $1} END {printf "fit_s=%.6f run_s=%.3f share=%.5f\n", fit_end - fit_start, last - first, (fit_end - fit_start) / (last - first)}'
done
```

On `24barras-fpha`, at commit `cff56f7`, on the reference machine at rest (`## Environment` of `docs/perf/e4-results.md`), the medians of 5 runs are `fit_s` 1.589 ms, `run_s` 2.238 s and `share` 0.07 %.

The fit stays serial. Fitting plant by plant in parallel pays only when the median share reaches 10 % on a named case: with 4 threads the gain is at most 75 % of the fit, and below that share it falls inside the spread of about 7 % in section `Benchmarks`.

## Heap profile

`heap_profile` (`crates/labdessem-simulation/tests/heap_profile.rs`) is a test binary that runs one case per process under dhat. It is `harness = false` and does nothing without the `slow-tests` feature. It takes the case name as an argument and runs any of the five named cases whose `Used by` cell lists `heap_profile`. It prints:

- `heap_at_start_bytes=`: the heap in use once the `System` is loaded or generated, before the run;
- one `step=` line per solve, with `rows=`, `cols=`, `status=`, `solve_s=` and the phase fields of the previous section;
- `cuts=`, `network_slack=`, `limit_slack=` and `wall_s=`;
- `max_bytes=`, `max_blocks=`, `total_bytes=` and `total_blocks=`: the heap at the global peak and the totals of the run;
- `estimate_bytes=` and one `term=` line per term of the resident-memory estimate.

dhat also writes its profile to `<target directory>/tmp/dhat-heap-<case>.json`, which the DHAT viewer (`dh_view.html`) opens. `wall_s` covers reading or generating the case plus the simulation. The binary stops at `run_simulation_with_max_swallowing`, so the FPHA fit and the output phase are outside it.

The limit: dhat sees only the Rust allocator. The C++ memory of HiGHS is outside `max_bytes`; the RSS of the next section includes it.

`alloc_ceiling` (`crates/labdessem-simulation/tests/alloc_ceiling.rs`) is the block ratchet. It counts the heap blocks that the whole run of `synthetic-small` allocates and compares them with `ALLOC_BLOCK_CEILING`, exactly and with no slack: a run that allocates one block more fails, and a run that allocates fewer fails until the constant is lowered. The exact check holds only in the test profile (`cargo test`), so run it as below and not with `--profile profiling` or `--release`. It is not behind `slow-tests`.

To validate the estimate against the peak, see `docs/perf/e4-results.md`: it compares the estimate with the peak that dhat and `/usr/bin/time -v` measure on the named cases, and records what the estimate is a ceiling of.

```bash
EXE=$(cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run 2>&1 | sed -n 's/^ *Executable tests\/heap_profile\.rs (\(.*\))$/\1/p')
"$EXE" synthetic-small | grep -E 'heap_profile (case|heap_at_start|step|cuts|max_bytes)'
ls -l "${CARGO_TARGET_DIR:-target}/tmp/dhat-heap-synthetic-small.json"
cargo test -p labdessem-simulation --test alloc_ceiling
```

## Resident set size

`/usr/bin/time -v` prints the peak resident set size of a process as `Maximum resident set size (kbytes)`. It is the coarse check of `memory.md` section 8 and the only one that includes the C++ memory of HiGHS.

- Run the binary directly, never through `cargo`: the measurement would include the `cargo` process around it. `cargo test --no-run` prints the path of the test executable on its `Executable` line.
- Report the median of 5 runs, on a machine at rest, with one process at a time. The protocol is in the `## Protocol` section of `docs/perf/e4-results.md`.

The `heap_profile` executable on `synthetic-small`, without dhat, 5 runs, the median in kB:

```bash
EXE=$(cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run 2>&1 | sed -n 's/^ *Executable tests\/heap_profile\.rs (\(.*\))$/\1/p')
for run in 1 2 3 4 5; do
  /usr/bin/time -v "$EXE" synthetic-small --no-dhat 2>&1 >/dev/null | awk '/Maximum resident set size/ {print $NF}'
done | sort -n | sed -n 3p
```

`labdessem run` on a copy of `24Barras`, a fresh copy per run:

```bash
cargo build --profile profiling -p labdessem-cli
BIN="${CARGO_TARGET_DIR:-target}/profiling/labdessem"
WORK=$(mktemp -d)
for run in 1 2 3 4 5; do
  cp -r examples/24Barras "$WORK/run$run"
  /usr/bin/time -v "$BIN" run "$WORK/run$run" 2>&1 >/dev/null | awk '/Maximum resident set size/ {print $NF}'
done | sort -n | sed -n 3p
```

## Benchmarks

Three criterion targets, all on `synthetic`. They report times and assert none.

| Target | Crate | Ids |
| --- | --- | --- |
| `solver_phases` | `labdessem-solver` | `solver/model_build`, `solver/lp_template`, `solver/load_model`, `solver/row_batch` |
| `network_phases` | `labdessem-network` | `network/ptdf`, `network/line_flows`, `network/flow_violations` |
| `simulation_run` | `labdessem-simulation` | `simulation/run_synthetic` |

`cargo bench --workspace --no-run` only compiles them; no CI job gates on an absolute time. `-- --test` runs each bench once and prints `Success`, which is the quick check that a bench still works.

```bash
cargo bench --workspace --no-run
cargo bench -p labdessem-solver --bench solver_phases -- --test
cargo bench -p labdessem-network --bench network_phases -- --test
cargo bench -p labdessem-simulation --bench simulation_run -- --test
```

To compare before and after, save a baseline on the tree before the change and compare against it on the tree after. Both runs must read and write the same baseline directory. Criterion keeps baselines under `<target directory>/criterion`; when the two sides use different `CARGO_TARGET_DIR`, set `CRITERION_HOME` to one directory for both, because criterion reads it before `CARGO_TARGET_DIR`. The block runs the pair on the same tree, so the second run compares a tree with itself; on the reference machine such pairs reported changes of up to about 7 % in both directions (`Performance has improved` and `Performance has regressed`), so a difference inside that spread is not a result.

```bash
cargo bench -p labdessem-network --bench network_phases -- --save-baseline before
cargo bench -p labdessem-network --bench network_phases -- --baseline before
```

## Scale tests

A scale test pins a complexity rule: it times the same kernel at size `n` and at `4n`, takes the smallest of 7 timings of each, and requires `t(4n)/t(n)` to be at most 8. A linear kernel gives about 4 and a quadratic one about 16. The helpers are in `labdessem_core::test_support::scale` (`min_elapsed`, `assert_linear_growth`, `LINEAR_GROWTH_MAX_RATIO`). The two ratio tests are behind `slow-tests` and build their own systems by size, not from a named case. Run them on a machine at rest: other work in parallel raises the ratio.

The two ratio tests:

- `constant_load_shift_time_grows_linearly_with_buses`, in `crates/labdessem-network/tests/scale.rs`: a fixed sweep of `constant_load_shift` at 150 and 600 buses;
- `summarize_added_flow_cut_lines_time_grows_linearly_with_branches`, in `crates/labdessem-simulation/src/stages/helpers.rs`: the flow cut summary at 200 and 800 branches.

Where the kernel exposes a work counter, a counter test pins the rule instead, deterministically and without `slow-tests`:

- `row_transpose_work_is_linear` (the CSC to row transposition) and `append_row_work_is_linear` (appending rows), in `labdessem-solver`;
- `invert_work_matches_single_elimination_count` (the inversion by one elimination) and `compute_ptdf_work_is_incidence_nnz_times_buses` (the PTDF product), in `labdessem-network`.

```bash
cargo test -p labdessem-network --features slow-tests --test scale
cargo test -p labdessem-simulation --features slow-tests --lib summarize_added_flow_cut_lines_time_grows_linearly_with_branches
```

## CPU profiling on WSL2

The reference machine is WSL2 (kernel `6.18.58.1-microsoft-standard-WSL2`). What the kernel offers, checked on 2026-12-17:

- `/proc/sys/kernel/perf_event_paranoid` is 2;
- `/sys/bus/event_source/devices` lists `breakpoint`, `kprobe`, `msr`, `power`, `software`, `tracepoint` and `uprobe`. There is no `cpu` PMU, so no hardware event is available;
- `perf_event_open` with the hardware event `cycles` fails with `ENOENT`. The software event `cpu-clock`, in user space only, opens with sampling and a user stack, and the mmap of the ring buffer works;
- `perf`, `samply`, `valgrind`, `heaptrack` and `flamegraph` are not installed.

The recommendation is samply. In samply 0.13.1 (`src/linux/profiler.rs`), `record` tries the hardware event first and, on `ENOENT` (any error that is not a permission error), falls back to `cpu-clock`, which is the case on this machine. The operator installs it with `cargo install --locked samply`; it is never a dependency of the workspace. Record the `profiling` binary on a copy of a case, with the profile written outside the checkout:

```bash
cargo install --locked samply
cargo build --profile profiling -p labdessem-cli
OUT=$(mktemp -d)
cp -r examples/24Barras "$OUT/24Barras"
samply record --save-only -o "$OUT/profile.json.gz" "${CARGO_TARGET_DIR:-target}/profiling/labdessem" run "$OUT/24Barras"
samply load --no-open "$OUT/profile.json.gz"
```

The alternative is a `perf` built from `tools/perf` of the WSL2 kernel source tree, sampling the software event in user space:

```bash
perf record -e cpu-clock:u -o "$OUT/perf.data" -- "${CARGO_TARGET_DIR:-target}/profiling/labdessem" run "$OUT/24Barras"
```

This procedure was not run on the reference machine: samply and perf are not installed there, and no CPU profile has been taken.

## Output phase

The peak memory of the output phase is not measured. Three facts decide it:

- `heap_profile` stops at `run_simulation_with_max_swallowing`;
- `convert_to_output_data`, `output_prep::build_variable_values`, `output_prep::build_constraint_duals` and `write_all_results` run only in `execute` (`crates/labdessem-cli/src/run.rs`), inside the binary crate `labdessem-cli`, which no dhat binary and no bench reaches;
- the RSS of `labdessem run` covers the whole process (reading, FPHA fit, simulation and output) and does not isolate the phase.

The only check is that coarse one: the RSS of `labdessem run`, from the section `Resident set size`. Until the output phase is measured, no text claims a memory gain from writing the output.

## Reporting a claim

A number reported in a commit message, a pull request or the changelog carries:

- the named case (section `Named cases`);
- the commit (`git rev-parse HEAD`), and whether the tree had uncommitted changes;
- the machine: CPU, number of CPUs, memory, kernel, glibc and `cc`, as the `## Environment` section of `docs/perf/e4-results.md` lists them for the reference machine, and that it was at rest;
- the tool and its version: `rustc --version` and `cargo --version`, and the version of `criterion` or `dhat` in `Cargo.lock`;
- the same command before and after, one process at a time.

A change that claims to preserve results also passes the golden comparison bit for bit, without recapturing a golden file. A golden that fails means the change altered a result, which is a behavior change and not an optimization; the rule for recapturing is in `testdata/golden/README.md`.

```bash
cargo test -p labdessem-cli --features slow-tests golden
```
