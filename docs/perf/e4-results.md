# E4 results: the resident-memory estimate against the measured peak

This report validates the resident-memory estimate of `Sizing::estimate_resident_bytes` (`memory.md` section 3) against the peak that `dhat` and `/usr/bin/time -v` measure on five named cases, calibrates the one term that has no closed formula, and compares the end of E3 with the end of E4 on the two cases of the E0 baseline. It records measured values and reads them; it changes no result and no golden file.

The estimate has 15 terms. Terms 1 to 14 are closed-form (`Sizing::resident_terms`). Term 15, `HiGHS workspace and process (calibrated)`, is `F + h x nnz_max`, with two constants fitted on measured runs. The acceptance criterion is that the total estimate is at or above the total measured in every one of the five cases, compared on the median RSS of 5 runs. `F` is fitted so that the estimate also covers the highest RSS recorded for each calibration case.

**What the estimate is a ceiling of.** The total measured is the RSS of the process minus the loaded `System` (`heap_at_start`), because the `System` is not a term. The logged estimate is therefore a ceiling of the memory the run adds to the loaded `System`, not of the process RSS that `/usr/bin/time -v` prints. The difference is visible in `24barras`: the estimate is 39309655 B (37.5 MiB) and the median process RSS is 42680 kB (41.7 MiB), so the logged estimate is 10.1 % below it; the `System` holds 6322634 B (6.0 MiB). To compare the logged estimate with a process RSS, add the `System` to it. The log line says `Estimated resident memory besides the loaded system`.

## Environment

- start commit: `69ee44ab219a642103380543ff47edcbfc189509` (`perf(simulation): reuse one solution buffer in the LP cut loop`), the last commit before the commit that adds this report. The measured tree is that commit plus the edits of the commit that adds this report: the new cases and lines of `heap_profile` and the calibrated term, whose only effect on a run is one more term string in the estimate line logged at its start. The dhat `max_bytes` of the measured binary equal those of the start commit's binary, byte for byte, on `24barras` and `synthetic`.
- end of E3: `c748744` (`feat: complete epic epic-03-modelo-persistente`); 6 commits separate it from the start commit (`6ba2304`, `8cf212e`, `4cf3c91`, `b6ae5d2`, `31fb27b`, `69ee44a`).
- machine: Intel(R) Core(TM) Ultra 7 265U, 14 CPUs, 15.35 GiB, 6.18.58.1-microsoft-standard-WSL2, glibc 2.39, cc 13.3.0
- tool versions: `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`
- profile: `profiling` (release + line tables), the `[profile.profiling]` of `Cargo.toml`
- highs threads: 1 (`heap_profile` fixes `threads = 1`)
- solver: `highs` 2.0.0 and `highs-sys` 1.12.1 (`Cargo.lock`), which bundles HiGHS 1.11.0 (`docs/perf/e3-backend.md`). The two constants of term 15 belong to this version.
- heap profiler: dhat 0.3.3, through the `heap_profile` test binary; `max_bytes` is the heap at the global peak. dhat sees only the Rust allocator, so HiGHS's C++ memory is outside it.
- date: 2026-12-16 (UTC-3), machine idle, one process at a time
- cases (seed 2026 unless stated; all with the network on, `Iterative`, max swallowing off, `threads = 1`):
  - `synthetic-small`: seed 19, 30 buses, 45 branches, 10 thermals, 4 hydros, 2 submarkets, 24 periods, factor 2.0 (the case of `alloc_ceiling`); 90 cuts, no slack. Calibration case.
  - `24barras`: `examples/24Barras`, `UCT = 1`, `EngMax = 1`; 1632 cuts, no slack. Calibration case, and the only one with unit commitment: its `MILP #01` solve takes 0.494 s (`solve_s` of the dhat run), against 0.002 to 0.030 s for the `MILP #01` steps of the synthetic cases, whose `System` has `thermal_unit_commitment_enabled = false`.
  - `synthetic`: 150 buses, 250 branches, 60 thermals, 20 hydros, 4 submarkets, 24 periods, factor 4.0 (the E0 report case); 36 cuts, no slack. Calibration case.
  - `synthetic-large`: 250 buses, 400 branches, 120 thermals, 40 hydros, 4 submarkets, 48 periods, factor 4.0; 66 cuts, no slack. Validation case.
  - `synthetic-low-injection`: 200 buses, 400 branches, 15 thermals, 5 hydros, 4 submarkets, 24 periods, factor 4.0; 603 cuts, **with slack** (`network_slack=1413`, steps `LP #02` to `LP-CALC-CMO #01` end `OPTIMAL_WITH_SLACK`). Validation case.

