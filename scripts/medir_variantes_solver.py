#!/usr/bin/env python3
"""Measure solver options on one case.

Runs `labdessem run` once per variant of the case's study_config.json and joins the
RESULTADOS/estatisticas_solver.csv of every run into one CSV. See docs/solver-measurement.md.

The case directory is never modified. The case is copied once into WORK_DIR; each run writes
its variant's study_config.json into that copy, runs labdessem there and moves RESULTADOS into
the run's own directory.

Only the Python 3 standard library is used; Python 3.8 or later.
"""

from __future__ import annotations

import argparse
import csv
import json
import logging
import re
import shutil
import subprocess
import sys
import time
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

CONFIG_FILE = "study_config.json"
RESULTS_DIR = "RESULTADOS"
STATISTICS_FILE = "estatisticas_solver.csv"

# The study_config.json keys that choose the solver's options. Every variant starts from the
# case's configuration without them, so a variant names every solver option it changes and
# `{}` runs the solver's defaults.
SOLVER_KEYS = ("metodo_pl", "perfil_solver", "ajustes_cplex")

# The variants measured when --variants is not given: the solver's defaults, then one change at
# a time. Each maps study_config.json keys to their values in that variant.
DEFAULT_VARIANTS: dict[str, dict[str, Any]] = {
    "padrao": {},
    "lp_barreira": {"metodo_pl": "pontos_interiores_simplex"},
    "lp_barreira_cmo": {"metodo_pl": "pontos_interiores_simplex_cmo"},
    "grande_porte": {"perfil_solver": "grande_porte"},
    "raiz_simplex_dual": {"ajustes_cplex": {"algoritmo_raiz_milp": "simplex_dual"}},
    "probing_desligado": {"ajustes_cplex": {"probing": "desligado"}},
}

VARIANT_NAME = re.compile(r"^[A-Za-z0-9_.-]+$")

log = logging.getLogger("medir_variantes_solver")


class UsageError(Exception):
    """A problem with the arguments or the inputs, found before or between runs."""


def parse_args(argv: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Run labdessem once per study_config.json variant of a case and join the "
            f"{STATISTICS_FILE} of every run."
        )
    )
    parser.add_argument("case_dir", type=Path, help="case directory, with study_config.json")
    parser.add_argument(
        "work_dir",
        type=Path,
        help="directory for the copy of the case and every run's results; must not exist",
    )
    parser.add_argument(
        "--labdessem", required=True, help="the labdessem binary to run (the CPLEX build)"
    )
    parser.add_argument(
        "--variants",
        type=Path,
        help="JSON file mapping each variant name to its study_config.json keys "
        "(default: the variants --list prints)",
    )
    parser.add_argument(
        "--repeat", type=int, default=1, help="runs of each variant, taken in turns (default: 1)"
    )
    parser.add_argument("--threads", type=int, help="passed to labdessem run --threads")
    parser.add_argument(
        "--timeout", type=float, help="seconds after which a run is stopped (default: none)"
    )
    parser.add_argument(
        "--list",
        action="store_true",
        help="print each variant's study_config.json and run nothing",
    )
    args = parser.parse_args(argv)
    if args.repeat < 1:
        parser.error("--repeat must be at least 1")
    if args.threads is not None and args.threads < 1:
        parser.error("--threads must be at least 1")
    if args.timeout is not None and args.timeout <= 0:
        parser.error("--timeout must be positive")
    return args


def load_variants(path: Path | None) -> dict[str, dict[str, Any]]:
    if path is None:
        return DEFAULT_VARIANTS
    with path.open(encoding="utf-8") as file:
        variants = json.load(file)
    if not isinstance(variants, dict) or not variants:
        raise UsageError(f"{path}: expected a non-empty JSON object of variants")
    for name, keys in variants.items():
        if not VARIANT_NAME.match(name):
            raise UsageError(f"{path}: variant name {name!r} may only use letters, digits, _ . -")
        if not isinstance(keys, dict):
            raise UsageError(f"{path}: variant {name!r} must be a JSON object of keys")
    return variants


def variant_config(base: Mapping[str, Any], keys: Mapping[str, Any]) -> dict[str, Any]:
    """The case's configuration without its solver keys, with the variant's keys over it."""
    config = {key: value for key, value in base.items() if key not in SOLVER_KEYS}
    config.update(keys)
    return config


def read_statistics(path: Path) -> tuple[list[str], list[list[str]]]:
    """The header and rows of a statistics file, after its description preamble."""
    lines = path.read_text(encoding="utf-8").splitlines()
    start = next((i for i, line in enumerate(lines) if line.startswith("Etapa;")), None)
    if start is None:
        raise UsageError(f"{path}: no header line starting with 'Etapa;'")
    rows = list(csv.reader(lines[start:], delimiter=";"))
    return rows[0], rows[1:]


