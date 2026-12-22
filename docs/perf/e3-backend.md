# E3 backend re-evaluation

This report is the measurement and the recommendation of ticket-051 (efficiency plan, epic E3). It splits the `solver` phase of `PhaseTimes` into six timed parcels with a timer probe built in a throwaway tree, turns the parcels into ceilings for what a change of backend could save at most, compares five backend options against those ceilings, and proposes ADR-020. It changes no code, manifest, `Cargo.lock` or golden file of the repository. The probe and the copy of good_lp that carries it are not committed.

The ceilings are upper bounds, not gains: a gain is claimed only after an implementation has been measured (`performance.md` section 8). The choice of backend is a one-way door and belongs to the operator (gate G5). This report recommends; it applies nothing.

## Environment

- HEAD: `cc7c7255aa92e27f8c84d15457460a0d218665e0` (`feat: complete epic epic-02-modelo-indexado`), branch `feat/eficiencia-memoria-robustez`. The measured trees are a `git archive` of this commit plus the probe edits listed in `## Protocol`.
- machine: Intel(R) Core(TM) Ultra 7 265U, 14 CPUs, 15.35 GiB, 6.18.58.1-microsoft-standard-WSL2, glibc 2.39, cc 13.3.0, fma yes
- tool versions: `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`; `rust-toolchain.toml` channel 1.100.0
- profile: `profiling` (release + line tables), the `[profile.profiling]` of `Cargo.toml`. highs threads: 1 (`heap_profile` fixes `threads = 1`; the golden test passes `Some(1)` unless `LABDESSEM_GOLDEN_THREADS=auto`, which was not set).
- solver chain locked by `Cargo.lock`: good_lp 1.15.0 (line 656), highs 2.0.0 (line 684), highs-sys 1.12.1 (line 694), which bundles HiGHS 1.11.0 (`highs-sys-1.12.1/HiGHS/Version.txt`). The local registry also holds highs 2.4.0 (it needs highs-sys >= 1.14.3, `highs-2.4.0/Cargo.toml:41-42`), highs-sys 1.15.0 (HiGHS 1.15), highs-sys 1.16.0 (HiGHS 1.16) and good_lp 1.15.3. Registry paths in this report are relative to `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.
- cpu profiler: none installed on 2026-12-13 (`command -v` prints nothing for perf, samply, flamegraph, cargo-flamegraph, valgrind, callgrind, heaptrack, hotspot and uftrace: all absent; only `/usr/bin/gprof` exists, useless for Rust without `-pg`; `/proc/sys/kernel/perf_event_paranoid` is 2 on the WSL2 kernel), so the split comes from a timer probe (`std::time::Instant` in the code) in a throwaway tree with a copy of good_lp 1.15.0 linked by `[patch.crates-io]`
- green tree before measuring: `cargo test --workspace --offline` in the checkout at HEAD without the probe printed only `test result: ok` lines (22, none failed) and exited 0
- dates: 2026-12-13 (UTC), round 1 at 09:33:11Z and round 2 at 09:42:44Z, both with the 5 passes of the protocol (see `## Protocol`)
- cases:
  - `examples/24Barras`: 2 solves (`MILP #01`, `LP-CALC-CMO #01`), 6742 rows x 2885 columns each, `cuts=1632`; one MILP path, no LP cut loop and no LP-FIXED loop.
  - synthetic (`seed=2026`, `buses:150,branches:250,thermals:60,hydros:20,submarkets:4,periods:24,factor:4.0`): `LP #01` to `LP #03` (2497, 2565 and 2569 rows x 4244 columns), `MILP #01` (2569 x 4244) and `LP-CALC-CMO #01` (14497 x 4244, because ADR-015 builds it with all the flow cuts of `all_flow_constraints`, `cuts=36`); no LP-FIXED loop.
  - `golden_v3_lp_fixed` of `labdessem-cli` (24Barras with `opcao_execucao=1` and capacity 380 on line 10, `edit_v3_lp_fixed`, `crates/labdessem-cli/src/golden_tests.rs:139-142`), run in process by `run_case`: `LP #01`, `MILP #01`, `LP-FIXED #01` and `LP-CALC-CMO #01`. It is the only case with an LP-FIXED solve.

## Protocol

`<repo>` is the checkout and `<scratch>` a directory outside it (the session scratchpad); nothing below runs `cargo` inside the checkout except the first command, and the probe tree never uses the checkout's `target/`.

```bash
# green tree first, in the checkout (HEAD, no probe)
cargo test --workspace --offline

# throwaway probe tree
mkdir -p <scratch>/tree
git -C <repo> archive cc7c7255aa92e27f8c84d15457460a0d218665e0 | tar -x -C <scratch>/tree
cp -r <repo>/crates/labdessem-model/vendor/qhull <scratch>/tree/crates/labdessem-model/vendor/
cp -r ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/good_lp-1.15.0 <scratch>/good_lp-1.15.0
# appended to <scratch>/tree/Cargo.toml:
#   [patch.crates-io]
#   good_lp = { path = "<scratch>/good_lp-1.15.0" }

# probe build, in <scratch>/tree
CARGO_TARGET_DIR=<scratch>/target cargo test --offline --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run
CARGO_TARGET_DIR=<scratch>/target cargo test --offline --profile profiling -p labdessem-cli --features slow-tests golden_v3_lp_fixed --no-run

# unprobed reference tree for the objective check: the same git archive and qhull copy in <scratch>/ref,
# no [patch.crates-io], only the heap_profile.rs edit below, built with CARGO_TARGET_DIR=<scratch>/target-ref
CARGO_TARGET_DIR=<scratch>/target-ref cargo test --offline --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run

# one pass, in <scratch>/tree (<heap_profile> is the path printed on the "Executable tests/heap_profile.rs (...)" line)
<heap_profile> 24barras --no-dhat   > r<i>-24barras.log   2>&1
<heap_profile> synthetic --no-dhat  > r<i>-synthetic.log  2>&1
CARGO_TARGET_DIR=<scratch>/target cargo test --offline --profile profiling -p labdessem-cli --features slow-tests golden_v3_lp_fixed -- --nocapture > r<i>-golden.log 2>&1
```

### Probe edits

All edits are in the throwaway tree. The probe only reads clocks and prints; it writes no value that the solver uses. Line numbers are those of the original file (HEAD, or the registry copy of good_lp) with the probe line in parentheses.

