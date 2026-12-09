//! Simulation orchestration and strategy execution.

use std::collections::BTreeSet;
use std::path::Path;

use labdessem_core::system::System;
use labdessem_model::SolveMode;
use labdessem_network::{DcNetworkModel, FlowCutKey, all_flow_constraints, compute_line_flows};
use labdessem_solver::{ActiveProfile, ActiveSolver, SolverInterface, StageProfiles};

use crate::error::SimulationError;
use crate::max_swallowing::MaxSwallowingState;
use crate::results::IterativeSimulationResult;
use crate::workflow::{ExecutionOption, IterationStage};

use super::helpers::{compute_cmb_cmo_data, extend_cut_set, summarize_added_flow_cut_lines};
use super::solve::{StageSolver, run_lp_cut_loop, solve_stage, solve_stage_without_network};

/// Run simulation with the specified execution option.
pub fn run_simulation(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
) -> Result<IterativeSimulationResult, SimulationError> {
    run_simulation_with_state(
        system,
        network_enabled,
        execution_option,
        None,
        &StageProfiles::default(),
        None,
    )
}

/// Run simulation with the specified execution option, optional max swallowing and the solver
/// profile of each kind of solve, with the solver log of this build in `output_dir`.
pub fn run_simulation_with_max_swallowing(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
    max_swallowing_enabled: bool,
    profiles: &StageProfiles<ActiveProfile>,
    output_dir: &Path,
) -> Result<IterativeSimulationResult, SimulationError> {
    let mut max_swallowing_state = max_swallowing_enabled
        .then(|| MaxSwallowingState::new(system))
        .transpose()?;
    run_simulation_with_state(
        system,
        network_enabled,
        execution_option,
        max_swallowing_state.as_mut(),
        profiles,
        Some(output_dir),
    )
}

/// Runs the simulation with a solver opened by [`ActiveSolver::for_run`] in `output_dir`, which
/// writes the solver log of this build there, or by [`ActiveSolver::new`] without one.
pub(super) fn run_simulation_with_state(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    profiles: &StageProfiles<ActiveProfile>,
    output_dir: Option<&Path>,
) -> Result<IterativeSimulationResult, SimulationError> {
    let solver = match output_dir {
        Some(dir) => ActiveSolver::for_run(dir),
        None => ActiveSolver::new(),
    }
    .map_err(|e| SimulationError::IterativeProcess(format!("Failed to create solver: {e}")))?;
    let mut solver = StageSolver::new(solver, *profiles);

    let mut result = match execution_option {
        ExecutionOption::Iterative => run_iterative_simulation_strategy(
            system,
            network_enabled,
            max_swallowing.as_deref_mut(),
            &mut solver,
        ),
        ExecutionOption::SingleMilp => run_single_milp_simulation(
            system,
            network_enabled,
            max_swallowing.as_deref_mut(),
            &mut solver,
        ),
    }?;
    // LP-CALC-CMO, the last solve of every path, solves in LP-FIXED.
    result.max_swallowing = max_swallowing
        .as_deref()
        .map(|state| {
            state.outcome(
                system,
                SolveMode::LinearProgrammingWithFixedCommitment,
                &result.cmo_solution,
            )
        })
        .transpose()?;
    result.solves = solver.into_records();
    Ok(result)
}

