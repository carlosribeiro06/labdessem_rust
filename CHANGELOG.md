# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.14.0] - 2026-12-28

### Added
- `labdessem run --threads N` sets how many threads HiGHS uses, like DESSEM's `UCTPAR` / `-c`; it can come before or after `CASE_DIR`, and `--threads=N` works too
  - Without the flag HiGHS keeps its automatic default, half the logical CPUs rounded up, and the run and its output do not change; with it the run header adds a `Threads:` line
  - `N` goes from 1 to 2147483647 (HiGHS takes an `i32`). A missing, zero, negative, non-numeric or too large value, or a repeated `--threads`, stops the run before it reads the case, with exit code 1, an `Error: ...` line and a hint to run `labdessem run --help`
  - HiGHS starts `N - 1` worker threads on the first solve. A value the system cannot start that many threads for (2147483647, for example) makes the process abort there, instead of stopping with exit code 1
  - Only the solver uses threads; reading the case, fitting FPHA, building each LP/MILP and writing the results stay serial
  - What it changes: on `examples/24Barras` (14 logical CPUs) the HiGHS pool takes the requested size and every result is identical for 1, 2, 4 and 8 threads, but the run time does not change (median 1.37 s to 1.41 s, CPU time equal to wall time), because HiGHS keeps its serial dual simplex for LPs under its default `parallel` option. The option caps the CPUs a run takes; it does not speed this case up
- `HighsProfile::threads` (0 = automatic, the default), which `HighsSolver` passes to HiGHS
- `IterationReport::phase_times` (model build, LP template, solver, extraction and stage total wall times, plus the count of relaxed re-solves), printed under each step of the Process block
- `labdessem_model::lazy_names` with `column_name(&Model, &System, VarRef)` and `row_name(&Model, &System, RowRef)`, which return the name a builder stores for a column or a row, generated from its typed id (`None` when the id is past the end of its family or names an entity that is not in the system); the model stores no names, so this is where a name comes from (see the BREAKING entry on `Variable` and `LinearConstraint`)
- `labdessem_model::names` has one function per name format, so that the builders and `lazy_names` share them: `future_cost_name`, `interchange_name`, `network_flow_slack_name`, the row names `interchange_limit_constraint_name`, `hydro_turbining_limit_constraint_name`, `hydro_spillage_nonnegative_constraint_name`, `hydro_fpha_constraint_name`, `hydro_generation_turbining_coupling_constraint_name`, `hydro_productivity_constraint_name`, `future_cost_cut_constraint_name`, `network_flow_cuts_marker_name`, `unit_commitment_marker_name`, `thermal_unit_constraint_name`, `hydro_unit_constraint_name`, `operational_limit_constraint_name`, with `uc_row_label` for the prefix of a UC row; and the slack name of an operational limit, `operational_limit_slack_name`, and the label of its variable, `operational_limit_variable_label`, which now live there too
- `labdessem_model::names::max_swallowing_constraint_name(plant_name, period)` names a max swallowing row (`engmax[p=..,t=..]`, period counted from 0 and written from 1); the max swallowing diagnosis of `labdessem-simulation` builds the name with it, only for the rows that exceed the bound
- `labdessem run` prints to standard error, before the first solve, one line with the estimated resident memory of the run besides the loaded system: the total in MiB, then the 15 terms it is made of
  - The estimate covers what the run adds to the case data already in memory, not the resident set of the process: on `examples/24Barras` it is 37.5 MiB against a process of 41.7 MiB, whose case data holds 6.0 MiB. There is no memory limit to set, and no result file changes
  - 14 terms are formulas on the case dimensions. The last one (the work area of HiGHS and the process) is fitted on measured runs, with one real MILP among them, so a larger MILP can exceed the estimate; `docs/perf/e4-results.md` has the measurements and the limits
- `labdessem_simulation::Sizing` gives the largest row, column, term and flow-cut counts of a run and its estimated memory (`from_system`, `resident_terms`, `estimate_resident_bytes`)
- `HighsSolver::with_capacity(rows, cols, nnz)` reserves the buffers of the backend once for the largest model of a run; `HighsSolver::new` still reserves nothing
- `SolutionView::copy_into(&mut LpSolution)` copies a solution into an existing buffer, the reusing form of `to_owned`
- `FlowCutInput::entry_count()` gives the largest number of terms one flow cut can have
- `labdessem_io::output::{OutputFile, OutputPlan, RUN_COMPLETE_MARKER, RUN_PARTIAL_MARKER}` declare the result files in one place
  - `OutputFile::ALL` lists the 14 result CSV files in a fixed order and `OutputFile::file_name` gives each name; `OutputPlan::from_config(&StudyConfig)` gives the files a study writes: the eight fixed ones, the FCF file when `FCF != 0`, the four network files when `rede != 0` and the FPHA file when `FPHA` is `"computed"`
  - `RUN_COMPLETE_MARKER` (`execucao_completa.json`) and `RUN_PARTIAL_MARKER` (`execucao.partial`) name the run markers. The entries below write them, and no result file changes
- `labdessem run` proves `RESULTADOS/` accepts writes before it reads the case, and marks the run as in progress with `RESULTADOS/execucao.partial`
  - After `study_config.json` is read and validated, `labdessem_io::output::prepare_output_dir(results_dir)` creates the directory and writes `execucao.partial` (status `em_andamento`) through the atomic writer, which creates, syncs and renames a real file. A directory that cannot be created or written stops the run in milliseconds, with exit code 1 and `Error: failed to write <path>: <cause>`, before the case is read and with nothing deleted
  - `labdessem_io::output::remove_partial_marker(results_dir)` deletes `execucao.partial` once every result file is written; if that fails, the run prints `Warning: failed to write <path>: <cause>` and still exits 0, because the CSVs are complete. A run that fails after the check leaves `execucao.partial` behind
  - `execucao.partial` is JSON, version 1: `versao_formato` (`1`), `status` (`em_andamento` or `falhou`) and `cadeia_erro` (empty list while `em_andamento`, the error chain for `falhou`), in this order, indented by 2 spaces, with a line break at the end. A reader that finds `execucao_completa.json` knows the run finished, even if `execucao.partial` is there too; one that finds only `execucao.partial` knows the run started and did not finish, and `em_andamento` also covers a killed process or a power loss. Read `versao_formato` first and ignore fields it does not know; the module doc of `run_marker.rs` has the full rule
- A `labdessem run` that fails after the output directory check records the failure in `RESULTADOS/execucao.partial`: status `falhou` and the chain of errors in `cadeia_erro`; `labdessem_io::output::record_failure(results_dir, error)` writes it
  - `record_failure` rewrites `execucao.partial` through the atomic writer. `cadeia_erro` holds the `Display` of the error and then of each `source()` below it, from the outer error to the root cause, with no joining and no deduplication: an outer text that embeds its cause repeats it in the next item, and an error without a `source()` (`FphaComputeError`, which keeps only text) gives one item
  - It covers every failure after the check: reading the case, FPHA, the sizing and the solve, and writing the results. The `Error: ...` line on standard error and exit code 1 do not change; if the marker cannot be written, the run prints `Warning: <cause>` and still returns the original error. The chain can hold a path, so the marker is not a data file and its bytes are not compared across runs
  - A panic, `SIGKILL` or a power loss leaves `em_andamento`, which a reader also treats as a run that did not finish
- A `labdessem run` that finishes writes `RESULTADOS/execucao_completa.json` after its last result file; `labdessem_io::output::write_complete_marker(results_dir, plan)` writes it
  - It is JSON, version 1, serialized like `execucao.partial`: `versao_formato` (`1`), `status` (`completa`) and `arquivos`, one `{ "nome", "bytes" }` per file of the run (name inside `RESULTADOS/`, size in bytes), in the order of `OutputFile::ALL`, 8 to 14 items. It has no date, host, duration or hash. The reader rule above holds; in addition, a file in `RESULTADOS/` that is not in `arquivos` is not from the run
  - The files come from `OutputPlan::from_config` on the `study_config.json` of the run, not from listing the directory, so a foreign file cannot enter the marker. A planned file that is missing stops the run with `Error: cannot read the size of <path>: <cause>`, no marker is written, and `execucao.partial` becomes `falhou`
  - The run writes it after the last result file and before it deletes `execucao.partial`, so a crash in between leaves both and the success marker rules. On Unix the directory is synced before the marker, so the renames of the CSV files are on disk first; on Windows it is not, and after a power loss the marker can be present while a CSV rename is not
  - The standard error text and the exit code of a successful run do not change
- A bit-for-bit golden comparison of what `labdessem run` computes, in `testdata/golden/`: 11 variants of `examples/24Barras` (network on and off, both execution modes, UCT, UCH, EngMax, computed FPHA, the flow-cut loop, pumping, renewable and operational limits, and a run that stops on an infeasible max swallowing), each with a `bits.golden` (objectives, row and column counts, a digest of the CMO solution, CMB and CMO) and a `csv.golden` (every result file byte for byte, apart from the `TempoResolucaoSeg` column)
  - One variant runs in a plain `cargo test`; all of them run with `cargo test -p labdessem-cli --features slow-tests golden`. `testdata/golden/README.md` says how to recapture (`LABDESSEM_BLESS_GOLDEN=1`) and lists every recapture since the first one
- A `profiling` Cargo profile (release code generation with line tables) and a `heap_profile` test binary in `labdessem-simulation` that runs one case under dhat (behind `slow-tests`); `docs/perf/profiling.md` describes how to profile time and memory
- Performance and memory reports in `docs/perf/`: the baseline (`e0-baseline.md`), the results of each change (`e1-results.md`, `e3-backend.md`, `e4-results.md`) and the memory and build time of the dense network by size (`dense-network.md`)
- `DEBT.md`, the register of known technical debt, and the contributor rules in `.claude/rules/` (`io-disk.md`, `memory.md`, `performance.md`, `solver-contract.md`, `testing.md`)

### Changed
- The workspace pins Rust 1.100.0, with rustfmt and clippy, in `rust-toolchain.toml`; rustup installs that toolchain on the first build in the checkout
  - The golden comparison is bit for bit, so it holds only while the compiler under it does not change. The result contract and the premises the pin does not cover (the C library math, the system C/C++ compiler, the CPU class and the `CFLAGS`/`CXXFLAGS`/`RUSTFLAGS` of the build) are in `ARCHITECTURE.md`
- `labdessem-io` no longer depends on `labdessem-solver`, and `labdessem-uc` no longer depends on `labdessem-core`; no version in `Cargo.lock` changes
- **BREAKING**: `SolverInterface::set_row_bounds` and `set_col_bounds` return `Result<(), SolverError>`, and the new `SolverError::InvalidBoundsPatch(String)` reports a patch the solver cannot apply
  - Before: both returned `()`; `HighsSolver` panicked when `lower` or `upper` had another length than `indices` and when an index was past the last row or column, returned without a word when no model was loaded, and kept the first `HiGHS` error of a patch until the next `solve`, which returned it
  - Now: both return `Result<(), SolverError>`. A length or index error returns `SolverError::InvalidBoundsPatch` (`invalid bounds patch: 2 indices for 1 lower bounds`, `invalid bounds patch: row index 3 is out of range for 3 rows`), and a call with no model loaded returns `SolverError::InternalError` (`no model loaded`), like `add_rows`. The checks run in that order before `HiGHS` is called, and the model stays as it was. An error of `HiGHS` is returned by the patch itself, with the name of the C function (a repeated column index fails in `set_col_bounds` now), and the next `solve` no longer carries it
  - An empty patch is still accepted, and so is a `set_row_bounds` that turns a row into a range: the `solve` rejects that row with `SolverError::UnsupportedRow`, and a later patch can undo it. The `# Errors` of `load_model` and `add_rows` now name `SolverError::UnsupportedRow`, which both already returned
  - No run changes: the patches the simulation makes are all valid (golden comparison without recapture)
  - To migrate, handle the returned `Result` (`solver.set_col_bounds(&columns, &lower, &upper)?`) and add a `SolverError::InvalidBoundsPatch(_)` arm to exhaustive matches on `SolverError`; an implementer of `SolverInterface` changes the return type of both methods and returns `SolverError::InvalidBoundsPatch` where it used to panic
- `read_inflow_history` decodes only the four columns it uses (`hydro_id`, `start_date`, `end_date`, `value_m3s`), so an `inflow_history.parquet` with extra columns costs no decoding for them, and it reserves its output once from the row count in the file
  - The error of a batch that cannot be read names the file: `failed to read <path>: <cause>`, where it used to print `failed to read batch: <cause>`
  - `examples/24Barras/OPER/inflow_history.parquet` has exactly those four columns, so nothing changes for it, and no result file changes
- The error of an input CSV that is missing or cannot be read names the file: `Error: failed to read <case>/OPER/OPER_DURACAO.csv: No such file or directory (os error 2)`, where it used to print only `No such file or directory (os error 2)`; every CSV reader opens its file through one function, and the `Lendo arquivo:` lines are unchanged
- The error of an input CSV that does not parse names the file, the line and the column: `Error: failed to parse <case>/CAD/CAD_USIE.csv: line 4: column 'Codigo': invalid value 'abc'`, where it used to print `invalid Codigo in CAD_USIE.csv` or a `csv` crate text with no file; the line is counted from the byte offset of the error, so it is right in CRLF files, and a record with a different number of fields prints `line N: 2 fields, the header has 3`
  - `CAD_GEOMETRIA_UHE.csv`, `CAD_TAILRACE.csv` and `CAD_FPHA_CONFIG.csv` print the same format when a row does not parse; they used to print `failed to parse CAD_TAILRACE.csv at line N:` followed by the `csv` crate text with a second line number, and the two did not always agree
  - An input CSV whose header is not UTF-8 (an accented name saved as Latin-1, for example) now stops the run. `labdessem_io::readers::read_csv` and the readers of those three files used to ignore such a header in silence and fill the fields by position, which swapped the values when the columns were in another order
