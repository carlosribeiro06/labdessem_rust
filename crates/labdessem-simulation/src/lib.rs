//! # labdessem-simulation
//!
//! Simulation orchestration for LABDESSEM.
//!
//! This crate provides:
//! - Iterative solve workflow (LP → MILP → LP-FIXED → LP-CALC-CMO)
//! - Network constraint iteration
//! - Dual extraction for marginal costs
//! - Max swallowing inter-stage recalculation
//!
//! ## Note
//!
//! This crate does NOT perform file I/O. All input reading and output writing
//! is handled by the `labdessem-io` crate.
//!
//! ## Solver
//!
//! Every solve goes through `labdessem_solver::ActiveSolver`, the backend the
//! build selects: feature `highs` (the default) or `cplex`, forwarded to
//! `labdessem-solver`. Exactly one of them must be enabled.

#[cfg(not(any(feature = "highs", feature = "cplex")))]
compile_error!(
    "labdessem-simulation needs a solver backend: enable the `highs` feature (the default) or \
     `cplex`."
);

mod error;
mod flow_units;
mod max_swallowing;
mod results;
mod stages;
mod workflow;

pub use error::SimulationError;
pub use results::{
    AddedFlowCutLineResult, FlowViolation, IterationReport, IterativeSimulationResult,
    LineFlowResult, MaxSwallowingDiagnostic, MaxSwallowingOutcome, NetworkInfeasibilityRecord,
    OperationalLimitInfeasibilityRecord, SolveKind, SolveRecord,
};
pub use workflow::{ExecutionOption, IterationStage};

use std::path::Path;

use labdessem_core::system::System;
use labdessem_solver::{ActiveProfile, StageProfiles};

/// Run iterative simulation with optional network constraints.
pub fn run_iterative_simulation(
    system: &System,
    network_enabled: bool,
) -> Result<IterativeSimulationResult, SimulationError> {
    stages::run_simulation(system, network_enabled, ExecutionOption::Iterative)
}

/// Run simulation with specified execution option.
pub fn run_simulation(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
) -> Result<IterativeSimulationResult, SimulationError> {
    stages::run_simulation(system, network_enabled, execution_option)
}

/// Run simulation with specified execution option, optional max swallowing,
/// the solver log of this build in `output_dir` and
/// the profiles of the solver of this build ([`labdessem_solver::active_solver_name`]):
/// `profiles.milp` for the MILP stage, `profiles.cmo` for the LP-CALC-CMO stage and
/// `profiles.lp` for the LP and LP-FIXED stages. [`StageProfiles::new`] builds them
/// from a run's [`labdessem_solver::SolverOptions`]; [`StageProfiles::default`] is
/// the solver's default for every stage.
///
/// A `threads` of 0 keeps the solver's automatic default. Both solvers take the
/// count as a C `int`.
///
/// - `HiGHS`: the default is half the logical CPUs, rounded up, and never
///   conflicts. `HiGHS` fixes its thread pool on the first solve of each OS
///   thread, so a later run on that OS thread whose count differs from the
///   size already fixed (the automatic one included) panics inside the `highs`
///   crate. A count above `i32::MAX` panics there too, and a large one that
///   the system cannot start `n - 1` threads for aborts the process.
/// - CPLEX: the default lets CPLEX choose (`CPXPARAM_Threads` = 0); each run
///   sets its own count. A count above `i32::MAX` fails the run with a
///   solver error.
///
/// `output_dir` is the run's output directory, which must exist. The solver log
/// goes there as [`labdessem_solver::ActiveSolver::LOG_FILE`]: the CPLEX build
/// writes `cplex.log`, created before the first solve and written as the run
/// goes, with a line naming each solve before the solve's own lines; the
/// `HiGHS` build writes nothing.
pub fn run_simulation_with_max_swallowing(
    system: &System,
    network_enabled: bool,
    execution_option: ExecutionOption,
    max_swallowing_enabled: bool,
    profiles: &StageProfiles<ActiveProfile>,
    output_dir: &Path,
) -> Result<IterativeSimulationResult, SimulationError> {
    stages::run_simulation_with_max_swallowing(
        system,
        network_enabled,
        execution_option,
        max_swallowing_enabled,
        profiles,
        output_dir,
    )
}