fn run_iterative_simulation_strategy<S: SolverInterface>(
    system: &System,
    network_enabled: bool,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    solver: &mut StageSolver<S>,
) -> Result<IterativeSimulationResult, SimulationError> {
    if !network_enabled {
        return run_simulation_without_network(system, max_swallowing, solver);
    }

    let dc_network = DcNetworkModel::from_system(system)?;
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
        solver,
    )?;

    let (milp_summary, milp_violations, milp_used_slacks) = solve_stage(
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
        solver,
    )?;

    if milp_violations.is_empty() || milp_used_slacks {
        let all_cuts = all_flow_constraints(system);
        let cmo_solution = solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgrammingWithFixedCommitment,
            &all_cuts,
            Some(&milp_summary),
            max_swallowing.as_deref_mut(),
            IterationStage::LinearProgrammingCalculateCmo,
            1,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            solver,
        )?
        .0;

        let indexing = labdessem_model::indexing::Indexing::from_system(system);
        let col_offsets = indexing.compute_column_offsets(system.horizon.periods);
        let final_line_flows =
            compute_line_flows(system, &dc_network, &cmo_solution.primal, &col_offsets);
        let added_flow_cut_lines =
            summarize_added_flow_cut_lines(system, &accumulated_cuts, &final_line_flows);

        let (cmb_records, cmo_values, flow_cut_mapping) =
            compute_cmb_cmo_data(system, Some(&dc_network), &cmo_solution, &all_cuts);

        return Ok(IterativeSimulationResult {
            steps,
            cmo_solution,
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
            solves: Vec::new(),
        });
    }

    extend_cut_set(&mut accumulated_cuts, system, &milp_violations);

    let mut fixed_iteration = 1usize;
    let final_violations;
    loop {
        let (_, violations, used_slacks) = solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgrammingWithFixedCommitment,
            &accumulated_cuts,
            Some(&milp_summary),
            max_swallowing.as_deref_mut(),
            IterationStage::LinearProgrammingWithFixedCommitment,
            fixed_iteration,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            solver,
        )?;

        if violations.is_empty() {
            final_violations = violations;
            break;
        }

        let new_cuts = extend_cut_set(&mut accumulated_cuts, system, &violations);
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
    let cmo_solution = solve_stage(
        system,
        &dc_network,
        SolveMode::LinearProgrammingWithFixedCommitment,
        &all_cuts,
        Some(&milp_summary),
        max_swallowing,
        IterationStage::LinearProgrammingCalculateCmo,
        1,
        &mut steps,
        &mut network_infeasibilities,
        &mut operational_limit_infeasibilities,
        solver,
    )?
    .0;

    let indexing = labdessem_model::indexing::Indexing::from_system(system);
    let col_offsets = indexing.compute_column_offsets(system.horizon.periods);
    let final_line_flows =
        compute_line_flows(system, &dc_network, &cmo_solution.primal, &col_offsets);
    let added_flow_cut_lines =
        summarize_added_flow_cut_lines(system, &accumulated_cuts, &final_line_flows);

    let (cmb_records, cmo_values, flow_cut_mapping) =
        compute_cmb_cmo_data(system, Some(&dc_network), &cmo_solution, &all_cuts);

    Ok(IterativeSimulationResult {
        steps,
        cmo_solution,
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
        solves: Vec::new(),
    })
}

fn run_single_milp_simulation<S: SolverInterface>(
    system: &System,
    network_enabled: bool,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    solver: &mut StageSolver<S>,
) -> Result<IterativeSimulationResult, SimulationError> {
    let mut steps = Vec::new();
    let mut network_infeasibilities = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();

    if network_enabled {
        let dc_network = DcNetworkModel::from_system(system)?;
        let accumulated_cuts = all_flow_constraints(system);
        let (milp_summary, final_violations, _) = solve_stage(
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
            solver,
        )?;

        let cmo_solution = solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgrammingWithFixedCommitment,
            &accumulated_cuts,
            Some(&milp_summary),
            max_swallowing.as_deref_mut(),
            IterationStage::LinearProgrammingCalculateCmo,
            1,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            solver,
        )?
        .0;

        let indexing = labdessem_model::indexing::Indexing::from_system(system);
        let col_offsets = indexing.compute_column_offsets(system.horizon.periods);
        let final_line_flows =
            compute_line_flows(system, &dc_network, &cmo_solution.primal, &col_offsets);
        let added_flow_cut_lines =
            summarize_added_flow_cut_lines(system, &accumulated_cuts, &final_line_flows);

        let (cmb_records, cmo_values, flow_cut_mapping) =
            compute_cmb_cmo_data(system, Some(&dc_network), &cmo_solution, &accumulated_cuts);

        return Ok(IterativeSimulationResult {
            steps,
            cmo_solution,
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
            solves: Vec::new(),
        });
    }

    let milp_summary = solve_stage_without_network(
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

    let cmo_solution = solve_stage_without_network(
        system,
        SolveMode::LinearProgrammingWithFixedCommitment,
        Some(&milp_summary),
        max_swallowing,
        IterationStage::LinearProgrammingCalculateCmo,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        solver,
    )?;

    let empty_cuts = BTreeSet::new();
    let (cmb_records, cmo_values, flow_cut_mapping) =
        compute_cmb_cmo_data(system, None, &cmo_solution, &empty_cuts);

    Ok(IterativeSimulationResult {
        steps,
        cmo_solution,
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
        solves: Vec::new(),
    })
}

