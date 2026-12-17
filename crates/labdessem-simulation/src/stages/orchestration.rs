//! Simulation orchestration and strategy execution.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use labdessem_core::system::System;
use labdessem_model::SolveMode;
use labdessem_network::{
    DcNetworkModel, FlowBuffers, FlowCutKey, all_flow_constraints, compute_line_flows,
};
use labdessem_solver::{HighsProfile, HighsSolver, SolverInterface};

use crate::error::SimulationError;
use crate::max_swallowing::MaxSwallowingState;
use crate::results::IterativeSimulationResult;
use crate::workflow::{ExecutionOption, IterationStage};

use super::helpers::{
    compute_cmb_cmo_data, extend_cut_set, injection_columns, summarize_added_flow_cut_lines,
};
use super::sizing::Sizing;
use super::solve::{
    CommitmentFixes, StageSolution, run_lp_cut_loop, solve_stage, solve_stage_without_network,
};

/// Run simulation with the specified execution option.
pub fn run_simulation(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
) -> Result<IterativeSimulationResult, SimulationError> {
    run_simulation_with_max_swallowing(system, network_enabled, execution_option, false, None)
}

/// Run simulation with the specified execution option, optional max swallowing
/// and an optional `HiGHS` thread count (`None` keeps the automatic default).
pub fn run_simulation_with_max_swallowing(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
    max_swallowing_enabled: bool,
    threads: Option<NonZeroU32>,
) -> Result<IterativeSimulationResult, SimulationError> {
    let mut max_swallowing_state = max_swallowing_enabled
        .then(|| MaxSwallowingState::new(system))
        .transpose()?;
    run_simulation_with_state(
        system,
        network_enabled,
        execution_option,
        max_swallowing_state.as_mut(),
        threads,
    )
}

pub(super) fn run_simulation_with_state(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    threads: Option<NonZeroU32>,
) -> Result<IterativeSimulationResult, SimulationError> {
    let sizing = Sizing::from_system(system, network_enabled, max_swallowing.is_some())?;
    eprintln!("{}", sizing.estimate_line());

    let mut solver =
        HighsSolver::with_capacity(sizing.rows_max(), sizing.cols_max(), sizing.nnz_max())
            .map_err(|e| {
                SimulationError::IterativeProcess(format!("Failed to create solver: {e}"))
            })?;
    if let Some(threads) = threads {
        solver.apply_profile(&HighsProfile {
            threads: threads.get(),
        });
    }

    let mut result = match execution_option {
        ExecutionOption::Iterative => run_iterative_simulation_strategy(
            system,
            network_enabled,
            max_swallowing.as_deref_mut(),
            &mut solver,
            &sizing,
        ),
        ExecutionOption::SingleMilp => run_single_milp_simulation(
            system,
            network_enabled,
            max_swallowing.as_deref_mut(),
            &mut solver,
        ),
    }?;
    result.max_swallowing = max_swallowing
        .as_deref()
        .map(|state| state.outcome(system, &result.cmo_solution, &result.cmo_columns))
        .transpose()?;
    Ok(result)
}

