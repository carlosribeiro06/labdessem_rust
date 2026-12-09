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
  Optimization backend integration through `good_lp`.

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

- `metodo_pl` (optional)
  Selects how the solver solves the `LP`, `LP-FIXED` and `LP-CALC-CMO` stages. The `MILP` stage always keeps the solver's default method.
  - `"automatico"`: the solver's default method (default; the run is the same as without the key)
  - `"pontos_interiores_simplex"`: interior point (barrier), then crossover to a basic solution. CPLEX binaries only
  - `"pontos_interiores"`: interior point (barrier) without crossover. CPLEX binaries only
  - `"pontos_interiores_simplex_cmo"`: interior point without crossover in `LP` and `LP-FIXED`, with crossover in `LP-CALC-CMO`. CPLEX binaries only

  A HiGHS binary stops with exit code 1 on every barrier value, right after reading `study_config.json` and before reading the case. Effects on the results and the CPLEX settings behind each value: [Solve the LPs by interior point](#solve-the-lps-by-interior-point).

- `perfil_solver` (optional)
  Names the set of solver options a run starts from:
  - `"padrao"`: the solver's default options (default; the run is the same as without the key)
  - `"grande_porte"`: the root relaxation of the `MILP` by barrier. CPLEX binaries only; **not validated**, see [Solver preset and CPLEX adjustments](#solver-preset-and-cplex-adjustments)

- `ajustes_cplex` (optional)
  An object of CPLEX options set over `perfil_solver`, one key per option, to measure each one: `algoritmo_raiz_milp`, `algoritmo_nos_milp`, `enfase_milp`, `probing`, `agregador`, `escala`, `enfase_numerica`, `presolve_dual`. CPLEX binaries only; a HiGHS binary stops on any key. Values: [Solver preset and CPLEX adjustments](#solver-preset-and-cplex-adjustments)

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
- `estatisticas_solver.csv`: one row per solve, with the model's size and what the solver reported; it holds times, so it is not a result (see [Solver statistics](#solver-statistics))
- `resultado_rest_lim.csv`
- `resultado_inviabilidade_lim.csv`
- `resultado_fcf_eco.csv` when `FCF = 1`
- `resultado_fpha_computed.csv` when `FPHA = "computed"`
- `cplex.log` with the CPLEX binary: CPLEX's log, written as the run goes, not a result (see [The CPLEX log](#the-cplex-log))

With `EngMax = 1`, `resultado_hidreletricas.csv` also holds the `EngMaxHM3` and `EngMaxM3s` columns. They are filled only on the `99;99` row of each plant and hold the plant bound that built the final `LP-CALC-CMO` model. The value is raw and may exceed `TurbinamentoMaxHM3`/`TurbinamentoMaxM3s`. The file's own preamble states this meaning.

When network treatment is enabled, the run also writes:

- `resultado_rede.csv`
- `resultado_linhas_adicionadas.csv`
- `resultado_inviabilidade_rede.csv`
- `resultado_cmobar.csv` (nodal marginal costs per bus)

### Solver statistics

`estatisticas_solver.csv` has one row per solve, in the order the solves ran. Besides the solve of each step of `resultado_processo_iter.csv`, it lists the solves that step needed: a stage model that was infeasible and the solve with slacks after it, and the max swallowing diagnosis.

| Column | Meaning |
|---|---|
| `Etapa`, `Iteracao` | The step of `resultado_processo_iter.csv` |
| `Resolucao` | `ETAPA` (the stage's model), `COM_FOLGAS` (with slacks, after the stage's model was infeasible) or `DIAGNOSTICO_ENGOLIMENTO_MAXIMO` |
| `NumeroRestricoes`, `NumeroVariaveis`, `NumeroVariaveisInteiras` | Rows, columns and binary columns of the model sent to the solver |
| `NumeroNaoNulos` | Matrix entries as `labdessem` builds them: an entry the model lists twice counts twice, though the solver sums the two |
| `StatusSolucao` | `OPTIMAL`, or how the solve failed: `INFEASIBLE`, `UNBOUNDED`, `NUMERICAL_DIFFICULTY`, `TIME_LIMIT`, `DETERMINISTIC_TIME_LIMIT`, `TREE_MEMORY_LIMIT`, `ITERATION_LIMIT`, `INTERNAL_ERROR`, ... |
| `TempoResolucaoSeg` | Seconds the solver took. With HiGHS it includes building the problem |
| `TempoDeterministicoTicks` | CPLEX's deterministic time, which does not depend on the machine's load |
| `IteracoesSimplex` | Simplex iterations; in the `MILP`, those of the whole branch and bound. After the barrier, the crossover's |
| `IteracoesBarreira` | Barrier iterations of an LP |
| `NosMip`, `GapRelativoMip` | Branch-and-bound nodes of the `MILP`, and its relative gap when the solve ended (a fraction; empty without an integer solution) |

- A cell is empty when the solver does not supply the value or it does not apply, never 0. HiGHS fills `TempoResolucaoSeg` only; CPLEX fills every column that applies.
- The file holds times and changes from run to run: leave it out of any comparison of `RESULTADOS`.
- A run that fails writes no result file, this one included. Its solves are in `RESULTADOS/cplex.log` with the CPLEX binary.

## Build and Run

### Get the source

```bash
git clone --recurse-submodules https://github.com/carlosribeiro06/labdessem_rust.git
cd labdessem_rust
```

For an existing clone, run `git submodule update --init --recursive`.

`labdessem-model` compiles the vendored qhull C sources with the `cc` crate, so the C/C++ compiler listed under Solver Requirements is also needed for that crate.

### Install the CLI

```bash
cargo install --path crates/labdessem-cli
```

This installs the `labdessem` binary to `~/.cargo/bin/`. It solves with HiGHS; for a binary that solves with CPLEX, see [Building with CPLEX](#building-with-cplex).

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

`--threads N` sets how many threads the solver of the binary (HiGHS or CPLEX) uses, like DESSEM's `UCTPAR` / `-c`. It can come before or after `CASE_DIR`, and `--threads=N` works too:

```bash
labdessem run examples/24Barras --threads 4
labdessem run --threads=1          # current directory, one solver thread
```

- Without the flag, the solver uses its automatic default. HiGHS takes half the logical CPUs, rounded up (7 threads on a 14-CPU machine); CPLEX chooses the count itself (`CPXPARAM_Threads` = 0). The run and its output are the same as before the option existed.
- Only the solver uses threads. Reading the case, fitting FPHA, building each LP/MILP and writing the results stay serial.
- The value holds for the whole process: every solve of the run uses the same thread pool. The run header shows it on a `Threads:` line, printed only when the flag is given.
- `N` is a whole number from 1 to 2147483647, the largest value of the C `int` that both solvers receive. A missing, zero, negative, non-numeric or too large value, a repeated `--threads`, an unknown option or a second `CASE_DIR` stops the run before it reads the case, with exit code 1, an `Error: ...` line and a hint to run `labdessem run --help`.
- HiGHS starts `N - 1` worker threads on the first solve. A value the system cannot start that many threads for (2147483647, for example) makes the process abort there, instead of stopping with exit code 1.
- CPLEX receives `N` as `CPXPARAM_Threads` and runs in deterministic parallel mode, in which CPLEX repeats its results for the same `N` on the same machine. Runs with different `N` may differ, within the MIP gap.
- On a shared node or under Slurm, give a CPLEX binary `--threads` with the cores the job was given, for example `--threads "$SLURM_CPUS_PER_TASK"`. Without the flag CPLEX sizes its threads from the cores it detects, which can be more than the job's share of the node.

Measured with HiGHS on `examples/24Barras` (release build, 14 logical CPUs, 5 interleaved runs per setting):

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

Each `labdessem` binary solves with one solver, chosen when it is built by a Cargo feature of `labdessem-cli`:

- `highs` (the default): HiGHS, through `good_lp`. The `highs-sys` crate builds HiGHS from source, which needs CMake, a C++ compiler and `libclang`.
- `cplex`: IBM ILOG CPLEX, through its C callable library. See [Building with CPLEX](#building-with-cplex).

The two features cannot be enabled together. The `Solver:` line of the run header names the solver of the binary.

On Windows, the HiGHS build typically requires:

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

## Building with CPLEX

A `labdessem` binary built with the `cplex` feature solves every LP and MILP with CPLEX instead of HiGHS. The case files, the options and the result files are the same. Validate a new build with the steps of [Validate a CPLEX build](#validate-a-cplex-build) before you use its results.

### Prerequisites

- Rust 1.88 or newer (`rustc --version`). The workspace uses `let` chains, stable since Rust 1.88.
- A C compiler (`cc`: GCC or Clang). It compiles the vendored qhull and `crates/labdessem-solver/csrc/cplex_wrapper.c`, the thin C layer that calls CPLEX. The CPLEX build does not build HiGHS, so it needs neither CMake nor `libclang`.
- The `qhull` submodule (see [Get the source](#get-the-source)).
- A full installation of IBM ILOG CPLEX Optimization Studio for Linux x86-64, with the C header and the static library:
  - `$CPLEX_STUDIO_DIR/cplex/include/ilcplex/cplex.h`
  - `$CPLEX_STUDIO_DIR/cplex/lib/x86-64_linux/static_pic/libcplex.a`

  The `cplex` interactive executable alone is not enough: the build compiles against the header and links the library.

### Build

```bash
export CPLEX_STUDIO_DIR=/opt/ibm/ILOG/CPLEX_Studio2211   # your installation
CARGO_TARGET_DIR=target-cplex cargo build --release -p labdessem-cli --no-default-features --features cplex
```

The binary is `target-cplex/release/labdessem`. Its own target directory keeps the HiGHS binary, `target/release/labdessem` from `cargo build --release -p labdessem-cli`, next to it; the validation below uses both. Building the HiGHS binary needs what [Solver Requirements](#solver-requirements) lists for HiGHS.

- CPLEX is linked statically. At run time the binary needs neither `CPLEX_STUDIO_DIR` nor a CPLEX shared library, only the system's `libm`, `libpthread` and `libdl`. Since it contains CPLEX, copy it only where your CPLEX license allows.
- Without `CPLEX_STUDIO_DIR`, or with a directory that lacks one of the two files, the build stops with a message that names what is missing.
- `--features cplex` without `--no-default-features` stops the build with a message that the two solvers are mutually exclusive.

To install it without replacing the HiGHS binary in `~/.cargo/bin`:

```bash
cargo install --path crates/labdessem-cli --no-default-features --features cplex --root ~/labdessem-cplex
```

This installs `~/labdessem-cplex/bin/labdessem`.

### Confirm the solver

The run header, printed on stderr, names the solver of the binary and, for CPLEX, the version of the CPLEX headers it was compiled against:

```text
Execution
  Case:      examples/24Barras
  Solver:    CPLEX 22.1.1.0
```

A HiGHS binary prints `Solver:    HiGHS`. `labdessem --help` names the solver too.

### Solve the LPs by interior point

`metodo_pl` in `study_config.json` (see [Study Configuration](#study-configuration)) chooses the CPLEX algorithm of the `LP`, `LP-FIXED` and `LP-CALC-CMO` stages. The `MILP` stage keeps CPLEX's defaults whatever its value, and the run header adds `metodo_pl=<value>` to its `Flags:` line when the value is not `"automatico"`.

| Value | `CPXPARAM_LPMethod` | `CPXPARAM_SolutionType` | Solution of each LP |
|---|---|---|---|
| `"automatico"` (default) | automatic | automatic | as before this option existed |
| `"pontos_interiores_simplex"` | barrier | basic (the barrier runs crossover) | a basic solution, as with the simplex |
| `"pontos_interiores"` | barrier | non-basic (no crossover) | an interior solution, without a basis |
| `"pontos_interiores_simplex_cmo"` | barrier | non-basic in `LP` and `LP-FIXED`, basic in `LP-CALC-CMO` | interior in `LP` and `LP-FIXED`, basic in `LP-CALC-CMO` |

- The objective of every LP stage is the same for the three values, within the barrier's tolerance.
- With `"pontos_interiores"` the CMOs and the other duals of `LP-CALC-CMO` can change. When an LP has more than one optimal dual solution (a degenerate LP), the simplex returns one vertex of that set and the barrier without crossover a point inside it, both optimal. When the dual solution is unique, every value gives the same duals, within the barrier's tolerance.
- With `"pontos_interiores_simplex_cmo"` the duals of `LP-CALC-CMO` come from a basic solution, as with `"pontos_interiores_simplex"`, and only `LP` and `LP-FIXED` skip the crossover, which took 3.4 s to 6.9 s per LP in one DESSEM CPLEX log. Those two stages end at an interior primal solution; where one has more than one optimal primal solution, the flow violations it finds, and so the flow cuts added, can differ.
- The iteration count of an LP solve is its simplex iterations plus its barrier iterations; after the barrier the simplex ones are the crossover's.
- Without crossover there is no basis. A basis passed to a barrier solve is ignored, so the solve starts cold; labdessem passes none.
- These values have not been measured on large cases. Choose one by running your case with each value and comparing time and results.

### Solver preset and CPLEX adjustments

`perfil_solver` and `ajustes_cplex` in `study_config.json` set CPLEX options for measuring a case; both are optional and change nothing when absent. The run header adds `perfil_solver=<value>` and `ajustes_cplex(<key>=<value> ...)` to its `Flags:` line when either sets something.

`perfil_solver: "grande_porte"` solves the root relaxation of the `MILP` by barrier (`CPXPARAM_MIP_Strategy_StartAlgorithm` = 4) and leaves every other option at CPLEX's default; the LP stages do not change. **It is not validated.** It is a hypothesis from one CPLEX log of a DESSEM case, whose `MILP` took 116.2 s, 48.6 s of them in the root relaxation (CPLEX's default there is the concurrent optimizer), and from IBM's advice to try the barrier when the root relaxation is slow. It has not been run on any case, and nothing here claims it is faster: measure it on your case first.

`ajustes_cplex` sets, over `perfil_solver` and on every stage, the options below; an absent key keeps the value of `perfil_solver`, and the `MILP` keys act on the `MILP` stage only. The first value listed is CPLEX's default.

| Key | Values | CPLEX parameter |
|---|---|---|
| `algoritmo_raiz_milp` | `"automatico"`, `"simplex_primal"`, `"simplex_dual"`, `"simplex_rede"`, `"pontos_interiores"`, `"sifting"`, `"concorrente"` | `CPXPARAM_MIP_Strategy_StartAlgorithm` |
| `algoritmo_nos_milp` | `"automatico"`, `"simplex_primal"`, `"simplex_dual"`, `"simplex_rede"`, `"pontos_interiores"`, `"sifting"` | `CPXPARAM_MIP_Strategy_SubAlgorithm` |
| `enfase_milp` | `"equilibrada"`, `"viabilidade"`, `"otimalidade"`, `"melhor_limite"`, `"viabilidade_oculta"`, `"heuristica"` | `CPXPARAM_Emphasis_MIP` |
| `probing` | `"automatico"`, `"desligado"`, `"moderado"`, `"agressivo"`, `"muito_agressivo"` | `CPXPARAM_MIP_Strategy_Probe` |
| `agregador` | `"automatico"`, `"desligado"`, or a number of passes from 1 to 2147483647 | `CPXPARAM_Preprocessing_Aggregator` |
| `escala` | `"equilibrio"`, `"nenhuma"`, `"agressiva"` | `CPXPARAM_Read_Scale` |
| `enfase_numerica` | `0`, `1` | `CPXPARAM_Emphasis_Numerical` |
| `presolve_dual` | `"automatico"`, `"desligado"`, `"ligado"` | `CPXPARAM_Preprocessing_Dual` |

```json
"perfil_solver": "grande_porte",
"ajustes_cplex": { "probing": "desligado", "agregador": 1 }
```

- An unknown key, a key set to `null` or a value outside its list stops the run while reading `study_config.json`, with a message that lists the accepted values.
- A HiGHS binary stops with exit code 1 on `"grande_porte"` and on any key of `ajustes_cplex` (an empty `{}` is accepted), before reading the case.
- Every option changes how CPLEX searches: it can change the time of a run and, where the case has more than one optimal solution, which one CPLEX returns. None has been measured on a large case.
- No option turns on CPLEX's memory emphasis or node files, which may write the branch-and-cut tree to disk.
- To measure the options on a case of yours before adopting one, follow [Measuring solver options on a case](docs/solver-measurement.md): `scripts/medir_variantes_solver.py` runs the case once per variant and joins the `estatisticas_solver.csv` of every run.

### The CPLEX log

Every run of the CPLEX binary writes CPLEX's own log to `RESULTADOS/cplex.log`. The file is created, or overwritten, before the first solve, and the run header names it:

```text
Solver log: examples/24Barras/RESULTADOS/cplex.log
```

- Each CPLEX message is written and flushed as it arrives, so `tail -f <case>/RESULTADOS/cplex.log` follows a running case.
- Before each solve, a line names it: `==== labdessem: MILP #01 ====`. The stage and number are those of the `Process` list and of `resultado_processo_iter.csv`. `, com folgas` marks the solve with slacks after an infeasible stage, and `, diagnostico do engolimento maximo` the solve that finds the max swallowing rows of an infeasible model.
- It is not a result file: it holds times and changes from run to run, so leave it out of any comparison of `RESULTADOS`.
- When the file cannot be created, the run stops before the first solve. When a write fails later, a full disk for example, the run stops at the next solve. Both errors name the file.
- The HiGHS binary writes no solver log.

### Check the code without CPLEX

With `LABDESSEM_CPLEX_CHECK_ONLY=1` the build skips the C wrapper and the link to CPLEX, so `cargo check` and `cargo clippy` can check the CPLEX code on a machine without CPLEX:

```bash
LABDESSEM_CPLEX_CHECK_ONLY=1 cargo clippy --workspace --all-targets --no-default-features --features cplex
```

Such a build cannot run CPLEX: a binary or test that calls it fails to link.

### Build on a cluster without internet access

Cargo downloads the dependencies from crates.io. For a cluster that cannot reach it, vendor them on a machine that can, in a clone with the `qhull` submodule checked out:

```bash
mkdir -p .cargo
cargo vendor --locked vendor > .cargo/config.toml
```

`cargo vendor` copies every dependency into `vendor/` and writes the source replacement that points Cargo at it. Copy the whole directory, `vendor/`, `.cargo/` and the submodule included, to the cluster and build there with `--offline`:

```bash
export CPLEX_STUDIO_DIR=/opt/ibm/ILOG/CPLEX_Studio2211   # your installation
CARGO_TARGET_DIR=target-cplex cargo build --release --offline -p labdessem-cli --no-default-features --features cplex
```

Do not commit `vendor/` (`.gitignore` excludes it) or `.cargo/config.toml`. They belong to that one copy, and `cargo vendor` must run again after every change of `Cargo.lock`.

### Validate a CPLEX build

Run these three steps in order on the machine with CPLEX, after the first build and after a change of CPLEX version. Go to the next step only when the previous one passes.

1. The solver tests. They include the CPLEX backend's own tests and `crates/labdessem-solver/tests/conformance.rs`, the contract every backend must meet: dual signs of `<=`, `>=`, `=` and ranged rows, infinite bounds, repeated matrix entries, edits of the loaded model (appended rows, bound changes that change a row's sense), MIP, infeasible and unbounded status, bit-identical results from fresh solver instances, basis content and a restart from a basis.

   ```bash
   cargo test -p labdessem-solver --no-default-features --features cplex
   ```

2. The whole workspace. The tests of HiGHS-specific behavior are left out of this build.

   ```bash
   cargo test --workspace --no-default-features --features cplex
   ```

3. `examples/24Barras` with both binaries, from the repository root:

   ```bash
   W=$(mktemp -d)
   for solver in highs cplex; do cp -r examples/24Barras "$W/$solver"; rm -rf "$W/$solver/RESULTADOS"; done
   target/release/labdessem run "$W/highs"
   target-cplex/release/labdessem run "$W/cplex"
   H="$W/highs/RESULTADOS"; C="$W/cplex/RESULTADOS"
   ```

   Compare the objective of every stage (`resultado_processo_iter.csv`), the unit commitment the MILP fixed (`StatusOn` in `resultado_termicas.csv`) and the CMO (`resultado_cmosist.csv`):

   ```bash
   paste -d';' <(sed -n '/^Etapa;/,$p' "$H/resultado_processo_iter.csv") <(sed -n '/^Etapa;/,$p' "$C/resultado_processo_iter.csv") \
     | awk -F';' 'NR > 1 { d = $12 - $5; if (d < 0) d = -d; s = ($5 < 0 ? -$5 : $5); if (s < 1) s = 1
         printf "%-12s %3s  HiGHS %18s %-8s  CPLEX %18s %-8s  rel %.1e\n", $1, $2, $5, $6, $12, $13, d / s }'
   paste -d';' <(sed -n '/^Usina;/,$p' "$H/resultado_termicas.csv") <(sed -n '/^Usina;/,$p' "$C/resultado_termicas.csv") \
     | awk -F';' 'NR > 1 && $6 != $15 { k++ } END { printf "%d unit-periods with a different StatusOn\n", k }'
   paste -d';' <(sed -n '/^Periodo;/,$p' "$H/resultado_cmosist.csv") <(sed -n '/^Periodo;/,$p' "$C/resultado_cmosist.csv") \
     | awk -F';' 'NR > 1 { d = $8 - $4; if (d < 0) d = -d; n++; if (d > 0.01) { k++; print $1, $2, $4, $8 } }
         END { printf "%d of %d period/submarket CMOs differ by more than 0.01 R$/MWh\n", k, n }'
   ```

   The objectives must agree within these relative tolerances (`rel` column):

   | Name | Value | Applies to | Why |
   |---|---|---|---|
   | `TOL_LP` | 1e-6 | `LP`; `LP-FIXED` and `LP-CALC-CMO` when no unit-period has a different `StatusOn` | Both binaries solve the same LP, and two optimal solutions of one LP have the same objective. 1e-6 is the order of the solvers' feasibility and optimality tolerances (HiGHS 1e-7, CPLEX 1e-6); a larger difference is not explained by them. |
   | `TOL_MIP` | 1e-4 | `MILP`; the stages after it when the commitment differs | Both solvers stop a MILP when the relative gap to the best bound is below 1e-4 (HiGHS `mip_rel_gap`, CPLEX `CPXPARAM_MIP_Tolerances_MIPGap`), so each MILP objective can be up to 1e-4 from the optimum, and each solver can stop at a different commitment. |

   `$C/cplex.log` must hold a `==== labdessem:` line before each solve, each followed by CPLEX's own lines.

   `$C/estatisticas_solver.csv` must fill, on every row, `TempoDeterministicoTicks` and `IteracoesSimplex`; on the LP rows `IteracoesBarreira`; on the `MILP` row `NosMip` and `GapRelativoMip`, the gap at most 1e-4:

   ```bash
   sed -n '/^Etapa;/,$p' "$C/estatisticas_solver.csv" | column -t -s';'
   ```

#### What to expect

- The result files of the two binaries need not be identical. A different simplex path, a MILP that stops at another solution within the gap, and LPs whose optimal duals are not unique all change results without either being wrong.
- Every objective must agree within its tolerance. A larger difference is a defect: report it with both `resultado_processo_iter.csv` files.
- When the commitment differs, the LPs after the MILP are different problems. Their objectives are then compared with `TOL_MIP`, and generation and CMO can differ.
- A CMO that differs while the objectives agree and the commitment is the same needs investigation. The first hypothesis is degeneracy: the LP-CALC-CMO optimum has more than one set of duals, and each solver returns a different, equally optimal one (the CMO is the dual of the demand row). A difference of sign or scale in every period is not degeneracy: report it.

## Documentation

The repository also contains:

- project website sources in [`docs/`](docs)
- development guides and code connection maps for contributors
- [`docs/solver-measurement.md`](docs/solver-measurement.md), how to measure solver options on a case with [`scripts/medir_variantes_solver.py`](scripts/medir_variantes_solver.py)

## License

See [`LICENSE`](LICENSE).