- The error of an invalid `study_config.json` names the file: `Error: failed to parse study config <path>: <cause> at line N column M`, where it used to print only the `serde_json` text
- A run that fails no longer leaves the result files of the previous run next to `execucao.partial`: `labdessem run` deletes them before it reads the case
  - Before: `RESULTADOS/` kept the CSVs of the last successful run until a run overwrote each one, so a run that failed early left files that looked like its own
  - Now `prepare_output_dir` deletes exactly 30 names: the 14 result CSVs of `OutputFile::ALL`, `execucao_completa.json`, and the `<name>.tmp` scratch file of each of those 15. It deletes with `fs::remove_file` only, never by name pattern and never a directory; a missing name is skipped, and a directory named like a result file stops the run with `Error: failed to write <path>`. Every other file in `RESULTADOS/` (`resultado_hidreletricas.csv.bak`, notes, subdirectories) is left as it is
  - The deletion starts only after `execucao.partial` is written, `execucao_completa.json` goes first, and a study that does not write a file (`rede` off, for example) no longer finds that file from an older run
- Every result file is written to `<name>.tmp` in the same directory, flushed, synced to disk and renamed over its final name, so a reader never sees a half-written CSV under the final name
  - Before: a failure in the middle of a write left a truncated CSV with the final name, which looks valid
  - Now: when a create, write, sync or rename fails, the previous file stays as it was, no `.tmp` is left, and the error names the final path (`failed to write RESULTADOS/resultado_rede.csv: <cause>`). A process killed in the middle of a write can leave its `<name>.tmp`, which the next run truncates
  - The bytes of every result file are unchanged (golden comparison without recapture); each file is now synced to disk, which on `examples/24Barras` moved the median run time from 0.51 s to 0.56 s
  - On Windows the rename fails when another process holds the final CSV open (Excel, for example), and the failure only shows after the solve
  - A symbolic link with the name of a result file is replaced by the new file, not followed
- **BREAKING**: `labdessem-io` has the new error variants `IoError::ReadFailed` and `IoError::WriteFailed`, the variants `IoError::Io`, `IoError::Json`, `IoError::Csv` and `IoError::MissingFileName` are removed, and `labdessem_io::output::{csv_with_header, write_csv_file}` are removed
  - Before: `write_csv_file(path, contents) -> io::Result<()>` wrote a `String` that `csv_with_header(columns, column_descriptions)` and the writers had built in memory; `write_network_csv`, `write_added_flow_cut_lines_csv` and `write_cmb_csv` reported a failed write as `IoError::Io`, without the path, and `write_fpha_computed` as `IoError::InvalidData`
  - Now: `csv_with_header` and `write_csv_file` no longer exist, and every result writer writes its rows straight into the file and reports a failed write as `IoError::WriteFailed { path, source }`, with the final path and the `io::Error` cause; its `Display` is `failed to write {path}: {source}` and `source()` returns the cause
  - Before: `IoError::Io(io::Error)`, `IoError::Json(serde_json::Error)` and `IoError::Csv(csv::Error)` carried no path, and `From<io::Error>`, `From<serde_json::Error>` and `From<csv::Error>` let a `?` pass any of them on; a CSV that did not parse printed the `csv` crate text, with a line that is one short in a CRLF file and no file name; `IoError::MissingFileName(PathBuf)` was never built; `read_study_config`, `read_future_cost_cuts` and the Parquet readers reported a file that does not open as `IoError::InvalidData`, with the path in the text and no `source()`
  - Now: a file that `read_study_config`, `read_future_cost_cuts` or a Parquet reader cannot open or read is `IoError::ReadFailed { path, source }`, with the path and the `io::Error` cause; its `Display` is `failed to read {path}: {source}` and `source()` returns the cause. `Io`, `Json`, `Csv`, `MissingFileName` and the three `From` impls no longer exist, so a `?` on an `io::Error`, a `serde_json::Error` or a `csv::Error` does not compile inside `labdessem-io`. A CSV that cannot be opened or read is `IoError::ReadFailed { path, source }`, and one that does not parse is `IoError::InvalidData("failed to parse {path}: line {n}: column '{name}': {cause}")`. A `study_config.json` that does not parse is `IoError::InvalidData("failed to parse study config {path}: {error}")`, and a file that opens but is not Parquet is still `IoError::InvalidData`
  - To migrate, in matches on `IoError` replace the `Io` arm with `ReadFailed { .. }` and `WriteFailed { .. }` arms, replace the `Json` arm with `InvalidData(_)`, replace the `Csv` arm with `InvalidData(_)` and `ReadFailed { .. }`, and drop the `MissingFileName` arm; and write the file that called `csv_with_header` or `write_csv_file` with `std::fs` or with the caller's own writer
- **BREAKING**: `labdessem_io::output::write_fpha_computed` takes the output directory instead of the case directory, and neither it nor `write_all_results` creates the directory
  - Before: `write_fpha_computed(case_path, system, fits)` built `<case_path>/RESULTADOS` and created it, and `write_all_results` ran `create_dir_all` on its `output_dir`, so a caller that skipped `prepare_output_dir` got the directory made in silence, without the writability proof and the cleanup of the previous run
  - Now: `write_fpha_computed(output_dir, system, fits)` writes `resultado_fpha_computed.csv` straight into `output_dir`, like every other writer, and `labdessem run` passes the same `RESULTADOS/` to it and to `write_all_results`. A missing directory fails the first writer with `IoError::WriteFailed { path }`, the path of the file, and the directory is not created. `prepare_output_dir` is the only function that creates `RESULTADOS/`; the files `labdessem run` writes and where it writes them do not change
  - To migrate, call `prepare_output_dir(&case.join("RESULTADOS"))` before the writers and pass that path to `write_fpha_computed` in place of `case`; a caller of `write_all_results` that relied on it creating `output_dir` does the same
- **BREAKING**: `resultado_cmobar.csv` and the `CMO` column of `resultado_cmosist.csv` have the right sign when the lower flow limit of a line binds
  - Before: good_lp stores a `>=` row as `-expr <= -rhs`, and `HighsSolver` returned the HiGHS dual of that negated row, so the network term of the CMB had the wrong sign whenever the lower flow-cut row (`flow >= -limit`) was the binding one, and the price depended on the from/to order of the line in `OPER_LINHA.csv`. On `examples/24Barras` with only LINHA-11 limited to 50 MW and declared 7→8 (`opcao_execucao 2, rede 1, UCT 0, EngMax 0`), bus 7 published a CMB of 96.3300 in period 0 and Fic1 a CMO of 292.844000 in period 1
  - Now `SolutionView::dual` and `LpSolution::dual` are ∂objective/∂rhs in the sense the row was declared (`<=`, `>=` or `==`), the CMB equals the change of the objective per MW of bus load in both flow directions, and it no longer depends on the line orientation: the same case publishes 203.6700 for bus 7 and 307.156000 for Fic1, as with the line declared 8→7
  - Only runs where a lower flow-cut row binds change, and only in `resultado_cmobar.csv` and in the `CMO` column of `resultado_cmosist.csv`; `examples/24Barras` as shipped binds none and is unchanged
  - To migrate, code that read `HighsSolver` duals of a `>=` row and negated them must stop negating
- **BREAKING**: `resultado_cmobar.csv` gives the CMB in R$/MWh per original study period, numbered from 1
  - Before: `Periodo` was the internal period counted from 0 and `CMB` the raw LP value in R$/MW per internal period (R$/MWh times the period duration): with the 0.5 h periods of `examples/24Barras`, bus 2 published 0.0514 in period 0 while `resultado_cmosist.csv` gave a `PiDemanda` of 0.102880 R$/MWh for its submarket in period 1
  - Now `Periodo` is the original period counted from 1, as in `resultado_cmosist.csv`, and `CMB` is in R$/MWh: the raw value divided by the internal period duration and averaged over the internal periods of the original period with duration weights, the aggregation that `PiDemanda` and `CMO` already use. Where no flow-cut row binds, `CMB` equals the `PiDemanda` of the bus's submarket
  - `labdessem_io::output::CmbRecordDto::original_period` is renamed `period` and holds the 0-based internal period; `labdessem_io::output::write_cmb_csv` takes `&System` as its first argument
  - To migrate, read `Periodo` as 1-based, drop any conversion of `CMB` to R$/MWh, and pass the `System` to `write_cmb_csv`
- **BREAKING**: `resultado_cmobar.csv` lists the angle reference (swing) bus, and the `CMO` of `resultado_cmosist.csv` weights it by its load
  - Before: the swing bus had no row in `resultado_cmobar.csv` and was left out of the demand-weighted average that gives the `CMO` of its submarket, while MM 22.3.0 eq. 29.2 sums every bus of the submarket: on `examples/24Barras` with only LINHA-11 limited to 50 MW, Fic1 published a CMO of 307.156000 in period 1
  - Now the swing bus has a row in every period, with a CMB equal to the demand balance price of its submarket (its PTDF column is zero), and the `CMO` average includes it: the same case publishes 306.7088 for Fic1
  - With the network on, `resultado_cmobar.csv` gains one row per period; the `CMO` changes only where the CMB is not uniform within the swing bus's submarket
  - To migrate, expect the swing bus row in `resultado_cmobar.csv`
- **BREAKING**: `labdessem_simulation::run_simulation_with_max_swallowing` takes the HiGHS thread count
  - Before: `run_simulation_with_max_swallowing(system, network_enabled, execution_option, max_swallowing_enabled)`
  - Now: a fifth argument `threads: Option<NonZeroU32>`. `None` keeps HiGHS's automatic default and the previous behaviour; `Some(n)` makes every solve of the run use `n` threads. `run_simulation` and `run_iterative_simulation` keep their signatures and use `None`
  - HiGHS fixes its thread pool on the first solve of each OS thread. A later run on the same OS thread whose `Some(n)` differs from that size (the automatic size included) returns `SimulationError::Solver { source: SolverError::ThreadCountConflict { .. }, .. }`; `None` never conflicts. A `Some(n)` above `i32::MAX` makes the solve return `SolverError::InternalError` too (HiGHS takes an `i32`), and one the system cannot start `n - 1` threads for aborts the process
  - To migrate, pass `None` as the new last argument
- **BREAKING**: `HighsProfile` drops its seven fields that did nothing and gains `threads: u32`
  - Before: `primal_feasibility_tolerance`, `dual_feasibility_tolerance`, `simplex_iteration_limit`, `simplex_scale_strategy`, `time_limit`, `presolve` and `output_flag`, which `HighsSolver` stored and never passed to HiGHS, so `time_limit: 60.0` still ran with no limit
  - Now: `HighsProfile { threads: u32 }`, with `Default` derived; code that names a removed field fails to compile. Tolerances, scaling, presolve and limits stay at the HiGHS defaults of the version locked in `Cargo.lock`, and the console output stays off because the `highs` crate turns it off when it creates the instance, as they did before, so no result changes
  - To migrate, delete the seven fields from the literal and write `HighsProfile { threads: 0 }` (automatic), or use `HighsProfile::default()`
- **BREAKING**: `labdessem run` reads every argument
  - Before: only the first argument after `run` was read. `labdessem run a b` ran `a` and ignored `b`, `labdessem run a --help` ran `a`, and an option such as `--foo` was taken as the case directory
  - Now `-h`/`--help` prints the `run` help in any position, and an unknown option or a second `CASE_DIR` stops with exit code 1 before reading the case
  - To migrate, give at most one `CASE_DIR` and no argument besides it other than `--threads N`, and write a case directory whose name starts with `-` as `./-name`
- **BREAKING**: With `FCF=1`, the cuts of `OPER_FCF.bin` are applied to the total final volume of each hydro plant, the convention of the model that writes the file (audit NU-R02, decision D4)
  - Before: each cut was shifted by `−Σ πᵢ × Vminᵢ` on its right-hand side, so it acted on the useful volume: `α ≥ π₀ + Σ πᵢ × (V_T,i − Vminᵢ)`
  - Now: `α ≥ π₀ + Σ πᵢ × V_T,i`, with `V_T` the total stored volume at the end of the horizon (dead storage included) and the intercept `π₀` used as read
  - A run changes when `FCF=1` and some plant with a nonzero coefficient in an active cut has `Vmin > 0`. With cuts of equal coefficients only the objective moves, by `Σ πᵢ × Vminᵢ`. With cuts of different coefficients the active cut can change, and with it the water value and the dispatch
  - `examples/24Barras`: the objective goes from 4,497,640.3859 to 4,497,678.4970 (+38.1111). Every other result file is identical, because its 20 cuts have the same coefficients
  - To migrate a file whose cuts were written over useful volume, convert each intercept with `π₀,total = π₀,useful − Σ πᵢ × Vminᵢ` before writing it. The coefficients do not change
- `docs/design/future-cost-function.md` no longer says that `OPER_FCF.bin` is compatible with DECOMP/DESSEM cut files (audit NU-R04): it is a FlatBuffers layout of its own
- The network term of the CMB is summed in ascending branch order instead of hash map order, so repeated runs of the same case give bit-identical `resultado_cmobar.csv` and `CMO` values; compared with earlier runs only the last bits can differ
- **BREAKING**: `IterationReport` has the public field `phase_times`; code that builds an `IterationReport` with a struct literal must set it (`PhaseTimes::default()` keeps the old behaviour)
- **BREAKING**: `SolverInterface::load_model` takes the `LpTemplate` by value and returns `Result<(), SolverError>`
  - Before: `fn load_model(&mut self, template: &LpTemplate)`; `HighsSolver` copied the nine template vectors on every load and panicked on a template that failed `LpTemplate::validate`
  - Now: `fn load_model(&mut self, template: LpTemplate) -> Result<(), SolverError>`; `HighsSolver` keeps the template's vectors without copying them, and an invalid template returns `SolverError::InvalidTemplate` with the `validate` message and leaves the previously loaded model in place
  - No run changes: every result file and objective is bit-identical (golden comparison without recapture)
  - To migrate, pass the template by value (`solver.load_model(template)?`), clone it first only if you still need it after the call, and add a `SolverError::InvalidTemplate(_)` arm to exhaustive matches on `SolverError`
- **BREAKING**: `SolverInterface::add_rows` returns `Result<(), SolverError>`
  - Before: `fn add_rows(&mut self, rows: &RowBatch)`; `HighsSolver` panicked on a batch that failed `RowBatch::validate` and inserted each nonzero into its column-wise copy of the matrix, shifting every later column start
  - Now: `fn add_rows(&mut self, rows: &RowBatch) -> Result<(), SolverError>`; an invalid batch returns `SolverError::InvalidRowBatch` with the `validate` message and a call with no model loaded returns `SolverError::InternalError`, both leaving the solver unchanged; `HighsSolver` appends the rows to its row-wise storage without moving the existing ones, and keeps the column-wise copy no longer
  - No run changes: the simulation does not call `add_rows`, and a solve after `add_rows` gives the same bits as loading a template that already holds the rows
  - To migrate, handle the returned `Result` (`solver.add_rows(&batch)?`) and add a `SolverError::InvalidRowBatch(_)` arm to exhaustive matches on `SolverError`