## Protocol

`<scratch>` is a directory outside the checkout; `<heap_profile>` is the path that `cargo test --no-run` prints on its `Executable tests/heap_profile.rs (...)` line. The binary is run directly, never through `cargo` (the RSS of `cargo test` would include the `cargo` process).

```bash
# build, in the checkout, with its own target directory
CARGO_TARGET_DIR=<scratch>/target cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run

# per case, one at a time, nothing else running
<heap_profile> <case>                                    # one dhat run: heap_at_start_bytes, max_bytes, estimate_bytes, 15 term= lines
/usr/bin/time -v <heap_profile> <case> --no-dhat         # 5 runs: Maximum resident set size (kB)
/usr/bin/time -v <heap_profile> --no-dhat                # 5 runs, no case selected: the idle process

# the pair of section "E3 to E4", one tree per side
git archive c748744  | tar -x -C <scratch>/e3      # and 69ee44a into <scratch>/e4
cp -r crates/labdessem-model/vendor/qhull <scratch>/e3/crates/labdessem-model/vendor/       # and into e4
CARGO_TARGET_DIR=<scratch>/target-e3 cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile --no-run   # in <scratch>/e3; same in e4 with target-e4
<heap_profile of e3> 24barras --no-dhat ; <heap_profile of e4> 24barras --no-dhat                      # 5 interleaved rounds, under /usr/bin/time -v, also for synthetic
<heap_profile of e3> 24barras ; <heap_profile of e4> 24barras                                          # dhat, once per side, also for synthetic
```

- Quantities, per case:
  - `heap_at_start` is `heap_at_start_bytes`: the dhat heap in use once the `System` is loaded or generated, before the run. The `System` is the one resident structure the estimate does not include.
  - `Rust measured = max_bytes - heap_at_start`.
  - `total measured = RSS median x 1024 - heap_at_start`, with the RSS in kB as `/usr/bin/time -v` prints it (1 kB = 1024 B).
  - `formula sum` is the sum of terms 1 to 14; `estimate` is the sum of the 15 terms.
  - Every discrepancy is `(estimate - measured) / measured x 100`, with sign: positive means the estimate is above the measure.
- RSS: the median of 5 runs, to be repeated on a quiet machine if the 5 runs of a case spread more than 20 % around the median. That never happened: in `m2` the largest spread, (max - min) / median, is 3.7 % (`24barras`).
  - `highest RSS` is the largest `Maximum resident set size` among all the runs recorded for a case, over the three series of `### RSS runs`.
- The RSS series of the tables is the last one taken (`m2`), on the binary with the 15th term. Two earlier series, on binaries without the 15th term (`m1`, the same cases; `m0`, the first, without the two validation cases), are in `### RSS runs`. `h` is the same in the three series; `F` is fitted on the highest run over the three (see `### The fit`).

## Estimate against measurement

Dimensions of the `Sizing` of each case (`Sizing::from_system`, maxima as the estimate reads them):

