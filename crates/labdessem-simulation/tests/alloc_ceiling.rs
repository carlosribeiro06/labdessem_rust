//! Allocation ceiling of a network run with flow cuts (ADR-007, `testing.md` section 3).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::hint::black_box;
use std::num::NonZeroU32;

use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};
use labdessem_simulation::{ExecutionOption, run_simulation_with_max_swallowing};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Heap blocks the whole run allocates, exactly, with no slack: 9428.
///
/// Ratchet: a change that alters the count updates this constant in the same commit, to the value
/// the failing check prints (`lower ALLOC_BLOCK_CEILING to <n>` when the count drops, the count and
/// the ceiling when it rises). A run that allocates one block more fails. The check is
/// `cargo test -p labdessem-simulation --features slow-tests --test alloc_ceiling`.
///
/// The count is deterministic only with the pinned toolchain and `Cargo.lock` (ADR-008),
/// `threads = 1`, and the test profile (`cargo test`, with `debug_assertions`): the ratchet is off
/// in other profiles, and the constant must not be set from one.
///
/// History, newest first, as the count after each change and the change in blocks (dhat charges the
/// growth of a `Vec` to the line that first allocated it, so a block count is the sum of the
/// sites a change touches):
/// - reading the line flows of the final LP-CALC-CMO solution from the `InjectionColumns` of the
///   `ColumnLayout` the stage returns, instead of the column offsets of an `Indexing` built for that
///   call: 9428, -11 (the blocks of that `Indexing`)
/// - reading the commitment columns of `CommitmentFixes::from_solution` from the `ColumnLayout` that
///   the MILP stage returns, a fixed array that adds no heap block, instead of an `Indexing` built
///   per MILP solution: 9439, -11
/// - adding the 15th term to the estimate line logged at the start of the run: 9450, +2 (its
///   `String`)
/// - copying the solution of each LP solve of the cut loop into one `LpSolution` reserved from the
///   `Sizing` with `SolutionView::copy_into`, instead of `SolutionView::to_owned`: 9448, -9 (18
///   blocks of `to_vec` over the 6 solves of the run become 9)
/// - sizing the `HighsSolver`, new-key, row batch and patch buffers of the LP cut loop from the
///   `Sizing`, so none of them grows: 9457, -89 (the first `add_rows` of a new instance allocates 0
///   blocks)
/// - building the terms of each flow cut into one scratch `Vec` per `add_flow_cuts` call and giving
///   each row a `Vec<LinearTerm>` of its exact length, and sizing the `FlowCutInput` of each period
///   from the `Indexing`: 9546, -2007
/// - logging the estimated resident memory at the start of the run: 11553, +813 (781 from
///   `Sizing::from_system` building the base `Model` and its `RowLayout` once more, 32 from
///   `Sizing::estimate_line`)
/// - appending the rows of the new cuts to the model the solver holds, instead of rebuilding the
///   `Model`, converting it to a template and loading it, in each iteration of the LP cut loop
///   after the first: 10740, -2991
/// - fixing the commitment of LP-FIXED with `CommitmentFixes`, which built an `Indexing` once per
///   MILP solution: 13731, +11 (this case has no UCT and no UCH, so `apply` allocates nothing)
/// - keeping one `HiGHS` instance resident and passing each loaded template to it as flat buffers,
///   instead of building a `RowProblem` per solve: 13720, -15273
/// - reading the `HiGHS` solution into the backend buffers with `Highs_getSolution` and
///   `Highs_getIntInfoValue`: 28993, -30 (five blocks on each of the six solves of this case)
/// - handing each problem to `HiGHS` through the `highs` crate instead of building an expression
///   map per term and per row: 29023, -57933
/// - removing the stored `name` of every `Variable` and `LinearConstraint`: 86956, -10950
/// - building the `FlowCutInput` of a period once per `add_flow_cuts` call instead of once per cut,
///   and dropping the `FlowCutMapping` that nobody read: 97906, -5260 (28 blocks the mapping, 5232
///   the shared input; caching the input by the last period seen instead of by period measures
///   103138 here, as an input per cut does, so this check fails on it)
/// - reading the duals of LP-CALC-CMO through the `RowLayout` of the solved model, so
///   `compute_cmb_cmo_data` no longer builds an `Indexing`: 103166, -11
/// - replacing the `String` name of every constraint and objective term by a `VarRef` and removing
///   the name map of the LP conversion: 103177, -63558
///
/// The ceiling is not zero because the simulation builds a `Model`, an `LpTemplate` and a `RowLayout`
/// per stage (ADR-007). The dhat profile of this run at 9450 blocks, read with full backtraces
/// (`trim_backtraces(None)`), gave every block a `labdessem` site; a block counts the allocation and
/// the reallocations of a grown `Vec`. The two 11-block drops since were not profiled again:
/// - 3242: `compute_line_flows`, of which 2160 are the `String` of the from and to bus names of each
///   branch and period and 1080 the `branch.name.clone()` of each branch and period;
/// - 3217: the model builders, which run once per stage solve and once more in
///   `Sizing::from_system`: 768 for the `Vec<LinearTerm>` of each plant and period of
///   `build_hydro_balance_constraints`, 576 for `demand_balance_terms`, 384 on each of four other
///   hydro sites;
/// - 2243: `add_flow_cuts`, whose largest sites are the two rows of each of the 1116 cut keys (2232
///   blocks together);
/// - 748 on the rest: the duals and `all_flow_constraints` of the network crate 262
///   (`compute_cmo_from_cmb` 144, `all_flow_constraints` 108), `FlowCutInput::with_capacity` 164,
///   other network sites 118 (`detect_flow_violations` 90), the solver 96 (`HighsSolver` 25,
///   `model_to_lp_template` 65, `SolutionView::copy_into` 6) and other simulation sites 108.
///
/// The solve loop of the backend (`load_model`, the patches, `add_rows`, `solve` and the read of the
/// solution) is pinned to zero by `solve_loop_no_alloc` in `labdessem-solver/tests/no_alloc.rs`, and
/// the labdessem kernels are pinned to zero elsewhere; this ceiling catches a regression anywhere
/// else in the run.
///
/// Review trigger: the biggest site left is `compute_line_flows`, 3242 blocks. Moving those names
/// out of the run (`LineFlowResult` carrying ids, resolved to names in the CLI conversions) lowers
/// this ceiling by about that many blocks; the next site to review is the two rows of each cut key
/// in `add_flow_cuts`, 2232 blocks together.
const ALLOC_BLOCK_CEILING: u64 = 9_428;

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