| file | function | edit |
|------|----------|------|
| `good_lp-1.15.0/src/solvers/highs.rs` | `HighsProblem::solve` (263) | `probe_t0` before `self.into_inner()` (275, probe 275). `pass` ends after line 293 (probe 295): it covers `into_inner()` (the `RowProblem` to `ColMatrix` conversion and the HiGHS pass), the verbose block, the option loop (277-286) and the `initial_solution` check (289-292, never taken because `HighsSolver` sets no initial solution). |
| same | same | `highs_run` wraps `model.solve()` (294, probe 297-298). `eprintln!("probe-goodlp pass=.. highs_run=..")` follows at probe 299, before the status match, so an attempt that ends infeasible is timed too. |
| same | same | `solved.get_solution()` (328) is evaluated into a local under a timer (probe 331-333) and printed by `eprintln!("probe-goodlp-gs get_solution=..")` (probe 334); the field is initialised from the local (probe 337). |
| `crates/labdessem-solver/src/backends/highs.rs` | `HighsSolver::build_and_solve` (162) | `probe_t0` at function start (probe 163). `assemble` = elapsed time at probe 230, before `// Solve` (229). `probe_t_call` (probe 232) and `probe_t1`, `probe_solve_call` (probe 234-235) bracket `problem.solve()` (230, probe 233). |
| same | same | Ok branch: `eprintln!("probe-highs assemble=.. extract=.. solve_call=.. rows=.. cols=.. binary=.. failed=false")` before `Ok(())` (after 277, probe 283); `extract` = time since `probe_t1`. Err branch (285-294): the `if msg_lower.contains("infeasible") {...}` chain is bound to `probe_result` (probe 291-302) and the same line is printed with `failed=true`. |
| same | `HighsSolver::load_model` (312) | `probe_load_t0` as first statement (probe 321); `eprintln!("probe-load load=..")` before `Ok(())` (after 357, probe 367). |
| `crates/labdessem-cli/src/golden_tests.rs` | `capture` (682) | a loop over `outcome.result.steps` as first statement of the `(Expect::Run(coverage), Ok(outcome))` arm (after 686, probe 687-704) printing `probe-step step=<label>#NN rows= cols= status= build_s= template_s= solver_s= extract_s= total_s= relaxed= obj=`. The golden test prints no `step=` line, and the `solver` of `LP-FIXED #01` has no other source. |
| `crates/labdessem-simulation/tests/heap_profile.rs` | step print (122, 134) | `obj={:?}` with `step.objective_value` appended to the `step=` line. The same edit is in the reference tree. |
| `Cargo.toml` | | `[patch.crates-io]` with `good_lp` pointing at the copy. `Cargo.lock` loses only the `source` and `checksum` lines of good_lp (a path source); the version stays 1.15.0, so the golden header does not change. |

### Method

- Runs: 5 passes per series. In each pass the three cases ran in this order: `heap_profile 24barras --no-dhat`, `heap_profile synthetic --no-dhat`, `golden_v3_lp_fixed`. The whole procedure ran twice, **round 1** and **round 2**, because of the dispersion rule below. Both rounds are reported; round 2 is the reference.
- Dispersion rule (as in `docs/perf/e0-baseline.md`, `## E2 measurement`): a 24barras series whose spread, (max - min) / median of `wall_s`, passes 10 % triggers a repeat with the machine idle. In round 1 the 24barras `wall_s` spread was 18.4 %. Round 1 started 09:33:11Z with the load average at `0.44 5.03 4.50`: the 1-minute average was low but the 5-minute average still held the load of the builds. Round 2 started at 09:42:44Z with `0.17 0.89 2.49` and nothing else running; its 24barras spread is 5.8 %.
- Cells: `median (min-max)` over the 5 runs of that column, in seconds. `sum` is the per-run sum of the six parcels and `coverage` is the per-run ratio `sum / solver`, so their medians are medians of per-run values, not computed from the other medians.
- Association: each `Resolvendo <stage> #NN...` line opens a solve. The `probe-*` lines that follow belong to it. A solve whose first attempt is infeasible (the relaxed stages of `v3_lp_fixed`) prints one set of `probe-*` lines per attempt, and the parcels are summed over the attempts. `solver` is `solver_s` of the `step=` line of the same solve (`heap_profile step=` or `probe-step step=`), which is `PhaseTimes.solver` (`load_model` plus `solve`, `crates/labdessem-simulation/src/stages/solve.rs:42-60`) summed over the attempts too.
- Parcels: `load` is `HighsSolver::load_model` (validation and the row-wise copy of the template). `assemble` is the labdessem and good_lp work before the solve: variables, objective expression, one `constraint!` per row (the `highs()` builder and `add_constraint`, `good_lp-1.15.0/src/solvers/highs.rs:22-66, 335-352`). `pass` is `into_inner()` plus the option loop. `highs_run` is `model.solve()`. `get_solution` is `solved.get_solution()` (four fresh `Vec`s plus `Highs_getSolution`, `highs-2.0.0/src/lib.rs:649-670`). `extract` is the copy of the primal values, `solution.eval(obj_expr)` and the duals.
- Objective check (ticket Error Handling): for both `heap_profile` cases the `obj=` of every step, printed with `{:?}` (the shortest string that identifies the `f64`), is identical between the probe build and the unprobed reference build, and identical in all 5 runs of both rounds. 24Barras: `MILP #01` `4497678.496968665`, `LP-CALC-CMO #01` `4497678.496968765` (both `4497678.4970` to 4 decimals, as the ticket expects); rows, columns, status, `relaxed` and `cuts=1632` are identical too. Synthetic: `LP #01` `36256758.81870497`, `LP #02` `36757802.53152673`, `LP #03` `36758437.02379007`, `MILP #01` and `LP-CALC-CMO #01` `36758437.02379007`; rows and columns identical, `cuts=36`, no slack. The probe build of `golden_v3_lp_fixed` passes the comparison against the committed golden file (`test golden_tests::golden_v3_lp_fixed ... ok` in all 10 runs), so the probe changed no bit that the golden compares. The probe-step objectives are `1979364.9601320103` (`LP #01`), `4497678.496968766` (`MILP #01`), `33861407.87883862` (`LP-FIXED #01`) and `33861407.87883871` (`LP-CALC-CMO #01`).
- Scope: the numbers belong to these three cases, this machine and `--threads 1`. No claim is made for other cases or sizes.

## Solve split