| case | periods | buses (non-slack) | branches | injections per period | base rows / cols / nnz | max swallowing rows / nnz | `rows_max` | `cols_max` | `nnz_max` |
|------|--------:|------------------:|---------:|----------------------:|-----------------------:|--------------------------:|-----------:|-----------:|----------:|
| synthetic-small | 24 | 30 (29) | 45 | 16 | 529 / 820 / 1440 | 0 / 0 | 2689 | 2980 | 38160 |
| 24barras | 48 | 24 (23) | 34 | 20 | 3286 / 2885 / 17797 | 192 / 816 | 6742 | 6149 | 87157 |
| synthetic | 24 | 150 (149) | 250 | 84 | 2497 / 4244 / 7392 | 0 / 0 | 14497 | 16244 | 1027392 |
| synthetic-large | 48 | 250 (249) | 400 | 164 | 9793 / 16168 / 28224 | 0 / 0 | 48193 | 54568 | 6364224 |
| synthetic-low-injection | 24 | 200 (199) | 400 | 24 | 697 / 1349 / 2352 | 0 / 0 | 19897 | 20549 | 482352 |

Estimate against measurement, in bytes. Two comparisons: the formula sum against the Rust heap measured (`formula vs Rust`), and the whole estimate against the total measured (the last column), which is the acceptance criterion.

| case | heap at start | `max_bytes` | Rust measured | formula sum (1 to 14) | formula vs Rust | RSS median kB (min-max) | total measured | estimate (1 to 15) | estimate vs total |
|------|--------------:|------------:|--------------:|----------------------:|----------------:|-------------------------:|---------------:|-------------------:|------------------:|
| synthetic-small | 20586 | 3985880 | 3965294 | 5341965 | +34.72 % | 16200 (15976-16228) | 16568214 | 29804301 | +79.89 % |
| 24barras | 6322634 | 17632266 | 11309632 | 11711511 | +3.55 % | 42680 (41568-43152) | 37381686 | 39309655 | +5.16 % |
| synthetic | 97900 | 92323375 | 92225475 | 108816301 | +17.99 % | 178552 (178496-178580) | 182739348 | 196589485 | +7.58 % |
| synthetic-large | 235824 | 603597680 | 603361856 | 644025873 | +6.74 % | 977624 (977608-977808) | 1000851152 | 1073356305 | +7.24 % |
| synthetic-low-injection | 96410 | 61715476 | 61619066 | 60935826 | -1.11 % | 106672 (106576-106712) | 109135718 | 113826450 | +4.30 % |

The estimate is at or above the total measured in all five cases: the three calibration cases by construction, and the two validation cases by +7.24 % and +4.30 %. Three readings:

- The formula alone is not a ceiling of the Rust heap: in `synthetic-low-injection` it is 1.11 % below `max_bytes - heap_at_start`. The formula terms sum buffers that live at different moments, so they overshoot where one instant dominates (`synthetic-small`, +34.72 %) and fall short where the peak holds something no term lists.
- Against the total measured the formula sum is far below in every case (the 14 terms are 31 % to 64 % of the total measured), because HiGHS's C++ memory and the process are outside them. Term 15 is what closes that gap.
- `24barras` is the thin case: +5.16 % on the median, +1.90 % over the highest run recorded. The fit makes it the case that sets `F`, so a thin margin there is expected; see `### Limits`.

Terms of the estimate, in bytes:

| term | synthetic-small | 24barras | synthetic | synthetic-large | synthetic-low-injection |
|------|----------------:|---------:|----------:|----------------:|------------------------:|
| 1. PTDF | 10440 | 6256 | 298000 | 796800 | 636800 |
| 2. susceptance B | 6728 | 4232 | 177608 | 496008 | 316808 |
| 3. B inverse | 6728 | 4232 | 177608 | 496008 | 316808 |
| 4. inversion workspace | 13456 | 8464 | 355216 | 992016 | 633616 |
| 5. scaled incidence | 10440 | 6256 | 298000 | 796800 | 636800 |
| 6. flow buffers | 14400 | 22272 | 76800 | 249600 | 115200 |
| 7. stage models | 199408 | 1311296 | 1003504 | 3865456 | 305104 |
| 8. LP-CALC-CMO flow cuts | 1693440 | 2976768 | 35520000 | 211968000 | 19968000 |
| 9. LP template | 587368 | 1332081 | 13031736 | 78724252 | 6702501 |
| 10. solver buffers | 1376869 | 3146998 | 30438693 | 183784149 | 15708753 |
| 11. HiGHS model copy | 584388 | 1325932 | 13015492 | 78669684 | 6681952 |
| 12. cut loop buffers | 518404 | 940036 | 12672004 | 77414404 | 6451204 |
| 13. solutions | 207576 | 456960 | 1127640 | 3775896 | 1463880 |
| 14. line flows | 112320 | 169728 | 624000 | 1996800 | 998400 |
| formula sum (1 to 14) | 5341965 | 11711511 | 108816301 | 644025873 | 60935826 |
| 15. HiGHS workspace and process (calibrated) | 24462336 | 27598144 | 87773184 | 429330432 | 52890624 |
| estimate (1 to 15) | 29804301 | 39309655 | 196589485 | 1073356305 | 113826450 |