- **BREAKING**: `HighsSolver` rejects range rows and rows without a usable bound
  - Before: a row with two finite, different bounds was sent to HiGHS as `expr <= upper`, dropping its lower bound, and a row with neither bound was skipped, which moved the dual of every later row to the wrong index
  - Now: `load_model`, `add_rows` and `solve` (for a row changed by `set_row_bounds`) return `SolverError::UnsupportedRow { row, kind }`, with `kind` `UnsupportedRowKind::Range` or `UnsupportedRowKind::Free`
  - No run changes: the models the simulation builds have no such rows (golden comparison without recapture)
  - To migrate, split a range row into one `<=` row and one `>=` row before loading it, drop rows without bounds, and add a `SolverError::UnsupportedRow { .. }` arm to exhaustive matches on `SolverError`
- **BREAKING**: The dense linear algebra of `labdessem_network` takes and returns `labdessem_network::Matrix`, a row-major matrix stored in one `Vec<f64>`
  - Before: `invert_matrix(&[Vec<f64>]) -> Result<Vec<Vec<f64>>, NetworkError>`, `solve_linear_system(Vec<Vec<f64>>, Vec<f64>) -> Result<Vec<f64>, NetworkError>` and `multiply_matrices(&[Vec<f64>], &[Vec<f64>]) -> Result<Vec<Vec<f64>>, NetworkError>`
  - Now: `invert_matrix(&Matrix) -> Result<Matrix, NetworkError>`, `solve_linear_system(&Matrix, &[f64]) -> Result<Vec<f64>, NetworkError>` and `multiply_matrices(&Matrix, &Matrix) -> Result<Matrix, NetworkError>`; `solve_linear_system` returns `NetworkError::NonSquareMatrix` for a non-square matrix instead of panicking or ignoring the extra columns
  - No run changes: the PTDF and every result file are bit-identical (golden comparison without recapture)
  - To migrate, build the operands with `Matrix::from_rows(&rows)?` or `Matrix::zeros` plus `matrix[(i, j)] = value`, and read the results with `matrix.row(i)` or `matrix[(i, j)]`
- **BREAKING**: The PTDF builders of `labdessem_network` return `Matrix`
  - Before: `build_reduced_susceptance` and `build_reduced_incidence` returned `Vec<Vec<f64>>`, and `compute_ptdf` returned `Result<Vec<Vec<f64>>, NetworkError>`
  - Now they return `Matrix` (`compute_ptdf` returns `Result<Matrix, NetworkError>`), and `DcNetworkModel` keeps the PTDF in one `Matrix`; `DcNetworkModel::ptdf_row_for_branch` keeps its signature
  - No run changes (golden comparison without recapture)
  - To migrate, read the results with `matrix[(i, j)]` or `matrix.row(i)` instead of `rows[i][j]`
- **BREAKING**: `build_branch_susceptance_diag` returns the branch susceptances as a vector
  - Before: it returned an `L × L` diagonal matrix as `Vec<Vec<f64>>`
  - Now it returns `Vec<f64>` with `1 / x` of each branch, in branch order, and `compute_ptdf` scales the incidence rows by it instead of multiplying by a diagonal matrix
  - No run changes (golden comparison without recapture)
  - To migrate, read `diagonal[k]` instead of `matrix[k][k]`
- **BREAKING**: `detect_flow_violations` computes the flows in caller-owned buffers, and it and `compute_line_flows` take their injection columns as `InjectionColumns`
  - Before: `detect_flow_violations(system, dc_network, primal_values, col_offsets: &ColumnOffsets)` returned a new `Vec<FlowViolation>` and built three `String`s for every branch and period on the way; `compute_line_flows(system, dc_network, primal_values, col_offsets: &ColumnOffsets)` took the same last argument, the 17 column positions that `Indexing::compute_column_offsets` calculates by hand from the system sizes, and both read four of them
  - Now: `detect_flow_violations(system, dc_network, primal_values, columns: InjectionColumns, buffers, out)` clears `out` and writes the violations into it, keeping injections and flows in a `FlowBuffers` built once with `FlowBuffers::new(system, dc_network)`; `FlowViolation` has a new field `branch_idx`, the position of the branch in `system.branches`. `compute_line_flows(system, dc_network, primal_values, columns: InjectionColumns)` keeps its other arguments and its return type. `InjectionColumns` is a new `Copy` struct of `labdessem_network` with the four starts they read: `thermal_generation`, `hydro_generation`, `renewable_generation` and `pumping`. Each is the first column of its family in the model that produced the solution, and the family runs by entity and then by period. The four fields are required and there is no `Default`. `labdessem-simulation` takes them from the `ColumnLayout` that the stage returns with its solution, so they are the columns of the model that was solved (the relaxed one when it was needed), and `labdessem-network` does not depend on `labdessem-model`
  - No run changes: the flows are summed in the same order over the same columns (golden comparison without recapture), and the allocation ceiling of the network run falls by 11 heap blocks, the `Indexing` that the run built to find those columns
  - To migrate, create one `FlowBuffers` and one output `Vec` per run, pass them on every call, and set `branch_idx` where a `FlowViolation` is built; build the `InjectionColumns` with the four starts, or from a `ColumnLayout` with `layout.range(family).start` for `VarFamily::ThermalGeneration`, `HydroGeneration`, `RenewableGeneration` and `Pumping`
- **BREAKING**: `model_to_lp_template` returns a `Result` and rejects names that are no column or that repeat
  - Before: `fn model_to_lp_template(&Model) -> LpTemplate`; a constraint or objective term whose variable name is no column was left out without a message, and two variables with the same name shared one column
  - Now: `fn model_to_lp_template(&Model) -> Result<LpTemplate, SolverError>`; it checks the columns first, then the objective terms, then the constraint terms, and returns the first error found: `SolverError::DuplicateVariable { name }`, `SolverError::UnknownObjectiveVariable { name }` or `SolverError::UnknownVariable { constraint, name }`
  - No run changes: no model the simulation builds meets any of the three (golden comparison without recapture); an error stops the run as `SimulationError::Solver`
  - To migrate, handle the returned `Result` (`model_to_lp_template(&model)?`) and add the three new variants to exhaustive matches on `SolverError`
- **BREAKING**: `labdessem-uc` constraints refer to variables and rows by typed references instead of names, and its constraint constructors no longer take variable slices
  - Before: `UcTerm { variable: String, coefficient }` with `UcTerm::new(impl Into<String>, f64)`; `UcConstraint::new/equal/leq/geq(name, ..)`; `build_thermal_transition_constraints`, `build_startup_shutdown_exclusive_constraints`, `build_trajectory_bounds_constraints`, `build_initial_state_fixing_constraints`, `build_min_up_time_constraints`, `build_min_down_time_constraints` and `build_hydro_channeling_constraints` took `&[UcVariable]` (and `&[String]` for generation) and returned an empty `Vec` when those slices were empty; the model cloned the name of every commitment, startup, shutdown and generation variable on each build to fill them
  - Now: `UcTerm { var: UcVarRef, coefficient }` with `UcTerm::new(UcVarRef, f64)`, where `UcVarRef::new(UcVarFamily, idx)` is a family plus the index inside it (`unit_idx * horizon + period`); `UcConstraint::new/equal/leq/geq(row: UcRowRef, name, ..)` with a new public field `row`, where `UcRowRef::new(UcRowKind, unit, period)` names the row; the seven constructors take only the unit slice and `horizon`, and the model decides whether the variable families exist before calling them. `UcVarFamily`, `UcVarRef`, `UcRowKind` and `UcRowRef` are exported from the crate root; `UcVariable` and `CommitmentDomain` are unchanged
  - No run changes: row names, term names, coefficients, senses and the order of rows and terms are identical (golden comparison without recapture); the model no longer clones the variable names for the UC builders
  - To migrate, build terms with `UcTerm::new(UcVarRef::new(family, idx), coefficient)`, pass a `UcRowRef` as the first argument of `UcConstraint::new/equal/leq/geq`, drop the variable slices from the seven constructor calls and skip the call when the families are empty, and read `term.var` (family and `idx()`) instead of `term.variable`
- **BREAKING**: constraint and objective terms refer to their variable by `VarRef` instead of by name, and `model_to_lp_template` and the `labdessem-network` flow-cut types follow
  - Before: `LinearTerm { variable: String, coefficient }` and `ObjectiveTerm { variable: String, coefficient }`; `model_to_lp_template` built a map from every variable name to its column and returned `SolverError::DuplicateVariable { name }`, `SolverError::UnknownObjectiveVariable { name }` or `SolverError::UnknownVariable { constraint, name }`; `GeneratorEntry`, `PumpingEntry`, `FlowCutInput`, `NetworkTerm` and `NetworkConstraint` of `labdessem-network` held a `variable_name: String` and `build_flow_cut_terms` returned `Vec<NetworkTerm>`; `build_demand_balance_constraints`, `build_interchange_limit_constraints`, `build_hydro_balance_constraints`, `build_hydro_turbining_limit_constraints`, `build_hydro_spillage_nonnegativity_constraints`, `build_hydro_fpha_constraints`, `build_hydro_generation_turbining_coupling_constraints`, `build_hydro_productivity_constraints`, `build_max_swallowing_constraints`, `build_operational_limit_constraints` and `ConstraintSet::extend_with_max_swallowing` took a `&Variables` to read names from
  - Now: `LinearTerm { var: VarRef, coefficient }` and `ObjectiveTerm { var: VarRef, coefficient }`, both `Copy`, where `VarRef::new(VarFamily, idx)` is a family plus the index inside it (`unit_idx * horizon + period` for the per-unit families, `plant_idx * (horizon + 1) + slot` for `HydroVolume`); `model_to_lp_template` resolves a term with `ColumnLayout::column(term.var)` and returns `SolverError::UnknownObjectiveVariable { var }` or `SolverError::UnknownVariable { row, var }` (the index of the row) when the index is past the end of its family, checking the objective terms first and then the constraint terms in row and term order; `SolverError::DuplicateVariable` is removed, because a family cannot repeat an index. `GeneratorEntry<K>`, `PumpingEntry<K>`, `FlowCutInput<K>`, `NetworkTerm<K>` and `NetworkConstraint<K>` carry a `key: K` that `build_flow_cut_terms<K: Clone>` copies without reading it; the simulation uses `K = VarRef`. `FlowCutInput<K>` no longer derives `Default` (`FlowCutInput::new(flow_conversion)` builds it). The eleven functions listed above no longer take `&Variables`; `build_future_cost_constraints`, `build_hydro_commitment_channeling_constraints`, `build_thermal_ramp_constraints`, `build_thermal_min_up_down_constraints` and `ConstraintSet::for_system` keep it to test whether a family exists
  - No run changes: the `LpTemplate` (matrix, objective, bounds, domains) is bit-identical and the golden comparison passes without recapture; on the allocation-ceiling case the run allocates 63558 fewer heap blocks (166735 to 103177)
  - To migrate, build terms with `LinearTerm { var: VarRef::new(family, idx), coefficient }` and `ObjectiveTerm { var, coefficient }`, read `term.var` (family and `idx()`) instead of `term.variable` and look a name up with `Variables::get(term.var)` where one is needed, delete the `SolverError::DuplicateVariable` arm and read `row` and `var` in the two unknown-variable variants, put a `VarRef` (or any `Clone` key) in the `key` of the network entries, and drop the `&Variables` argument from the eleven calls
- **BREAKING**: `LinearConstraint` has a new field `row` that names the row by a typed reference, and the `ConstraintSet` filters select rows by it instead of by name prefix
  - Before: `LinearConstraint { name, terms, sense, rhs }`; the 14 filters of `ConstraintSet` (`demand_balance`, `hydro_balance`, `thermal_min_up_down`, `thermal_ramps`, `max_swallowing` and the others) kept the rows whose `name` started with a fixed prefix
  - Now: `LinearConstraint { row: RowRef, name, terms, sense, rhs }`; every builder sets `row`, the flow-cut rows of `labdessem-simulation` included, and the UC rows carry `RowRef::Uc(UcRowRef)`; the 14 filters keep the rows whose `row.family()` is in a `RowFamily` list, which are the same rows in the same order; the names stay until an entry below removes them. `BoundSide`, `RowFamily`, `RowRef` and `RowLayout` are new and exported from the crate root; `RowLayout::from_constraints(&ConstraintSet, horizon)` returns the row range of each family and `ModelError::RowFamilyNotContiguous { family }` or `ModelError::RowLayoutMismatch { family, row }` when the rows are not grouped by family, or a balance row is off its (major, period) place, or the flow-cut rows are not ordered (upper, lower) pairs
  - No run changes: the rows, names, terms and their order are identical (golden comparison without recapture), and the allocation ceiling is unchanged at 103177 blocks
  - To migrate, add `row: RowRef::..` to every `LinearConstraint { .. }` literal, with the `u32` indices that the name of the row spells (see the doc of `RowRef`), and add the two new variants to exhaustive matches on `ModelError`
