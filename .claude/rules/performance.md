---
paths:
  - "crates/labdessem-solver/**/*.rs"
  - "crates/labdessem-simulation/src/**/*.rs"
  - "crates/labdessem-model/src/**/*.rs"
  - "crates/labdessem-network/src/**/*.rs"
  - "crates/labdessem-uc/src/**/*.rs"
---

# Computational Performance Rules

These rules describe the target contract for every code path that runs per
hour, per stage, per block or per solve. Code that predates a rule is brought
into line when the surrounding function is touched; a violation found in code
you are not otherwise changing is reported, not silently rewritten (it may
need its own golden capture — see `testing.md` §2).

Performance work is only accepted with a measurement (§8) **and** a
bit-identical golden comparison. A faster result that differs in the last bit
is a behavior change, not an optimization.

## 1. Build once, patch, solve

The LP structure (columns, rows, matrix) is built once per structural change
and loaded into the solver once. Everything that varies between solves is a
**patch** of bounds or right-hand sides:

- Data-only changes (demand, inflow, prices, commitment fixings, flow cuts'
  RHS) go through `set_row_bounds` / `set_col_bounds`, never through a model
  rebuild.
- Rows that must be appended (`add_rows`) are appended in one batch per
  iteration of the cut loop, not one call per row.
- A `LpTemplate` is never cloned per solve. If a backend needs to consume a
  template, the clone happens once in `load_model`, not in the solve path.
- Each family of patched bounds has exactly **one** owning function. Two
  call sites writing the same bound family is a bug waiting for an ordering
  change.

## 2. No quadratic scans hiding in assembly code

Any loop nest whose innermost statement is an equality test of an element
against an *outer loop index* (`if row_index[k] == row`) is a transpose that
was not written as a transpose. Assembling row-wise data from CSC (or
column-wise from CSR) is **one pass over the non-zeros** into pre-sized
per-row storage — `O(nnz)`, never `O(rows × nnz)` or `O(rows × cols × nnz)`.

The same holds for lookups: no `Vec::contains`, `iter().position(..)` or
linear `find` inside a loop over the same collection. Build the index once.

## 3. Typed indices, not strings, inside loops

Strings (variable names, constraint names, entity names) exist for input
validation, diagnostics and output. They never participate in per-term,
per-row or per-hour work:

- A term of a constraint refers to its variable by a typed offset
  (`VarRef`, mapped by the `ColumnLayout` of the built model; for rows,
  `RowRef` and `RowLayout`), resolved **once** at model-construction time.
- No `HashMap<&str, usize>` / `HashMap<String, _>` lookup per term while
  building or patching a model.
- No `format!`, `to_string`, `clone` of a `String` in a solve loop, except on
  an error path that is about to return.
- Names for diagnostics are produced lazily from the typed index when
  (and only when) a message is actually emitted.

## 4. Allocation discipline in solve loops

A solve loop is any code executed once per hour/stage/segment/iteration/
solve. Inside it:

- No `Vec::new()`, `vec![..]`, `collect()` into a fresh `Vec`, `Box::new`,
  `String` building or `clone()` of an owned collection.
- Buffers are owned by a workspace/context struct, sized at construction
  (see `memory.md` §2), and reused with `clear()` + `extend`/`resize` or by
  overwriting in place.
- Moving a buffer out of `&mut self` for the duration of a call uses
  `std::mem::take` and puts it back; it is not re-allocated.
- Results handed to the next stage are written into a caller-provided output
  buffer (`fn f(.., out: &mut Vec<f64>)`) rather than returned as a fresh
  `Vec` when the call is per-hour.
- A loop that is allocation-free today is pinned by a counting-allocator test
  (`testing.md` §3) so it stays so.

## 5. Linear algebra: factor once, reuse

- A matrix that depends only on topology (susceptance, PTDF, reduced
  matrices) is computed **once per run** and stored in the context; it is
  never recomputed per hour.
- Inverting an `n × n` matrix is **one** elimination over `[A | I]` (or one
  factorization reused for all right-hand sides). Solving `n` right-hand
  sides by running `n` independent full eliminations is `O(n⁴)` work for an
  `O(n³)` problem and is not allowed.
- Dense matrices are flat row-major `Vec<f64>` with an explicit stride, not
  `Vec<Vec<f64>>` (one allocation, contiguous rows, predictable cache
  behavior). Use a `Matrix` newtype so the stride lives in one place.
- Reductions over `f64` have a **fixed association order** that is part of the
  result contract. Changing the order of a sum (iterator `rev`, chunked
  `sum`, parallel reduce) changes bits: it needs a golden capture and a
  `BREAKING` CHANGELOG marker.

## 6. Parallelism is allowed only if deterministic

- Independent units of work (e.g. fitting per hydro, per-case runs) may run
  in parallel; each worker **owns** its solver instance and its workspace.
  Nothing mutable is shared; a `SolverInterface` is `Send`, never shared
  between threads.
- When the outer level is parallel, the solver runs with `threads = 1`; two
  levels of parallelism oversubscribe cores and make timings meaningless.
- Results land in **index-ordered slots** (`results[i] = ..`) and are
  combined afterwards in canonical order. Never reduce in completion order,
  never iterate a `HashMap` to produce numerical output.
- A parallel path must produce output byte-identical to the sequential path;
  the sequential path stays as the reference and is the one under test.

## 7. Float and build flags are part of the result contract

- Do not add `-ffast-math`, `-ffp-contract=fast`, `-march=native` or
  `-C target-cpu=native` to any profile, `.cargo/config.toml`, `build.rs` or
  `cc` invocation. They can change floating-point results between machines;
  bit-identity is a project contract (see `CHANGELOG.md`).
- Any change of solver presolve / scaling / tolerance / algorithm option is a
  result-affecting change: golden capture + CHANGELOG entry.
- Release profile changes (`lto`, `codegen-units`, `panic`, `opt-level`) are
  verified with the golden comparison before merge, not assumed neutral.

## 8. Claims require measurement

- "Faster" or "uses less memory" in a commit message, PR or CHANGELOG entry
  needs a before/after number from a reproducible harness (Criterion bench or
  an `--ignored` timing test) on a case large enough for the effect to be
  visible, with the case named.
- Measure on a representative size: an optimization of an `O(n²)` pattern is
  invisible on the 24-hour toy case and decisive on a full-horizon case.
- Profile before optimizing (`cargo flamegraph` / `perf`) and say which
  function dominated. Do not optimize what was not measured.