### Against the highest recorded run

The criterion is on the median. The same estimate against the highest RSS recorded for each case over the three series (all 15 runs of the three calibration cases, 10 of each validation case):

| case | highest RSS kB | total measured at the highest | estimate (1 to 15) | estimate vs highest |
|------|---------------:|------------------------------:|-------------------:|--------------------:|
| synthetic-small | 16228 | 16596886 | 29804301 | +79.58 % |
| 24barras | 43848 | 38577718 | 39309655 | +1.90 % |
| synthetic | 178600 | 182788500 | 196589485 | +7.55 % |
| synthetic-large | 977808 | 1001039568 | 1073356305 | +7.22 % |
| synthetic-low-injection | 107076 | 109549414 | 113826450 | +3.90 % |

No recorded run of any of the five cases is above the estimate. The narrowest cover is `24barras`, which sets `F`: +1.90 % over the total measured at its highest run (43848 kB), +5.16 % over its median.

## Calibration

### The fit

The residual of a case is the total measured minus the formula sum. Term 15 is `F + h x nnz_max`:

- `h` is the slope of the line through the residuals of `synthetic-small` and `synthetic` on `nnz_max`, the residual taken on the median RSS of each, rounded up to a multiple of 8 bytes per nonzero.
- `F` is the largest of `residual - h x nnz_max` over `synthetic-small`, `24barras` and `synthetic`, rounded up to a whole MiB. The residual here is the one of the **highest** RSS recorded for each case, over all the series of `### RSS runs`, not the one of the median: the estimate is read as a ceiling of the memory besides the `System`, so it has to cover every recorded run. Fitted on the medians of `m2` instead, `F` would be 20 MiB (19.16 MiB at `24barras`), and 2 of the 15 recorded runs of `24barras` (43728 and 43848 kB, both in `m1`) end above that estimate, by 0.5 % and 0.8 %.

| calibration case | `nnz_max` | residual at the median (B) | highest RSS kB | residual at the highest (B) | `residual_highest - 64 x nnz_max` (B) | in MiB |
|------------------|----------:|---------------------------:|---------------:|----------------------------:|--------------------------------------:|-------:|
| synthetic-small | 38160 | 11226249 | 16228 | 11254921 | 8812681 | 8.40 |
| 24barras | 87157 | 25670175 | 43848 | 26866207 | 21288159 | 20.30 |
| synthetic | 1027392 | 73923047 | 178600 | 73972199 | 8219111 | 7.84 |

- slope, on the residuals at the median: (73923047 - 11226249) / (1027392 - 38160) = 63.38 B per nonzero, rounded up to a multiple of 8: **`h = 64`** (`HIGHS_WORKSPACE_BYTES_PER_NONZERO`).
- `F`: the maximum of the last column is 21288159 B (20.30 MiB), set by `24barras`; rounded up to a whole MiB: **`F = 21 MiB = 22020096 B`** (`HIGHS_WORKSPACE_FIXED_BYTES`).
- Both are positive: the 14 formula terms do not already cover the memory that term 15 adds.
- The idle process, `heap_profile --no-dhat` with no case selected, has an RSS of 8112 kB (7.92 MiB; runs 8000, 8004, 8112, 8120, 8180). In the two LP-only cases the constant that the fit leaves is 7.84 to 8.40 MiB, which is that process; the other 12.4 MiB that `24barras` needs on top (20.30 MiB) is the part the fit hands to its MILP work area. That reading is an inference: `24barras` also differs from the synthetic cases in 48 periods, its unit-commitment rows and a different shape, and nothing in these runs isolates the branch-and-bound memory from those.
- The fit has three points for two constants plus the rounding, so it is a bound, not a regression: only the validation cases check it.