One table per case and round, one row per solve; rows and columns are those of the last attempt (what HiGHS solved). `binary` solves (`MILP #01`) create their binary columns with `variable().binary()` (`crates/labdessem-solver/src/backends/highs.rs:183`). Round 2 comes first in every case because it is the reference; round 1 follows because it triggered the repeat.

### 24barras

Round 2 (machine idle, `wall_s` 0.510 0.540 0.513 0.511 0.518 s, spread 5.8 %):

| solve | rows | cols | load | assemble | pass | highs_run | get_solution | extract | sum | solver | coverage |
|-------|------|------|------|----------|------|-----------|--------------|---------|-----|--------|----------|
| MILP #01 | 6742 | 2885 | 0.000261 (0.000254-0.000283) | 0.005903 (0.005846-0.005911) | 0.000850 (0.000827-0.000879) | 0.470060 (0.464181-0.497046) | 0.000015 (0.000013-0.000018) | 0.000166 (0.000151-0.000175) | 0.477186 (0.471368-0.504177) | 0.477255 (0.471439-0.504253) | 1.000 (1.000-1.000) |
| LP-CALC-CMO #01 | 6742 | 2885 | 0.000332 (0.000324-0.000344) | 0.005710 (0.005655-0.005967) | 0.000736 (0.000700-0.000877) | 0.014713 (0.014241-0.014989) | 0.000006 (0.000006-0.000007) | 0.000163 (0.000154-0.000218) | 0.021598 (0.021243-0.022075) | 0.021811 (0.021386-0.022231) | 0.993 (0.990-0.994) |

Round 1 (`wall_s` 0.609 0.543 0.643 0.549 0.542 s, spread 18.4 %):

| solve | rows | cols | load | assemble | pass | highs_run | get_solution | extract | sum | solver | coverage |
|-------|------|------|------|----------|------|-----------|--------------|---------|-----|--------|----------|
| MILP #01 | 6742 | 2885 | 0.000271 (0.000256-0.000287) | 0.006221 (0.005874-0.006289) | 0.000879 (0.000855-0.001015) | 0.500937 (0.497808-0.580191) | 0.000019 (0.000014-0.000026) | 0.000173 (0.000158-0.000217) | 0.508495 (0.505440-0.587873) | 0.508586 (0.505510-0.587966) | 1.000 (1.000-1.000) |
| LP-CALC-CMO #01 | 6742 | 2885 | 0.000337 (0.000319-0.000509) | 0.005877 (0.005632-0.008886) | 0.000789 (0.000727-0.001411) | 0.015690 (0.014493-0.026539) | 0.000007 (0.000007-0.000013) | 0.000186 (0.000174-0.000265) | 0.022867 (0.021356-0.037623) | 0.023062 (0.021586-0.037944) | 0.991 (0.988-0.992) |

### synthetic

Round 2 (`wall_s` 0.427 0.458 0.464 0.429 0.441 s, spread 8.4 %):

| solve | rows | cols | load | assemble | pass | highs_run | get_solution | extract | sum | solver | coverage |
|-------|------|------|------|----------|------|-----------|--------------|---------|-----|--------|----------|
| LP #01 | 2497 | 4244 | 0.000041 (0.000040-0.000060) | 0.001196 (0.001134-0.001250) | 0.000327 (0.000311-0.000344) | 0.005520 (0.005199-0.005801) | 0.000005 (0.000005-0.000006) | 0.000232 (0.000224-0.000258) | 0.007291 (0.006948-0.007632) | 0.007396 (0.007027-0.007713) | 0.989 (0.986-0.990) |
| LP #02 | 2565 | 4244 | 0.000038 (0.000035-0.000048) | 0.001053 (0.001018-0.001075) | 0.000292 (0.000279-0.000321) | 0.006130 (0.005784-0.006354) | 0.000005 (0.000005-0.000007) | 0.000229 (0.000215-0.000236) | 0.007750 (0.007336-0.008026) | 0.007823 (0.007418-0.008138) | 0.990 (0.986-0.992) |
| LP #03 | 2569 | 4244 | 0.000036 (0.000032-0.000047) | 0.001084 (0.001024-0.001117) | 0.000296 (0.000280-0.000324) | 0.006213 (0.005975-0.006463) | 0.000006 (0.000005-0.000012) | 0.000229 (0.000219-0.000235) | 0.007865 (0.007581-0.008166) | 0.007936 (0.007649-0.008252) | 0.991 (0.990-0.992) |
| MILP #01 | 2569 | 4244 | 0.000035 (0.000032-0.000036) | 0.001162 (0.001101-0.001170) | 0.000293 (0.000284-0.000372) | 0.006225 (0.006033-0.006266) | 0.000005 (0.000005-0.000006) | 0.000227 (0.000219-0.000229) | 0.007963 (0.007676-0.008042) | 0.008030 (0.007758-0.008127) | 0.990 (0.989-0.992) |
| LP-CALC-CMO #01 | 14497 | 4244 | 0.010500 (0.009103-0.010547) | 0.058539 (0.056757-0.063170) | 0.024877 (0.023505-0.026850) | 0.246561 (0.236678-0.270642) | 0.000017 (0.000013-0.000022) | 0.000275 (0.000267-0.000289) | 0.344260 (0.330449-0.365414) | 0.345569 (0.331787-0.366742) | 0.996 (0.996-0.996) |

Round 1 (`wall_s` 0.478 0.479 0.545 0.462 0.474 s, spread 17.4 %):