fn run_iterative_simulation_strategy(
    system: &System,
    network_enabled: bool,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    solver: &mut HighsSolver,
    sizing: &Sizing,
) -> Result<IterativeSimulationResult, SimulationError> {
    if !network_enabled {
        return run_simulation_without_network(system, max_swallowing, solver);
    }

    let dc_network = DcNetworkModel::from_system(system)?;
    let mut flow_buffers = FlowBuffers::new(system, &dc_network);
    let mut accumulated_cuts = BTreeSet::<FlowCutKey>::new();
    let mut steps = Vec::new();
    let mut network_infeasibilities = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();

    run_lp_cut_loop(
        system,
        &dc_network,
        &mut accumulated_cuts,
        max_swallowing.as_deref_mut(),
        &mut steps,
        &mut network_infeasibilities,
        &mut operational_limit_infeasibilities,
        &mut flow_buffers,
        solver,
        sizing,
    )?;

    let StageSolution {
        solution: milp_summary,
        violations: milp_violations,
        used_slacks: milp_used_slacks,
        columns: milp_columns,
        ..
    } = solve_stage(
        system,
        &dc_network,
        SolveMode::MixedIntegerLinearProgramming,
        &accumulated_cuts,
        None,
        max_swallowing.as_deref_mut(),
        IterationStage::MixedIntegerLinearProgramming,
        1,
        &mut steps,
        &mut network_infeasibilities,
        &mut operational_limit_infeasibilities,
        &mut flow_buffers,
        solver,
    )?;
    let fixes = CommitmentFixes::from_solution(&milp_columns, &milp_summary)?;

    if milp_violations.is_empty() || milp_used_slacks {
        let all_cuts = all_flow_constraints(system);
        let StageSolution {
            solution: cmo_solution,
            rows: cmo_rows,
            columns: cmo_columns,
            constraints: cmo_constraints,
            ..
        } = solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgrammingWithFixedCommitment,
            &all_cuts,
            Some(&fixes),
            max_swallowing.as_deref_mut(),
            IterationStage::LinearProgrammingCalculateCmo,
            1,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            &mut flow_buffers,
            solver,
        )?;

        let final_line_flows = compute_line_flows(
            system,
            &dc_network,
            &cmo_solution.primal,
            injection_columns(&cmo_columns),
        );
        let added_flow_cut_lines =
            summarize_added_flow_cut_lines(system, &accumulated_cuts, &final_line_flows);

        let (cmb_records, cmo_values, flow_cut_mapping) = compute_cmb_cmo_data(
            system,
            Some(&dc_network),
            &cmo_solution,
            &cmo_constraints,
            &cmo_rows,
            &all_cuts,
        )?;

        return Ok(IterativeSimulationResult {
            steps,
            cmo_solution,
            cmo_rows,
            cmo_columns,
            final_violations: milp_violations,
            accumulated_flow_cuts: accumulated_cuts.len(),
            final_line_flows,
            added_flow_cut_lines,
            network_infeasibilities,
            operational_limit_infeasibilities,
            cmb_records,
            cmo_values,
            flow_cut_mapping,
            max_swallowing: None,
        });
    }

    extend_cut_set(&mut accumulated_cuts, &milp_violations, &mut Vec::new());

    let mut fixed_iteration = 1usize;
    let final_violations;
    loop {
        let StageSolution {
            violations,
            used_slacks,
            ..
        } = solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgrammingWithFixedCommitment,
            &accumulated_cuts,
            Some(&fixes),
            max_swallowing.as_deref_mut(),
            IterationStage::LinearProgrammingWithFixedCommitment,
            fixed_iteration,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            &mut flow_buffers,
            solver,
        )?;

        if violations.is_empty() {
            final_violations = violations;
            break;
        }

        let new_cuts = extend_cut_set(&mut accumulated_cuts, &violations, &mut Vec::new());
        if new_cuts == 0 {
            if used_slacks {
                final_violations = violations;
                break;
            }

            return Err(SimulationError::IterativeProcess(
                "LP with fixed commitment still has flow violations, but no new flow cut could be added".into(),
            ));
        }

        fixed_iteration += 1;
    }

    let all_cuts = all_flow_constraints(system);
    let StageSolution {
        solution: cmo_solution,
        rows: cmo_rows,
        columns: cmo_columns,
        constraints: cmo_constraints,
        ..
    } = solve_stage(
        system,
        &dc_network,
        SolveMode::LinearProgrammingWithFixedCommitment,
        &all_cuts,
        Some(&fixes),
        max_swallowing,
        IterationStage::LinearProgrammingCalculateCmo,
        1,
        &mut steps,
        &mut network_infeasibilities,
        &mut operational_limit_infeasibilities,
        &mut flow_buffers,
        solver,
    )?;

    let final_line_flows = compute_line_flows(
        system,
        &dc_network,
        &cmo_solution.primal,
        injection_columns(&cmo_columns),
    );
    let added_flow_cut_lines =
        summarize_added_flow_cut_lines(system, &accumulated_cuts, &final_line_flows);

    let (cmb_records, cmo_values, flow_cut_mapping) = compute_cmb_cmo_data(
        system,
        Some(&dc_network),
        &cmo_solution,
        &cmo_constraints,
        &cmo_rows,
        &all_cuts,
    )?;

    Ok(IterativeSimulationResult {
        steps,
        cmo_solution,
        cmo_rows,
        cmo_columns,
        final_violations,
        accumulated_flow_cuts: accumulated_cuts.len(),
        final_line_flows,
        added_flow_cut_lines,
        network_infeasibilities,
        operational_limit_infeasibilities,
        cmb_records,
        cmo_values,
        flow_cut_mapping,
        max_swallowing: None,
    })
}