### Validation outside the calibration

`synthetic-large` and `synthetic-low-injection` entered neither `F` nor `h`. With the constants above, the estimate is at or above the total measured in both:

| validation case | estimate (B) | total measured (B) | discrepancy |
|-----------------|-------------:|-------------------:|------------:|
| synthetic-large | 1073356305 | 1000851152 | +7.24 % |
| synthetic-low-injection | 113826450 | 109135718 | +4.30 % |

What this validates, stated narrowly: the two shapes were run in a probe sweep before the form `F + h x nnz_max` was chosen (`### Probe sweep`), so their results were seen when the form was chosen. They validate the constants `F` and `h`, not the choice of the form.

### The rejected form

A term per column with no fixed part, `c x cols_max` with `c = 5120` B per column, was the first alternative to `F + h x nnz_max` (the largest residual per column of the calibration cases, rounded up to a multiple of 1024). Against the same totals measured:

| case | estimate with `c = 5120` (B) | vs total measured |
|------|-----------------------------:|------------------:|
| synthetic-small | 20599565 | +24.33 % |
| 24barras | 43194391 | +15.55 % |
| synthetic | 191985581 | +5.06 % |
| synthetic-low-injection | 166146706 | +52.24 % |
| synthetic-large | 923414033 | **-7.74 %** |

It is below the total measured in `synthetic-large`, which has the most columns and the most nonzeros of the five, and it overshoots `synthetic-low-injection` by 52 %. The probe sweep (`### Probe sweep`) had already shown the same shortfall on this shape (-7.73 %) and one on the injection-dense shape `nnzheavy` (-2.54 %). A per-column constant also has no fixed part for the process. A first fit, a two-point line through `synthetic-small` and `synthetic` with no `24barras` in it, left `24barras` 31 % below the measured total; that is why `24barras` is a calibration case here.

### Probe sweep

Before the form of term 15 was chosen, a sweep of synthetic shapes was run on a temporary edit of the `heap_profile` binary, to see how the residual behaves away from the calibration cases. Only the five named cases of this report (`synthetic-small`, `24barras`, `synthetic`, `synthetic-low-injection`, `synthetic-large`) can be reproduced from the repository; `tiny`, `baseheavy` and `nnzheavy` exist only in that edit.

Each row is one dhat run and the median RSS of 5 `--no-dhat` runs, on the 14-term binary of the sweep. The estimate is the 14 formula terms of that run plus the final term 15 (`F = 21 MiB`, `h = 64`); the discrepancy is `(estimate - total measured) / total measured`. The five named cases come from the sweep's own runs, not from the series of the tables above, so their medians differ from those by less than 0.5 %. Dimensions are buses / branches / thermals / hydros / periods; the synthetic shapes use seed 2026, factor 4.0 and 4 submarkets, except `tiny` (2 submarkets) and `synthetic-small` (seed 19, 2 submarkets, factor 2.0); `24barras` has 3 thermal units and 4 hydros (`CAD/CAD_UNID_UTE.csv` and `CAD/CAD_UHE.csv`).