| solve | rows | cols | load | assemble | pass | highs_run | get_solution | extract | sum | solver | coverage |
|-------|------|------|------|----------|------|-----------|--------------|---------|-----|--------|----------|
| LP #01 | 2497 | 4244 | 0.000044 (0.000042-0.000074) | 0.001253 (0.001175-0.001873) | 0.000342 (0.000326-0.000602) | 0.006079 (0.005776-0.009892) | 0.000006 (0.000005-0.000008) | 0.000262 (0.000243-0.000343) | 0.007985 (0.007568-0.012752) | 0.008078 (0.007642-0.012921) | 0.988 (0.987-0.990) |
| LP #02 | 2565 | 4244 | 0.000041 (0.000040-0.000069) | 0.001185 (0.001021-0.001660) | 0.000309 (0.000293-0.000508) | 0.006574 (0.006075-0.010544) | 0.000005 (0.000005-0.000008) | 0.000255 (0.000217-0.000285) | 0.008356 (0.007652-0.013074) | 0.008439 (0.007714-0.013241) | 0.990 (0.987-0.992) |
| LP #03 | 2569 | 4244 | 0.000033 (0.000033-0.000060) | 0.001158 (0.001033-0.001766) | 0.000299 (0.000294-0.000498) | 0.007049 (0.006561-0.010493) | 0.000006 (0.000005-0.000008) | 0.000261 (0.000242-0.000352) | 0.008760 (0.008276-0.013177) | 0.008855 (0.008371-0.013393) | 0.989 (0.984-0.990) |
| MILP #01 | 2569 | 4244 | 0.000042 (0.000037-0.000072) | 0.001359 (0.001226-0.001789) | 0.000351 (0.000300-0.000568) | 0.007084 (0.006515-0.010507) | 0.000006 (0.000005-0.000010) | 0.000272 (0.000243-0.000331) | 0.009114 (0.008340-0.013268) | 0.009228 (0.008412-0.013473) | 0.989 (0.985-0.992) |
| LP-CALC-CMO #01 | 14497 | 4244 | 0.010206 (0.009586-0.010819) | 0.060150 (0.058095-0.064826) | 0.025252 (0.023821-0.028677) | 0.276465 (0.263963-0.296219) | 0.000015 (0.000015-0.000016) | 0.000292 (0.000271-0.000362) | 0.372505 (0.355963-0.400119) | 0.374037 (0.357579-0.401731) | 0.996 (0.995-0.996) |

`LP-CALC-CMO #01` has 14497 rows because of the formulation (ADR-015 builds it with all the cuts), not because of the backend.

### golden_v3_lp_fixed

Round 2:

| solve | rows | cols | load | assemble | pass | highs_run | get_solution | extract | sum | solver | coverage |
|-------|------|------|------|----------|------|-----------|--------------|---------|-----|--------|----------|
| LP #01 | 2613 | 2453 | 0.000033 (0.000031-0.000065) | 0.000814 (0.000797-0.000882) | 0.000273 (0.000261-0.000322) | 0.005834 (0.005745-0.005922) | 0.000004 (0.000004-0.000005) | 0.000104 (0.000098-0.000123) | 0.007085 (0.006944-0.007267) | 0.007140 (0.006992-0.007316) | 0.993 (0.991-0.993) |
| MILP #01 | 3478 | 2885 | 0.000062 (0.000058-0.000073) | 0.001323 (0.001239-0.001346) | 0.000280 (0.000263-0.000306) | 0.283272 (0.279186-0.315482) | 0.000012 (0.000011-0.000034) | 0.000142 (0.000119-0.000303) | 0.285097 (0.281034-0.317379) | 0.285155 (0.281096-0.317508) | 1.000 (1.000-1.000) |
| LP-FIXED #01 | 3480 | 2887 | 0.000149 (0.000127-0.000259) | 0.002730 (0.002702-0.005347) | 0.000601 (0.000590-0.001297) | 0.009487 (0.009317-0.011961) | 0.000005 (0.000005-0.000006) | 0.000127 (0.000121-0.000145) | 0.013110 (0.012879-0.018990) | 0.013212 (0.012986-0.019178) | 0.992 (0.989-0.992) |
| LP-CALC-CMO #01 | 6742 | 6149 | 0.000719 (0.000707-0.000915) | 0.009959 (0.009410-0.010097) | 0.001770 (0.001746-0.001823) | 0.027999 (0.025822-0.032701) | 0.000009 (0.000009-0.000010) | 0.000279 (0.000255-0.000289) | 0.040839 (0.038442-0.044829) | 0.041198 (0.038794-0.045183) | 0.991 (0.991-0.992) |

Round 1:

| solve | rows | cols | load | assemble | pass | highs_run | get_solution | extract | sum | solver | coverage |
|-------|------|------|------|----------|------|-----------|--------------|---------|-----|--------|----------|
| LP #01 | 2613 | 2453 | 0.000032 (0.000031-0.000035) | 0.000799 (0.000773-0.000862) | 0.000287 (0.000271-0.000300) | 0.005784 (0.005577-0.006322) | 0.000004 (0.000004-0.000005) | 0.000114 (0.000101-0.000118) | 0.006994 (0.006787-0.007627) | 0.007042 (0.006835-0.007682) | 0.993 (0.990-0.993) |
| MILP #01 | 3478 | 2885 | 0.000065 (0.000063-0.000076) | 0.001337 (0.001277-0.001449) | 0.000295 (0.000287-0.000319) | 0.293371 (0.280752-0.305617) | 0.000014 (0.000011-0.000022) | 0.000135 (0.000131-0.000213) | 0.295395 (0.282742-0.307432) | 0.295458 (0.282832-0.307506) | 1.000 (1.000-1.000) |
| LP-FIXED #01 | 3480 | 2887 | 0.000158 (0.000129-0.000192) | 0.002816 (0.002760-0.002850) | 0.000651 (0.000630-0.000677) | 0.009874 (0.009757-0.010365) | 0.000005 (0.000005-0.000006) | 0.000127 (0.000126-0.000141) | 0.013586 (0.013460-0.014153) | 0.013711 (0.013549-0.014317) | 0.991 (0.989-0.993) |
| LP-CALC-CMO #01 | 6742 | 6149 | 0.000751 (0.000733-0.000806) | 0.010366 (0.010325-0.010666) | 0.001861 (0.001787-0.001928) | 0.027748 (0.026964-0.028216) | 0.000009 (0.000008-0.000011) | 0.000284 (0.000281-0.000294) | 0.041048 (0.040130-0.041878) | 0.041396 (0.040407-0.042349) | 0.990 (0.989-0.993) |

- `LP-FIXED #01` and `LP-CALC-CMO #01` took two attempts in every run: the first (3480 x 2885 and 6742 x 2885 rows x columns, the sizes of the `step=` lines) ended infeasible and the relaxed attempt added slack columns (2887 and 6149 columns, the table sizes, `relaxed=1`, status `OPTIMAL_WITH_SLACK`). The parcels and `solver` of those two rows are summed over both attempts.
- The LP-FIXED loop ran one iteration only: `orchestration.rs:196-227` breaks when the solve has violations, no new cut can be added and slacks were used, so there is no `LP-FIXED #02` in any case here.

### Coverage

`coverage` is between 0.984 and 1.000 in every row of both rounds (smallest observed 0.984 in round 1 and 0.986 in round 2), so no row falls below the 0.95 that would need a note. The code that stays outside the six parcels, and inside `solver`, is:

