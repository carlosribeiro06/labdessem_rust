# Measuring solver options on a case

`perfil_solver`, `ajustes_cplex` and the CPLEX values of `metodo_pl` (README, "Solver preset and CPLEX adjustments") have not been validated on any case: none is known to make a run faster. This procedure measures them on a case of yours before you adopt one. `scripts/medir_variantes_solver.py` runs the case once per variant of its `study_config.json` and joins the `RESULTADOS/estatisticas_solver.csv` of every run (README, "Solver statistics") into one CSV.

## Before you start

- A CPLEX binary that passed the three steps of "Validate a CPLEX build" in the README. A HiGHS binary rejects every variant but `padrao`.
- Python 3.8 or later; the script uses the standard library only.
- A case large enough for the options to matter. On `examples/24Barras` every solve takes under a second, so differences are noise.
- A quiet machine: run nothing else while measuring, because wall times depend on the load. `TempoDeterministicoTicks` does not.
- Disk space for one copy of the case plus the `RESULTADOS` of every run.

## Run

```bash
python3 scripts/medir_variantes_solver.py <case> <work> --labdessem target-cplex/release/labdessem --repeat 3 --threads 2
```

- `<case>` is not modified. The script copies it once into `<work>/caso`, which must not exist yet.
- Each run writes its variant's `study_config.json` into the copy, runs `labdessem run <work>/caso` and moves `RESULTADOS` into `<work>/execucoes/<variant>/<repetition>/`, with the run's `study_config.json`, `stdout.txt` and `stderr.txt`.
- `--repeat N` runs every variant `N` times, taking the variants in turns (all of them once, then all again), so that a change in the machine's load spreads over every variant. Use at least 3 to judge wall times.
- `--threads N` is passed to `labdessem run`. Keep it the same in every measurement you compare.
- `--timeout S` stops a run after `S` seconds; its exit code is then `TIMEOUT`.
- `--list` prints each variant's `study_config.json` and runs nothing. Check it first.

The script exits with 0 when every run succeeded, 1 when a run failed (the others still count), and 2 on a problem with its arguments.

## Variants

A variant names the `study_config.json` keys it sets. Every variant starts from the case's own configuration **without** `metodo_pl`, `perfil_solver` and `ajustes_cplex`, so `{}` runs the solver's defaults and each variant states every solver option it changes. Any other key of the case is kept unless the variant sets it, which a measurement of solver options should not do.

Without `--variants`, the script measures one change at a time from the defaults:

| Variant | Keys | Why |
|---|---|---|
| `padrao` | `{}` | The reference |
| `lp_barreira` | `"metodo_pl": "pontos_interiores_simplex"` | Barrier with crossover in every LP stage |
| `lp_barreira_cmo` | `"metodo_pl": "pontos_interiores_simplex_cmo"` | Barrier without crossover in `LP` and `LP-FIXED`, with it in `LP-CALC-CMO` |
| `grande_porte` | `"perfil_solver": "grande_porte"` | Barrier at the `MILP` root; in the DESSEM CPLEX log behind it, the root relaxation took 48.6 s of a 116.2 s `MILP` |
| `raiz_simplex_dual` | `"ajustes_cplex": {"algoritmo_raiz_milp": "simplex_dual"}` | The other common choice at the `MILP` root |
| `probing_desligado` | `"ajustes_cplex": {"probing": "desligado"}` | In the same log, presolve and probing took 38 s |

To measure other options, write a JSON file that maps each variant name (letters, digits, `_`, `.`, `-`) to its keys, and pass it with `--variants`:

```json
{
  "padrao": {},
  "grande_porte": {"perfil_solver": "grande_porte"},
  "grande_porte_sem_probing": {
    "perfil_solver": "grande_porte",
    "ajustes_cplex": {"probing": "desligado"}
  }
}
```

Keep `padrao` in every file, so each measurement has its own reference.

## Results

- `<work>/execucoes.csv`: one row per run, with its exit code, its total wall time and its keys.
- `<work>/estatisticas_variantes.csv`: the rows of every successful run's `estatisticas_solver.csv`, each preceded by `Variante` and `Repeticao`. A failed run has no rows; read its `stderr.txt` and its `RESULTADOS/cplex.log`.

To compare the variants stage by stage, take the median of each over the repetitions:

```bash
python3 - <work>/estatisticas_variantes.csv <<'EOF'
import csv, statistics, sys
from collections import defaultdict
seconds, ticks = defaultdict(list), defaultdict(list)
with open(sys.argv[1], encoding="utf-8") as file:
    for row in csv.DictReader(file, delimiter=";"):
        key = (row["Variante"], row["Etapa"], row["Iteracao"], row["Resolucao"])
        seconds[key].append(float(row["TempoResolucaoSeg"]))
        if row["TempoDeterministicoTicks"]:
            ticks[key].append(float(row["TempoDeterministicoTicks"]))
for key in sorted(seconds):
    median_ticks = statistics.median(ticks[key]) if ticks[key] else float("nan")
    print(*key, f"{statistics.median(seconds[key]):10.2f} s", f"{median_ticks:14.2f} ticks")
EOF
```

Read the numbers with these rules:

- **Compare like with like.** Each row of a variant must have the same `Etapa`, `Iteracao` and `Resolucao` as in `padrao`. A variant that needs more iterations of the network loop, or a solve with slacks, changes the problem, not only the time.
- **Ticks first, seconds second.** `TempoDeterministicoTicks` measures the solver's work and does not depend on the machine's load; `TempoResolucaoSeg` is what you wait for. An option that lowers the ticks but not the seconds did not help.
- **Check the results, not only the time.** An option changes how CPLEX searches. Compare each run's `resultado_processo_iter.csv` with `padrao`'s: the objectives must agree within the tolerances of "Validate a CPLEX build" in the README (1e-6 for the LP stages, 1e-4 for the `MILP` and the stages after a different commitment). `GapRelativoMip` must stay within the MIP gap. With `lp_barreira_cmo` or `"metodo_pl": "pontos_interiores"` the CMOs can change where the duals are not unique.
- **One case is one case.** An option that helps one case can hurt another. Before adopting one, measure it on more than one case and report what you measured, with the case named.
