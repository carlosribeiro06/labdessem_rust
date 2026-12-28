<div align="center">
  <img src="docs/logo.svg" alt="LabDessem Rust logo" width="110">

  <h1>LABDESSEM RUST</h1>

  <p><strong>Open infrastructure for hydrothermal scheduling</strong></p>

  <p>
    A modular Rust workspace for thermal unit commitment, hydro scheduling,
    optional FPHA, renewables, pumping plants, operational limits, and
    network-aware dispatch studies.
  </p>

  <p>
    <a href="https://github.com/carlosribeiro06/labdessem_rust/releases/latest"><img src="https://img.shields.io/github/v/release/carlosribeiro06/labdessem_rust?label=version" alt="Latest Release"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License"></a>
  </p>

  <p>
    <a href="https://carlosribeiro06.github.io/labdessem_rust/">Website</a> •
    <a href="docs/">Docs</a> •
    <a href="examples/24Barras/study_config.json">Study config</a> •
    <a href="CHANGELOG.md">Changelog</a>
  </p>
</div>

## Current Scope

The current model supports:

- thermal unit commitment with startup and shutdown trajectories
- minimum up/down time for thermal units
- thermal residual TON cost treatment at the end of the horizon
- hydro scheduling with cascades, water diversion, pumping plants, and hydraulic balance
- two hydro generation formulations:
  - `FPHA = "precomputed"` or `"computed"`: generation limited by FPHA cuts
  - `FPHA = "constant_productivity"`: generation linked to turbining through plant productivity
- future cost function via Benders cuts read from binary file
- generic renewable plants with dispatch bounded by programmed generation
- submarket demand balance with optional network representation
- operational limit constraints and infeasibility reporting
- iterative network-constrained workflow with LP, MILP, LP-FIXED, and LP-CALC-CMO
- single-shot MILP workflow as an alternative execution mode
- nodal marginal cost (CMB) and submarket marginal operating cost (CMO) computation when network is enabled

## Workspace Structure

```text
labdessem_rust/
|-- crates/
|   |-- labdessem-cli
|   |-- labdessem-core
|   |-- labdessem-io
|   |-- labdessem-model
|   |-- labdessem-network
|   |-- labdessem-simulation
|   |-- labdessem-solver
|   `-- labdessem-uc
|-- docs/
|-- examples/
|-- Cargo.toml
`-- README.md
```

### Crates

- `labdessem-cli`
  Command-line interface for running studies. Produces the `labdessem` binary.

- `labdessem-core`
  Domain entities, identifiers, validations, horizon representation, and study data structures.

- `labdessem-io`
  File I/O. Reads study input (`study_config.json`, `CAD/`, `OPER/`) and writes all result CSVs.

- `labdessem-model`
  Indexing, variables, objective function and algebraic constraints, plus the FPHA production engine (`production`), the max swallowing formula (`swallowing`), the shared VHA and tailrace geometry (`hydro_geometry`) and a crate-private qhull binding (`hull`) built from the vendored `vendor/qhull` submodule.

- `labdessem-network`
  DC network flow computation, PTDF matrices, flow cut constraints, and CMB/CMO dual extraction.

- `labdessem-simulation`
  End-to-end orchestration: solve workflow, network-cut iterations, and dual extraction.

- `labdessem-solver`
  Optimization backend integration with HiGHS through the `highs` crate.

- `labdessem-uc`
  Solver-agnostic unit commitment formulation: thermal and hydro UC variables and constraints.

## Execution Modes

The study configuration supports two execution modes through `opcao_execucao`:

- `1`: `LP -> MILP -> LP-FIXED -> LP-CALC-CMO` (iterative network cuts)
- `2`: `MILP -> LP-CALC-CMO` (all network constraints upfront)

Both modes use the `LP-CALC-CMO` stage to extract valid dual information:

- submarket marginal operating cost (`PiDemanda`)
- hydro water balance dual (`PiBalHidr`)