- the end of `HighsProblem::solve` after `solved.get_solution()`: the status match (`good_lp-1.15.0/src/solvers/highs.rs:295-327`) and the drop of the HiGHS model (`Highs_destroy`). Measured as the `solve()` call minus `pass + highs_run + get_solution`: 1.29 to 1.55 ms on the 14497-row `LP-CALC-CMO #01` of the synthetic case, at most 0.30 ms in every other solve. It includes two of the probe's own prints (see the last item).
- the preamble and the epilogue of `HighsSolver::solve` (`crates/labdessem-solver/src/backends/highs.rs:419-442`: the `has_binary` scan of the column domains at 426-430 and the `SolutionView`).
- the four `eprintln!` calls of the probe per attempt (`probe-load`, `probe-goodlp`, `probe-goodlp-gs`, `probe-highs`), which sit inside the `solver` timer and outside every parcel; the two of `HighsProblem::solve` are also inside the first item.

## Gain ceilings

Definitions (ticket-051, requirement 5), computed from the per-solve medians of the tables above (a ceiling is a sum over solves of the per-solve median):

- assembly ceiling (options H0, H4, F): the sum of `assemble + pass` over all solves. A direct backend still passes the matrix once, and `pass` contains the HiGHS pass itself, so the ceiling overstates the saving.
- warm-start ceiling (H0, H4, F with a resident model): the sum of `highs_run` of the repeated solves (`LP #02` and later, `LP-FIXED #02` and later). Only the synthetic case has repeated solves (`LP #02`, `LP #03`).
- K ceiling: the sum of `model_build + template` (the `step=` lines) of the repeated solves, which is what can be saved without changing the backend.

Percentages are of the median `wall_s` of the case. `golden_v3_lp_fixed` runs in process and prints no `wall_s`, so its percentage is of the sum of the median `stage_total` of its solves.

Round 2 (reference):

| case | median wall_s in s (min-max) | spread of wall_s | assembly ceiling | warm-start ceiling | assembly + warm start | K ceiling |
|------|-------------------------|------------------|------------------|--------------------|-----------------------|-----------|
| 24barras | 0.513 (0.510-0.540) | 0.030 s (5.8 %) | 0.013199 s (2.57 %) | 0 s (no repeated solve) | 0.013199 s (2.57 %) | 0 s |
| synthetic | 0.441 (0.427-0.464) | 0.037 s (8.4 %) | 0.089119 s (20.21 %) | 0.012343 s (2.80 %) | 0.101462 s (23.01 %) | 0.000857 s (0.19 %) |
| golden_v3_lp_fixed | no wall_s (sum of stage_total 0.356896 s) | not applicable | 0.017750 s (4.97 %) | 0 s (no repeated solve) | 0.017750 s (4.97 %) | 0 s |

Round 1:

| case | median wall_s in s (min-max) | spread of wall_s | assembly ceiling | warm-start ceiling | assembly + warm start | K ceiling |
|------|-------------------------|------------------|------------------|--------------------|-----------------------|-----------|
| 24barras | 0.549 (0.542-0.643) | 0.101 s (18.4 %) | 0.013766 s (2.51 %) | 0 s (no repeated solve) | 0.013766 s (2.51 %) | 0 s |
| synthetic | 0.478 (0.462-0.545) | 0.083 s (17.4 %) | 0.091658 s (19.18 %) | 0.013623 s (2.85 %) | 0.105281 s (22.03 %) | 0.000947 s (0.20 %) |
| golden_v3_lp_fixed | no wall_s (sum of stage_total 0.368339 s) | not applicable | 0.018412 s (5.00 %) | 0 s (no repeated solve) | 0.018412 s (5.00 %) | 0 s |

Reading:

- Where the `solver` time goes. The sum of `highs_run` is 97.1 % of the `solver` phase on 24barras (0.484773 s of 0.499066 s in round 2, 94.5 % of `wall_s`), 71.8 % on the synthetic case (0.270649 s of 0.376754 s, 61.4 % of `wall_s`) and 94.2 % on `golden_v3_lp_fixed`. The E0, E1 and E2 reports could not separate good_lp from HiGHS; this is the separation: on 24barras the `solver` phase is HiGHS itself, the MILP `highs_run` alone is 0.470060 s, and no option that keeps HiGHS 1.11.0 changes it.
- The 24barras ceiling is 2.5 to 2.6 % of `wall_s` and 13.2 to 13.8 ms, below its own spread in both rounds (30 ms and 101 ms). Its warm-start ceiling and its K ceiling are 0: the case has no repeated solve.
- The synthetic ceiling is 20 to 23 % of `wall_s`, but 83.4 ms of the 89.1 ms assembly ceiling (round 2; 85.4 of 91.7 ms in round 1) is the cold `LP-CALC-CMO #01` of 14497 rows (`assemble` 58.5 ms, `pass` 24.9 ms). It is cold by decision (ADR-015), so a resident model does not touch it; a direct backend can remove the labdessem per-row `constraint!` assembly, but `pass` contains the `Highs_passLp` call that every option pays, and this probe does not separate the transposition (removable) from the HiGHS pass (not removable). The other four synthetic solves add 5.7 ms.
- The warm-start ceiling is the whole `highs_run` of `LP #02` and `LP #03` (12.3 ms in round 2, 13.6 ms in round 1); a warm start removes only part of it. Iteration counts are not measured (`HighsSolver` publishes `last_iterations = 0`, `crates/labdessem-solver/src/backends/highs.rs:274`).
- The K ceiling is 0.86 to 0.95 ms on the synthetic case and 0 elsewhere.
- The `load` parcel (the row copy of `load_model`, 0.59 ms on 24barras and 10.65 ms on the synthetic case, 10.50 ms of it in the 14497-row solve) belongs to no ceiling: any backend still has to take the template.
- Ticket-052 (LP-FIXED fixations as bound patches) has a measured ceiling of 0 on all three cases, because no case runs a second LP-FIXED solve.

## Options

Paths without a crate prefix are in the repository. `h-api` is `highs-sys-1.12.1/HiGHS/highs/interfaces/highs_c_api.h`. Ceilings are the upper bounds of `## Gain ceilings` (assembly + warm start for H0, H4 and F; the K ceiling for K), round 2 first and round 1 in parentheses.