- **BREAKING**: `SolutionAccessor` reads the primal values from the column layout and the duals from the row layout of the model that produced the solution, the CMB reads its flow-cut duals the same way, and `IterativeSimulationResult` carries both layouts
  - Before: `SolutionAccessor::new(solution, indexing, &ConstraintOffsetParams)` found the first column of each family with `ColumnOffsets` (`Indexing::compute_column_offsets`), recomputed the first row of each family from the `System` (`ConstraintOffsets`, wrong after `hydro_balance`, audit NU-10) and kept five entity counts for its `debug_assert!`s; it had `col_offsets()`, `row_offsets()`, `network_flow_slack(idx)` and `operational_limit_slack(idx)`, and no run called `col_offsets()`, `network_flow_slack` or `operational_limit_slack`. `demand_balance_dual(s, p)` and `hydro_balance_dual(plant, p)` returned `f64`, the CMB took the start of the flow-cut rows as `dual.len().saturating_sub(2 * cuts)`, and a row past the end of the dual vector was published as a dual of `0.0`. `IterativeSimulationResult` had no layout
  - Now: `SolutionAccessor::new(solution: &LpSolution, columns: &ColumnLayout, horizon: usize)`; each primal accessor adds its entity and period to the first column of its family in `columns`, and a debug build checks that the position is inside the family. `demand_balance_dual(&RowLayout, s, p)` and `hydro_balance_dual(&RowLayout, plant, p)` return `Option<f64>`, `None` when the layout has no such row or the dual vector does not reach it. `IterativeSimulationResult` has the new fields `cmo_rows: RowLayout` and `cmo_columns: ColumnLayout`, the layouts of the LP-CALC-CMO model (the relaxed one after a relaxed re-solve), so where each family sits in `cmo_solution.dual` and in `cmo_solution.primal`; the CMB and CMO use `cmo_rows` to find the demand rows and the first flow-cut row, and the published constraint duals (`labdessem` binary) come from the same layout. `SimulationError::MissingDualRow { family, index, period }` is a row without a dual, and `SimulationError::FlowCutCountMismatch { expected, got }` a cut set that does not match the pairs of flow-cut rows; a run that meets either stops with that error instead of publishing a price of `0.0`. `ConstraintOffsets`, `ConstraintOffsetParams`, `Indexing::compute_constraint_offsets`, `SolutionAccessor::col_offsets()`, `row_offsets()`, `network_flow_slack` and `operational_limit_slack` are removed
  - `hydro_commitment` was the exception and kept reading the position where the hydro commitment columns would start, so that no result changed in this entry; the next entry (`StatusOn` of `resultado_hidreletricas.csv`, DEBT-003) fixes it
  - No run changes: CMB, CMO, `resultado_cmobar.csv`, `resultado_cmosist.csv`, the published duals and every other result file are bit-identical (golden comparison without recapture); on the allocation-ceiling case the CMB step allocates 11 fewer heap blocks (103177 to 103166), the `Indexing` that it built on each call
  - To migrate, pass a `ColumnLayout` (`IterativeSimulationResult::cmo_columns`, or `ColumnLayout::from_variables(&model.variables)` for a model of your own) and `system.horizon.periods` to `SolutionAccessor::new` instead of the `Indexing` and the `ConstraintOffsetParams`; pass a `RowLayout` (`IterativeSimulationResult::cmo_rows`, or `RowLayout::from_constraints(&model.constraints, horizon)?` for a model of your own) to the two dual methods and handle the `Option`; set `cmo_rows` and `cmo_columns` where an `IterativeSimulationResult` is built; add the two new variants to exhaustive matches on `SimulationError`; read the row range of a family with `RowLayout::range(family)` and a slack column with `ColumnLayout::range(VarFamily::NetworkFlowSlack)` or `VarFamily::OperationalLimitSlack` in place of the removed accessors
- **BREAKING**: `resultado_hidreletricas.csv` gives the `StatusOn` and `StatusOff` of a hydro unit from its generation when the model has no hydro commitment column (audit HI-02, DEBT-003)
  - Before: with `UCH` 0, or in a plain LP, the model has no hydro commitment column, but `SolutionAccessor::hydro_commitment` read the position where that family would start, which belongs to the network-flow slack columns, or is past the end of the solution (0.0). `StatusOn` was 0 for every unit, generating or not, and a slack value where a slack was there: in `v1_congestao_dois_sentidos`, FURNAS unit 4 published `StatusOn` 7.517503 and `StatusOff` -6.517503 in period 2 while generating 152 MW
  - Now: `SolutionAccessor::hydro_commitment` returns `Option<f64>`, `None` when the model has no hydro commitment column and the value of the unit's column otherwise, and the output gets a commitment value only when there is one. Without it, the writer counts a unit as on in the internal periods where it generates more than 1e-8 MW, the rule it already had for that case. The FURNAS row above publishes 1.000000 and 0.000000. The plant row (`99;99`) is the mean of its units and changes with them
  - Only `StatusOn` and `StatusOff` of `resultado_hidreletricas.csv` change, and only in runs without hydro commitment columns; the optimization does not change. The `csv.golden` of the nine variants without hydro unit commitment are recaptured (all but `r77_uch1` and `g6_erro_engolimento`), and every `bits.golden` is unchanged
  - To migrate, handle the `Option` that `hydro_commitment` returns (`if let Some(on) = accessor.hydro_commitment(unit, period)`)
- **BREAKING**: `names::flow_cut_name` takes the period from 0 and a `BoundSide`, and `FlowCutDirection`, `flow_cut_upper_name` and `flow_cut_lower_name` are removed
  - Before: `flow_cut_upper_name(branch_name, period)` and `flow_cut_lower_name(branch_name, period)` wrote `period` as given, so the caller passed the period counted from 1, `flow_cut_name(branch_name, period, FlowCutDirection)` chose between them, and the slack columns of the flow cuts were named by a crate-private `flow_slack_name` of `labdessem-simulation`
  - Now: `flow_cut_name(branch_name, period, side: BoundSide)` takes the period counted from 0 and writes it from 1 like every other name, and `network_flow_slack_name(branch_name, period, side)` names the slack column; `labdessem-simulation` builds both through them
  - No run changes: the row and column names are identical (golden comparison without recapture), and the allocation ceiling is unchanged at 97906 blocks
  - To migrate, replace `flow_cut_upper_name(branch, p)` and `flow_cut_name(branch, p, FlowCutDirection::Upper)` by `flow_cut_name(branch, p - 1, BoundSide::Upper)`, and the lower ones likewise with `BoundSide::Lower`
- **BREAKING**: `Variable` and `LinearConstraint` store no name, `ConstraintSet::names` is removed, and `RowRef::FutureCostCut { cut }` holds the position of the cut
  - Before: `Variable { name, lower_bound, upper_bound, domain, fixed_value }` and `LinearConstraint { row, name, terms, sense, rhs }`, with `ConstraintSet::names() -> Vec<&str>`; the model builders and the flow cuts, flow slacks and operational-limit slacks that `labdessem-simulation` appends built one `String` per column and per row, and `labdessem_model::lazy_names::stored_name_mismatches` compared those names with the generated ones; `RowRef::FutureCostCut { cut }` held the `cut_id` that `OPER_FCF.bin` gives the cut, cast to `u32`
  - Now: both structs lose `name`, `ConstraintSet::names` and `stored_name_mismatches` are removed, and a name comes from `labdessem_model::lazy_names::{column_name, row_name}` (or the functions of `labdessem_model::names`) when a message or a file needs one. `RowRef::FutureCostCut { cut }` holds the position of the cut in `System::future_cost_cuts`, counted over every cut of the list, the inactive ones included, so a position that no row carries stays free; `row_name` has no name for a position past the end of the list or at an inactive cut, and prints the full `u64` id of the cut, which a `u32` truncated. `UcVariable::name` and `UcConstraint::name` of `labdessem-uc` stay until the next entry
  - No run changes: the `LpTemplate`, the row order and every result file are bit-identical (golden comparison without recapture; the suite has one test fewer, `golden_variant_models_have_lazy_names`, which compared the stored names); on the allocation-ceiling case the run allocates 10950 fewer heap blocks (97906 to 86956)
  - To migrate, drop `name` from `Variable` and `LinearConstraint` literals, read a name with `column_name(&model, &system, var)` or `row_name(&model, &system, row.row)` instead of `variable.name` or `row.name`, replace `ConstraintSet::names()` by those calls over `linear_constraints`, and read the `cut` of `RowRef::FutureCostCut` as an index into `system.future_cost_cuts` instead of a cut id
- **BREAKING**: `labdessem-uc` stores no name on its variables and constraints, and its builders take a unit count instead of a slice that only held names
  - Before: `UcVariable { name, lower_bound, upper_bound, domain }` with `UcVariable::binary(name)`, `fixed(name, value)` and `unit_interval(name)`; `UcConstraint { row, name, terms, sense, rhs }` with `UcConstraint::new/equal/leq/geq(row, name, ..)`; `build_thermal_commitment_variables`, `build_thermal_startup_variables`, `build_thermal_shutdown_variables` and `build_hydro_commitment_variables` took `&[ThermalUnitInfo]` or `&[HydroUnitInfo]`, and `build_startup_shutdown_exclusive_constraints` took `&[ThermalUnitExclusiveInfo]`, three structs that held only `plant_name`, `unit_name` and (hydro) `group_name`; `ThermalUnitMinUpDownInfo`, `ThermalUnitTransitionInfo`, `ThermalUnitTrajectoryInfo` and `HydroUnitChannelingInfo` also held those names, the first, second and fourth with a lifetime parameter; each builder formatted one `String` per unit and period that the model dropped without reading
  - Now: `UcVariable { lower_bound, upper_bound, domain }` with `UcVariable::binary()`, `fixed(value)` and `unit_interval()`; `UcConstraint { row, terms, sense, rhs }` with `UcConstraint::new(row, terms, sense, rhs)`, `equal(row, terms, rhs)`, `leq(row, terms, rhs)` and `geq(row, terms, rhs)`; `ThermalUnitInfo`, `HydroUnitInfo` and `ThermalUnitExclusiveInfo` are removed, and the five builders above take `unit_count: usize` in their place (`UcRowRef::unit` and the index of a `UcVarRef` count units from 0 up to `unit_count`, in the order of `Indexing::thermal_unit_entries` or `hydro_unit_entries`); the four other info structs lose `plant_name`, `unit_name` and `group_name`, and only `ThermalUnitTrajectoryInfo`, which still borrows the trajectory slices, keeps its lifetime parameter. A commitment domain of `CommitmentDomain::Inactive` returns an empty `Vec` from the four variable builders by a total `match`, with no `unreachable!`. A name comes from `labdessem_model::lazy_names::{column_name, row_name}`
  - No run changes: the variables, the rows, their order, bounds, terms, senses and right-hand sides are identical (golden comparison without recapture, `v0_oficial` with UCT on and `r77_uch1` with UCH on included), and `every_family_has_a_pinned_name` passes unchanged; the allocation-ceiling case has no unit commitment, so its count stays at 86956 blocks
  - To migrate, drop the name argument of `UcVariable::binary/fixed/unit_interval` and `UcConstraint::new/equal/leq/geq`, drop `name` from `UcVariable` and `UcConstraint` literals, pass the number of units (`indexing.thermal_unit_entries.len()` or `indexing.hydro_unit_entries.len()`) to the five builders in place of a `ThermalUnitInfo`, `HydroUnitInfo` or `ThermalUnitExclusiveInfo` slice, drop `plant_name`, `unit_name` and `group_name` from the four other info literals, and read a name with `column_name` or `row_name` instead of the removed field
- `labdessem-solver` uses the `highs` crate 2.0.0 directly instead of `good_lp` 1.15.0, and HiGHS stays 1.11.0 (`highs-sys` 1.12.1)
  - `HighsSolver` keeps its name, its export and the `SolverInterface`, and the next entry describes how it holds the problem; `fnv` 1.0.7 becomes a direct dependency of the crate and `good_lp` leaves `Cargo.lock`
  - No run changes: every result file and objective is bit-identical (golden comparison without recapture), because the problem reaches HiGHS in the same form (column and row order, signed zeros, `>=` rows stored as `-expr <= -rhs`, status mapping and objective summation order)
  - On the allocation-ceiling run, the heap blocks drop from 86956 to 29023
- `HighsSolver` keeps one resident HiGHS instance for its whole life, instead of rebuilding the HiGHS problem on every `solve`
  - `load_model` passes the whole LP to the instance once, which drops the basis of the previous model, so the next `solve` starts cold. `set_row_bounds`, `set_col_bounds` and `add_rows` are applied to that instance, and a `solve` after one of them continues from the basis HiGHS kept. A basis passed to `solve` is ignored; the `# Resident model` section of the `HighsSolver` docs has the whole contract
  - No run changes: every result file and objective is bit-identical (golden comparison without recapture)
- The LP flow-cut loop of `labdessem-simulation` appends the cuts it finds to the resident HiGHS model and re-solves from the basis HiGHS kept, instead of rebuilding the model, the `LpTemplate` and the HiGHS problem on every iteration
  - Before: each iteration of the loop built the stage model with every accumulated cut, converted all of it to an `LpTemplate` and loaded it cold
  - Now: from the second iteration on, with the network on, the loop keeps the stage model, converts only the rows of the cuts found by the previous iteration (`labdessem_solver::conversion::rows_to_row_batch`), makes one `add_rows` call and solves with the basis in place. The first iteration and the solve that follows a relaxed (slack) solve stay cold, and a warm solve that comes back infeasible or unbounded goes on to the relaxed solve as before. LP-CALC-CMO, the MILP and LP-FIXED stay cold, so every dual that feeds a price is still taken from a cold solve
  - With EngMax off no run changes: every result file and objective is bit-identical (golden comparison without recapture, 11 variants; with EngMax on, see the BREAKING entry below). A warm solve may stop at a different optimal vertex than a cold one, so the loop's own duals can differ from a cold run's; the objective of the last iteration matches a cold solve with the same cuts to 1e-9 relative, and two runs on fresh solvers give the same bits
  - On the allocation-ceiling run, the heap blocks drop from 13731 to 10740. The wall time of the synthetic case and of `examples/24Barras` did not change beyond run-to-run noise (five runs each, ranges overlap)
  - `labdessem_solver::conversion::rows_to_row_batch(model, rows, out)` is new and fills a `RowBatch` from a range of the rows of a `Model`; the rows keep the encoding of `model_to_lp_template` and their terms are sorted by column
- **BREAKING**: with max swallowing (EngMax) on, the LP flow-cut loop solves from the resident model, so the objective of its second and later iterations can move in the last bits
  - Before: with EngMax on, each iteration of the loop built the stage model with every accumulated cut, converted all of it to an `LpTemplate` and loaded it cold
  - Now: with the network on and EngMax on, the loop loads the model once. Each later iteration sets the right-hand side of the max swallowing rows to the bounds the previous solve left in the EngMax state (one `set_row_bounds` call, the only writer of those right-hand sides once the model is built), appends the rows of the new cuts and solves from the basis HiGHS kept. The fallbacks of the previous entry are unchanged, the max swallowing diagnosis still builds its own model without the max swallowing rows and solves it cold, and LP-CALC-CMO, the MILP and LP-FIXED stay cold, so every dual that feeds a price comes from a cold solve
  - The published CSV outputs are byte-identical. Only the per-iteration objective of LP #02 and later in runs with EngMax on moves, by a few ulp: on the `v2_laco_de_cortes` golden, LP #02 goes from 6101461.922874679 to 6101461.922874675 and LP #03 from 6211105.360513729 to 6211105.360513725 (4 ulp each, about 6e-16 relative); the objective of LP #01, the MILP, LP-FIXED and LP-CALC-CMO and the 10 other golden variants do not change
  - A warm solve may stop at a different optimal vertex than a cold one. With a bound that binds, the objective of the last iteration matches a cold solve with the same cuts and bounds to 1e-9 relative, and two runs on fresh solvers give the same bits
  - On `examples/24Barras` (EngMax on) the wall time did not change beyond run-to-run noise (five runs each, ranges overlap); the allocation-ceiling case runs with EngMax off and its count is unchanged
  - To migrate, compare the per-iteration objectives of an EngMax run with a tolerance (1e-9 relative) instead of bit for bit, and recapture a golden of a run with EngMax on
