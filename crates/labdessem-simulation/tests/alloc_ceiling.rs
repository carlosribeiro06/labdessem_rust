//! Allocation ceiling of a network run with flow cuts (ADR-007, `testing.md` section 3).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::hint::black_box;
use std::num::NonZeroU32;

use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};
use labdessem_simulation::{ExecutionOption, run_simulation_with_max_swallowing};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Heap blocks the whole run allocates, exactly, with no slack: 9428 (9439 measured with the
/// commitment columns read from the layout, 9450 measured by ticket-061,
/// 9448 by ticket-060, 9457 by ticket-059, 9546 by ticket-059a, 11553 by ticket-058, 10740 by ticket-053, 13731 by ticket-052, 13720 by
/// ticket-051d, 28993 by ticket-051c, 29023 by ticket-051b, 86956 by ticket-049a, 97906 by
/// ticket-047, 103166 by ticket-045, 103177 by ticket-043, 166735 by ticket-041, 166753 by
/// ticket-038).
/// `CommitmentFixes::from_solution` reads the commitment columns from the `ColumnLayout` that the
/// MILP stage returns with its solution, a fixed array of 17 positions that adds no heap block,
/// instead of building an `Indexing` and its column offsets from the system. The run goes from 9450
/// to 9439 blocks, the 11-block drop: the 11 blocks the dhat profile attributed to that `Indexing`,
/// built once per MILP solution. The site list below was read before this change and was not read
/// again.
/// The line flows of the final LP-CALC-CMO solution are computed from the `InjectionColumns` that
/// `injection_columns` takes from the `ColumnLayout` the stage returns with its solution, instead of
/// from the column offsets of an `Indexing` built for that call. The run goes from 9439 to 9428
/// blocks, the 11-block drop: the 11 blocks of that `Indexing`, built once per run. The site list
/// below was read before this change and was not read again.
/// Ticket-061 adds the 15th term to the estimate line logged at the start of the run: its `String`
/// is the 2-block rise.
/// Ticket-060 copies the solution of each LP solve of the cut loop into one `LpSolution` reserved
/// from the `Sizing`, with `SolutionView::copy_into`, instead of `SolutionView::to_owned`, which
/// built three `Vec` with `to_vec` in each solve. Blocks of the sites it changes, before and after:
/// the `to_vec` of `SolutionView::to_owned` 18 (the primal, dual and reduced cost vectors of each of
/// the 6 solves of the run: LP #01 to #04, the MILP and LP-CALC-CMO) and 0; the `extend_from_slice`
/// of `SolutionView::copy_into` 0 and 6 (the MILP and the LP-CALC-CMO solutions, which outlive the
/// next solve and keep a copy each, one block per vector); the solution buffer of the cut loop 0 and
/// 3 (the `Vec::with_capacity` of its three vectors, which the four LP solves refill without
/// growing). The sum goes from 18 to 9, the 9-block drop of the run.
/// Ticket-059 sizes the `HighsSolver` and the new-key, row batch and patch buffers of the LP cut loop
/// from the `Sizing`, so none of them grows. Blocks of the sites it changes, before and after (dhat
/// charges the growth of a `Vec` to the line that first allocated it): `rows_to_row_batch` 41 and 0
/// (the five vectors of the batch grew by `push`); `new_keys` growth in `extend_cut_set` 6 and 0;
/// the `HighsSolver` buffers 66 (`pass_template`, `load_from_csc`, `load_model`) and 20 (the 15
/// `Vec::with_capacity` of `HighsSolver::with_capacity` and the 5 of `RowStorage::reserve`, one block
/// each, no growth); `model_to_lp_template` 2 fewer (the row bound `Vec` the solver adopts no longer
/// grows); the reserved buffers of the cut loop 0 and 6 (the five vectors of the batch and
/// `new_keys`, one block each; the patch buffers hold 0, with max swallowing off). The sum goes from
/// 115 to 26, the 89-block drop of the run. Measured on the first `add_rows` of the fresh solver of
/// this run (`HeapStats` around the call): 6 blocks before (not the 2 ticket-055a counted) and 0
/// after, so the blocks of the first `add_rows` of a new instance are gone; the later two calls
/// allocated 0 in both.
/// Ticket-059a builds the terms of each flow cut into one scratch `Vec` per `add_flow_cuts` call and
/// gives each of the two rows of a cut a `Vec<LinearTerm>` of its exact length, instead of growing a
/// `Vec<NetworkTerm>` by `push` and cloning it, and it sizes the `FlowCutInput` of each period from
/// the `Indexing`. Blocks of the three sites, before and after (dhat charges the growth of a `Vec` to
/// the line that first allocated it, and the `Vec` that became the lower row came from the growing
/// `Vec<NetworkTerm>`, so only the sum of the three compares): `build_flow_cut_terms` 2964 and 0;
/// `add_flow_cuts` 1116 (the `terms.clone()` of the upper row) and 2237 (two rows for each of the
/// 1116 cut keys the run builds, plus 5 scratch `Vec`, one per call with a cut);
/// `FlowCutInput::add_*` 328 and 164 (the thermal and hydro vectors of the 82 period inputs). The
/// sum goes from 4408 to 2401, the 2007-block drop of the run. The 6 blocks of the `period_inputs`
/// vector of each call are untouched.
/// Ticket-058 logs the estimated resident memory at the start of the run. Of the 813-block rise,
/// 781 are `Sizing::from_system`, which builds the base `Model` and its `RowLayout` once more
/// (measured on its own on this case, with the network on and max swallowing off), and 32 are
/// `Sizing::estimate_line`, the `String` of each of the 14 terms with its growth, the join and the
/// final line; the `eprintln!` allocates nothing.
/// Ticket-053 appends the rows of the new cuts to the model the solver holds in each iteration of
/// the LP cut loop after the first, instead of rebuilding the `Model`, converting it to a template
/// and loading it; the 2991-block drop is the measured total of that change, not split between its
/// parts.
/// Ticket-052 fixes the commitment of LP-FIXED with `CommitmentFixes`, which builds an `Indexing`
/// once per MILP solution; the 11-block rise is that call, which the dhat profile of this run
/// attributes 11 blocks to. This case has no UCT and no UCH, so the fixes hold no column: `apply`
/// allocates nothing, and neither did the `apply_commitment_fixes` it replaces.
/// Ticket-051d keeps one `HiGHS` instance resident and passes each loaded template to it as flat
/// buffers, so `HighsSolver` no longer builds a `RowProblem` per solve; the 15273-block drop is the
/// measured total of that change, not split between its parts. Of the 13720 blocks left, the dhat
/// profile of this run attributes 55 to `HighsSolver` and 122 to `model_to_lp_template`.
/// Ticket-051c reads the `HiGHS` solution into the backend buffers with `Highs_getSolution` and
/// `Highs_getIntInfoValue` instead of `SolvedModel::get_solution` (four `Vec`) and
/// `primal_solution_status` (one `CString`); the 30-block drop is those five blocks on each of the six
/// solves of this case.
/// Ticket-051b hands each problem to `HiGHS` through the `highs` crate instead of building an
/// expression map per term and per row; the 57933-block drop is the measured total of the swap, not
/// split between its parts.
/// Ticket-049a removed the stored `name` of every `Variable` and `LinearConstraint`, so the model
/// builders and `add_flow_cuts` no longer build those `String`s; the 10950-block drop is the
/// measured total, not split between the builders.
/// Ticket-047 builds the `FlowCutInput` of a period once per `add_flow_cuts` call instead of once
/// per cut, and `add_flow_cuts` no longer builds the `FlowCutMapping` that nobody read. Of the
/// 5260-block drop, 28 blocks are the mapping (103138 blocks with the mapping gone and an input
/// still built per cut) and 5232 are the shared input. Caching by the last period seen instead of
/// by period measures 103138 here, the same as an input per cut (the cut set is ordered by branch
/// before period), so this check fails on it. This case has no operational limit, so the
/// limit-slack code ticket-047 changed adds nothing to the drop.
/// Ticket-043 replaced the `String` name of every constraint and objective term by a `VarRef` and
/// removed the name map of the LP conversion; the 63558-block drop is the measured total of both,
/// not split between them.
/// Ticket-045 reads the duals of LP-CALC-CMO through the `RowLayout` of the solved model, so
/// `compute_cmb_cmo_data` no longer builds an `Indexing`: the 11-block drop is that call, which
/// allocates 11 blocks on this case (measured on its own).
///
/// The ceiling is not zero because the simulation builds a `Model`, an `LpTemplate` and a `RowLayout`
/// per stage (ADR-007). The dhat profile of this run after ticket-061, read with full backtraces
/// (`trim_backtraces(None)`), gives every one of the 9450 blocks a `labdessem` site; a block counts
/// the allocation and the reallocations of a grown `Vec`:
/// - 3242: `compute_line_flows`, of which 2160 are the `String` of the from and to bus names of each
///   branch and period (`computation.rs:29`) and 1080 the `branch.name.clone()` of each branch and
///   period (`computation.rs:38`);
/// - 3217: the model builders, which run once per stage solve and once more in
///   `Sizing::from_system`: 768 for the `Vec<LinearTerm>` of each plant and period of
///   `build_hydro_balance_constraints` (`hydro.rs:38`), 576 for `demand_balance_terms`
///   (`demand.rs:75`), 384 on each of four hydro sites (`hydro.rs:153`, `164`, `191` and `346`);
/// - 2243: `add_flow_cuts`, whose largest sites are the two rows of each of the 1116 cut keys
///   (`helpers.rs:155` and `156`, 2232 blocks together);
/// - 748 on the rest: the duals and `all_flow_constraints` of the network crate 262
///   (`compute_cmo_from_cmb` 144, `all_flow_constraints` 108), `FlowCutInput::with_capacity` 164,
///   other network sites 118 (`detect_flow_violations` 90), the solver 96 (`HighsSolver` 25,
///   `model_to_lp_template` 65, `SolutionView::copy_into` 6) and other simulation sites 108 (the
///   solution buffer of the cut loop 3 and the 2 blocks of ticket-061 among them).
///
/// Ticket-056 listed five sites with 7632 of its 10740 blocks and left 3108 without a site, because
/// its reader cut the backtraces before the first `labdessem` frame. Of the five, `build_flow_cut_terms`
/// (2790 blocks) is gone since ticket-059a, `compute_line_flows` still holds 3240, the `terms.clone()`
/// of the upper row is now inside `add_flow_cuts`, and the hydro balance site is the 768 above (576
/// before ticket-058 added a `Model` build). What ticket-056 could not place is now 3197 blocks, all
/// with a site: 2449 in the other model builders and the 748 listed last. The count moved from 3108
/// because tickets 058, 059a, 059, 060 and 061 changed the run since.
///
/// The solve loop of the backend (`load_model`, the patches, `add_rows`, `solve` and the read of the
/// solution) is pinned to zero by `solve_loop_no_alloc` in `labdessem-solver/tests/no_alloc.rs`.
///
/// The labdessem kernels are pinned to zero elsewhere (ticket-025, ticket-037); this ceiling catches
/// a regression anywhere else in the run.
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
/// Review trigger: the biggest site left is `compute_line_flows`, 3242 blocks here (2160 the `String`
/// of the from and to bus names of each branch and period, `computation.rs:29`, and 1080 the
/// `branch.name.clone()`, `computation.rs:38`). The follow-up that moves those names out of the run
/// (PD-4 of the E4 refinement report: `LineFlowResult` carries ids, resolved to names in the CLI
/// conversions) lowers this ceiling by about that many blocks and reviews the next site, the two rows
/// of each cut key in `add_flow_cuts` (`helpers.rs:155` and `156`, 2232 blocks together).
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