When the network flag is active, mode 1 adds DC flow cuts iteratively for violated line-period pairs, while mode 2 includes all network constraints from the start. The `LP-CALC-CMO` stage always uses all flow constraints for correct dual extraction.

## Study Configuration

Each study case must contain a `study_config.json` file in its root directory.
See [`examples/24Barras/study_config.json`](examples/24Barras/study_config.json) for a reference.

Current keys:

- `opcao_execucao`
  Execution strategy selector.

- `rede`
  Enables or disables electrical network treatment.

- `UCT`
  Enables or disables thermal unit commitment.

- `UCH`
  Enables or disables hydro commitment variables.

- `TON_Residual`
  Enables or disables thermal residual TON treatment in the objective and reports.

- `FPHA`
  Selects hydro generation formulation:
  - `"constant_productivity"`: use plant productivity times turbining
  - `"precomputed"`: read `OPER/OPER_FPHA.csv` and enforce FPHA cuts
  - `"computed"`: fit FPHA planes to the production function of each hydro plant at runtime

  A number (the earlier `0` and `1` flags) makes `study_config.json` fail to parse.

  When `"computed"` mode is active, every hydro plant with generating units needs:
  - `CAD/CAD_GEOMETRIA_UHE.csv` — VHA geometry table (`volume.hm3`, `cota.m`, `area.km2`)
  - `CAD/CAD_TAILRACE.csv` — tailrace level as a degree-4 polynomial of the total outflow
  - `Eficiencia` and `Perda.m` in `CAD/CAD_UHE.csv` — an explicit `Perda.m = 0` is valid; an absent column or an empty cell counts as missing

  Optional inputs of `"computed"` mode:
  - `CAD/CAD_FPHA_CONFIG.csv` — fitting parameters per plant: plane limit, angle tolerance and volume window. Without the file, or with an empty cell, a plant uses at most 10 planes, a 1.0 degree tolerance and the whole `[Vmin, Vmax]` volume interval of `CAD_UHE.csv`; the 5 x 5 fit grid is not configurable. Columns, aliases and units: [Configuration](https://carlosribeiro06.github.io/labdessem_rust/configuration.html#fpha-config).
  - `OPER/inflow_history.parquet` — sets the long-term mean inflow of the fit; without it the mean of the deck inflows is used and a warning is printed

  The computed planes are injected into the hydro plant model and written to `RESULTADOS/resultado_fpha_computed.csv`. Computed mode does not read `OPER/OPER_FPHA.csv`.

  To reuse the planes as a precomputed deck, copy the rows of a plant into `OPER/OPER_FPHA.csv` with `USIH = codigo_usina`, `SegFPHA = plane_index + 1`, `Fcorrec = alpha`, `Rhs.mw = gamma_0`, `Varm.mw/hm3 = gamma_v`, `Qtur.mw/m3s = gamma_q` and `Qlat.mw/m3s = gamma_s`. The copy reproduces the computed run; `Fcorrec = 1` would be a different model.

  A hydro plant with generating units that cannot be fitted (a missing input, an invalid input file or a plane limit that cannot be reached) stops the run: the CLI prints `Error: <message>` and exits with code 1 before any result is written. Plants without generating units are not fitted. Messages and fixes: [Computed FPHA failures](https://carlosribeiro06.github.io/labdessem_rust/configuration.html#fpha-failures).

  Formulation and decisions: [docs/design/fpha-formulation.md](docs/design/fpha-formulation.md). The BREAKING changes of the FPHA corrections, with their before and after behavior and migration notes, are in [CHANGELOG.md](CHANGELOG.md).

- `FCF`
  Enables or disables future cost function:
  - `1`: read `OPER_FCF.bin` and add Benders cuts to the model
  - `0`: ignore future cost (default)

  The cuts are applied to the total final volume of each plant (hm³, dead storage included), not to the useful volume `V − Vmin`, and the intercept is used as read. Convention and conversion of useful-volume cuts: [docs/design/future-cost-function.md](docs/design/future-cost-function.md#volume-convention).

- `EngMax`
  Enables or disables dynamic maximum swallowing constraint:
  - `1`: calculate head-dependent turbining limits and add one max swallowing row per hydro plant and period, recalculated after every solve
  - `0`: disable max swallowing (default)

  Design notes and limitations: [docs/design/max-swallowing-formulation.md](docs/design/max-swallowing-formulation.md).

Example:

```json
{
  "$schema": "../../schemas/study_config.schema.json",
  "opcao_execucao": 2,
  "rede": 0,
  "UCT": 1,
  "UCH": 0,
  "TON_Residual": 0,
  "FPHA": "constant_productivity",
  "FCF": 1
}
```

### JSON Schema

A JSON Schema is provided for IDE autocompletion and validation. Add `$schema` to your config file pointing to `schemas/study_config.schema.json`, or configure VS Code:

```json
// .vscode/settings.json
{
  "json.schemas": [
    {
      "fileMatch": ["**/study_config.json"],
      "url": "./schemas/study_config.schema.json"
    }
  ]
}
```

## Input Data

Each study directory is organized with:

- `CAD/`
  Static registration data such as thermal plants, hydro plants, renewable plants, buses, lines, pumping plants, and thermal ramp trajectories.

- `OPER/`
  Time-varying data such as demand, inflows, renewable availability, operational limits, interchange limits, residual costs, and FPHA cuts.

Representative files currently used by the reader include:

- `CAD_UNID_UTE.csv`
- `CAD_RAMPAS_TERMICAS.csv`
- `CAD_UHE.csv`
- `CAD_CONJ_UHE.csv`
- `CAD_REN.csv`
- `CAD_USIE.csv`
- `CAD_GEOMETRIA_UHE.csv` — VHA geometry for net head calculation (required by computed FPHA for every plant with generating units; optional for max swallowing)
- `CAD_TAILRACE.csv` — tailrace polynomial coefficients (required by computed FPHA for every plant with generating units; optional for max swallowing)
- `CAD_FPHA_CONFIG.csv` — computed FPHA fitting parameters per plant (optional)
- `OPER_SBM.csv`
- `OPER_VAZAO.csv`
- `OPER_REN.csv`
- `OPER_REST_LIM.csv`
- `OPER_CUSTO_RESIDUAL.csv`
- `OPER_FPHA.csv` when `FPHA = "precomputed"`
- `OPER_FCF.bin` when `FCF = 1`

## Model Highlights

### Thermal

- unit-level generation variables
- binary commitment, startup, and shutdown variables when `UCT = 1`
- startup and shutdown trajectories read from `CAD_RAMPAS_TERMICAS.csv`
- minimum up/down times from input data, interpreted in hours
- residual end-of-horizon treatment controlled by `TON_Residual`

### Hydro

- plant, group, and unit representation
- hydraulic balance with upstream cascade mapping
- water diversion support
- pumping plants with electrical consumption
- turbining and spillage tracked in both `hm3` and `m3/s` in outputs
- optional FPHA-based generation envelope or productivity-based generation relation
- dynamic maximum swallowing (EngMax) constraint based on net head calculation

### Renewables

- unified renewable representation
- generation bounded by programmed availability
- single output file for all renewable plants

### Network and Limits

- optional DC network flow evaluation
- iterative line-cut addition in execution mode `1`
- explicit operational limit input and infeasibility reporting

## Outputs

After a successful run, CSV files are written under:

```text
<case_path>/RESULTADOS
```

Current outputs include:

- `resultado_hidreletricas.csv`
- `resultado_termicas.csv`
- `resultado_renovaveis.csv`
- `resultado_elevatorias.csv`
- `resultado_cmosist.csv`
- `resultado_processo_iter.csv`
- `resultado_rest_lim.csv`
- `resultado_inviabilidade_lim.csv`
- `resultado_fcf_eco.csv` when `FCF = 1`
- `resultado_fpha_computed.csv` when `FPHA = "computed"`

With `EngMax = 1`, `resultado_hidreletricas.csv` also holds the `EngMaxHM3` and `EngMaxM3s` columns. They are filled only on the `99;99` row of each plant and hold the plant bound that built the final `LP-CALC-CMO` model. The value is raw and may exceed `TurbinamentoMaxHM3`/`TurbinamentoMaxM3s`. The file's own preamble states this meaning.

When the solved model has no hydro commitment column (`UCH = 0`, for example), `StatusOn` and `StatusOff` of `resultado_hidreletricas.csv` count a unit as on in the internal periods where it generates more than 1e-8 MW.

When network treatment is enabled, the run also writes:

- `resultado_rede.csv`
- `resultado_linhas_adicionadas.csv`
- `resultado_inviabilidade_rede.csv`
- `resultado_cmobar.csv` (nodal marginal costs per bus)

`resultado_cmobar.csv` has one row per original period, numbered from 1, and per bus, the angle reference bus included, with the CMB in R$/MWh: the LP value divided by the internal period duration and averaged over the internal periods of the original period, weighted by duration. Where no flow-cut row binds, the CMB equals the `PiDemanda` of the bus's submarket.

### Run markers

Two JSON files in `RESULTADOS/` say whether the run finished:

- `execucao_completa.json` is the last file a run writes, after every result file. It holds `versao_formato` (`1`), `status` (`completa`) and `arquivos`: the `nome` and the size in `bytes` of each result file of the run.
- `execucao.partial` is written before the case is read and deleted when the run finishes. It holds `versao_formato` (`1`), `status` (`em_andamento` or `falhou`) and `cadeia_erro`, the chain of errors of a failed run, from the outer error to the root cause.

To tell whether a run finished:

- With `execucao_completa.json` present a run finished and wrote every file listed in `arquivos`, even if `execucao.partial` is there too. Both are there when that run did not get to delete `execucao.partial` at the end (it was killed, or the deletion failed), or when a later run stopped before it deleted anything: the files are then still those of the run that finished.
- With only `execucao.partial` present the run did not finish. `em_andamento` also covers a killed process or a power loss, so it does not mean the run is still going.
- A file in `RESULTADOS/` that is not in `arquivos` is not from this run.
- Read `versao_formato` first. With a value other than `1`, do not read the other fields; the two rules above still hold. Ignore fields you do not know.

Before it reads the case, `labdessem run` deletes the 14 result files above, `execucao_completa.json` and the `.tmp` scratch file of each of those names, so a failed run does not leave the files of the previous run next to its marker. Every other file in `RESULTADOS/` (notes, backups, subdirectories) stays.

On Windows the directory is not synced before `execucao_completa.json` is written, so after a power loss the marker can be present while the rename of a CSV file is not. On other systems the directory is synced first.

## Build and Run

### Get the source

```bash
git clone --recurse-submodules https://github.com/carlosribeiro06/labdessem_rust.git
cd labdessem_rust
```

For an existing clone, run `git submodule update --init --recursive`.

The checkout pins Rust 1.100.0 (with rustfmt and clippy) in `rust-toolchain.toml`; rustup installs it on the first build. The bit-for-bit golden results in `testdata/golden/` assume that toolchain.

`labdessem-model` compiles the vendored qhull C sources with the `cc` crate, so the C/C++ compiler listed under Solver Requirements is also needed for that crate.

### Install the CLI

```bash
cargo install --path crates/labdessem-cli
```

This installs the `labdessem` binary to `~/.cargo/bin/`.

### Run a study case

```bash
labdessem run examples/24Barras
```

### Run from the case directory

```bash
cd examples/24Barras
labdessem run
```

### Choose the solver threads

`--threads N` sets how many threads HiGHS uses, like DESSEM's `UCTPAR` / `-c`. It can come before or after `CASE_DIR`, and `--threads=N` works too:

```bash
labdessem run examples/24Barras --threads 4
labdessem run --threads=1          # current directory, one solver thread
```

- Without the flag, HiGHS uses its automatic default: half the logical CPUs, rounded up (7 threads on a 14-CPU machine). The run and its output are the same as before the option existed.
- Only the solver uses threads. Reading the case, fitting FPHA, building each LP/MILP and writing the results stay serial.
- The value holds for the whole process: every solve of the run uses the same thread pool. The run header shows it on a `Threads:` line, printed only when the flag is given.
- `N` is a whole number from 1 to 2147483647, the largest value of the `i32` that HiGHS receives. A missing, zero, negative, non-numeric or too large value, a repeated `--threads`, an unknown option or a second `CASE_DIR` stops the run before it reads the case, with exit code 1, an `Error: ...` line and a hint to run `labdessem run --help`.
- HiGHS starts `N - 1` worker threads on the first solve. A value the system cannot start that many threads for (2147483647, for example) makes the process abort there, instead of stopping with exit code 1.

Measured on `examples/24Barras` (release build, 14 logical CPUs, 5 interleaved runs per setting):

| Setting | Median wall time | CPU time / wall time | Process threads (peak) | Objective |
|---|---|---|---|---|
| no flag (automatic) | 1.37 s | 1.08 | 7 | 4497678.4970 |
| `--threads 1` | 1.41 s | 0.99 | 1 | 4497678.4970 |
| `--threads 2` | 1.39 s | 1.05 | 2 | 4497678.4970 |
| `--threads 4` | 1.37 s | 1.06 | 4 | 4497678.4970 |
| `--threads 8` | 1.39 s | 1.08 | 8 | 4497678.4970 |

HiGHS sizes its pool as requested and every result file is identical for every setting in the table, apart from the `TempoResolucaoSeg` column of `resultado_processo_iter.csv`, but the run time does not change: the CPU time stays at the wall time. With its default `parallel` option, which `labdessem` does not change, HiGHS solves LPs with a serial dual simplex, and this case's MILP gives the pool no measurable work. Use `--threads` to cap the CPUs a run takes, for example `--threads 1` when several cases run side by side, not to speed up a single run.

### Run summary and logging

The banner, the run header and the final summary are printed on stderr. The file-reading and solve progress lines go to stdout. With `EngMax = 1` the summary includes a line such as:

```text
  Swallowing:  0 plant-periods above the recomputed max swallowing bound (0 above a zero bound)
```

Before the first solve, stderr also gets one line with the estimated resident memory the run adds to the loaded case: `Estimated resident memory besides the loaded system: <total> MiB (<15 terms>)`, each term with its name and size in MiB. It is an estimate, not the resident set of the process: on `examples/24Barras` it is 37.5 MiB against a process of 41.7 MiB. `docs/perf/e4-results.md` has the measurements and the limits.

Warnings and other log events go to stderr as well, at `WARN` level by default. Set `RUST_LOG` to change the level:

```bash
RUST_LOG=info labdessem run examples/24Barras
```

### Show help

```bash
labdessem --help
labdessem run --help
```

### Development (without installing)

```bash
cargo run -p labdessem-cli -- run examples/24Barras
```

### Check the workspace

```bash
cargo check
```

## Solver Requirements

The workspace solves through the `HiGHS` solver, used via the `highs` crate. Building it needs CMake, a C/C++ compiler and `libclang`, which generates the HiGHS bindings; on Linux, install your distribution's CMake, GCC or Clang, and libclang packages.

On Windows, the current toolchain typically requires:

- CMake
- Visual Studio C++ Build Tools
- LLVM/Clang with `libclang`

If `libclang` is installed but not detected automatically:

```powershell
$env:LIBCLANG_PATH="C:\Program Files\LLVM\bin"
```

To persist it:

```powershell
setx LIBCLANG_PATH "C:\Program Files\LLVM\bin"
```

## Documentation

The repository also contains:

- project website sources in [`docs/`](docs)
- development guides and code connection maps for contributors

## License

See [`LICENSE`](LICENSE).