| id | HiGHS version change | golden recapture | unsafe | resident model + bound patches | warm start | ceiling 24barras | ceiling synthetic |
|----|----------------------|------------------|--------|--------------------------------|------------|------------------|-------------------|
| K | none: HiGHS 1.11.0 through highs-sys 1.12.1 (`Cargo.lock:694`, `highs-sys-1.12.1/HiGHS/Version.txt`) | no: it is the code that produced the golden. Its encodings are what the other options would have to reproduce: a `>=` row is stored as `-expr <= -rhs` (`good_lp-1.15.0/src/constraint.rs:62-64`, `good_lp-1.15.0/src/solvers/highs.rs:335-352`), coefficients live in an `FnvHashMap` (`good_lp-1.15.0/src/expression.rs:4,13`), and the published objective is `solution.eval(obj_expr)` (`crates/labdessem-solver/src/backends/highs.rs:250`) | none (workspace `unsafe_code = "forbid"`, `Cargo.toml:22`) | no: `solve(mut self)` consumes the problem (`good_lp-1.15.0/src/solvers/highs.rs:263`) and `HighsSolver` rebuilds it on every solve (`crates/labdessem-solver/src/backends/highs.rs:57-74, 415-421`); `set_row_bounds` and `set_col_bounds` only edit the backend's own copy (`highs.rs:389, 402`) | none: the basis is ignored (`highs.rs:415-424`) and `get_basis` is a placeholder (`highs.rs:444-451`); good_lp can take a primal initial solution (`good_lp-1.15.0/src/solvers/highs.rs:358-364`, applied at 290-292) but labdessem sets none | K ceiling 0 s: no repeated solve | K ceiling 0.000857 s, 0.19 % of `wall_s` (round 1: 0.000947 s, 0.20 %): `model_build + template` of `LP #02` and `LP #03` |
| H0 | none: highs 2.0.0 on the locked highs-sys 1.12.1, HiGHS 1.11.0 | expected yes, not verified by an implementation: the objective would come from HiGHS (`highs-2.0.0/src/lib.rs:614-615`) or a column-order sum instead of the `FnvHashMap`-order sum above, and a `>=` row passed as it is (`Problem<ColMatrix>::add_row` takes any range, `highs-2.0.0/src/matrix_col.rs:27`) instead of `-expr <= -rhs` changes the matrix HiGHS sees. The HiGHS version does not change. Avoidable only by reproducing good_lp's presentation by hand: negate `>=` rows, equality as `[rhs, rhs]`, CSC in (column, row) order (the template already has it, `crates/labdessem-solver/src/conversion.rs:86`, and so does the `RowMatrix` to `ColMatrix` conversion, `highs-2.0.0/src/matrix_row.rs:91-110`), objective summed in `FnvHashMap` order | none for the assembly ceiling and for `set_solution`: safe API `Model::try_new` (`highs-2.0.0/src/lib.rs:291`), `add_row` (385), `add_col` (428), `set_solution` (472), `From<SolvedModel> for Model` (531). `unsafe` only for bound patches and basis: raw highs-sys calls on `Model::as_mut_ptr()` (`lib.rs:269`): `Highs_changeColsBoundsBySet` (`h-api:1643`), `Highs_changeRowsBoundsBySet` (`h-api:1707`), `Highs_setBasis` (`h-api:1220`), `Highs_getBasis` (`h-api:968`); plus highs-sys as a direct dependency and an `unsafe_code` override restricted to `labdessem-solver` (precedent `crates/labdessem-model/Cargo.toml:23-27`, `crates/labdessem-model/src/lib.rs:5`) | resident yes (`From<SolvedModel> for Model`, `lib.rs:531`; `add_row`, 385). Bound patches are not in the safe API: `highs-2.0.0/src/lib.rs` has no `Highs_change*` call apart from `Highs_changeObjectiveSense` (275), so they go through the raw calls above | solution: primal and dual hot start with `set_solution` (`lib.rs:472`; `try_set_solution` returns an error instead of panicking). Basis: raw `Highs_setBasis` and `Highs_getBasis` | assembly 0.013199 s (2.57 %) + warm start 0 s = 0.013199 s (round 1: 0.013766 s, 2.51 %) | assembly 0.089119 s (20.21 %) + warm start 0.012343 s (2.80 %) = 0.101462 s (23.01 %) (round 1: 0.105281 s, 22.03 %) |
| H4 | yes: highs 2.4.0 needs highs-sys >= 1.14.3 (`highs-2.4.0/Cargo.toml:41-42`), that is highs-sys 1.15.0 (HiGHS 1.15) or 1.16.0 (HiGHS 1.16) in place of the locked 1.12.1 (HiGHS 1.11.0); R80: a bump is a result change | yes, certain: the HiGHS version changes (R80, ADR-016), on top of the encoding causes of H0. Not verified by an implementation | none for the assembly ceiling and for `set_solution` (`highs-2.4.0/src/lib.rs:844`); column bounds and cost have safe calls (`change_column_bounds` 817, `change_column_cost` 805). There is no row-bound call: the only `Highs_change*` calls are `ChangeObjectiveSense` (412), `ChangeColIntegrality` (715), `ChangeColCost` (807) and `ChangeColBounds` (825), so row bounds (EngMax, ticket-054) and the basis need raw calls on `as_mut_ptr()` (`lib.rs:406`) | resident yes (`From<SolvedModel> for Model`, `highs-2.4.0/src/lib.rs:1014`; `add_row`, 566); column bounds yes (817); row bounds no | solution: `set_solution` (`highs-2.4.0/src/lib.rs:844`); basis through raw calls; iteration count `simplex_iteration_count` (1190) | same upper bound as H0 (the assembly work is labdessem and good_lp work, independent of the HiGHS version): 0.013199 s (2.57 %); the `highs_run` time of HiGHS 1.15 or 1.16 is not measured and no claim is made for it | same upper bound as H0: 0.101462 s (23.01 %) |
| F | none by default (highs-sys 1.12.1); any other highs-sys is a free but result-changing choice (R80) | expected yes, not verified: same causes as H0 (objective sum, `>=` coding); avoidable only by the same hand-made presentation | every call: create, pass, run, get solution and info, change bounds, basis, destroy, in one module under the `unsafe_code` override restricted to `labdessem-solver`; new `usize as i32` casts at the boundary on top of the 3 remaining DEBT-002 sites (`crates/labdessem-solver/src/conversion.rs:103, 111, 122`) | full: `Highs_passLp` (`h-api:441`), `Highs_changeColsBoundsByRange` and `BySet` (`h-api:1624`, `1643`), `Highs_changeRowsBoundsByRange` and `BySet` (`h-api:1688`, `1707`), `Highs_changeColsCostByRange` (`h-api:1567`), `Highs_changeCoeff` (`h-api:1736`), `Highs_addRows` (`h-api:1426`), `Highs_clearSolver` (`h-api:368`) | solution (`Highs_setSolution`, `h-api:1247`) and basis (`Highs_setBasis` 1220, `Highs_getBasis` 968); iteration count (`Highs_getSimplexIterationCount`, `h-api:2462`) and run time (`Highs_getRunTime`, `h-api:1303`) | same upper bound as H0: 0.013199 s (2.57 %); the copy into `ColMatrix` that H0 pays (`add_row` per row to obtain the `Row` handles, then `add_column` per column; the fields are `pub(crate)`, `highs-2.0.0/src/matrix_col.rs:15-20`) is not measured and is not claimed | same upper bound as H0: 0.101462 s (23.01 %) |
| C | excluded by S8 | excluded by S8 | excluded by S8 | excluded by S8 | excluded by S8 | excluded by S8 (not measured) | excluded by S8 (not measured) |

