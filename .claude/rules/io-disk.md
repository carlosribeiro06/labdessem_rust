---
paths:
  - "crates/labdessem-io/**/*.rs"
  - "crates/labdessem-cli/**/*.rs"
---

# I/O and Disk Rules

Disk is touched at two moments only: **reading inputs** before the first
solve, and **writing final outputs**. No intermediate state is spilled to disk
(see `memory.md`). The rules below make those two moments safe: bounded
memory, no half-written files that look valid, and byte-identical outputs for
identical inputs.

Code that predates a rule is corrected when the surrounding function is
touched (see `performance.md` intro). Changing the *content* of an output
file (columns, order, number formatting) is a `BREAKING` CHANGELOG item; the
rules here change *how* files are written, never *what* they contain.

## 1. Atomic writes through one helper

- Every output file is written to `<final-name>.tmp` in the **same
  directory**, flushed (`flush()` — and `sync_all()` for files whose loss
  after a crash would be silent), and then moved with `fs::rename`. A reader
  never observes a half-written final file.
- Exactly one helper in `labdessem-io` (`output/common.rs`) implements this.
  No other code calls `fs::write` or `File::create` on a final output path.
- The explicit `flush()` before `rename` is mandatory: a `BufWriter` dropped
  without flushing swallows write errors.
- A failed or interrupted run leaves either complete previous outputs or a
  clearly marked incomplete state (§3) — never a mix that looks complete.

## 2. Stream, do not materialize

- Output rows are written through a `BufWriter` as they are produced. Building
  the whole file as one `String` (`csv_with_header(..) -> String` followed by
  `fs::write`) doubles peak memory and scales with output size; it is
  acceptable only for outputs bounded by a small constant.
- Inputs are parsed record by record with a reused record buffer
  (`csv::StringRecord` / `ByteRecord` with `read_record`), not collected into
  `Vec<Vec<String>>` and then converted.
- Each input file is read **once**. Re-reading a file to get a second column
  set is a bug.
- Writing and solving may overlap through a **bounded** channel to a writer
  thread (`sync_channel(n)`); an unbounded channel turns a slow disk into
  unbounded RAM.

## 3. A run states whether it finished

- The output directory carries a run-complete marker that is the **last**
  file written (it can list the files and their sizes). Consumers treat its
  absence as "run did not finish".
- On failure the run writes a `.partial` marker instead, so that a stale
  directory from an earlier run is never mistaken for the result of this one.
- The marker is written with the same atomic helper as everything else.

## 4. Fail before the solve, not after it

- The output directory is created and proven writable (probe file created and
  removed) **before the first solve**. A bad `--output-dir` must fail in
  milliseconds, not after hours of computation.
- All input validation that can be done without solving is done up front, in
  one pass, and reports all problems found (with file and line), not just the
  first.
- The list of output files a run will produce is declared in one place, so
  the pre-flight check, the completion marker and the documentation agree.

## 5. Outputs are byte-deterministic

Identical inputs produce byte-identical output files:

- Rows are emitted in an order that is a pure function of sorted entity ids
  and time index — never `HashMap` iteration order, never input-file order.
- `f64` formatting is a single documented function (shortest round-trip, or a
  fixed precision) used by every writer. No mixing of `{}` and `{:.6}` across
  files for the same quantity.
- No timestamps, hostnames, absolute paths, thread counts or run ids inside
  data files. Such metadata, if wanted, goes in the marker/manifest, which
  tests exclude from byte comparison.

## 6. Errors carry their location

- I/O errors carry the operation and the path (`ReadFailed { path, source }`,
  `WriteFailed { path, source }`); no bare `io::Error` propagated with `?`
  from library code, no `unwrap`/`expect`.
- Parse errors carry file, line and column name.
- The CLI maps errors to a non-zero exit code and prints the full chain; it
  never prints partial success.

## 7. Temp files only in tests

Production code does not create temporary files. If a code path appears to
need one, that is a design question to escalate, because it breaks the
RAM-centric contract. Tests use `tempfile::TempDir` and never write into the
repository tree or the current directory.