| shape | buses / branches / thermals / hydros / periods | `rows_max` | `cols_max` | `nnz_max` | RSS median kB | total measured | estimate | discrepancy |
|-------|-----------------------------------------------:|-----------:|-----------:|----------:|--------------:|---------------:|---------:|------------:|
| tiny | 10 / 14 / 4 / 2 / 4 | 161 | 186 | 1136 | 9948 | 10180432 | 22303803 | +119.09 % |
| synthetic-small | 30 / 45 / 10 / 4 / 24 | 2689 | 2980 | 38160 | 16128 | 16494486 | 29804301 | +80.69 % |
| 24barras | 24 / 34 / 3 / 4 / 48 | 6742 | 6149 | 87157 | 42620 | 37320246 | 39309655 | +5.33 % |
| baseheavy | 40 / 50 / 150 / 60 / 48 | 19393 | 27228 | 1072224 | 154012 | 157561124 | 205458405 | +30.40 % |
| nnzheavy | 100 / 160 / 200 / 60 / 24 | 14977 | 20124 | 2056512 | 311224 | 318540616 | 361057045 | +13.35 % |
| synthetic | 150 / 250 / 60 / 20 / 24 | 14497 | 16244 | 1027392 | 178488 | 182673812 | 196589485 | +7.62 % |
| synthetic-low-injection | 200 / 400 / 15 / 5 / 24 | 19897 | 20549 | 482352 | 107032 | 109504358 | 113826450 | +3.95 % |
| synthetic-large | 250 / 400 / 120 / 40 / 48 | 48193 | 54568 | 6364224 | 977520 | 1000744656 | 1073356305 | +7.26 % |

All eight estimates are at or above their total measured, from +3.95 % to +119.09 %. The large overshoot is `tiny`, where the idle process that `F` carries is most of the RSS. A ninth shape (300 buses, 500 branches, 250 thermals, 80 hydros, 4 submarkets, 48 periods, factor 4.0) did not finish, because the flow-cut loop stalled (`IterativeProcess` error), so it has no measurement.

### Limits

- **One MILP.** `24barras` is the only case with a real MILP. `F` carries the extra memory of its solve; the work area of a larger MILP (more commitment columns, a longer branch-and-bound) has no measurement and no validation. A study of that kind can exceed the logged estimate.
- **The `24barras` margin is thin and its RSS moves.** Its RSS varies more than the others': 41568 to 43152 kB in `m2`, 41776 to 43848 kB in `m1`, 5.3 % of the median between the smallest and the largest of the 15 runs, against 0.5 % or less in `synthetic`, `synthetic-large` and `synthetic-low-injection`. The estimate is +5.16 % above the median of `24barras` and corresponds to 44563 kB of RSS; the highest of the 15 recorded runs, 43848 kB, is covered by 1.63 % of RSS (+1.90 % of the total measured). That is the narrowest cover of the five cases, because `24barras` sets `F`. `F` is fitted on the highest run for that reason: fitted on the median (`F` = 20 MiB), the estimate corresponded to 43538 kB and 2 of the 15 recorded runs (43728 and 43848 kB) were above it. No recorded run is above the estimate now, but a run of `24barras` higher than the 15 recorded ones can exceed it. The cause of the spread was not investigated.
- **One machine, one allocator.** The residual includes the glibc allocator's overhead and the pages it keeps after a free; another allocator or machine moves `F` and `h`.
- **The `System` is not in the estimate.** It is subtracted as `heap_at_start`, so the process RSS can be above the logged estimate: in `24barras` the estimate is 10.1 % below the median RSS of the process (12.5 % below the highest recorded run). In the four synthetic cases the `System` is at most 235824 B and the estimate is above the process RSS too. A deck with more data than `24barras` has a larger `System`, and its size was not measured. The heap of the `String`s of a `LineFlowResult` and the nodes of the `BTreeSet` beyond its keys are not terms either; the fit absorbs them.
- **The largest solve.** The largest model of a run is the one of `LP-CALC-CMO #01`, which holds every cut row (14497 rows in `synthetic`, 48193 in `synthetic-large`, 19897 in `synthetic-low-injection`, 2689 in `synthetic-small`; in `24barras` the `MILP #01` model has the same 6742 rows). Its size is `nnz_max` (1027392 nonzeros in `synthetic`), the quantity `h` multiplies. The residual is not proportional to it: the three residuals at the highest run, per nonzero, are 295, 308 and 72 B, and `F` carries what a line through the first and the last leaves.
- **Review trigger.** A new resident structure (`memory.md` section 3) or another HiGHS version invalidates `F` and `h`; measure again as in `## Protocol` and recompute them as in `### The fit`.

