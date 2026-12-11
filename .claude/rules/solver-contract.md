---
paths:
  - "crates/labdessem-solver/**/*.rs"
  - "crates/labdessem-simulation/src/**/*.rs"
  - "crates/labdessem-uc/src/**/*.rs"
---

# Solver Contract

Each rule below is a contract, not a style preference: a plausible deviation
still compiles and still returns numbers, but those numbers are wrong,
unreproducible, or misleading to whoever reads the statistics.

Code that predates a rule is corrected when the surrounding function is
touched (see `performance.md` intro).

## 1. One door to the solver

`SolverInterface` (in `labdessem-solver`) is the only way the rest of the
workspace talks to an LP/MIP solver. Backend types (`good_lp`, HiGHS handles,
raw status codes) do not appear in `labdessem-model`, `-network`, `-uc`,
`-simulation` or `-io`. A CLI argument that selects a backend maps to a
`labdessem-solver` enum; it does not re-export a backend type.

## 2. The model is resident; solves are patches

- `load_model` is called once per structural change of the LP. Between solves
  the backend keeps the model resident; it does not rebuild or re-consume it.
- Per-solve changes use `set_row_bounds` / `set_col_bounds` with index slices;
  appended rows use one `add_rows` batch.
- A backend that cannot keep the model resident (it consumes the problem on
  each solve) must say so in its type-level documentation and must **not**
  claim support for warm start or patch semantics. Silently rebuilding behind
  a patch-style interface is a violation: the interface promises a cost model
  the backend does not honor.

## 3. Statistics are measured, never fabricated

- Every field of `SolverStatistics` is either read from the solver or
  measured by the wrapper (wall time around the call). A value the backend
  cannot supply is **absent** (`Option`/documented not-available), never
  `0` — a zero that means "unknown" is indistinguishable from "zero
  iterations" and corrupts any aggregate.
- `SolutionView::iterations` reports the solver's iteration count for that
  solve, not a placeholder.
- A counter named `basis_offered` / `retry_count` / `first_try_successes`
  counts real events. A basis that is accepted by the signature but ignored
  by the backend must not be counted as "offered" without a matching
  "applied" counter, and the ignore must be explicit in the doc comment of the
  method.

## 4. Warm start and dual non-uniqueness

- A warm-started solve may return a different but equally optimal vertex than
  a cold solve: same objective and primal values where unique, **different
  duals**. Never assert `hot == cold`; assert (a) run-to-run reproducibility
  (same inputs, fresh solver instances → bit-identical outputs) and
  (b) declaration-order invariance (shuffling the order of entities in the
  input → bit-identical outputs).
- Any stage whose outputs are *derived from duals* (marginal cost / CMO,
  reduced costs, water values) stays **cold-started** unless the warm-started
  version is validated against the golden capture on the example cases and
  that validation is recorded in the commit message.
- A stored basis is applied only to the exact LP structure it was captured
  from. If the structure changed (rows added/removed, columns changed), the
  basis is dropped, not repaired heuristically.

## 5. Profiles: every field is forwarded or does not exist

- `HighsProfile` (and any future backend profile) holds only options the
  backend actually forwards to the solver. A field that is stored but not
  applied is a lie to the caller; remove it, or forward it and pin it with a
  test that observes the effect.
- Tolerances, presolve, scaling, algorithm and thread options are **explicit**
  in the profile — never inherited from the backend crate's defaults, which
  can change on a dependency bump.
- Per-phase profiles (e.g. UC-MIP vs. LP-CALC-CMO) are applied by delta: set
  only what differs from the previously applied profile.
- Changing any profile value is a result-affecting change: golden capture +
  CHANGELOG entry.

## 6. Status mapping is total and typed

- Every solver status maps to a variant of `SolverError` (or `Ok`). No `_ =>`
  catch-all that hides a new status; no `panic!`, `unwrap` or `expect` on
  solver output.
- Infeasible / unbounded / time-limit / numerical-trouble errors carry the
  diagnostic context needed to locate the problem (stage, hour, model name),
  attached by the caller that knows it — the backend does not invent context.
- If a retry ladder is ever introduced it is **count-based and clock-free**
  (attempt `k` uses profile `k`), so the result does not depend on machine
  speed. A wall-clock budget makes results irreproducible.

## 7. Threads and ownership

- One solver instance per worker; instances are never shared between threads.
- The solver's own thread count is part of the profile and is `1` whenever
  the caller parallelizes (see `performance.md` §6).
- Solution views borrow from the solver (`SolutionView<'_>`): copy out what
  must outlive the next call into a caller-owned buffer; do not hold the view
  across a patch or a solve.

## 8. Determinism of the model itself

- Rows and columns are emitted in an order that is a pure function of the
  *sorted* entity ids, never of input-file order or `HashMap` iteration. This
  is what makes declaration-order invariance (§4) true by construction.
- Row/column names, if emitted to the solver or to an LP dump, are derived
  from typed ids, so dumps of two equivalent runs are byte-identical and can
  be diffed.
