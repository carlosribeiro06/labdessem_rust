---
paths:
  - "crates/labdessem-core/src/**/*.rs"
  - "crates/labdessem-model/src/**/*.rs"
  - "crates/labdessem-network/src/**/*.rs"
  - "crates/labdessem-simulation/src/**/*.rs"
  - "crates/labdessem-solver/src/**/*.rs"
  - "crates/labdessem-uc/src/**/*.rs"
---

# Memory Rules — RAM-Centric by Design

The working set of a run lives in RAM. Disk is for **inputs** (read once) and
**final outputs** (written once, atomically — see `io-disk.md`). There is no
spill-to-disk of intermediate state, no memory-mapped scratch, no temporary
files in the solve path. The price of that choice is that peak RAM must be
**known and bounded by the study dimensions**, which is what the rules below
enforce.

Code that predates a rule is corrected when the surrounding function is
touched (see `performance.md` intro).

## 1. Everything is sized from the study dimensions

After input load and validation, the dimensions of the study are known:
hours/periods, hydros, thermals, buses, branches, segments, cut counts. Every
resident structure has a size that is a **closed-form function of those
dimensions**. If you cannot write the formula for how many bytes a new
structure occupies, the design is not finished.

## 2. Workspace structs, allocated once, grow-only

- Per-run mutable buffers live in a workspace/context struct built from a
  `Sizing` value derived from the `System` and horizon. Construction is the
  only place that allocates (`Vec::with_capacity(sizing.x)`).
- Reuse paths (called per hour/stage/solve) **never grow** a buffer. If a
  buffer would need to grow there, that is a sizing bug: put a
  `debug_assert!` on the capacity so tests catch it, and fix `Sizing`.
- Buffers are grow-only across runs of the same workspace; shrinking and
  re-allocating per call is forbidden.
- Prefer one flat `Vec<f64>` + stride (or `Range<usize>` slices into an
  arena) over `Vec<Vec<f64>>` and over one `Vec` per entity.

## 3. Estimate peak RAM in exactly one place

- A single function (`estimate_resident_bytes(&Sizing) -> u64` or
  equivalent) returns the estimated resident size of a run, summing the
  per-structure formulas. It is logged at run start.
- Any change that adds or enlarges a resident structure updates that
  function **in the same commit**.
- Dense `O(n²)` structures (bus-by-bus matrices, PTDF, cut-by-variable
  matrices) are named explicitly in the estimate; they are the ones that turn
  a 1k-bus case into a memory problem.
- When a configured memory limit exists, a run whose estimate exceeds it
  fails **before the first solve** with a typed error that states the
  estimate and the limit. Failing hours into a run with the OOM killer is not
  acceptable.

## 4. Strings and names are interned once

- Entity names are read once at input load and mapped to typed ids
  (`labdessem-core::ids`). The model refers to entities by id.
- No `String` clone per term, per row, per hour. Cloning a name is allowed
  only to build output records at the output boundary.
- Prefer `&'static str` or an id→name table lookup at the point of emitting
  messages.

## 5. Borrow big things, share read-only with `Arc`

- `System`, `LpTemplate` and the network model are built once and passed by
  reference. Cloning one of them is a design smell that needs a stated
  reason.
- Data shared read-only across workers is wrapped in `Arc` (or borrowed via
  scoped threads); mutable per-worker data is owned by the worker.
- No `Box::leak`, no global mutable state, no `lazy_static`/`OnceLock` caches
  keyed by input data (they make runs depend on call history).

## 6. No `Box<dyn Trait>` for closed sets

When the set of variants is closed and known (solver backends, constraint
families, objective terms), use an `enum` (or a generic parameter with static
dispatch, as `SolverInterface` already does). Reserve trait objects for
genuinely open extension points, and never on a per-hour path.

## 7. Release working data as soon as it is final

- Per-hour/per-stage result rows are handed to the writer (or accumulated in
  a bounded structure) and dropped; a run does not keep every intermediate
  `Vec<Row>` alive to the end just to write them in one go.
- Large temporaries inside a function are scoped so they drop before the next
  large allocation; do not hold two copies of a big matrix live at once
  (e.g. the original and its inverse) unless the algorithm needs both, and
  then say so in the estimate.

## 8. Memory claims require measurement

"Reduces memory" needs a number from a heap profiler (`heaptrack`, DHAT) on a
named case, before and after. Peak RSS from `/usr/bin/time -v` is acceptable
as a coarse check. The estimate in §3 is validated against the measured peak
on at least one case and the discrepancy is recorded when the formula is
changed.
