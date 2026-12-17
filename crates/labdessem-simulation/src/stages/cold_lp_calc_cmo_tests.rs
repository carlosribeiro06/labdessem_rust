//! LP-CALC-CMO stays cold: on a solver that ran the whole history it returns the same bits as on
//! a fresh solver, because the CMB and the CMO come from its duals (ADR-015, `solver-contract.md`
//! section 4). Both sides are cold solves of the same model, so comparing bits is the
//! reproducibility contract and not a `hot == cold` assertion.

use std::collections::BTreeSet;

use labdessem_core::system::System;
use labdessem_core::test_support::synthetic::synthetic_system;
use labdessem_core::test_support::two_bus_congested_system;
use labdessem_model::{ColumnLayout, Model, SolveMode};
use labdessem_network::{DcNetworkModel, FlowBuffers, FlowCutKey, all_flow_constraints};
use labdessem_solver::{HighsProfile, HighsSolver, LpSolution, SolverInterface};

use crate::workflow::IterationStage;

use super::sizing::Sizing;
use super::solve::{CommitmentFixes, StageSolution, run_lp_cut_loop, solve_stage};
use super::synthetic_smoke_tests::{SMOKE_DIMS, SMOKE_SEED};

fn new_solver() -> HighsSolver {
    let mut solver = HighsSolver::new().expect("HiGHS solver is created");
    solver.apply_profile(&HighsProfile { threads: 1 });
    solver
}

fn solve_cmo(
    system: &System,
    dc_network: &DcNetworkModel,
    flow_buffers: &mut FlowBuffers,
    solver: &mut HighsSolver,
    milp: &LpSolution,
) -> LpSolution {
    let milp_columns = ColumnLayout::from_variables(
        &Model::from_system(system, SolveMode::MixedIntegerLinearProgramming).variables,
    );
    let fixes = CommitmentFixes::from_solution(&milp_columns, milp)
        .expect("the MILP solution has every commitment column");
    solve_stage(
        system,
        dc_network,
        SolveMode::LinearProgrammingWithFixedCommitment,
        &all_flow_constraints(system),
        Some(&fixes),
        None,
        IterationStage::LinearProgrammingCalculateCmo,
        1,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
        flow_buffers,
        solver,
    )
    .expect("LP-CALC-CMO solves")
    .solution
}

/// Cut loop, MILP and LP-CALC-CMO on `solver`, as `run_iterative_simulation_strategy` chains them.
/// Returns the MILP solution and the LP-CALC-CMO solution.
fn run_history(system: &System, solver: &mut HighsSolver) -> (LpSolution, LpSolution) {
    let dc_network = DcNetworkModel::from_system(system).expect("fixture network builds");
    let mut flow_buffers = FlowBuffers::new(system, &dc_network);
    let mut accumulated_cuts = BTreeSet::<FlowCutKey>::new();
    let mut steps = Vec::new();
    let mut network_infeasibilities = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();

    run_lp_cut_loop(
        system,
        &dc_network,
        &mut accumulated_cuts,
        None,
        &mut steps,
        &mut network_infeasibilities,
        &mut operational_limit_infeasibilities,
        &mut flow_buffers,
        solver,
        &Sizing::from_system(system, true, false).expect("fixture sizes"),
    )
    .expect("LP cut loop solves");

    let StageSolution {
        solution: milp,
        violations,
        used_slacks,
        ..
    } = solve_stage(
        system,
        &dc_network,
        SolveMode::MixedIntegerLinearProgramming,
        &accumulated_cuts,
        None,
        None,
        IterationStage::MixedIntegerLinearProgramming,
        1,
        &mut steps,
        &mut network_infeasibilities,
        &mut operational_limit_infeasibilities,
        &mut flow_buffers,
        solver,
    )
    .expect("MILP solves");
    assert!(
        violations.is_empty() || used_slacks,
        "the fixture reaches LP-CALC-CMO right after the first MILP"
    );

    let cmo = solve_cmo(system, &dc_network, &mut flow_buffers, solver, &milp);
    (milp, cmo)
}