#[cfg(test)]
// Rationale: Tests use expect() for cleaner failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::run_iterative_simulation;
    use labdessem_core::{
        entities::{
            HydroFphaSegment, HydroGroup, HydroInitialCondition, HydroPlant, HydroUnit, Reservoir,
            ThermalInitialCondition, ThermalPlant, ThermalUnit, TurbineType,
        },
        ids::{
            BranchId, BusId, HydroGroupId, HydroPlantId, HydroUnitId, SubmarketId, ThermalPlantId,
            ThermalUnitId,
        },
        system::{Branch, Bus, StudyHorizon, Submarket, System},
    };

    fn fpha_segments() -> Vec<HydroFphaSegment> {
        vec![HydroFphaSegment {
            segment: 1,
            correction_factor: 1.0,
            rhs: 0.0,
            volume_coefficient: 0.0,
            turbining_coefficient: 1.0,
            lateral_flow_coefficient: 0.0,
        }]
    }

    fn build_system() -> System {
        System {
            horizon: StudyHorizon {
                periods: 2,
                period_duration_hours: 1.0,
                original_periods: 2,
                original_period_durations_hours: vec![1.0, 1.0],
                internal_to_original_period: vec![1, 2],
                internal_subperiod_index: vec![1, 1],
            },
            thermal_unit_commitment_enabled: true,
            hydro_unit_commitment_enabled: true,
            ton_residual_enabled: false,
            fpha_enabled: true,
            future_cost_enabled: false,
            residual_costs: vec![],
            future_cost_cuts: vec![],
            submarkets: vec![
                Submarket {
                    id: SubmarketId(1),
                    name: "SE".into(),
                    demand_mw: vec![100.0, 100.0],
                },
                Submarket {
                    id: SubmarketId(2),
                    name: "S".into(),
                    demand_mw: vec![50.0, 50.0],
                },
            ],
            interchange_limits: vec![],
            operational_limits: vec![],
            buses: vec![
                Bus {
                    id: BusId(1),
                    name: "BUS-1".into(),
                    submarket_id: SubmarketId(1),
                    angle_reference: true,
                    demand_mw: vec![0.0, 0.0],
                },
                Bus {
                    id: BusId(2),
                    name: "BUS-2".into(),
                    submarket_id: SubmarketId(2),
                    angle_reference: false,
                    demand_mw: vec![150.0, 150.0],
                },
            ],
            branches: vec![Branch {
                id: BranchId(1),
                name: "L1".into(),
                from_bus_id: BusId(1),
                to_bus_id: BusId(2),
                reactance_pu: 0.1,
                thermal_limit_mw: 200.0,
            }],
            thermal_plants: vec![ThermalPlant {
                id: ThermalPlantId(1),
                name: "UTE1".into(),
                submarket_id: SubmarketId(2),
                bus_id: BusId(2),
                units: vec![ThermalUnit {
                    id: ThermalUnitId(1),
                    name: "UTE1-1".into(),
                    min_generation_mw: 0.0,
                    max_generation_mw: 200.0,
                    startup_trajectory_mw: vec![50.0],
                    shutdown_trajectory_mw: vec![50.0],
                    min_up_time: 1,
                    min_down_time: 1,
                    startup_cost: 1.0,
                    shutdown_cost: 1.0,
                    variable_cost_per_mwh: 100.0,
                    initial_condition: ThermalInitialCondition {
                        is_on: false,
                        generation_mw: 0.0,
                        time_in_state: 1,
                        time_in_ramp: 0,
                        is_ramping_up: false,
                        is_ramping_down: false,
                    },
                }],
            }],
            hydro_plants: vec![HydroPlant {
                id: HydroPlantId(1),
                name: "UHE1".into(),
                submarket_id: SubmarketId(1),
                bus_id: BusId(1),
                upstream_plant_ids: vec![],
                downstream_plant_id: None,
                diversion_upstream_plant_ids: vec![],
                diversion_plant_id: None,
                fpha_segments: fpha_segments(),
                reservoir: Reservoir {
                    min_volume_hm3: 0.0,
                    max_volume_hm3: 500.0,
                    initial_volume_hm3: 200.0,
                },
                natural_inflow_hm3: vec![100.0, 100.0],
                water_withdrawal_hm3: vec![0.0, 0.0],
                spillage_cost_per_hm3: 0.1,
                turbining_cost_per_hm3: 0.0,
                specific_productivity_mw_per_m3s: 1.0,
                hydraulic_loss_m: None,
                efficiency: None,
                groups: vec![HydroGroup {
                    id: HydroGroupId(1),
                    name: "CJ1".into(),
                    units: vec![HydroUnit {
                        id: HydroUnitId(1),
                        name: "UG1".into(),
                        min_generation_mw: 0.0,
                        max_generation_mw: 200.0,
                        max_turbining_hm3: 500.0,
                        effective_head_m: 0.0,
                        initial_condition: HydroInitialCondition {
                            is_on: true,
                            generation_mw: 0.0,
                            time_in_state: 1,
                        },
                    }],
                }],
                turbine_type: TurbineType::default(),
                volume_level_table: None,
                tailrace_coefficients: None,
            }],
            pumping_plants: Vec::new(),
            renewable_plants: vec![],
            inflow_history: vec![],
        }
    }

    #[test]
    fn runs_iterative_process_and_reports_steps() {
        let result = run_iterative_simulation(&build_system(), true)
            .expect("iterative simulation should solve the simple case");

        assert!(!result.steps.is_empty());
        assert_eq!(
            result
                .steps
                .iter()
                .filter(|step| step.stage == super::IterationStage::MixedIntegerLinearProgramming)
                .count(),
            1
        );
    }

    #[test]
    fn a_run_records_each_of_its_solves_in_the_order_they_ran() {
        use super::{ExecutionOption, IterationStage, SolveKind, run_simulation};

        let system = build_system();
        for network_enabled in [false, true] {
            for option in [ExecutionOption::Iterative, ExecutionOption::SingleMilp] {
                let result =
                    run_simulation(&system, network_enabled, option).expect("the run solves");

                let solves: Vec<_> = result
                    .solves
                    .iter()
                    .map(|solve| (solve.stage, solve.iteration, solve.kind, solve.status))
                    .collect();
                let steps: Vec<_> = result
                    .steps
                    .iter()
                    .map(|step| (step.stage, step.iteration, SolveKind::Stage, "OPTIMAL"))
                    .collect();
                assert_eq!(solves, steps);
                for solve in &result.solves {
                    assert_eq!(
                        solve.integer_columns > 0,
                        solve.stage == IterationStage::MixedIntegerLinearProgramming,
                        "{solve:?}"
                    );
                    assert!(solve.rows > 0 && solve.columns > 0 && solve.nonzeros > 0);
                }
            }
        }
    }

    #[test]
    fn mode2_calls_lp_calc_cmo_without_network() {
        use super::{ExecutionOption, IterationStage, run_simulation};

        let system = build_system();
        let result = run_simulation(&system, false, ExecutionOption::SingleMilp)
            .expect("Mode 2 simulation should succeed");

        // Verify LP-CALC-CMO was called
        let has_cmo_stage = result
            .steps
            .iter()
            .any(|step| step.stage == IterationStage::LinearProgrammingCalculateCmo);
        assert!(
            has_cmo_stage,
            "Mode 2 without network should call LP-CALC-CMO stage"
        );

        // Verify we have both MILP and LP-CALC-CMO
        let milp_count = result
            .steps
            .iter()
            .filter(|step| step.stage == IterationStage::MixedIntegerLinearProgramming)
            .count();
        assert_eq!(milp_count, 1, "Should have exactly one MILP stage");
    }

    #[test]
    fn mode2_calls_lp_calc_cmo_with_network() {
        use super::{ExecutionOption, IterationStage, run_simulation};

        let system = build_system();
        let result = run_simulation(&system, true, ExecutionOption::SingleMilp)
            .expect("Mode 2 simulation with network should succeed");

        // Verify LP-CALC-CMO was called
        let has_cmo_stage = result
            .steps
            .iter()
            .any(|step| step.stage == IterationStage::LinearProgrammingCalculateCmo);
        assert!(
            has_cmo_stage,
            "Mode 2 with network should call LP-CALC-CMO stage"
        );

        // Verify stages order: MILP then LP-CALC-CMO
        let stages: Vec<_> = result.steps.iter().map(|s| s.stage).collect();
        let milp_pos = stages
            .iter()
            .position(|&s| s == IterationStage::MixedIntegerLinearProgramming);
        let cmo_pos = stages
            .iter()
            .position(|&s| s == IterationStage::LinearProgrammingCalculateCmo);

        assert!(milp_pos.is_some(), "Should have MILP stage");
        assert!(cmo_pos.is_some(), "Should have LP-CALC-CMO stage");
        assert!(
            milp_pos.unwrap() < cmo_pos.unwrap(),
            "MILP should come before LP-CALC-CMO"
        );
    }

    #[test]
    #[cfg(feature = "highs")]
    fn threads_reach_highs() {
        use super::{ExecutionOption, run_simulation_with_max_swallowing};
        use labdessem_solver::{SolverOptions, StageProfiles};
        use std::num::NonZeroU32;

        // HiGHS fixes its thread pool on the first solve of an OS thread and the
        // `highs` crate panics when a later run on that thread asks for a different
        // count, so the panic proves `threads` reaches the solver. Running on a
        // dedicated thread turns that panic into a value the test can check.
        let worker = std::thread::spawn(|| {
            let system = build_system();
            let output_dir = tempfile::tempdir().expect("temp dir");
            let run = |threads| {
                run_simulation_with_max_swallowing(
                    &system,
                    true,
                    ExecutionOption::Iterative,
                    false,
                    &StageProfiles::new(SolverOptions {
                        threads: NonZeroU32::new(threads),
                        ..SolverOptions::default()
                    })
                    .expect("HiGHS takes the default options"),
                    output_dir.path(),
                )
            };
            run(2).expect("a run with 2 threads should succeed");
            let _ = run(3);
        });

        let payload = worker
            .join()
            .expect_err("a different thread count on the same OS thread must be rejected");
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        assert!(
            message.contains("HiGHS error"),
            "expected the HiGHS thread-pool rejection, got: {message}"
        );
    }

    #[test]
    fn mode1_and_mode2_both_produce_lp_calc_cmo_without_network() {
        use super::{ExecutionOption, IterationStage, run_simulation};

        let system = build_system();

        // Run Mode 1 (Iterative)
        let result1 = run_simulation(&system, false, ExecutionOption::Iterative)
            .expect("Mode 1 should succeed");

        // Run Mode 2 (Single MILP)
        let result2 = run_simulation(&system, false, ExecutionOption::SingleMilp)
            .expect("Mode 2 should succeed");

        // Both should have LP-CALC-CMO
        let mode1_has_cmo = result1
            .steps
            .iter()
            .any(|s| s.stage == IterationStage::LinearProgrammingCalculateCmo);
        let mode2_has_cmo = result2
            .steps
            .iter()
            .any(|s| s.stage == IterationStage::LinearProgrammingCalculateCmo);

        assert!(mode1_has_cmo, "Mode 1 should have LP-CALC-CMO stage");
        assert!(mode2_has_cmo, "Mode 2 should have LP-CALC-CMO stage");

        // CMO solutions should have non-empty dual arrays
        assert!(
            !result1.cmo_solution.dual.is_empty(),
            "Mode 1 cmo_solution should have dual values"
        );
        assert!(
            !result2.cmo_solution.dual.is_empty(),
            "Mode 2 cmo_solution should have dual values"
        );
    }

    #[test]
    fn mode1_with_network_skips_lp_fixed_when_no_violations() {
        use super::{ExecutionOption, IterationStage, run_simulation};

        let system = build_system();
        let result = run_simulation(&system, true, ExecutionOption::Iterative)
            .expect("Mode 1 with network should succeed");

        // Get all stages in order
        let stages: Vec<_> = result.steps.iter().map(|s| s.stage).collect();

        // Find positions of key stages
        let milp_pos = stages
            .iter()
            .position(|&s| s == IterationStage::MixedIntegerLinearProgramming);
        let cmo_pos = stages
            .iter()
            .position(|&s| s == IterationStage::LinearProgrammingCalculateCmo);

        assert!(milp_pos.is_some(), "Should have MILP stage");
        assert!(cmo_pos.is_some(), "Should have LP-CALC-CMO stage");

        // MILP should come before LP-CALC-CMO
        let milp_idx = milp_pos.unwrap();
        let cmo_idx = cmo_pos.unwrap();
        assert!(milp_idx < cmo_idx, "MILP should come before LP-CALC-CMO");

        // If no violations, there should be no LP-FIXED between MILP and LP-CALC-CMO
        // (the test system is simple enough that it shouldn't have violations)
        let has_lp_fixed_after_milp = stages[milp_idx..cmo_idx]
            .contains(&IterationStage::LinearProgrammingWithFixedCommitment);

        // Note: This test verifies the structure. If the system has violations,
        // LP-FIXED stages may appear, which is also correct behavior.
        if result.final_violations.is_empty() {
            assert!(
                !has_lp_fixed_after_milp,
                "Should skip LP-FIXED when MILP has no violations"
            );
        }
    }

    #[test]
    fn mode1_output_comes_from_cmo_solution() {
        use super::{ExecutionOption, run_simulation};

        let system = build_system();
        let result = run_simulation(&system, true, ExecutionOption::Iterative)
            .expect("Mode 1 should succeed");

        // Verify cmo_solution has expected content
        assert!(
            !result.cmo_solution.primal.is_empty(),
            "cmo_solution should have primal values for output"
        );
        assert!(
            !result.cmo_solution.dual.is_empty(),
            "cmo_solution should have dual values for CMO extraction"
        );
    }

    #[test]
    fn max_swallowing_enabled_simulation_runs_without_error() {
        use super::{ExecutionOption, run_simulation_with_max_swallowing};

        let system = build_system();
        let output_dir = tempfile::tempdir().expect("temp dir");
        let result = run_simulation_with_max_swallowing(
            &system,
            false,
            ExecutionOption::Iterative,
            true,
            &labdessem_solver::StageProfiles::default(),
            output_dir.path(),
        )
        .expect("Simulation with max swallowing enabled should succeed");

        assert!(
            !result.steps.is_empty(),
            "Should have at least one iteration step"
        );
        assert!(
            !result.cmo_solution.primal.is_empty(),
            "Should have primal values"
        );
        assert!(
            result.max_swallowing.is_some(),
            "max swallowing enabled should carry the max swallowing outcome"
        );
    }

    #[test]
    fn max_swallowing_disabled_simulation_equivalent_to_regular() {
        use super::{ExecutionOption, run_simulation, run_simulation_with_max_swallowing};

        let system = build_system();

        let result_regular = run_simulation(&system, false, ExecutionOption::Iterative)
            .expect("Regular simulation should succeed");

        let output_dir = tempfile::tempdir().expect("temp dir");
        let result_max_swallowing_off = run_simulation_with_max_swallowing(
            &system,
            false,
            ExecutionOption::Iterative,
            false,
            &labdessem_solver::StageProfiles::default(),
            output_dir.path(),
        )
        .expect("Simulation with max swallowing disabled should succeed");

        assert!(
            result_regular.max_swallowing.is_none(),
            "run_simulation should not carry a max swallowing outcome"
        );
        assert!(
            result_max_swallowing_off.max_swallowing.is_none(),
            "max swallowing disabled should not carry a max swallowing outcome"
        );

        // Same number of stages
        assert_eq!(
            result_regular.steps.len(),
            result_max_swallowing_off.steps.len(),
            "Should have same number of stages"
        );

        // Same objective value (within tolerance)
        let obj_diff = (result_regular.cmo_solution.objective
            - result_max_swallowing_off.cmo_solution.objective)
            .abs();
        assert!(
            obj_diff < 1e-6,
            "Objective values should match: {} vs {}",
            result_regular.cmo_solution.objective,
            result_max_swallowing_off.cmo_solution.objective
        );
    }
}