fn run_simulation_without_network<S: SolverInterface>(
    system: &System,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    solver: &mut StageSolver<S>,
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

    let milp_summary = solve_stage_without_network(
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

    let cmo_solution = solve_stage_without_network(
        system,
        SolveMode::LinearProgrammingWithFixedCommitment,
        Some(&milp_summary),
        max_swallowing,
        IterationStage::LinearProgrammingCalculateCmo,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        solver,
    )?;

    let empty_cuts = BTreeSet::new();
    let (cmb_records, cmo_values, flow_cut_mapping) =
        compute_cmb_cmo_data(system, None, &cmo_solution, &empty_cuts);

    Ok(IterativeSimulationResult {
        steps,
        cmo_solution,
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
        solves: Vec::new(),
    })
}

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::expect_used)]
mod tests {
    use labdessem_core::system::System;
    use labdessem_core::test_support::minimal_system_with_hydro;
    use labdessem_solver::{
        ActiveSolver, Basis, LpTemplate, RowBatch, SolutionView, SolveReport, SolverError,
        SolverInterface, SolverStatistics, StageProfiles, VariableDomain,
    };

    use super::{run_iterative_simulation_strategy, run_single_milp_simulation};
    use crate::results::IterativeSimulationResult;
    use crate::stages::solve::StageSolver;
    use crate::workflow::IterationStage;