Notes:

- C is the CPLEX backend of the branch `feat/cplex-backend`. It is an independent effort (decision S8): this plan covers HiGHS only, so C is a discarded row, not measured, not compared and not described as working.
- A direct backend has a risk that K does not: HiGHS rejects a duplicate (row, column) entry in the matrix it is given (`highs-sys-1.12.1/HiGHS/highs/util/HighsMatrixUtils.cpp:142-181`), good_lp merges them in the `Expression` map (`good_lp-1.15.0/src/expression.rs:4,13`), and `LpTemplate::validate` (`crates/labdessem-solver/src/types.rs:76`) does not check for them. A direct backend has to check or merge. Whether any current model emits a duplicate was not measured.

## Recommendation

Rule (ticket-051, requirement 7): `keep` if, in both cases, the assembly ceiling plus the warm-start ceiling is below the spread of `wall_s` (max minus min of the 5 runs); otherwise the lowest-risk option (first without golden recapture, then without `unsafe`) that delivers the ceiling.

| case | round | assembly + warm start | spread of wall_s | below the spread |
|------|-------|-----------------------|------------------|------------------|
| 24barras | 2 | 0.013199 s | 0.030 s | yes |
| 24barras | 1 | 0.013766 s | 0.101 s | yes |
| synthetic | 2 | 0.101462 s | 0.037 s | no |
| synthetic | 1 | 0.105281 s | 0.083 s | no |

`keep` needs "yes" in both cases, and the synthetic case says "no" in both rounds, so `keep` does not hold. Among the options that deliver the ceilings:

- Without golden recapture: no option is known to avoid it without an implementation. H4 changes the HiGHS version (R80), so it recaptures for certain. H0 and F are expected to recapture for the encoding reasons of `## Options`, but could avoid it by reproducing good_lp's presentation by hand; they keep the HiGHS version. This criterion therefore ranks H0 and F above H4.
- Without `unsafe`: H0 needs none for the assembly ceiling and for `set_solution`; its `unsafe` is limited to the raw bound-patch and basis calls that tickets 052 and 054 need anyway. F needs `unsafe` for every call. This criterion ranks H0 above F.

So the lowest-risk option that delivers the ceiling is H0, highs 2.0.0 used directly on the locked highs-sys 1.12.1.

- ticket-052 recommendation: highs-2.0-direct — rule 7 does not give `keep` (synthetic assembly + warm-start ceiling 0.101462 s in round 2 and 0.105281 s in round 1 against a `wall_s` spread of 0.037 s and 0.083 s; 24barras 0.013199 s and 0.013766 s is below its spread in both rounds), and among the options that deliver it H0 has the lowest risk: no HiGHS version change (H4 moves HiGHS 1.11.0 to 1.15 or 1.16, R80) and no `unsafe` for the assembly ceiling (F needs it for every call)

The choice is a one-way door and belongs to the operator (gate G5). Points the operator should weigh before approving ADR-020:

- The recommendation is driven by the synthetic case. On 24barras, the shipped example case, the assembly ceiling is 2.5 to 2.6 % of `wall_s`, the `solver` phase is 97.1 % HiGHS itself, and `keep` would hold on that case alone. On the synthetic case 93 to 94 % of the assembly ceiling is the cold `LP-CALC-CMO #01` of 14497 rows.
- The ceilings are upper bounds. They include the `Highs_passLp` call that every option pays. The margin of the synthetic ceiling over its spread is 1.3 times in round 1 and 2.7 times in round 2; the delivered saving is smaller than the ceiling by an amount this probe did not measure.
- The reading of "lowest risk" in rule 7 (first without recapture, then without `unsafe`) leaves H0 and F tied on recapture, because the recapture of each is an expectation and not a measurement. The tie is broken by the `unsafe` surface, which favours H0. The tie-break is the implementer's reading of the rule.
- Nothing here was applied: no dependency, no code and no golden changed.