def write_json(path: Path, value: Mapping[str, Any]) -> None:
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def append_row(path: Path, row: Sequence[object]) -> None:
    with path.open("a", encoding="utf-8", newline="") as file:
        csv.writer(file, delimiter=";", lineterminator="\n").writerow(row)


def run_once(
    binary: str,
    case_copy: Path,
    config: Mapping[str, Any],
    run_dir: Path,
    threads: int | None,
    timeout: float | None,
) -> tuple[int | str, float]:
    """Run labdessem on the copy with `config`. Returns its exit code, or "TIMEOUT", and the
    seconds the run took."""
    write_json(case_copy / CONFIG_FILE, config)
    shutil.rmtree(case_copy / RESULTS_DIR, ignore_errors=True)
    command = [binary, "run", str(case_copy)]
    if threads is not None:
        command += ["--threads", str(threads)]
    run_dir.mkdir(parents=True)
    write_json(run_dir / CONFIG_FILE, config)
    code: int | str
    start = time.monotonic()
    with (run_dir / "stdout.txt").open("w", encoding="utf-8") as out:
        with (run_dir / "stderr.txt").open("w", encoding="utf-8") as err:
            try:
                code = subprocess.run(command, stdout=out, stderr=err, timeout=timeout).returncode
            except subprocess.TimeoutExpired:
                code = "TIMEOUT"
    seconds = time.monotonic() - start
    if (case_copy / RESULTS_DIR).exists():
        shutil.move(str(case_copy / RESULTS_DIR), str(run_dir / RESULTS_DIR))
    return code, seconds


def measure(args: argparse.Namespace) -> int:
    variants = load_variants(args.variants)
    with (args.case_dir / CONFIG_FILE).open(encoding="utf-8") as file:
        base = json.load(file)

    if args.list:
        for name, keys in variants.items():
            config = json.dumps(variant_config(base, keys), indent=2, ensure_ascii=False)
            sys.stdout.write(f"== {name}\n{config}\n")
        return 0

    if shutil.which(args.labdessem) is None:
        raise UsageError(f"{args.labdessem} is not an executable")
    if args.work_dir.exists():
        raise UsageError(f"{args.work_dir} exists; give a new directory")

    case_copy = args.work_dir / "caso"
    shutil.copytree(
        args.case_dir, case_copy, ignore=shutil.ignore_patterns(RESULTS_DIR), symlinks=True
    )
    runs_path = args.work_dir / "execucoes.csv"
    statistics_path = args.work_dir / "estatisticas_variantes.csv"
    append_row(
        runs_path, ["Variante", "Repeticao", "CodigoSaida", "TempoTotalSeg", "Configuracao"]
    )

    statistics_header: list[str] | None = None
    total = len(variants) * args.repeat
    done = 0
    failed = 0
    for repetition in range(1, args.repeat + 1):
        for name, keys in variants.items():
            done += 1
            run_dir = args.work_dir / "execucoes" / name / str(repetition)
            code, seconds = run_once(
                args.labdessem,
                case_copy,
                variant_config(base, keys),
                run_dir,
                args.threads,
                args.timeout,
            )
            log.info(
                "[%d/%d] %s #%d: exit %s in %.1f s", done, total, name, repetition, code, seconds
            )
            if code != 0:
                failed += 1
            compact = json.dumps(keys, ensure_ascii=False, separators=(",", ":"))
            append_row(runs_path, [name, repetition, code, f"{seconds:.3f}", compact])

            statistics = run_dir / RESULTS_DIR / STATISTICS_FILE
            if code != 0 or not statistics.exists():
                continue
            header, rows = read_statistics(statistics)
            if statistics_header is None:
                statistics_header = header
                append_row(statistics_path, ["Variante", "Repeticao", *header])
            elif header != statistics_header:
                raise UsageError(f"{statistics} has other columns than the first run's")
            for row in rows:
                append_row(statistics_path, [name, repetition, *row])

    log.info("runs: %s", runs_path)
    if statistics_header is None:
        log.info("no run succeeded: no statistics to join")
    else:
        log.info("statistics: %s", statistics_path)
    if failed:
        log.error("%d of %d runs failed: see each run's stderr.txt", failed, total)
        return 1
    return 0


def main(argv: Sequence[str]) -> int:
    logging.basicConfig(level=logging.INFO, format="%(message)s", stream=sys.stdout)
    args = parse_args(argv)
    try:
        return measure(args)
    except (UsageError, OSError, json.JSONDecodeError) as error:
        log.error("error: %s", error)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