### RSS runs

`/usr/bin/time -v`, `Maximum resident set size` in kB, 5 runs per case, sorted.

| case | `m2` (the tables above, binary with the 15th term) | `m1` (binary without the 15th term) | `m0` (first series, 14 terms, without the two validation cases) |
|------|--------------------------------------|-------------------------------------------------|-------------------------------|
| idle (no case) | 8000 8004 8112 8120 8180 | 7984 7984 8088 8092 8232 | |
| synthetic-small | 15976 16000 16200 16204 16228 | 15876 16120 16152 16172 16204 | 15940 15984 16036 16080 16164 |
| 24barras | 41568 42460 42680 43080 43152 | 41776 42784 42900 43728 43848 | 42824 42968 42992 43032 43128 |
| synthetic | 178496 178548 178552 178564 178580 | 178304 178348 178508 178560 178600 | 178348 178396 178420 178424 178532 |
| synthetic-low-injection | 106576 106592 106672 106688 106712 | 106700 106836 106836 106892 107076 | |
| synthetic-large | 977608 977616 977624 977720 977808 | 977508 977636 977720 977724 977724 | |

Medians `m2`, `m1`, `m0` of the three calibration cases: `synthetic-small` 16200, 16152, 16036; `24barras` 42680, 42900, 42992; `synthetic` 178552, 178508, 178420. The slope on the medians of each series, rounded as in `### The fit`, gives `h = 64` on each (63.41, 63.38 and 63.38 B per nonzero for `m0`, `m1` and `m2`). The largest `residual - h x nnz_max` at the highest run of each series is 19.60 MiB (`m0`), 20.30 MiB (`m1`) and 19.62 MiB (`m2`), all from `24barras`, so `F` is 20, 21 and 20 MiB on each series alone and 21 MiB over the three together: the highest run of `24barras` of the three series, 43848 kB, is in `m1`.

## E3 to E4

The same two cases of `e0-baseline.md` (`24barras` and `synthetic`), `heap_profile` built from a `git archive` of each commit outside the checkout, with `crates/labdessem-model/vendor/qhull` copied from the checkout and its own `CARGO_TARGET_DIR` per side, profile `profiling`, `threads = 1` (protocol of `## E2 measurement` of `e0-baseline.md`). 5 `--no-dhat` runs per case and side under `/usr/bin/time -v`, interleaved in 5 rounds (E3 first, E4 second in each round); one dhat run per side and case. `examples/24Barras` is identical in the two archives. E3 is `c748744`; E4 is `69ee44a`, the start commit.

| case | metric | E3 (`c748744`) | E4 (`69ee44a`) | change |
|------|--------|---------------:|---------------:|-------:|
| 24barras | dhat `max_bytes` | 16877028 | 17632266 | +4.47 % |
| 24barras | dhat `total_blocks` | 46708 | 43219 | -7.47 % |
| 24barras | RSS median kB (min-max) | 41676 (40924-43256) | 42400 (41664-43076) | +1.74 % |
| synthetic | dhat `max_bytes` | 59164130 | 92323375 | +56.05 % |
| synthetic | dhat `total_blocks` | 70362 | 45545 | -35.27 % |
| synthetic | RSS median kB (min-max) | 174000 (173848-174184) | 178380 (178288-178544) | +2.52 % |

Sorted RSS runs, kB: `24barras` E3 40924 41640 41676 42508 43256, E4 41664 42276 42400 42444 43076; `synthetic` E3 173848 173928 174000 174080 174184, E4 178288 178336 178380 178508 178544. The `24barras` ranges overlap, so no change of its RSS is claimed; the `synthetic` ranges do not overlap, and the rise is 4380 kB. The E4 side's dhat counts are those of the start commit; the binary of `## Estimate against measurement` counts 43222 and 45548 blocks: one more from the edited harness and two more from the string of term 15 in the estimate line that the run logs at its start; `max_bytes` is the same.