- **BREAKING**: `labdessem_network::build_flow_cut_terms` writes the terms to a caller-owned buffer
  - Before: `build_flow_cut_terms(dc_network, branch_idx, input)` returned a new `Vec<NetworkTerm<K>>`
  - Now: a fourth argument `out: &mut Vec<NetworkTerm<K>>` is cleared and filled with the same terms in the same order, and the function returns nothing. It allocates nothing when `out` has room for `input.entry_count()` terms
  - To migrate, pass `&mut Vec::new()`, or one buffer reused across calls
- A run reserves the solver and flow-cut loop buffers once, from the largest model it can build, and makes fewer heap allocations (45545 blocks instead of 70362 on the synthetic case of `docs/perf/e4-results.md`). The peak of the Rust heap rises on that case from 59.2 MB to 92.3 MB and the resident set of the process by 2.5 %; every result is bit-identical (golden comparison without recapture)
- **BREAKING**: `HighsSolver::solve` returns an error instead of panicking when HiGHS rejects the run, and `SolverError` has a new variant, `ThreadCountConflict { requested: u32 }`
  - Before: `solve` panicked with `HiGHS error: invalid problem` inside the `highs` crate on any error status of `Highs_run`
  - Now: a thread-count conflict returns `SolverError::ThreadCountConflict { requested }`, where `requested` is `HighsProfile::threads`, and its text is `HiGHS already runs with another thread count on this OS thread, so it cannot use 3; keep one count per OS thread`. HiGHS fixes its thread pool on the first solve of each OS thread, and a later solve on that thread with another `threads` in the `HighsProfile` is rejected; `labdessem run` does not meet it, because it solves on one thread with one count. HiGHS answers a failed run with a bare error status and the pool size cannot be read, so after a failed run `HighsSolver` runs an empty model with the same count on that OS thread, which fails exactly when the pool has another size. A solve that succeeds makes no extra call
  - Any other error status of `Highs_run` returns `InternalError { message: "Highs_run returned status -1", error_code: Some(-1) }`, and so does a count above `i32::MAX`. A count that the system cannot start that many threads for still aborts the process inside HiGHS. The docs of `HighsProfile::threads` and of the solver threads in `ARCHITECTURE.md` say which error each case returns
  - `cadeia_erro` of `execucao.partial` holds the text of the conflict when that is the cause
  - The solver stays usable: the model and the patches stay loaded, and a `solve` with the thread count of the pool succeeds again. The rejected `solve` counts in `failure_count` and in `total_solve_time_seconds`, and it returns before the status and the solution are read, so the results of the previous solve are not returned as new ones
  - To migrate, add a `SolverError::ThreadCountConflict { .. }` arm to exhaustive matches on `SolverError`; to avoid the error, keep one `threads` per OS thread, or solve on another OS thread
  - No run changes: every result file and objective is bit-identical (golden comparison without recapture), and the allocation ceiling is the same
- **BREAKING**: `HighsSolver::solve` returns an error when HiGHS stops without proving the result, even if it holds a feasible point
  - Before: a run that stopped at a time, iteration, solution or memory limit, at an interrupt, or at an objective bound or target, returned `Ok` with the feasible point as if it were optimal, and the status `Unknown` returned `InternalError`. `SolverError::TimeLimitExceeded`, `IterationLimit` and `NumericalDifficulty` existed and nothing built them
  - Now: `Optimal` is the only status that returns `Ok`, and it still needs a feasible primal point. `ReachedTimeLimit` returns `TimeLimitExceeded { elapsed_seconds }`, `ReachedIterationLimit` returns `IterationLimit { iterations }` with the simplex iteration count read from HiGHS (read for that status only), and `Unknown`, the status HiGHS ends with when it stops without proving the result (for example a stalled basis search or an interior-point run with no progress), returns `NumericalDifficulty { message }`. `Infeasible` and `UnboundedOrInfeasible` still return `Infeasible`, and `Unbounded` returns `Unbounded`
  - Every other status returns `InternalError` with the status name in the message: the objective bound and target, the solution, interrupt and memory limits, and `NotSet`, `LoadError`, `ModelError`, `PresolveError`, `SolveError`, `PostsolveError` and `ModelEmpty`. A status that a later `highs` crate adds returns the same, with its own name, instead of one shared `Unknown` text
  - `NumericalDifficulty` is documented as HiGHS ending without a proof of the result; there is no retry before it
  - The failed solve counts in `failure_count` and in `total_solve_time_seconds`, and `HighsSolver` passes no limit to HiGHS, so no run reaches a limit status today
  - To migrate, handle `TimeLimitExceeded`, `IterationLimit` and `NumericalDifficulty` where `solve` errors are matched; no variant is added, so exhaustive matches on `SolverError` still compile
  - No run changes: every result file and objective is bit-identical (golden comparison without recapture), and the allocation ceiling is the same
- **BREAKING**: `SimulationError::Solver` carries the stage and the iteration of the solve that failed, and `From<SolverError> for SimulationError` is removed
  - Before: `SimulationError::Solver(SolverError)` held only the solver error and printed its text, so a run that failed printed `Error: LP is infeasible` without saying which of the models of the run it was; `From<SolverError>` let a `?` build the variant from any `SolverError`
  - Now: `SimulationError::Solver { stage: IterationStage, iteration: usize, source: SolverError }`, printed as `<stage> #<nn>: <error>`, for example `LP-CALC-CMO #01: LP is infeasible`, with the same `<stage> #<nn>` as the `Process` block and `MaxSwallowingInfeasible`. `source()` still returns the `SolverError`. The error of `model_to_lp_template` carries the stage too, because the model is that of the solve. A failure to create the solver is still `IterativeProcess("Failed to create solver: ..")`, because it happens before the first stage
  - The `Error: ...` line of `labdessem run` and the first item of `cadeia_erro` in `execucao.partial` gain the `<stage> #<nn>: ` prefix; the second item is still the text of the `SolverError`
  - No run changes: no result file changes, and a run that finishes does not pass through this error (golden comparison without recapture)
  - To migrate, replace `SimulationError::Solver(error)` by `SimulationError::Solver { source, .. }` in `match`es, and where a `?` converted a `SolverError`, build the variant: `.map_err(|source| SimulationError::Solver { stage, iteration, source })?`
- `HighsSolver` reads the iterations and the reduced costs of a solve from HiGHS, and `SolverStatistics::total_iterations` sums the iterations
  - Before: `SolutionView::iterations` and `SolutionView::reduced_costs` were always 0, and `total_iterations` was never summed, so a reader could not tell zero iterations from a value that was not measured
  - Now: `iterations` is the HiGHS simplex iteration count of that solve (a solve that continues from an optimal basis reports 0, and that 0 is measured; for a MILP it is the total of the branch and bound), `reduced_costs` are the ones HiGHS reports for an LP, and `total_iterations` is the sum of the iterations of the solves that returned `Ok`. A MILP has no reduced costs, so it still publishes zeros there, as it does for the duals. A count that HiGHS cannot give, or a reduced cost buffer of the wrong size, makes the `solve` return `SolverError::InternalError`
  - No run changes: no result file reads these values, and every result file and objective is bit-identical (golden comparison without recapture), and the allocation ceiling is the same
- **BREAKING**: `SolverStatistics` loses the four fields that count no event and `copy_from`, and `failure_count` counts every `solve` that returns `Err`
  - Before: `SolverStatistics` had nine public fields. `retry_count` and `basis_consistency_failures` were always 0, `first_try_successes` was always equal to `success_count`, and `basis_offered` counted the bases passed to a `solve` that ignores them. `failure_count` counted only the solves whose run failed in the solver, so a `solve` that returned `Err` before the run, such as `no model loaded`, was not counted. `copy_from` copied the fields one by one
  - Now: the struct has five fields, `solve_count`, `success_count`, `failure_count`, `total_iterations` and `total_solve_time_seconds`, and only what is read from the solver or measured around a call is a field. `failure_count` counts every `solve` that returns `Err`, also one refused before the solver runs (no model loaded, a range or free row, a `threads` that does not fit the HiGHS int option), so `solve_count == success_count + failure_count` after every `solve`. `total_solve_time_seconds` still adds the time of a solve that failed in the solver run, and nothing for one refused before it
  - The error that `solve` returns does not change, and `HighsSolver::solve` still ignores the basis it is given; the docs of `HighsSolver` and of `solve` say so and no longer name a counter for it
  - No run changes: no production code reads `SolverStatistics`, and every result file and objective is bit-identical (golden comparison without recapture), and the allocation ceiling is the same
  - To migrate, read `success_count` where `first_try_successes` was read and delete the reads of `retry_count`, `basis_offered` and `basis_consistency_failures`; an implementer of `SolverInterface` that measures those events keeps the counters in its own backend; replace `stats.copy_from(&other)` with `stats.clone_from(&other)`
- **BREAKING**: `SolverInterface::get_basis` returns `Result<(), SolverError>`, and `HighsSolver::get_basis` reads the basis `HiGHS` holds
  - Before: `get_basis(&mut self, out: &mut Basis)` returned `()`, and `HighsSolver` filled `out` with every column `Lower` and every row `Basic`, whatever the last solve had found, so a caller that kept the result as a warm start began from a point that was not the basis of the solve, with no warning
  - Now: `get_basis` returns `Result<(), SolverError>`. `HighsSolver` returns the status `HiGHS` gives each column and each row of the last LP, and resizes `out` only then. With no basis it returns `SolverError::InternalError` (`no valid basis: the last solve must be an LP, and the model unchanged since`) and leaves `out` as it was: before the first solve, after a MILP, and after a change of bounds or rows that was not solved yet. With no model loaded it returns `no model loaded`, and a status code outside 0 to 4 is an `InternalError` with the code
  - The status of a row is the one of the model `HiGHS` holds: `HighsSolver` hands a `>=` row over as `-expr <= -rhs`, so `Lower` and `Upper` appear swapped on it
  - `HighsSolver::solve` still ignores the basis it is given, and no production code calls `get_basis`, so no run changes: every result file and objective is bit-identical (golden comparison without recapture), and the allocation ceiling is the same
  - To migrate, handle the returned `Result` (`solver.get_basis(&mut basis)?`); an implementer of `SolverInterface` changes the return type and returns `Ok(())`, or the error when it has no basis to give
- **BREAKING**: `ColumnOffsets` (`labdessem_core::ColumnOffsets` and the `labdessem_core::offsets` module) and `Indexing::compute_column_offsets` are removed, `labdessem_model::indexing` no longer re-exports `ColumnOffsets`, and `Indexing` loses five fields that nothing reads any more
  - Before: in v0.13.0 `ColumnOffsets` held 17 `usize` fields, the first column of each of the 16 variable families and the total, and `Indexing::compute_column_offsets(horizon)` summed the family sizes by hand from the system counts, a second account of the column order next to the `ColumnLayout` of the model. It gave both slack families the same start, the end of the other columns, because their size is not known from the system counts. `Indexing` had the fields `renewable_plants`, `pumping_plants`, `future_cost_enabled`, `thermal_unit_commitment_enabled` and `hydro_unit_commitment_enabled`, copies of counts and flags of `System`, which `compute_column_offsets` read, and the old `SolutionAccessor::new` read `renewable_plants` and `pumping_plants`
  - Now: neither exists, the five `Indexing` fields are removed (`thermal_units`, `hydro_units`, `buses`, `submarkets` and the entry lists stay), and `ColumnLayout` is the only account of the column order. `column_layout_ranges_follow_family_order` checks it against the model that was built. No code called them any more, so no run changes
  - To migrate, build `ColumnLayout::from_variables(&model.variables)` and read `range(family).start` for the first column of a family and `num_cols()` for the total; read the five removed `Indexing` values from `System` (`renewable_plants.len()`, `pumping_plants.len()`, `future_cost_enabled`, `thermal_unit_commitment_enabled`, `hydro_unit_commitment_enabled`)

## [0.13.0] - 2026-11-27

### Added
- Model audit report `docs/auditoria/2026-11-05-auditoria-modelo.md` (in Portuguese); the audit ids cited below (`FP-xx`, `HI-xx`, `EM-xx`, `NU-xx`) are its findings
- FPHA decision records ADR-025 to ADR-034 in `docs/auditoria/fpha-decisions/`, and the FPHA baseline and post-fix evidence in `docs/auditoria/fpha-baseline-reproduction.md`