```yaml
id: ADR-020
title: "Use the highs crate 2.0.0 directly in place of good_lp, on the locked highs-sys 1.12.1 (HiGHS 1.11.0)"
status: proposed
requirements: [R97, R17, R80, R57, R40, R18, R59]
# CPLEX (branch feat/cplex-backend) is excluded by S8 and is not an option of this ADR.
options:
  - name: "K: good_lp 1.15.0 (today)"
    pros:
      - "no result change, no golden recapture, no unsafe, no implementation cost"
      - "tickets 055 and 056 need no backend work"
    cons:
      - "rebuilds the HiGHS problem on every solve: no resident model, no bound patch and no warm start (R57)"
      - "the assembly ceiling stays: 0.013 s on 24barras and 0.089 s on the synthetic case (round 2)"
      - "tickets 052, 053 and 054 would be removed from the plan"
  - name: "H0: highs 2.0.0 direct on the locked highs-sys 1.12.1 (proposed)"
    pros:
      - "same HiGHS 1.11.0: a bit-preserving presentation of the LP is possible in principle, and the recapture, if needed, is caused by encodings the backend controls"
      - "the assembly ceiling needs no unsafe; set_solution gives a primal and dual hot start in the safe API"
      - "resident model through From<SolvedModel> for Model and add_row"
    cons:
      - "no safe row or column bound change and no basis API in highs 2.0.0: bound patches and basis need raw highs-sys calls and an unsafe_code override restricted to labdessem-solver"
      - "expected golden recapture (objective sum, >= coding), BREAKING by ADR-016, operator approval"
      - "a duplicate (row, column) entry is rejected by HiGHS and the template does not guard against it"
  - name: "H4: highs 2.4.0 direct"
    pros:
      - "safe column bound and cost changes, iteration count and set_solution"
    cons:
      - "needs highs-sys >= 1.14.3: HiGHS 1.15 or 1.16 in place of 1.11.0, a result change (R80) and a certain golden recapture"
      - "still no safe row-bound change: EngMax (ticket-054) and the basis need raw calls"
  - name: "F: own FFI over highs-sys 1.12.1"
    pros:
      - "full control: bound patches by set, Highs_addRows, basis, iteration count, the template passed without the ColMatrix copy"
    cons:
      - "unsafe on every solver call and new usize as i32 casts at the boundary"
      - "largest implementation and review surface; delivers nothing above H0 on the measured ceilings"
chosen: "H0 (proposal; the operator decides at gate G5)"
reversibility: one-way
rework_trigger: "reopen if the swap ticket measures (before and after binaries, the E2 protocol, non-overlapping min-max ranges) a saving on the synthetic case smaller than the observed spread of wall_s, if no bit-preserving presentation is reachable and the operator refuses the recapture, or if a required HiGHS fix needs a version bump (H4 then enters under R80 as its own ticket)"
supersedes: ADR-001
```

### Consequences for tickets 052-056

Under H0 with the in-place migration of the plan below. The E3 plan has no implementation ticket for a new backend, so new tickets are needed ahead of 052. Their ids are for the planner to assign at the `[SUPERSEDE]` re-refinement; here they are N1 and N2.

- New tickets:
  - N1, swap the backend in place: replace good_lp by highs 2.0.0 inside `HighsSolver` (`crates/labdessem-solver/Cargo.toml`, `src/backends/highs.rs`, `Cargo.lock`), building a `ColProblem` from the template per solve. Isolated, one-way, golden recapture in the same commit if bits change (ADR-016, BREAKING, operator approval). It first tries the bit-preserving presentation of `## Options` (negated `>=` rows, equality as `[rhs, rhs]`, column-major CSC, `FnvHashMap`-order objective sum), and checks or merges duplicate entries. Its saving is bounded above by the assembly ceiling, is for N1 to measure, and needs no resident model and no `unsafe`. The model is still rebuilt per solve after N1, so the `# Cost model` doc of `HighsSolver` stays (R57).
  - N2, resident model and patches: a resident `Model` kept across solves, `load_model` once per structural change, `set_row_bounds` and `set_col_bounds` by set, `add_rows` in batch, `get_basis` and `solve(Some(..))`, and getters that fill caller buffers instead of `Model::get_solution`, which allocates four `Vec`s per call (`highs-2.0.0/src/lib.rs:649-670`; ticket-056 needs this). The raw highs-sys calls live in one module under an `unsafe_code = "deny"` override in `crates/labdessem-solver/Cargo.toml` with `#[allow(unsafe_code)]` on that module, a `// SAFETY:` comment per block, and a test like `crates/labdessem-model/tests/unsafe_scope.rs`; the new module uses checked conversions, not `as i32`, so DEBT-002 does not grow. Retires the `# Cost model` doc.
- ticket-052 stays, blocked by N1, N2 and 055: LP-FIXED fixations by `set_col_bounds`, one owner per family (R40), on one load per structural change. Its measured ceiling is 0 on all three cases (no second LP-FIXED solve ran), so its justification is the contract (R40, R57, `solver-contract.md` section 2) and being the base of 053 and 054, not time.
- ticket-053 stays, split as its outline says: (a) cut duals addressed by key `(branch, period, side)`, bit-identical, no recapture; (b) incremental `add_rows` with warm start, BREAKING, operator approval and golden recapture. Its warm-start ceiling is at most 12.3 to 13.6 ms (2.8 to 2.9 % of `wall_s`) on the synthetic case and 0 on 24barras.
- ticket-054 stays, conditional on 053 (b), as its outline says: without incremental cuts every cut-loop iteration rebuilds the model anyway.
- ticket-055 is unchanged and independent. The cold contract must hold for the new backend: `LP-CALC-CMO` builds a fresh `Model` or goes through `load_model`, never a hot start (ADR-015, R18, R59).
- ticket-056 stays: it revisits ADR-007 after N2. dhat does not see the HiGHS C++ allocations, so the zero-allocation test covers the Rust side only.
- No ticket leaves the plan under H0. If the operator picks K instead, the K branches of the outlines apply: 052, 053 and 054 are removed, 056 reduces to a note that the ceiling stays, 055 stays, and no new ticket is created; the K ceiling is 0.86 to 0.95 ms on the synthetic case and 0 on 24barras.

Migration plan: in-place substitution or two backends side by side.

- In-place substitution (recommended). One backend at a time: N1 replaces the internals of `HighsSolver`, and `crates/labdessem-solver/src/lib.rs` keeps exporting `HighsSolver`, so `labdessem-simulation` (`stages/solve.rs`, `results.rs`, `stages/orchestration.rs`, `stages/max_swallowing_tests.rs`, `tests/alloc_ceiling.rs`) and the `labdessem-solver` tests keep compiling. Cost: one `SolverInterface` implementation, no selector, no new trait, so it stays inside the epic budget. The swap commit carries the recapture (ADR-016), and rollback is the revert of that commit, which moves the dependency pin with it (R80). There is no A/B inside one binary; the before and after comparison uses two `git archive` binaries, as E1 and E2 did.
- Two backends side by side during the migration. Cost: two `SolverInterface` implementations (good_lp `HighsSolver` and a direct one) compiled and tested until the old one is deleted by a later removal ticket (no dead code left behind); a selector, which by `solver-contract.md` section 1 is an enum in `labdessem-solver` (the CLI argument maps to the enum and no backend type is re-exported), and because the epic budget forbids a second solver trait, that enum has to delegate `SolverInterface` by a `match` per call, and every `&mut HighsSolver` of `labdessem-simulation` (for example `solve_model_direct`, `crates/labdessem-simulation/src/stages/solve.rs:42`) has to take the enum; two golden captures or one per backend, and both dependency chains pinned in `Cargo.lock` (R80). What it buys is an A/B and a fallback inside one binary, which the before and after binaries already provide.