    /// Stands in for the profile of one kind of solve.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    enum ProfileTag {
        /// No profile applied yet.
        #[default]
        Unset,
        Lp,
        Milp,
        Cmo,
    }

    /// One solve as [`RecordingSolver`] saw it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecordedSolve {
        /// Profile applied last before the solve.
        profile: ProfileTag,
        /// Whether the loaded model has binary columns, which only the MILP stage's has.
        binary_columns: bool,
        /// The log note written since the previous solve, if any.
        note: Option<String>,
    }

    /// Solves with `ActiveSolver` and records each solve.
    struct RecordingSolver {
        inner: ActiveSolver,
        applied: ProfileTag,
        binary_columns: bool,
        note: Option<String>,
        solves: Vec<RecordedSolve>,
    }

    impl RecordingSolver {
        fn new() -> Self {
            Self {
                inner: ActiveSolver::new().expect("solver instance"),
                applied: ProfileTag::Unset,
                binary_columns: false,
                note: None,
                solves: Vec::new(),
            }
        }
    }

    impl SolverInterface for RecordingSolver {
        type Profile = ProfileTag;

        fn apply_profile(&mut self, profile: &ProfileTag) {
            self.applied = *profile;
        }

        fn load_model(&mut self, template: &LpTemplate) {
            self.binary_columns = template.col_domains.contains(&VariableDomain::Binary);
            self.inner.load_model(template);
        }

        fn add_rows(&mut self, rows: &RowBatch) {
            self.inner.add_rows(rows);
        }

        fn set_row_bounds(&mut self, indices: &[usize], lower: &[f64], upper: &[f64]) {
            self.inner.set_row_bounds(indices, lower, upper);
        }

        fn set_col_bounds(&mut self, indices: &[usize], lower: &[f64], upper: &[f64]) {
            self.inner.set_col_bounds(indices, lower, upper);
        }

        fn log_note(&mut self, note: &str) {
            self.note = Some(note.to_owned());
        }

        fn solve(&mut self, basis: Option<&Basis>) -> Result<SolutionView<'_>, SolverError> {
            self.solves.push(RecordedSolve {
                profile: self.applied,
                binary_columns: self.binary_columns,
                note: self.note.take(),
            });
            self.inner.solve(basis)
        }

        fn get_basis(&mut self, out: &mut Basis) {
            self.inner.get_basis(out);
        }

        fn statistics(&self) -> SolverStatistics {
            self.inner.statistics()
        }

        fn last_solve_report(&self) -> SolveReport {
            self.inner.last_solve_report()
        }

        fn name(&self) -> &'static str {
            self.inner.name()
        }

        fn solver_name_version(&self) -> String {
            self.inner.solver_name_version()
        }
    }

    /// `minimal_system_with_hydro()` with both unit-commitment flags on, so the MILP stage has
    /// binary columns.
    fn uc_system() -> System {
        let mut system = minimal_system_with_hydro();
        system.thermal_unit_commitment_enabled = true;
        system.hydro_unit_commitment_enabled = true;
        system
    }

    /// Every solve of `run` applies the profile of its stage, which the log line naming the solve
    /// gives: `milp` to MILP, whose model alone has binary columns, `cmo` to LP-CALC-CMO, `lp`
    /// to LP and LP-FIXED.
    fn assert_each_stage_solves_with_its_profile(
        run: impl FnOnce(&mut StageSolver<RecordingSolver>),
    ) {
        let mut solver = StageSolver::new(
            RecordingSolver::new(),
            StageProfiles {
                lp: ProfileTag::Lp,
                milp: ProfileTag::Milp,
                cmo: ProfileTag::Cmo,
            },
        );
        run(&mut solver);

        let solves = &solver.solver().solves;
        for expected in [ProfileTag::Milp, ProfileTag::Cmo] {
            assert!(
                solves.iter().any(|solve| solve.profile == expected),
                "{solves:?}"
            );
        }
        for solve in solves {
            let note = solve.note.as_deref().expect("every solve is named");
            let expected = if note.contains(" MILP #") {
                ProfileTag::Milp
            } else if note.contains(" LP-CALC-CMO #") {
                ProfileTag::Cmo
            } else {
                ProfileTag::Lp
            };
            assert_eq!(solve.profile, expected, "{solves:?}");
            assert_eq!(
                solve.binary_columns,
                expected == ProfileTag::Milp,
                "{solves:?}"
            );
        }
    }

    /// The log names every solve of `run`, first, as the stage and iteration of the step that
    /// solve produced.
    fn assert_each_solve_is_named_by_its_step(
        run: impl FnOnce(&mut StageSolver<RecordingSolver>) -> Vec<(IterationStage, usize)>,
    ) {
        let mut solver = StageSolver::new(RecordingSolver::new(), StageProfiles::default());
        let steps = run(&mut solver);

        let notes: Vec<Option<String>> = solver
            .solver()
            .solves
            .iter()
            .map(|solve| solve.note.clone())
            .collect();
        let expected: Vec<Option<String>> = steps
            .iter()
            .map(|(stage, iteration)| {
                Some(format!(
                    "==== labdessem: {} #{iteration:02} ====",
                    stage.label()
                ))
            })
            .collect();
        assert_eq!(notes, expected);
    }

    #[test]
    fn every_solve_is_named_in_the_solver_log_before_it_runs() {
        let system = uc_system();
        let steps = |result: IterativeSimulationResult| {
            result
                .steps
                .iter()
                .map(|step| (step.stage, step.iteration))
                .collect()
        };
        for network_enabled in [false, true] {
            assert_each_solve_is_named_by_its_step(|solver| {
                steps(
                    run_iterative_simulation_strategy(&system, network_enabled, None, solver)
                        .expect("iterative run solves"),
                )
            });
            assert_each_solve_is_named_by_its_step(|solver| {
                steps(
                    run_single_milp_simulation(&system, network_enabled, None, solver)
                        .expect("single-MILP run solves"),
                )
            });
        }
    }

    #[test]
    fn each_stage_solves_with_its_profile() {
        let system = uc_system();
        for network_enabled in [false, true] {
            assert_each_stage_solves_with_its_profile(|solver| {
                run_iterative_simulation_strategy(&system, network_enabled, None, solver)
                    .expect("iterative run solves");
            });
            assert_each_stage_solves_with_its_profile(|solver| {
                run_single_milp_simulation(&system, network_enabled, None, solver)
                    .expect("single-MILP run solves");
            });
        }
    }
}
