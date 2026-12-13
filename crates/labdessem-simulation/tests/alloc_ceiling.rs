//! Allocation ceiling of a network run with flow cuts (ADR-007, `testing.md` section 3).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::hint::black_box;
use std::num::NonZeroU32;

use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};
use labdessem_simulation::{ExecutionOption, run_simulation_with_max_swallowing};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Heap blocks the whole run allocates, exactly, with no slack: 103166, measured by ticket-045
/// (103177 by ticket-043, 166735 by ticket-041, 166753 by ticket-038). Ticket-043 replaced the
/// `String` name of every constraint and objective term by a `VarRef` and removed the name map of
/// the LP conversion; the 63558-block drop is the measured total of both, not split between them.
/// Ticket-045 reads the duals of LP-CALC-CMO through the `RowLayout` of the solved model, so
/// `compute_cmb_cmo_data` no longer builds an `Indexing`: the 11-block drop is that call, which
/// allocates 11 blocks on this case (measured on its own).
///
/// The ceiling is not zero because `good_lp`'s `HighsSolver` rebuilds the problem on every `solve`
/// and allocates while doing so (ticket-028, ADR-007). The labdessem kernels are pinned to zero
/// elsewhere (ticket-025, ticket-037); this ceiling catches a regression anywhere else in the run.
///
/// Ratchet: a ticket that changes the count updates this constant in the same commit, to the value
/// the failing check prints (`lower ALLOC_BLOCK_CEILING to <n>` when the count drops, the count and
/// the ceiling when it rises). The check is
/// `cargo test -p labdessem-simulation --features slow-tests --test alloc_ceiling`.
///
/// The count is deterministic only with the pinned toolchain and `Cargo.lock` (ADR-008),
/// `threads = 1`, and the test profile (`cargo test`, with `debug_assertions`): the ratchet is off
/// in other profiles, and the constant must not be set from one.
///
/// Review trigger: ticket-056 replaces this ceiling with zero once the backend keeps a resident model.
const ALLOC_BLOCK_CEILING: u64 = 103_166;

const SEED: u64 = 19;
const DIMS: SyntheticDims = SyntheticDims {
    buses: 30,
    branches: 45,
    thermals: 10,
    hydros: 4,
    submarkets: 2,
    periods: 24,
    line_capacity_factor: 2.0,
};

fn blocks_during<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let before = dhat::HeapStats::get().total_blocks;
    let out = f();
    (out, dhat::HeapStats::get().total_blocks - before)
}

fn canary_counts_one_allocation() {
    let ((), blocks) = blocks_during(|| {
        black_box(Vec::<u64>::with_capacity(4));
    });
    dhat::assert_eq!(blocks, 1, "the counting allocator saw {blocks} blocks");
    println!("canary_counts_one_allocation: {blocks} block");
}

fn main() {
    let _profiler = dhat::Profiler::builder()
        .testing()
        .file_name(concat!(
            env!("CARGO_TARGET_TMPDIR"),
            "/dhat-heap-simulation-alloc_ceiling.json"
        ))
        .build();
    canary_counts_one_allocation();

    let system = synthetic_system(SEED, &DIMS);
    let (result, blocks) = blocks_during(|| {
        run_simulation_with_max_swallowing(
            &system,
            true,
            ExecutionOption::Iterative,
            false,
            NonZeroU32::new(1),
        )
    });
    let result = result.expect("synthetic network run with flow cuts failed");
    let cuts = result.accumulated_flow_cuts;
    dhat::assert!(cuts > 0, "the run added no flow cut");

    println!("alloc_ceiling: {blocks} blocks (ceiling {ALLOC_BLOCK_CEILING}), {cuts} flow cuts");
    dhat::assert!(
        blocks <= ALLOC_BLOCK_CEILING,
        "the run allocated {blocks} blocks, above the ceiling {ALLOC_BLOCK_CEILING}"
    );
    if cfg!(debug_assertions) {
        dhat::assert!(
            blocks >= ALLOC_BLOCK_CEILING,
            "lower ALLOC_BLOCK_CEILING to {blocks}"
        );
    }
}