### Changed
- **BREAKING**: The `labdessem-fpha` crate is removed
  - Before: the FPHA fit, the plant geometry and the max swallowing formula were the public API of the crate `labdessem-fpha`, which built the vendored qhull
  - Now the fit is `labdessem_model::production`, the shared geometry is `labdessem_model::hydro_geometry` and the formula is `labdessem_model::swallowing`; the qhull binding is crate-private (`labdessem_model::hull` is `pub(crate)`); no run changes: every result file and objective is bit-identical (golden capture `994158e`), and only the stderr texts named in the entries below change
  - Now `labdessem-model` compiles the vendored qhull C sources (`links = "qhull_r"`); building it needs a C compiler and the `qhull` submodule at `crates/labdessem-model/vendor/qhull`, which `git submodule update --init --recursive` fills
  - To migrate the fit, replace `labdessem_fpha::<name>` with `labdessem_model::production::<name>` for `FitPlantParams`, `FittingBounds`, `FphaFitDeviation`, `FphaFittingError`, `FphaPlantConfig`, `FphaPlantResult`, `GridParams`, `PlaneReductionConfig`, `ProductionFunction`, `RawPlane`, `build_grid`, `compute_alpha_fpha`, `fit_gamma_s_for_planes`, `fit_hull_planes`, `fit_plant` and `reduce_planes`, and replace `labdessem_fpha::config::<name>` with `labdessem_model::production::<name>` for `VolumeWindow`, `DEFAULT_MAX_PLANES`, `DEFAULT_VOLUME_POINTS`, `DEFAULT_FLOW_POINTS` and `DEFAULT_ANGLE_TOLERANCE_DEG`
  - To migrate the plant geometry, replace `labdessem_fpha::<name>` with `labdessem_model::hydro_geometry::<name>` for `ForebayTable`, `VhaRow` and `TailraceModel`
  - To migrate the max swallowing formula, replace `labdessem_fpha::calculate_max_swallowing` with `labdessem_model::swallowing::calculate_max_swallowing`
  - To migrate, stop calling `labdessem_fpha::<name>` for `build_cloud`, `compute_fit_deviation`, `is_origin_plane`, `resolve_fitting_bounds`, `resolve_s_max`, `scale_plane_affine`, `scale_planes` and `validate_fitted_planes` (no longer public: they are crate-internal in `labdessem_model::production` and `fit_plant` uses them) and for the qhull binding `convex_hull_3d`, `Hyperplane3d` and `HullError` (no longer public: private to `labdessem-model`)
  - To migrate, remove the uses of the names that are removed without replacement (RD-15; ADR-034 for `PlaneReductionConfig::Distance`): `FphaMode`, `fit_plants`, `envelope_max`, `FphaDeviationPoint`, `collect_fit_deviation_points`, `forebay_from_vha` and `tailrace_from_data` (module `from_io`), `TailraceSource` (see the `TailraceSource` entry below), `TailraceModel::Constant`, `VhaRow::area_km2`, the `ProductionFunction` methods `net_head`, `with_max_generation_mw`, `max_generation_mw`, `hydro_name` and `forebay`, the `fitting::rng` module and the `fpha_fit` example
  - To migrate `ProductionFunction::new`, pass `(forebay: ForebayTable, tailrace: TailraceModel, hydraulic_losses_m: f64, efficiency: f64, max_turbined_m3s: f64, max_generation_mw: f64)`; it used to take a `TailraceSource`, two `Option<f64>` (loss and efficiency, defaulting to 0 m and 1.0) and a trailing `hydro_name: String`, and it now applies no default
  - To migrate the changed shapes of the fit types: `FitPlantParams` and `FphaPlantResult` have `id: HydroPlantId` and `name: String` instead of `codigo: i32` and `nome: String`; `FitPlantParams` has `tailrace: TailraceModel`, `hydraulic_loss_m: f64` and `efficiency: f64` instead of three `Option` fields; `FphaPlantConfig` has no `mode` field and no `Default` (build it with `FphaPlantConfig::computed`); `PlaneReductionConfig` is the struct `PlaneReductionConfig { tolerance_deg }` instead of the enum with `Angle` and `Distance`, and `reduce_planes(planes, config)` no longer takes `pf`, `bounds`, `hydro_id` and `entry_level_bits`; `FphaFitDeviation::exceeds_warn_threshold` is removed
  - To migrate the changed shapes of the geometry and the errors: `ForebayTable::new` returns `labdessem_model::hydro_geometry::GeometryError`, and `FphaFittingError` has the variant `Geometry(GeometryError)` instead of `InsufficientPoints` and `DuplicateVolume` and no longer has `DegenerateProductionCloud`, `PlaneValidationFailed` and `IoError`; `SimulationError::Geometry` holds a `GeometryError` instead of an `FphaFittingError`; `TailraceModel` is the struct `TailraceModel { coefficients }`, so a constant level is `coefficients: vec![level_m]`; `ForebayTable` has no `hydro_name` accessor
  - To migrate an existing clone before pulling this change, run:

    ```bash
    git submodule deinit -f crates/labdessem-fpha/vendor/qhull
    git pull
    git submodule update --init --recursive
    rm -rf "$(git rev-parse --git-path modules/crates/labdessem-fpha)"
    rmdir "$(git rev-parse --git-path modules/crates)"
    ```
  - To migrate an existing clone that already pulled this change, run:

    ```bash
    git submodule update --init --recursive
    git config --remove-section submodule.crates/labdessem-fpha/vendor/qhull
    rm -rf crates/labdessem-fpha/vendor && rmdir crates/labdessem-fpha
    rm -rf "$(git rev-parse --git-path modules/crates/labdessem-fpha)"
    rmdir "$(git rev-parse --git-path modules/crates)"
    ```

    If `rmdir` fails, the directory holds files of your own. Inspect it before deleting it.
- **BREAKING**: Rust identifiers say max swallowing instead of EngMax
  - Before: the Rust identifiers of the dynamic maximum swallowing constraint were named `EngMax*` and `engmax*`, and the stderr texts said `EngMax`
  - Now the identifiers say `MaxSwallowing*` and `max_swallowing*`: `EngMaxBounds` -> `MaxSwallowingBounds` in `labdessem-core`, with its module `engmax_bounds` -> `max_swallowing_bounds`; `ConstraintSet::engmax` -> `ConstraintSet::max_swallowing`; `extend_with_engmax` -> `extend_with_max_swallowing`; `ModelError::MissingEngMaxBound` -> `ModelError::MissingMaxSwallowingBound`; `build_engmax_constraints` -> `build_max_swallowing_constraints`; `StudyConfig::engmax` -> `StudyConfig::max_swallowing`, with the serde key still `EngMax`; `EngMaxDiagnostic` -> `MaxSwallowingDiagnostic`; `EngMaxOutcome` -> `MaxSwallowingOutcome`; `IterativeSimulationResult::engmax` -> `IterativeSimulationResult::max_swallowing`; `run_simulation_with_engmax` -> `run_simulation_with_max_swallowing`; `SimulationError::EngMaxInfeasible` -> `SimulationError::MaxSwallowingInfeasible`
  - Now three stderr texts change, old -> new: the Summary line `  EngMax:      <n> plant-periods above the recomputed bound (<k> above a zero bound)` -> `  Swallowing:  <n> plant-periods above the recomputed max swallowing bound (<k> above a zero bound)`; the `EngMax: ` prefix of the `SimulationError` messages -> `max swallowing: `, and the infeasibility message `EngMax: <stage> #<nn> is infeasible with the EngMax rows and feasible without them; the EngMax-free solution exceeds <rows>` -> `max swallowing: <stage> #<nn> is infeasible with the max swallowing rows and feasible without them; the solution without them exceeds <rows>`; `missing EngMax bound for plant <plant> period <period>` -> `missing max swallowing bound for plant <plant> period <period>`
  - Now the same words change in two more places: the `IoError` of `write_hydro_csv` takes the same `missing max swallowing bound for plant <plant> period <period>` text, and the eight `tracing` messages of `labdessem-simulation` say `max swallowing` instead of `EngMax` (the four WARN ones are on stderr by default), for example `EngMax consistency: the final turbining exceeds the recomputed EngMax` -> `max swallowing consistency: the final turbining exceeds the recomputed max swallowing bound` and `Recalculated EngMax bounds` -> `Recalculated max swallowing bounds`
  - The serialized names are unchanged and keep `EngMax`: the `EngMax` key of `study_config.json` and its values, the `engmax[p=<plant>,t=<period>]` LP rows, the `EngMaxHM3` and `EngMaxM3s` columns of `resultado_hidreletricas.csv` with their preamble, and the banner flag that names the config key; no input deck, result file, LP row name or golden key changes
  - To migrate code, rename each identifier of the map above (`EngMax*` -> `MaxSwallowing*`, `engmax*` -> `max_swallowing*`); the `study_config.json` key stays `EngMax`
  - To migrate scripts that parse stderr, match the Summary label `Swallowing:` instead of `EngMax:`, the prefix `max swallowing: ` instead of `EngMax: ` on the simulation error messages, and the new texts above
- **BREAKING**: The io FPHA API is narrowed
  - Before: `labdessem_io::readers::read_vha_geometry`, `read_tailrace`, `VhaPoint`, `VhaGeometryData` and `TailraceData` were public, `read_fpha_config(case_path)` returned `HashMap<u32, FphaPlantConfig>` with the `labdessem_io::readers::FphaPlantConfig` overrides (`num_planes`, `tolerance`, `min_volume_pct`, `max_volume_pct`), and `write_fpha_computed(case_path, &[ComputedFphaRecord])` took `labdessem_io::output::ComputedFphaRecord` rows
  - Now `read_vha_geometry`, `read_tailrace`, `VhaPoint`, `VhaGeometryData` and `TailraceData` are `pub(crate)`, and `labdessem_io::readers::FphaPlantConfig` and `labdessem_io::output::ComputedFphaRecord` are removed
  - Now `read_fpha_config(case_path)` returns `HashMap<HydroPlantId, FphaConfigOverrides>`, where `labdessem_model::production::FphaConfigOverrides` holds the `Option` fields `max_planes`, `tolerance_deg`, `min_volume_fraction` and `max_volume_fraction`
  - Now `write_fpha_computed(case_path, &System, &[FphaPlantResult])` takes the system and the fit results, writes the same CSV as before, and returns an `IoError` without writing the file when a fit names a plant that is not in the system
  - To migrate, call `read_fpha_config` with the new map type (key `HydroPlantId`, value `FphaConfigOverrides`), pass `&System` and the fit results (`&[FphaPlantResult]`) to `write_fpha_computed` instead of building `ComputedFphaRecord` rows, and read the geometry from the `System` (`HydroPlant::volume_level_table` and `tailrace_coefficients`) instead of `read_vha_geometry` and `read_tailrace`
- **BREAKING**: `resultado_fpha_computed.csv`: the gamma columns are now unscaled and the model applies `alpha` once
  - Before: `gamma_0`, `gamma_v` and `gamma_q` were already multiplied by `alpha`, `gamma_s` was not, and the model multiplied all four by `alpha` again
  - Now `gamma_0`, `gamma_v`, `gamma_q` and `gamma_s` hold the unscaled fitted planes, and the model applies `alpha` once to all four coefficients
  - The `max_deviation_mw`, `mean_deviation_mw` and `rms_deviation_mw` columns describe `alpha` x plane against the FPH on the fit grid
  - Column names, positions and number format are unchanged
  - Copying the rows into `OPER_FPHA.csv` reproduces the computed run with `USIH = codigo_usina`, `SegFPHA = plane_index + 1`, `Fcorrec = alpha`, `Rhs.mw = gamma_0`, `Varm.mw/hm3 = gamma_v`, `Qtur.mw/m3s = gamma_q` and `Qlat.mw/m3s = gamma_s`
- **BREAKING**: Computed FPHA runs now fail when a hydro plant with generating units cannot be fitted
  - Before: `compute_fpha` printed a `Warning:` and skipped a plant with units whose geometry rows were missing, whose fit parameters were invalid or whose fit failed (every plant, when `CAD/CAD_GEOMETRIA_UHE.csv` was absent), and the plant generated without water
  - Now `compute_fpha` returns `FphaComputeError::PlantsNotFitted` listing every such plant, and the CLI prints `Error: computed FPHA could not be fitted for <n> hydro plant(s) with generating units:` with one `plant <id> (<name>): <reason>` line per plant and exits with code 1 before writing any result
  - Plants without generating units are no longer fitted: they are excluded before any geometry or `inflow_history.parquet` lookup and counted in `plants_skipped`
  - `FphaComputeError::MissingHydro` is unchanged and still fails the run at the first plant missing from `inflow_history.parquet`
- **BREAKING**: Computed FPHA runs now require a tailrace row, `Eficiencia` and `Perda.m` for every hydro plant with generating units
  - Before: a plant without a `CAD/CAD_TAILRACE.csv` row was fitted with a 0 m tailrace level, and an absent or empty `Eficiencia` or `Perda.m` was fitted as efficiency 1.0 and loss 0 m, silently inflating the plant's production function
  - Now `compute_fpha` returns `FphaComputeError::PlantsNotFitted` with `FitFailureReason::MissingInputs` naming every missing input of every affected plant, and the CLI exits with code 1 before writing any result
  - An explicit `Perda.m = 0` stays valid; only an absent column or an empty cell counts as missing
  - Max swallowing is unchanged and keeps its defaults for missing efficiency, loss and tailrace
- **BREAKING**: Precomputed FPHA decks are rejected when `OPER_FPHA.csv` has rows for a hydro plant without generating units
  - Before: a plant without rows in `CAD/CAD_CONJ_UHE.csv` kept its `OPER_FPHA.csv` rows, and the model built FPHA constraints for it with no generation or turbining terms
  - Now the reader fails with `OPER_FPHA.csv has FPHA rows for hydro plant(s) without generating units in CAD_CONJ_UHE.csv: <code> (<name>), ...`, listing every affected plant in ascending code order, and the CLI exits with code 1 before writing any result
  - A plant without generating units and without `OPER_FPHA.csv` rows reads as before; computed mode is unchanged
  - To migrate, delete the `OPER_FPHA.csv` rows of the listed plants or add their generating units to `CAD_CONJ_UHE.csv`
- **BREAKING**: The FPHA geometry readers reject non-finite values and duplicate rows
  - Before: `NaN` and `inf` passed the sign checks of the volume, level and area columns of `CAD/CAD_GEOMETRIA_UHE.csv` and of `tolerance` in `CAD/CAD_FPHA_CONFIG.csv`, `CAD/CAD_TAILRACE.csv` had no value check, a second row for the same plant in `CAD_TAILRACE.csv` or `CAD_FPHA_CONFIG.csv` silently replaced the first, and `CAD_GEOMETRIA_UHE.csv` kept two points of one plant with the same `volume.hm3`
  - Now each reader returns `IoError::InvalidData` with `plant <id> has non-finite <column> <value> at line <n> in <file>`, `plant <id> has duplicate rows at lines <a> and <b> in <file>` or `plant <id> has duplicate volume <v> at lines <a> and <b> in CAD_GEOMETRIA_UHE.csv`; when several plants have a duplicate volume, the error names the lowest plant code
  - `CAD_GEOMETRIA_UHE.csv` and `CAD_TAILRACE.csv` are read for every study, so a bad value fails the study read and the CLI exits with code 1 before writing any result; a bad `CAD_FPHA_CONFIG.csv` fails `compute_fpha`
  - Decks with finite values and one row per plant, such as `examples/24Barras`, read as before
  - To migrate, replace each non-finite cell with a finite value and delete the repeated row or point