### Why the dhat peak of `synthetic` rises 56 % while the RSS rises 2.5 %

The peak of the Rust heap of `synthetic` went from 59.2 MB to 92.3 MB (+33.2 MB) from E3 to E4, and the RSS peak of the process from 174000 to 178380 kB (+4.4 MB). Both numbers are measured and they do not contradict each other: they are different quantities at different instants.

What the dhat profiles show. The sites alive at the global peak, grouped by the first `labdessem` frame (dhat trims the backtraces, so the buffers allocated below `run_simulation_with_max_swallowing` are not split):

| site at the peak | E3 (B) | E4 (B) | change (B) |
|------------------|-------:|-------:|-----------:|
| buffers allocated under `run_simulation_with_max_swallowing` (`lib.rs`) | 26471180 | 38527225 | +12056045 |
| COO triples of `model_to_lp_template` (`conversion.rs:95`, 24 B per nonzero) | not alive | 25165824 | +25165824 |
| `Vec<LinearTerm>` blocks of the models (one alive in E3, two in E4) | 7303296 | 14606592 | +7303296 |
| `NetworkTerm` growth of `add_flow_cuts` | 11269632 | not alive | -11269632 |
| CSC arrays of `model_to_lp_template` (`conversion.rs:104` and `105`) | 11043648 | 11043648 | 0 |
| everything else | 3076374 | 2980086 | -96288 |
| `max_bytes` | 59164130 | 92323375 | +33159245 |

The peak sits at 142.9 ms of 491.3 ms in E3 and at 126.1 ms of 514.9 ms in E4.

- **The peak moved.** The E3 peak was inside `add_flow_cuts`, where the growing `Vec<NetworkTerm>` was alive (11.3 MB); the E4 changes removed that growth (`4cf3c91`). The E4 peak is the conversion of the `LP-CALC-CMO` model (14497 rows, 1027392 nonzeros) to the CSC template, with a 25.2 MB COO buffer of triples alive on top of the two models and of the buffers the run reserved. At E3 the same conversion happened at a lower total. The COO buffer is a transient: it is gone when the conversion returns, before HiGHS solves that model.
- **Capacity is counted when it is reserved.** The E4 commits size the model, the solver and the cut-loop buffers from the `Sizing` maxima and reserve them up front (`b6ae5d2`, `31fb27b`). dhat counts a reserved block in full at the allocation, while a page becomes resident only at its first write, so reserved capacity that the run does not fill raises `max_bytes` and not the RSS. The entry-site group is up by 12.1 MB, and a second `Vec<LinearTerm>` is alive at the peak (+7.3 MB); how much of that is unwritten capacity was not measured.
- **The RSS peak is another instant and another quantity.** It is the largest set of resident pages of the whole process, Rust heap and HiGHS's C++ memory together, and it is most likely reached while HiGHS solves the `LP-CALC-CMO` model, after the COO buffer is freed. `dhat` does not see that C++ memory. That reading is an inference: the RSS was not sampled over time, so the split between "the peak moved" and "capacity not written" is not measured. What is measured: the Rust heap peak rose by 33.2 MB and the RSS by 4.4 MB, with 35 % fewer allocation blocks.

The consequence for the estimate: the comparison of the formula against `Rust measured` depends on which instant holds the Rust peak, and that instant moved between E3 and E4; the comparison of the estimate against the total measured is on the RSS, which the E4 changes hardly moved, and is the one the logged estimate is for.

## Reproduce

```bash
cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile -- synthetic-small
```

prints `heap_at_start_bytes=`, `estimate_bytes=`, `nnz_max=` and 15 `term=` lines, after the lines the binary already printed. The constants are `HIGHS_WORKSPACE_FIXED_BYTES` and `HIGHS_WORKSPACE_BYTES_PER_NONZERO` in `crates/labdessem-simulation/src/stages/sizing.rs`.
