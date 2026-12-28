---
paths:
  - "crates/*/tests/**/*.rs"
  - "crates/*/src/**/tests.rs"
  - "crates/*/src/test_support.rs"
  - "crates/labdessem-cli/src/*_integration.rs"
---

# Testing Rules — Determinism, Golden Capture, Zero Allocation

Every performance or memory rule in `performance.md`, `memory.md`,
`solver-contract.md` and `io-disk.md` is only as good as the test that pins
it. A rule without a named test regresses silently.

## 1. Determinism is two properties, never three

1. **Run-to-run reproducibility** — same inputs, fresh solver instances,
   bit-identical outputs.
2. **Declaration-order invariance** — the same study with entities listed in a
   different order (thermals, hydros, buses, branches shuffled in the input
   files) produces bit-identical outputs.

Cross-algorithm equivalence is **not** part of the contract: a warm-started
solve may report a different optimal vertex (different duals) than a cold
one. Never write a test that asserts `hot == cold`; assert (1) and (2).

Compare `f64` with `to_bits()` equality when a test claims bit-identity.
Tolerance comparisons (`abs diff < eps`) are only for cases where the
contract genuinely is "numerically equal" (e.g. a different formulation of
the same math), and the epsilon is named and justified in the test.

## 2. Golden capture gates every "behavior-preserving" change

A refactor or optimization that claims to preserve results needs a golden
comparison that was **captured before the change**:

1. On the example cases under `examples/`, run the unchanged code and store
   the output files (or a hash of each, e.g. SHA-256, plus the `f64` bit
   patterns of the key result vectors).
2. After the change, rerun and require byte-identical files.
3. If a difference is intended, it is a `BREAKING` CHANGELOG entry with the
   reason, and the golden is re-captured in the same commit.

The golden capture lives in the repository as a test or a script with the
procedure documented — not in someone's scratch directory. One example case
per distinct code path (with/without UC, with/without network, with/without
FPHA, with pumping, …) so a path cannot regress unobserved.

## 3. Zero-allocation tests for solve loops

Every solve loop declared allocation-free in `performance.md` §4 has a test
that counts heap allocations across N iterations after one warm-up and
asserts the count is **zero**.

- Use a counting allocator from a **dev-dependency crate** (e.g. `stats_alloc`
  or `dhat`'s heap-testing mode). The workspace forbids `unsafe_code`, and a
  hand-written `unsafe impl GlobalAlloc` would violate that; the unsafe lives
  inside the dependency.
- A `#[global_allocator]` is per test **binary**: put each such test in its own
  file under `tests/` so it does not instrument unrelated tests.
- Warm up first (the first call legitimately sizes buffers), then measure.
- Name the test for the loop it pins: `solve_loop_no_alloc`,
  `flow_cut_loop_no_alloc`, `line_flow_no_alloc`, so a failure points at the
  rule.

## 4. Scaling tests for complexity rules

A rule such as "row assembly is `O(nnz)`" is pinned by a test that is robust
to machine speed: build two sizes (`n` and `4n`) and assert the work counter
(or the elapsed ratio with a generous bound) grows ≈ linearly, not
quadratically. Prefer a deterministic work counter (number of inner-loop
steps) over wall-clock where the code exposes one.

Benchmarks (Criterion) belong in `benches/` and are run by hand or in a
scheduled job; they do not gate CI on absolute times, only report. Tests that
take more than a few seconds are marked `#[ignore = "slow"]` or gated behind a
`slow-tests` feature so default `cargo test --workspace` stays fast.

## 5. Output and I/O tests

- Every test that writes files uses `tempfile::TempDir`; none writes into the
  repo tree or the current directory.
- Atomic-write behavior is tested by failure injection: make the final
  directory read-only or the target a directory, and assert that no final
  file and no `.tmp` is left behind and the error carries the path.
- Byte-determinism of outputs is tested by running the same study twice (and
  once with shuffled input order) and comparing every output file
  byte-for-byte, excluding the run marker.

## 6. Test hygiene

- Test code may use `unwrap`/`expect`/`float_cmp` through a **file-level**
  `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]` —
  never a crate-level or workspace-level relaxation.
- Shared fixtures live in `labdessem-core`'s `test_support` module behind the
  `test-support` feature; they are not copy-pasted between crates.
- One invariant per test, named for the invariant
  (`row_assembly_matches_reference_transpose`), not for the function.
- A bug fix starts with a failing test that reproduces it.
- The unsafe-code boundary test (`unsafe_scope`) is a fitness test: if it
  fails, fix the code, do not edit the test to match.