- **BREAKING**: Computed FPHA fits with the MM defaults and `CAD/CAD_FPHA_CONFIG.csv` takes effect
  - Before: every computed fit used a 6 x 6 volume-flow grid, and no field of the file changed the fit: `num_planes` was copied into the plane limit, which no production code enforced, and `tolerance`, `min_volume_pct` and `max_volume_pct` were read and dropped
  - Now every computed fit starts from 5 volume points, 5 flow points, at most 10 planes and an angle reduction tolerance of 1.0 degrees, so the planes, `alpha` and `resultado_fpha_computed.csv` of every computed run change, with or without the file
  - A row of `CAD_FPHA_CONFIG.csv` changes only its plant: `num_planes` is a plane limit, `tolerance` the angle tolerance in degrees, and `min_volume_pct` / `max_volume_pct` the fractions of the `[Vmin.hm3, Vmax.hm3]` interval of `CAD_UHE.csv` the fit covers (an absent bound keeps 0 or 1)
  - The plane limit is now enforced: the angle reduction is repeated with a doubled tolerance, always from the original plane set and at most 32 times, until the plant has at most `num_planes` planes; when the limit cannot be reached the fit fails with `hydro <name>: cannot reduce to <n> planes (<k> remain after the last tolerance)` and the plant is listed in `PlantsNotFitted`; the fit deviation grows, and `alpha` is fitted on the reduced planes (see the `alpha` entry below)
  - A window outside the geometry table of its plant fails the fit and the plant is listed in `PlantsNotFitted`; a window configured for a plant with a single-point geometry table is ignored and the CLI prints `Warning: plant <id> (<name>) has a single-point table in CAD/CAD_GEOMETRIA_UHE.csv, so min_volume_pct <a> and max_volume_pct <b> in CAD/CAD_FPHA_CONFIG.csv are ignored`
  - The `CAD_FPHA_CONFIG.csv` reader now returns `IoError::InvalidData` with `plant <id> has num_planes 0 (must be at least 1) at line <n> in CAD_FPHA_CONFIG.csv` or `plant <id> has min_volume_pct <a> not below max_volume_pct <b> at line <n> in CAD_FPHA_CONFIG.csv` (the latter only when both bounds are given), and `compute_fpha` fails with it
  - To migrate, set `num_planes` to at least 1 and `min_volume_pct` below `max_volume_pct` in each row, raise `num_planes` for a plant whose fit reports that the limit cannot be reached, and set `tolerance` where the previous plane count must be kept
- **BREAKING**: FPHA rows read the period-mean volume instead of the end-of-period volume (audit FP-06, ADR-030)
  - Before: the `hydro_fpha` row of a period carried `alpha * gamma_v` on the end-of-period volume only, while the max swallowing head volume and the Libs form of the row use the period mean
  - Now every `hydro_fpha` row, computed and precomputed, bounds generation by the planes at the period-mean volume `(V[t] + V[t+1]) / 2`: `alpha * gamma_v / 2` sits on each of the volume slots `t` and `t + 1`, and in the first period (`t=1`), where slot 0 is the fixed initial volume, the row has no slot-0 term and `alpha * gamma_v / 2 * VolInic` moves to the right-hand side
  - Row names, sense and row count are unchanged, and the plants with `gamma_v` 0 (ITUTINGA and FUNIL-GRANDE in `examples/24Barras`) are unaffected
  - `Varm.mw/hm3` of a precomputed `OPER_FPHA.csv` is now a coefficient on the period-mean volume; the columns of `resultado_fpha_computed.csv` and the fit are unchanged
  - `GeracaoMaxPontoMW` follows the period-mean volume; `VolumeHM3` is still the end-of-period volume
  - Measured on `examples/24Barras` before -> after (R$): `O_c` (computed) 2420590.3195 -> 2420558.7522, `O_alpha` (precomputed, `Fcorrec = alpha`) 2420591.0652 -> 2420559.4979, `O_one` (precomputed, `Fcorrec = 1`) 2374998.0326 -> 2374967.2890; the release `FPHA: computed` run `Objective:` 2420590.3195 -> 2420558.7522
  - Maximum static envelope difference `|E(V_mean) - E(V_end)|` along the solved trajectory, before -> after: CAMARGOS 0, ITUTINGA 0, FUNIL-GRANDE 0, FURNAS 0.011043 -> 0.011038 MW (period 9); the maximum change of `GeracaoMaxPontoMW` between the two runs is 0.011084 MW (FURNAS, period 9) and 0 for the other plants
- **BREAKING**: `TailraceSource` is removed
  - Before: `labdessem_fpha::TailraceSource` was a public enum with the variants `Entity(Option<TailraceModel>)` and `Families`; `Families` was documented as a placeholder for backwater coupling, no code constructed it and it evaluated to a 0 m tailrace level
  - Now the tailrace of a production function is the mandatory polynomial `labdessem_model::hydro_geometry::TailraceModel`; no run changes (computed planes, alpha and objectives are bit-identical); tailrace families stay unmodelled (ADR-032 (a); backwater, piecewise ranges and drowning are documented as limitations)
  - To migrate, pass the `TailraceModel` itself where a `TailraceSource::Entity` held `Some(model)`
- **BREAKING**: Computed FPHA fits `alpha` on 30 evaluation points of the final reduced planes (audit B5, ADR-033)
  - Before: `alpha` was fitted on the fit-grid nodes over the raw hull planes, before the gamma_S secant and the plane reduction, and did not depend on `num_planes`
  - Now `alpha` is fitted after the reduction on the planes written to `resultado_fpha_computed.csv`, over 30 evaluation points (6 volume x 5 flow over the fit window and `[0, Q_max]`, 2 x 15 for single-volume plants), so it depends on `num_planes`; the MM default count is 30 and the point distribution is a labdessem choice `[to confirm]`
  - The gamma columns and the plane counts are unchanged; the `alpha` and deviation columns and every computed objective change; the copy rule `Fcorrec = alpha` of precomputed decks is unchanged
  - Measured on `examples/24Barras` before -> after: `alpha` CAMARGOS 0.972834 -> 0.968663, ITUTINGA 1.000000 -> 1.014733, FUNIL-GRANDE 1.000000 -> 1.011552, FURNAS 0.993203 -> 0.989872 (planes 6 / 3 / 3 / 5 before and after); maximum fit deviation of `alpha x planes` (MW) CAMARGOS 2.876295 -> 2.826087, ITUTINGA 0 -> 0.766124, FUNIL-GRANDE 0 -> 2.079277, FURNAS 23.284586 -> 22.245847
  - Objectives (R$): `O_c` (computed) 2420558.7522 -> 2440503.4875, `O_alpha` (precomputed, `Fcorrec = alpha`) 2420559.4979 -> 2440499.3558, `O_one` (precomputed, `Fcorrec = 1`) 2374967.2890 -> 2374967.2890; the release `FPHA: computed` run `Objective:` 2420558.7522 -> 2440503.4875; which plant drives the `O_c` change is `[not measured]`
  - Single-volume plants can get `alpha` above 1 and an envelope above the FPH at the fit-grid nodes: ITUTINGA 1.014733 and FUNIL-GRANDE 1.011552 in `examples/24Barras`
  - The public `labdessem_model::production::compute_alpha_fpha` ignores `n_volume_points` and `n_flow_points` of its bounds and expects the final planes
- **BREAKING**: Public Rust API of the FPHA fit (now `labdessem_model::production`)
  - Before: `FphaPlantConfig::default()` used a 6 x 6 volume-flow grid, `fit_plant` returned `FphaPlantResult::planes` with `gamma_0`, `gamma_v` and `gamma_q` already multiplied by `alpha` and `gamma_s` not, and `FphaFittingError` had no variant for a fit window or an unreachable plane limit
  - Now `FphaFittingError` has the variants `InvalidFitWindow { hydro_name, reason }` and `PlaneLimitUnreachable { hydro_name, max_planes, remaining }`, so an exhaustive `match` must handle them; it is carried by `FitFailureReason::Fitting`
  - Now `FphaPlantConfig` has the public fields `volume_window: production::VolumeWindow` and `window_reference_hm3: Option<(f64, f64)>`, so a struct literal must set them (`FphaPlantConfig::computed` sets the full window); the default grid of a computed fit is 5 x 5 points, from the new constants `production::DEFAULT_VOLUME_POINTS`, `DEFAULT_FLOW_POINTS`, `DEFAULT_MAX_PLANES` and `DEFAULT_ANGLE_TOLERANCE_DEG`
  - Now `fit_plant` returns unscaled `FphaPlantResult::planes` and the fitted `FphaPlantResult::alpha`; the consumer applies `alpha` once to all four coefficients (the model does, as `correction_factor`)
  - To migrate, add the two variants to exhaustive matches, set `volume_window: VolumeWindow::FULL` and `window_reference_hm3: None` in struct literals (or use `FphaPlantConfig::computed`), and apply `alpha` once to all four coefficients wherever the old planes were used directly
- Computed FPHA stderr output follows the model fit results
  - A plant whose VHA table is invalid (empty or with a repeated volume) used to print `plant <id> (<name>): invalid fit parameters: Fitting error: ForebayTable creation failed: <geometry error>` in the `PlantsNotFitted` list; it now prints `plant <id> (<name>): fitting failed: <geometry error>`, where `<geometry error>` is `hydro <name>: insufficient geometry points (<n> < 2)` or `hydro <name>: duplicate volume <v> in geometry table`
  - A plant missing from `inflow_history.parquet` (when the file has rows) used to fail after the `Plant <id> (<name>): fitted <n> planes (α = <alpha>)` lines, and the single-point window `Warning:` lines, of the plants checked before it; now the run fails with the same `hydro <id> (<name>) missing from inflow_history.parquet` message before any such line, because `labdessem_model::production::fit_system` fits every plant before the CLI prints them
- `docs/design/engmax-formulation.md` is renamed `docs/design/max-swallowing-formulation.md`, and `docs/design/fpha-formulation.md` describes the implemented FPHA formulation and its decisions

### Fixed
- `examples/24Barras`: `OPER/OPER_VAZAO.csv` still used the plant codes 1, 2, 4 and 6 after `CAD_UHE.csv` and `CAD_CONJ_UHE.csv` were renumbered 0 to 3, and the hydro reader matches inflows by code only, so the inflow of CAMARGOS went to ITUTINGA and the FUNIL-GRANDE and FURNAS rows were dropped: the model saw 11.65% of the water
  - Only the `Codigo` column changes, and every result of the example changes
  - The reader still accepts an unknown plant code silently (audit HI-01)
- Computed FPHA applied `alpha` twice to `gamma_0`..`gamma_q` and only once to `gamma_s` (audit FP-02, FP-08); the LP now applies `alpha` once to all four coefficients
- A hydro plant with generating units and no fitted FPHA planes was skipped with a warning and generated without water (audit HI-03, FP-01, NU-04); the run now fails naming the plant and the reason
- Computed FPHA silently fitted a plant with a missing tailrace row as a 0 m tailrace level, and a missing `Eficiencia` or `Perda.m` as efficiency 1.0 and loss 0 m, inflating the production function (audit FP-R02); the run now fails naming the plant and every missing input
- Precomputed FPHA rows for a hydro plant without generating units were kept silently and became FPHA constraints with no generation term, hiding an inconsistent deck (audit FP-07); the reader now rejects the deck naming every such plant
- The FPHA geometry readers let `NaN` and infinities through (the sign checks are false for `NaN`), sorted the volume table in an undefined order for `NaN`, and silently kept the last of two rows for the same plant, so a `NaN` water level reached the fit or the net-head model (audit EM-04, FP-R01); the readers now reject the value or the duplicate naming the file, plant, column and line
- `CAD/CAD_FPHA_CONFIG.csv` had no effect on the fit: `num_planes` was copied but never enforced, `tolerance`, `min_volume_pct` and `max_volume_pct` were dropped, and the grid was fixed at 6 x 6 (audit FP-05); each field now changes the fit of its plant and the defaults follow the MM

## [0.12.0] - 2026-11-05

### Added
- `EngMaxOutcome` and `EngMaxDiagnostic` in `labdessem-simulation`, and the EngMax consistency diagnostic
  - `IterativeSimulationResult.engmax` carries the bound used, the bound recomputed from the final solution, and the diagnostic
  - The diagnostic is logged once and echoed as `EngMax:` lines in the CLI Summary on stderr
- `ModelError::MissingEngMaxBound { plant, period }` in `labdessem-model`
- EngMax infeasibility diagnosis: one EngMax-free re-solve, reported as `SimulationError::EngMaxInfeasible` with the exceeded `engmax[p,t]` rows
- `ConstraintOffsetParams::from_system(system, solve_mode)`, which also implements `PartialEq, Eq`
- `TurbineType::from_deck_field`
- CLI log subscriber (`tracing-subscriber`) on stderr: WARN by default, `RUST_LOG` overrides the level

### Changed
- **BREAKING**: `resultado_hidreletricas.csv`: `EngMaxHM3`/`EngMaxM3s` now report the plant bound that built the final LP-CALC-CMO model
  - Before: the CLI recomputed EngMax from the final LP-CALC-CMO solution, unit rows held per-unit values and the `99;99` row their sum
  - Now the columns hold the plant value per MM eq. 9.34, filled only on `99;99` rows and empty on unit rows and when EngMax is off
  - The value is raw and may exceed `TurbinamentoMaxHM3`/`TurbinamentoMaxM3s` on the same row
  - `EngMaxHM3` is summed over the internal periods of the original period, and `EngMaxM3s` is that sum over the original period's duration
  - Column names, positions and number format are unchanged
- **BREAKING**: Public Rust API of the EngMax correction
  - Removed `labdessem_simulation::initialize_engmax_bounds` and `labdessem_simulation::recalculate_engmax_bounds`
  - `EngMaxBounds::get(plant, unit, period)` and `set(plant, unit, period, value)` became `get(plant, period)` and `set(plant, period, value)`
  - `ConstraintSet::extend_with_engmax(.., engmax_bounds, engmax_enabled: bool)` became `extend_with_engmax(.., engmax_bounds) -> Result<(), ModelError>`
  - `build_engmax_constraints(.., engmax_bounds, engmax_enabled) -> Vec<LinearConstraint>` became `build_engmax_constraints(.., engmax_bounds) -> Result<Vec<LinearConstraint>, ModelError>`
  - `write_all_results` and `write_hydro_csv` lost the `engmax_enabled` parameter; `Some(bounds)` enables the EngMax columns
  - `SimulationError` gained `Model(ModelError)`, `PartialEffectiveHead { plant, groups }`, `Geometry(FphaFittingError)` and `EngMaxInfeasible { stage, iteration, rows }`, and `TurbineType` gained `Pelton`; both enums are exhaustive, so external exhaustive matches break
  - `IterativeSimulationResult` gained the public field `engmax: Option<EngMaxOutcome>`, which breaks external struct literals