/// LP-CALC-CMO on a fresh solver, with the commitment fixed by `milp`, the MILP solution of the
/// history solver.
fn fresh_cmo(system: &System, milp: &LpSolution) -> LpSolution {
    let dc_network = DcNetworkModel::from_system(system).expect("fixture network builds");
    let mut flow_buffers = FlowBuffers::new(system, &dc_network);
    solve_cmo(
        system,
        &dc_network,
        &mut flow_buffers,
        &mut new_solver(),
        milp,
    )
}

/// Compares every field but `solve_time_seconds`, which is wall-clock time, by `f64::to_bits`.
fn assert_bitwise_equal(history: &LpSolution, fresh: &LpSolution) {
    assert_eq!(
        history.objective.to_bits(),
        fresh.objective.to_bits(),
        "objective: history {} vs fresh {}",
        history.objective,
        fresh.objective
    );
    assert_eq!(
        history.iterations, fresh.iterations,
        "iterations: history {} vs fresh {}",
        history.iterations, fresh.iterations
    );
    for (field, history, fresh) in [
        ("primal", &history.primal, &fresh.primal),
        ("dual", &history.dual, &fresh.dual),
        (
            "reduced_costs",
            &history.reduced_costs,
            &fresh.reduced_costs,
        ),
    ] {
        assert_eq!(
            history.len(),
            fresh.len(),
            "{field} length: history {} vs fresh {}",
            history.len(),
            fresh.len()
        );
        for (index, (h, f)) in history.iter().zip(fresh).enumerate() {
            assert_eq!(
                h.to_bits(),
                f.to_bits(),
                "{field}[{index}]: history {h} vs fresh {f}"
            );
        }
    }
}

fn assert_history_matches_fresh(system: &System) {
    let mut solver = new_solver();
    let (milp, history) = run_history(system, &mut solver);
    assert_bitwise_equal(&history, &fresh_cmo(system, &milp));
}

#[test]
fn lp_calc_cmo_after_history_matches_a_fresh_solver_upper_cut() {
    assert_history_matches_fresh(&two_bus_congested_system(true));
}

#[test]
fn lp_calc_cmo_after_history_matches_a_fresh_solver_lower_cut() {
    assert_history_matches_fresh(&two_bus_congested_system(false));
}

#[test]
fn lp_calc_cmo_after_history_matches_a_fresh_solver_synthetic() {
    assert_history_matches_fresh(&synthetic_system(SMOKE_SEED, &SMOKE_DIMS));
}

#[test]
fn lp_calc_cmo_solved_twice_matches_a_fresh_solver() {
    let system = synthetic_system(SMOKE_SEED, &SMOKE_DIMS);
    let mut solver = new_solver();
    let (milp, _first) = run_history(&system, &mut solver);

    let dc_network = DcNetworkModel::from_system(&system).expect("fixture network builds");
    let mut flow_buffers = FlowBuffers::new(&system, &dc_network);
    let second = solve_cmo(&system, &dc_network, &mut flow_buffers, &mut solver, &milp);

    assert_bitwise_equal(&second, &fresh_cmo(&system, &milp));
}

#[test]
#[should_panic(expected = "dual[")]
fn bitwise_comparison_rejects_one_ulp() {
    let system = two_bus_congested_system(true);
    let mut solver = new_solver();
    let (_milp, cmo) = run_history(&system, &mut solver);

    let mut perturbed = cmo.clone();
    let index = perturbed
        .dual
        .iter()
        .position(|dual| *dual != 0.0)
        .expect("the congested fixture has a nonzero dual");
    perturbed.dual[index] = f64::from_bits(perturbed.dual[index].to_bits() + 1);

    assert_bitwise_equal(&perturbed, &cmo);
}