fn run_single_milp_simulation(
    system: &System,
    network_enabled: bool,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    solver: &mut HighsSolver,
) -> Result<IterativeSimulationResult, SimulationError> {
    let mut steps = Vec::new();
    let mut network_infeasibilities = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();

    if network_enabled {
        let dc_network = DcNetworkModel::from_system(system)?;
        let mut flow_buffers = FlowBuffers::new(system, &dc_network);
        let accumulated_cuts = all_flow_constraints(system);
        let StageSolution {
            solution: milp_summary,
            violations: final_violations,
            columns: milp_columns,
            ..
        } = solve_stage(
            system,
            &dc_network,
            SolveMode::MixedIntegerLinearProgramming,
            &accumulated_cuts,
            None,
            max_swallowing.as_deref_mut(),
            IterationStage::MixedIntegerLinearProgramming,
            1,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            &mut flow_buffers,
            solver,
        )?;
        let fixes = CommitmentFixes::from_solution(&milp_columns, &milp_summary)?;

        let StageSolution {
            solution: cmo_solution,
            rows: cmo_rows,
            columns: cmo_columns,
            constraints: cmo_constraints,
            ..
        } = solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgrammingWithFixedCommitment,
            &accumulated_cuts,
            Some(&fixes),
            max_swallowing.as_deref_mut(),
            IterationStage::LinearProgrammingCalculateCmo,
            1,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            &mut flow_buffers,
            solver,
        )?;

        let final_line_flows = compute_line_flows(
            system,
            &dc_network,
            &cmo_solution.primal,
            injection_columns(&cmo_columns),
        );
        let added_flow_cut_lines =
            summarize_added_flow_cut_lines(system, &accumulated_cuts, &final_line_flows);

        let (cmb_records, cmo_values, flow_cut_mapping) = compute_cmb_cmo_data(
            system,
            Some(&dc_network),
            &cmo_solution,
            &cmo_constraints,
            &cmo_rows,
            &accumulated_cuts,
        )?;

        return Ok(IterativeSimulationResult {
            steps,
            cmo_solution,
            cmo_rows,
            cmo_columns,
            final_violations,
            accumulated_flow_cuts: accumulated_cuts.len(),
            final_line_flows,
            added_flow_cut_lines,
            network_infeasibilities,
            operational_limit_infeasibilities,
            cmb_records,
            cmo_values,
            flow_cut_mapping,
            max_swallowing: None,
        });
    }

    let StageSolution {
        solution: milp_summary,
        columns: milp_columns,
        ..
    } = solve_stage_without_network(
        system,
        SolveMode::MixedIntegerLinearProgramming,
        None,
        max_swallowing.as_deref_mut(),
        IterationStage::MixedIntegerLinearProgramming,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        solver,
    )?;
    let fixes = CommitmentFixes::from_solution(&milp_columns, &milp_summary)?;

    let StageSolution {
        solution: cmo_solution,
        rows: cmo_rows,
        columns: cmo_columns,
        constraints: cmo_constraints,
        ..
    } = solve_stage_without_network(
        system,
        SolveMode::LinearProgrammingWithFixedCommitment,
        Some(&fixes),
        max_swallowing,
        IterationStage::LinearProgrammingCalculateCmo,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        solver,
    )?;

    let empty_cuts = BTreeSet::new();
    let (cmb_records, cmo_values, flow_cut_mapping) = compute_cmb_cmo_data(
        system,
        None,
        &cmo_solution,
        &cmo_constraints,
        &cmo_rows,
        &empty_cuts,
    )?;

    Ok(IterativeSimulationResult {
        steps,
        cmo_solution,
        cmo_rows,
        cmo_columns,
        final_violations: Vec::new(),
        accumulated_flow_cuts: 0,
        final_line_flows: Vec::new(),
        added_flow_cut_lines: Vec::new(),
        network_infeasibilities: Vec::new(),
        operational_limit_infeasibilities,
        cmb_records,
        cmo_values,
        flow_cut_mapping,
        max_swallowing: None,
    })
}

fn run_simulation_without_network(
    system: &System,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    solver: &mut HighsSolver,
) -> Result<IterativeSimulationResult, SimulationError> {
    let mut steps = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();

    solve_stage_without_network(
        system,
        SolveMode::LinearProgramming,
        None,
        max_swallowing.as_deref_mut(),
        IterationStage::LinearProgramming,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        solver,
    )?;

    let StageSolution {
        solution: milp_summary,
        columns: milp_columns,
        ..
    } = solve_stage_without_network(
        system,
        SolveMode::MixedIntegerLinearProgramming,
        None,
        max_swallowing.as_deref_mut(),
        IterationStage::MixedIntegerLinearProgramming,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        solver,
    )?;
    let fixes = CommitmentFixes::from_solution(&milp_columns, &milp_summary)?;

    let StageSolution {
        solution: cmo_solution,
        rows: cmo_rows,
        columns: cmo_columns,
        constraints: cmo_constraints,
        ..
    } = solve_stage_without_network(
        system,
        SolveMode::LinearProgrammingWithFixedCommitment,
        Some(&fixes),
        max_swallowing,
        IterationStage::LinearProgrammingCalculateCmo,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        solver,
    )?;

    let empty_cuts = BTreeSet::new();
    let (cmb_records, cmo_values, flow_cut_mapping) = compute_cmb_cmo_data(
        system,
        None,
        &cmo_solution,
        &cmo_constraints,
        &cmo_rows,
        &empty_cuts,
    )?;

    Ok(IterativeSimulationResult {
        steps,
        cmo_solution,
        cmo_rows,
        cmo_columns,
        final_violations: Vec::new(),
        accumulated_flow_cuts: 0,
        final_line_flows: Vec::new(),
        added_flow_cut_lines: Vec::new(),
        network_infeasibilities: Vec::new(),
        operational_limit_infeasibilities,
        cmb_records,
        cmo_values,
        flow_cut_mapping,
        max_swallowing: None,
    })
}