- EngMax is one plant-level row per plant with units and per period, `engmax[p=<plant>,t=<period>]`, over the sum of unit turbining; `Q_ef` is the sum and `h_ef` the unit-count-weighted mean
- EngMax bounds are recalculated after every solve (LP cut loop, MILP, LP-FIXED, LP-CALC-CMO), with or without network; the first solve uses the initial volume
- The tailrace flow is the previous solve's plant outflow (turbining plus spillage, in m³/s); spillage is always included and lateral influences are not modelled; the first solve uses the plant maximum turbining with no spillage
- Effective head: `Hef.m <= 0` on some but not all units of a plant is an initialization error (`SimulationError::PartialEffectiveHead`); a plant with `Hef.m <= 0` on every unit is inert (EngMax = `Q_ef`); non-positive heads are counted in one summary warning per bound computation; `calculate_max_swallowing` is now pure and no longer logs
- `Turbina` code 3 maps to Pelton (alpha 0.5, inferred from the deck); unknown codes warn once per plant
- The VHA geometry is built once per run; a malformed VHA table with EngMax on is an initialization error (`SimulationError::Geometry`)

### Fixed
- EngMax is no longer capped at `Q_ef` by the net head (c54620f); EngMax now exceeds `Q_ef` when the net head is above `h_ef`
- The head volume now uses the previous solve's period average `(V[t] + V[t+1]) / 2`, fixing an off-by-one that read `volume[t-1]`
- A missing EngMax bound is now an error in the model build, the diagnostic and the CSV writer; before, the row was silently omitted and the CSV writer wrote 0.0

## [0.11.0] - 2026-10-27

### Added
- **Dynamic Maximum Swallowing (EngMax)**: Head-dependent turbining limits for hydro units
  - New `EngMax` flag in `study_config.json` (0 = disabled, 1 = enabled)
  - Net head calculation from VHA geometry table and tailrace polynomial
  - Formula: `Q_max = Q_ef × (h_l / h_ef)^α` where α = 0.5 (Francis) or 0.2 (Kaplan)
  - Inter-stage recalculation using reservoir volumes from optimization solution
  - New geometry input files: `CAD_GEOMETRIA_UHE.csv` and `CAD_TAILRACE.csv`
  - EngMax columns in `resultado_hidreletricas.csv`: `EngMaxHM3`, `EngMaxM3s`
  - Fallback to effective head when geometry data is unavailable
- New `calculate_max_swallowing()` function in `labdessem-fpha`
- New `EngMaxBounds` storage in `labdessem-core`
- New `engmax.rs` module in `labdessem-simulation` for bounds initialization and recalculation
- Design document: `docs/design/engmax-formulation.md`

### Changed
- `HydroPlant` struct now includes `volume_level_table` and `tailrace_coefficients` fields
- Hydro reader loads geometry data from optional CSV files
- Simulation orchestrator recalculates EngMax bounds after each major solve stage
- Model constraints include EngMax when enabled via `extend_with_engmax()`

## [0.10.0] - 2026-10-23

### Added
- **New crate `labdessem-fpha`**: FPHA (Função de Produção Hidrelétrica Aproximada) fitting pipeline
  - Computes hyperplanes from VHA geometry using Qhull convex hull
  - Pipeline stages: hull fitting → α correction → γₛ secant → plane reduction → deviation metrics
  - Supports run-of-river plants with single-point VHA tables
  - New `fpha_fit` example binary for standalone fitting
- **New crate `labdessem-network`**: DC network flow computation extracted from simulation
  - PTDF matrix computation and incidence matrices
  - Flow cut constraint generation
  - CMB/CMO dual extraction algorithms
  - Linear algebra module for matrix operations
- **New crate `labdessem-uc`**: Solver-agnostic unit commitment formulation
  - Thermal UC: commitment, startup, shutdown variables and constraints
  - Hydro UC: commitment variables and channeling constraints
  - Extracted from `labdessem-model` for better modularity
- **FPHA computed mode** (`FPHA = "computed"`): compute FPHA hyperplanes at runtime
  - Reads `CAD/CAD_GEOMETRIA_UHE.csv` (VHA geometry table)
  - Reads `CAD/CAD_FPHA_CONFIG.csv` (optional fitting parameters per plant)
  - Writes `resultado_fpha_computed.csv` with fitted hyperplanes
- **New example case `caso_sin_computed`**: Full SIN case for FPHA computed mode testing
- **I/O orchestrator**: centralized output writing in `labdessem-io`

### Changed
- **I/O centralization**: migrated all CSV writers from `labdessem-simulation` to `labdessem-io`
  - Hydro, thermal, renewable, pumping, network, and infeasibility writers
  - Unified FPHA I/O with column aliases and deviation columns
- **Simulation refactoring**: decomposed monolithic `stages.rs` into `stages/` module
  - `common.rs`, `helpers.rs`, `orchestration.rs`, `solve.rs`
- Network flow logic migrated to `labdessem-network` crate
- Legacy network code removed from `labdessem-simulation`

### Fixed
- FPHA computed mode loading and unit conversion
- Run-of-river plant handling in FPHA fitting

## [0.9.0] - 2026-10-19

### Added
- **Nodal Marginal Cost (CMB)**: Compute bus-level marginal costs when network is enabled
  - CMB formula: `λ_DS + Σ(PTDF × λ_L)` using demand balance dual and flow constraint duals
  - New `compute_cmb_per_bus()` function in `labdessem-simulation`
  - New `resultado_cmobar.csv` output with columns: Periodo, CodigoBarra, NomeBarra, Submercado, CMB
- **Submarket Marginal Operating Cost (CMO)**: Demand-weighted average of CMBs per submarket
  - CMO formula: `Σ(CMB × demand) / Σ(demand)` for buses in each submarket
  - New `compute_cmo_from_cmb()` function
  - Added CMO column to `resultado_cmosist.csv` alongside existing PiDemanda
- **Flow dual extraction infrastructure**:
  - `FlowCutMapping` struct to track flow constraint row indices
  - `extract_flow_duals()` function for extracting `λ_L` from LP solution
  - Flow cut naming functions in `labdessem-model`
- **Documentation**: New `docs/design/cmb-cmo-formulation.md` with mathematical formulation

### Changed
- `IterativeSimulationResult` now includes `cmb_records`, `cmo_values`, and `flow_cut_mapping` fields
- `write_cmosist_csv()` accepts optional CMO values parameter
- When `rede=0`: CMO equals PiDemanda, no CMB computation
- When `rede=1`: Full CMB/CMO computation with network congestion component

## [0.8.0] - 2026-10-19

### Removed
- **BREAKING**: Removed deficit variable and `deficit_cost_per_mwh` field from the model
  - Demand balance constraints are now strict equalities: supply must exactly meet demand
  - If the system cannot meet demand, the optimization problem becomes infeasible (no load shedding)
  - Removed `deficit` field from `Variables` struct
  - Removed `deficit` offset from `ColumnOffsets` struct
  - Removed deficit cost loop from `Objective::for_system`
  - Removed deficit term from demand balance constraint
  - Removed `deficit_name()` function from `names.rs`
  - Removed `deficit_cost_per_mwh` field from `Submarket` entity
  - Removed `CustoDeficit` column from `OPER_SBM.csv` format
  - Removed `deficit()` method from `SolutionAccessor`

## [0.7.1] - 2026-10-19

### Fixed
- Fixed hydro volume offset calculation: use `(horizon + 1)` instead of `horizon` for volume variables that exist from t=0 to t=horizon
- Fixed conditional variable allocation in `Indexing`: future_cost, thermal commitment, and hydro commitment offsets now correctly account for disabled features (FCF=0, UCT=0, UCH=0)
- Fixed dual extraction in LP-CALC-CMO: commitment variables now use `Continuous` domain with fixed values instead of `Binary`, allowing proper LP dual extraction
- Fixed case-sensitive infeasibility detection in HiGHS backend: error messages are now compared case-insensitively ("Infeasible" vs "infeasible")

### Added
- Regression test `column_offsets_match_variable_counts` to verify offset consistency with actual variable counts
- Flags `future_cost_enabled`, `thermal_unit_commitment_enabled`, `hydro_unit_commitment_enabled` to `Indexing` struct

## [0.7.0] - 2026-10-19

### Changed
- **BREAKING**: Refactored `labdessem-solver` with clean trait-based architecture
- New `Solver` trait with `SolverBackend` abstraction for multiple solver support
- Extracted core types (`SparseColumn`, `SparseRow`, `Bound`, `Objective`) to dedicated modules
- New `SolutionAccessor` for unified access to primal/dual values
- HiGHS backend implementation with proper separation of concerns
- `Indexing` now includes `ColumnOffsets` and `ConstraintOffsets` for direct solution access
- Removed legacy solver functions from `labdessem-simulation`

### Added
- Integration tests for solver interface (`solve_simple_bounded_lp`, `statistics_accumulate_across_solves`)
- `SolverStatistics` for tracking solve time and iteration counts
- `BasisStatus` enum for LP basis information
- `SolverError` with structured error variants

## [0.6.3] - 2026-10-15

### Fixed
- Fixed period index calculation in `injections_by_period` that caused iterative network cut loop (`opcao_execucao=1`) to stall with error "LP flow-cut loop stalled because the same network violations persisted without generating new cuts"
- Flow calculations now correctly use generation values after the first LP iteration

## [0.6.2] - 2026-10-15

### Fixed
- Mode 1 now correctly skips LP-FIXED loop when MILP has no flow violations
- All output results now come from LP-CALC-CMO stage for economic consistency

### Changed
- Removed `final_summary` from `IterativeSimulationResult` (internal API change)
- Mode 1 without network no longer runs unnecessary LP-FIXED stage

## [0.6.1] - 2026-10-15

### Fixed
- Mode 2 (Single MILP) now includes LP-CALC-CMO stage for valid dual extraction
- Mode 1 LP-CALC-CMO now uses all flow constraints instead of only accumulated cuts

## [0.6.0] - 2026-10-14

### Added
- JSON Schema for `study_config.json` with IDE autocompletion support
- `test_support` module in `labdessem-core` for reusable test fixtures
- Design documentation in `docs/design/` covering architecture decisions
- Workspace-wide lints configuration with clippy pedantic rules

### Changed
- **BREAKING**: CLI now uses subcommand pattern: `labdessem run [CASE_DIR]`
- **BREAKING**: `study_config.json` must be placed inside each case directory
- **BREAKING**: Removed `case_path` field from `study_config.json`
- Binary is now named `labdessem` (configured via `[[bin]]` in Cargo.toml)
- CLI defaults to current directory when case path is omitted
- Refactored `system/mod.rs` from 861 to 31 lines (index-only pattern)
- Refactored `constraints/mod.rs` from 253 to 39 lines (index-only pattern)
- Major architecture improvements: modularized readers, writers, constraints
- Extracted `StudyHorizon` and `OperationalLimit` to dedicated modules

### Removed
- `labdessem-common` crate (was unused)
- `case_path` configuration field

### Fixed
- Improved error message when configuration file is missing
- Resolved all clippy warnings (72 → 0)

## [0.5.0] - 2026-10-13

### Added
- Future cost function (FCF) support with Benders cuts read from binary file
- `FCF` flag in study configuration to enable future cost constraints
- `future_cost` variable and `future_cost_cut` constraints in the model
- `resultado_fcf_eco.csv` output with cut coefficients per hydro plant
- Project logo and branding assets
- Centralized workspace versioning in `Cargo.toml`

### Changed
- Updated README with current model scope, execution modes, and outputs
- Refined website layout and landing page experience
- Updated example cases with new input datasets

## [0.4.0] - 2026-04-30

### Added
- `FPHA` execution flag to switch between hydro generation formulations
- Productivity-based hydro generation (`FPHA=0`) as alternative to FPHA cuts

### Removed
- Hydro ramp trajectories (startup/shutdown)
- Hydro startup and shutdown costs
- Hydro minimum up/down time logic

### Changed
- Simplified hydro unit commitment to on/off status only

## [0.3.0] - 2026-04-24

### Added
- Variable-duration periods with internal half-hour discretization
- Pumping plants (elevatórias) with electrical consumption and hydraulic balance
- Generic renewable plants with unified output file
- LP-CALC-CMO stage for marginal cost extraction
- Execution mode control via `opcao_execucao` flag
- Hydro water withdrawals for consumptive uses
- Hydro diversion flows between plants
- FPHA (linearized hydro production function) constraints
- Unit commitment flags (`UCT`, `UCH`) in study configuration
- Thermal ramp input file (`CAD_RAMPAS_TERMICAS.csv`)
- SIN case without network (`caso_sin_sem_rede`)
- Documentation website with methodology and architecture pages

### Changed
- Expanded hydro units with group-level structure
- Improved iterative process reporting
- Updated study cases for new features

## [0.2.0] - 2026-04-09

### Added
- Documentation site assets
- README with project details

### Changed
- PTDF computation now uses explicit network matrix construction
- Updated thermal input format with new columns
- Revised study configuration schema

### Fixed
- Period duration now uses `f64` for fractional hours

## [0.1.0] - 2026-04-07

### Added
- Initial release with core hydrothermal dispatch model
- Thermal unit commitment with startup/shutdown trajectories
- Minimum up/down time constraints for thermal units
- Hydro scheduling with cascade topology
- Submarket demand balance with deficit variables
- Directed interchange limits between submarkets
- DC network flow with iterative cut addition
- Two execution strategies: iterative (LP→MILP→LP-FIXED) and single MILP
- Operational limit constraints with slack variables
- CSV output files for all result categories
- 7-crate workspace architecture:
  - `labdessem-cli`: command-line interface
  - `labdessem-core`: domain entities and validation
  - `labdessem-io`: CSV/JSON input parsing
  - `labdessem-model`: variables, constraints, objective
  - `labdessem-solver`: HiGHS integration via good_lp
  - `labdessem-simulation`: solve orchestration and output
  - `labdessem-common`: shared utilities
- Example cases: 3Barras, 24Barras

[Unreleased]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.14.0...HEAD
[0.14.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.6.3...v0.7.0
[0.6.3]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.6.2...v0.6.3
[0.6.2]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/carlosribeiro06/labdessem_rust/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/carlosribeiro06/labdessem_rust/releases/tag/v0.1.0
