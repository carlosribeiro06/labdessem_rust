//! Solver-backed max swallowing tests: R44 fixture, trace checker and path properties (ADR-016).

use std::collections::BTreeSet;

use labdessem_core::entities::{
    HydroFphaSegment, HydroGroup, HydroInitialCondition, HydroPlant, HydroUnit,
    MaxSwallowingBounds, Reservoir, ThermalInitialCondition, ThermalPlant, ThermalUnit,
    TurbineType,
};
use labdessem_core::ids::{
    BranchId, BusId, HydroGroupId, HydroPlantId, HydroUnitId, SubmarketId, ThermalPlantId,
    ThermalUnitId,
};
use labdessem_core::system::{
    Branch, Bus, OperationalLimit, OperationalLimitTarget, OperationalLimitVariable, StudyHorizon,
    Submarket, System,
};
use labdessem_model::indexing::Indexing;
use labdessem_model::{Model, ModelError, RowLayout, SolveMode};
use labdessem_network::{DcNetworkModel, FlowBuffers, FlowCutKey};
use labdessem_solver::{
    HighsSolver, LpSolution, SolverError, SolverInterface, model_to_lp_template,
};

use crate::error::SimulationError;
use crate::max_swallowing::{MaxSwallowingState, MaxSwallowingTraceEntry};
use crate::results::IterationReport;
use crate::workflow::{ExecutionOption, IterationStage};

use super::helpers::add_flow_cuts;
use super::orchestration::run_simulation_with_state;
use super::sizing::Sizing;
use super::solve::{
    RowPatchBuffers, StageSolution, patch_max_swallowing_rows, run_lp_cut_loop, solve_stage,
    solve_stage_without_network,
};
use super::threads_1_solver;

/// Thermal limit of the single line of [`max_swallowing_network_fixture`].
#[derive(Debug, Clone, Copy)]
enum LineLimit {
    /// 40 MW, below what the hydro plant sends when nothing limits the line: the cut loop
    /// adds a flow cut and runs a second LP.
    Binding,
    /// 1.0e5 MW: no flow cut is ever generated.
    NonBinding,
}

/// R44 fixture: Iterative + network + max swallowing with non-trivial head.
///
/// - 3 periods of 1.0 h, one submarket `SE` (90 MW per period), `BUS-1` (angle reference, hydro)
///   and `BUS-2` (demand 90 MW, thermal `UTE1` at 100 per MWh) joined by line `L1`.
/// - One plant `UHE-ENG` with two groups of one unit (`Q_ef` = 60 + 40 = 100 hm3, `h_ef` =
///   (60 + 70) / 2 = 65 m), a volume-level table and a tailrace polynomial, so the net head
///   (20 to 50 m) comes from the plant geometry and not from the `h_ef` fallback.
/// - `h_ef` = 65 m exceeds the maximum net head of 50 m, so max swallowing < `Q_ef` on every solve.
/// - The single FPHA segment has `turbining_coefficient` 0.0036, which the FPHA row divides by
///   the hm3-to-m3/s conversion (0.0036 per hour): generation (MW) <= turbining (hm3 per 1-h
///   period). Max swallowing is therefore the hydro limit of the unconstrained first LP, and both
///   spillage and turbining costs are > 0, so the dispatch is unique.
/// - Inflow 50 hm3 per period and no withdrawal keep the reservoir inside [0, 500] whether the
///   hydro runs at max swallowing or at the line limit.
/// - With `Binding`, the first LP sends more than 40 MW over `L1`, the cut loop adds a flow cut
///   and runs a second LP at the line limit, so the volume trajectory, and with it the bounds,
///   change between the two LPs. The single submarket keeps the no-network path feasible when
///   max swallowing caps the hydro.
/// - Tuned value: the demand is 90 MW, not the specified 150 MW. `UTE1` starts off with a
///   one-step startup trajectory of 50 MW, so in period 1 it generates 0 or exactly 50 MW in
///   the MILP; 150 MW is out of reach of a hydro plant capped by max swallowing (and by the 40 MW
///   line under `Binding`), and the MILP was infeasible. At 90 MW the first LP still runs the
///   hydro at max swallowing (above the 40 MW line limit) and the MILP starts `UTE1` in period 1
///   (40 + 50 = 90). `thermal_limit_mw` keeps the specified 40.0.
fn max_swallowing_network_fixture(line: LineLimit) -> System {
    let thermal_limit_mw = match line {
        LineLimit::Binding => 40.0,
        LineLimit::NonBinding => 1.0e5,
    };
    System {
        horizon: StudyHorizon {
            periods: 3,
            period_duration_hours: 1.0,
            original_periods: 3,
            original_period_durations_hours: vec![1.0; 3],
            internal_to_original_period: vec![1, 2, 3],
            internal_subperiod_index: vec![1, 1, 1],
        },
        thermal_unit_commitment_enabled: true,
        hydro_unit_commitment_enabled: true,
        ton_residual_enabled: false,
        fpha_enabled: true,
        future_cost_enabled: false,
        residual_costs: vec![],
        future_cost_cuts: vec![],
        submarkets: vec![Submarket {
            id: SubmarketId(1),
            name: "SE".into(),
            demand_mw: vec![90.0; 3],
        }],
        interchange_limits: vec![],
        operational_limits: vec![],
        buses: vec![
            Bus {
                id: BusId(1),
                name: "BUS-1".into(),
                submarket_id: SubmarketId(1),
                angle_reference: true,
                demand_mw: vec![0.0; 3],
            },
            Bus {
                id: BusId(2),
                name: "BUS-2".into(),
                submarket_id: SubmarketId(1),
                angle_reference: false,
                demand_mw: vec![90.0; 3],
            },
        ],
        branches: vec![Branch {
            id: BranchId(1),
            name: "L1".into(),
            from_bus_id: BusId(1),
            to_bus_id: BusId(2),
            reactance_pu: 0.1,
            thermal_limit_mw,
        }],
        thermal_plants: vec![ThermalPlant {
            id: ThermalPlantId(1),
            name: "UTE1".into(),
            submarket_id: SubmarketId(1),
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
            name: "UHE-ENG".into(),
            submarket_id: SubmarketId(1),
            bus_id: BusId(1),
            upstream_plant_ids: vec![],
            downstream_plant_id: None,
            diversion_upstream_plant_ids: vec![],
            diversion_plant_id: None,
            fpha_segments: vec![HydroFphaSegment {
                segment: 1,
                correction_factor: 1.0,
                rhs: 0.0,
                volume_coefficient: 0.0,
                turbining_coefficient: 0.0036,
                lateral_flow_coefficient: 0.0,
            }],
            reservoir: Reservoir {
                min_volume_hm3: 0.0,
                max_volume_hm3: 500.0,
                initial_volume_hm3: 200.0,
            },
            natural_inflow_hm3: vec![50.0; 3],
            water_withdrawal_hm3: vec![0.0; 3],
            spillage_cost_per_hm3: 0.1,
            turbining_cost_per_hm3: 0.01,
            specific_productivity_mw_per_m3s: 1.0,
            hydraulic_loss_m: None,
            efficiency: None,
            groups: vec![
                HydroGroup {
                    id: HydroGroupId(1),
                    name: "CJ1".into(),
                    units: vec![HydroUnit {
                        id: HydroUnitId(1),
                        name: "UG1".into(),
                        min_generation_mw: 0.0,
                        max_generation_mw: 200.0,
                        max_turbining_hm3: 60.0,
                        effective_head_m: 60.0,
                        initial_condition: HydroInitialCondition {
                            is_on: true,
                            generation_mw: 0.0,
                            time_in_state: 1,
                        },
                    }],
                },
                HydroGroup {
                    id: HydroGroupId(2),
                    name: "CJ2".into(),
                    units: vec![HydroUnit {
                        id: HydroUnitId(2),
                        name: "UG2".into(),
                        min_generation_mw: 0.0,
                        max_generation_mw: 200.0,
                        max_turbining_hm3: 40.0,
                        effective_head_m: 70.0,
                        initial_condition: HydroInitialCondition {
                            is_on: true,
                            generation_mw: 0.0,
                            time_in_state: 1,
                        },
                    }],
                },
            ],
            turbine_type: TurbineType::Francis,
            volume_level_table: Some(vec![(0.0, 400.0), (250.0, 420.0), (500.0, 430.0)]),
            tailrace_coefficients: Some([380.0, 0.0, 0.0, 0.0, 0.0]),
        }],
        pumping_plants: Vec::new(),
        renewable_plants: vec![],
        inflow_history: vec![],
    }
}

/// Largest `|a - b|` over every `(plant, period)` of `system`; infinite when the two sets
/// have different keys.
fn max_abs_diff(system: &System, a: &MaxSwallowingBounds, b: &MaxSwallowingBounds) -> f64 {
    if a.len() != b.len() {
        return f64::INFINITY;
    }
    let mut largest = 0.0_f64;
    for plant in 0..system.hydro_plants.len() {
        for period in 0..system.horizon.periods {
            match (a.get(plant, period), b.get(plant, period)) {
                (Some(x), Some(y)) => largest = largest.max((x - y).abs()),
                (None, None) => {}
                _ => return f64::INFINITY,
            }
        }
    }
    largest
}

fn bounds_equal(system: &System, a: &MaxSwallowingBounds, b: &MaxSwallowingBounds) -> bool {
    max_abs_diff(system, a, b) == 0.0
}

/// Cross-run tolerance (ADR-016): two LPs may land on values that differ in the last ulps.
const ABS_TOL_HM3: f64 = 1e-9;
const REL_TOL: f64 = 1e-6;

/// True when both sets hold the same keys and every pair satisfies
/// `|a - b| <= ABS_TOL_HM3 + REL_TOL * |b|`.
fn bounds_close(system: &System, a: &MaxSwallowingBounds, b: &MaxSwallowingBounds) -> bool {
    a.len() == b.len()
        && (0..system.hydro_plants.len()).all(|plant| {
            (0..system.horizon.periods).all(|period| {
                match (a.get(plant, period), b.get(plant, period)) {
                    (Some(x), Some(y)) => (x - y).abs() <= ABS_TOL_HM3 + REL_TOL * y.abs(),
                    _ => false,
                }
            })
        })
}

/// Checks the four ADR-016 rules on the data one run recorded: (i) the trace is aligned with
/// the steps, (ii) the first solve used the initial bounds, (iii) every later solve used what
/// the solve before it produced, (iv) the trace saw the objective the step reports.
fn assert_max_swallowing_trace_consistent(
    system: &System,
    steps: &[IterationReport],
    trace: &[MaxSwallowingTraceEntry],
) {
    assert_eq!(
        trace.len(),
        steps.len(),
        "rule i: trace has {} entries for {} steps",
        trace.len(),
        steps.len()
    );
    let initial = MaxSwallowingState::new(system)
        .expect("fixture has full Hef.m")
        .bounds()
        .clone();
    for (k, (entry, step)) in trace.iter().zip(steps).enumerate() {
        assert!(
            entry.stage == step.stage && entry.iteration == step.iteration,
            "rule i: trace[{k}] is {:?} #{}, step[{k}] is {:?} #{}",
            entry.stage,
            entry.iteration,
            step.stage,
            step.iteration
        );
        if k == 0 {
            assert!(
                bounds_equal(system, &entry.used, &initial),
                "rule ii: trace[0].used != initial bounds"
            );
        } else {
            assert!(
                bounds_equal(system, &entry.used, &trace[k - 1].produced),
                "rule iii: trace[{k}].used != trace[{}].produced",
                k - 1
            );
        }
        assert!(
            entry.objective == step.objective_value,
            "rule iv: trace[{k}].objective {} != steps[{k}].objective_value {}",
            entry.objective,
            step.objective_value
        );
    }
}

#[test]
fn cut_loop_feeds_each_lp_the_previous_lp_bounds() {
    let system = max_swallowing_network_fixture(LineLimit::Binding);
    let mut state = MaxSwallowingState::new(&system).expect("fixture has full Hef.m");

    let result = run_simulation_with_state(
        &system,
        true,
        ExecutionOption::Iterative,
        Some(&mut state),
        None,
    )
    .expect("fixture simulation solves");
    let trace = state.trace();

    let lp_indices: Vec<usize> = result
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| step.stage == IterationStage::LinearProgramming)
        .map(|(k, _)| k)
        .collect();
    assert!(
        lp_indices.len() >= 2,
        "fixture became vacuous: the cut loop ran {} LP(s), need at least 2",
        lp_indices.len()
    );
    assert!(
        result.accumulated_flow_cuts > 0,
        "fixture became vacuous: no flow cut was accumulated"
    );
    assert_eq!(
        trace.len(),
        result.steps.len(),
        "R6: the max swallowing trace is not aligned with the steps: a solve stage skipped after_solve"
    );
    let lp_first = lp_indices[0];
    let lp_second = lp_indices[1];
    let lp_last = lp_indices[lp_indices.len() - 1];
    let milp = result
        .steps
        .iter()
        .position(|step| step.stage == IterationStage::MixedIntegerLinearProgramming)
        .expect("Iterative path solves one MILP");

    let initial = MaxSwallowingState::new(&system)
        .expect("fixture has full Hef.m")
        .bounds()
        .clone();
    assert!(
        max_abs_diff(&system, &initial, &trace[lp_first].produced) > 1e-6,
        "fixture became vacuous: the first LP did not move the bounds off the initial ones"
    );
    assert!(
        max_abs_diff(&system, &trace[lp_first].produced, &trace[lp_last].produced) > 1e-6,
        "fixture became vacuous: the last LP produced the same bounds as the first"
    );
    assert!(
        max_abs_diff(&system, &initial, &trace[lp_last].produced) > 1e-6,
        "fixture became vacuous: the last LP produced the initial bounds"
    );

    assert!(
        max_abs_diff(&system, &trace[lp_second].used, &trace[lp_first].used) > 1e-6,
        "R6: bounds did not change between consecutive LPs of the cut loop"
    );
    assert!(
        bounds_equal(&system, &trace[milp].used, &trace[lp_last].produced),
        "R6: the MILP did not receive the bounds the last LP produced"
    );

    assert_max_swallowing_trace_consistent(&system, &result.steps, trace);
}

#[test]
fn max_swallowing_trace_is_consistent_on_every_path() {
    let system = max_swallowing_network_fixture(LineLimit::Binding);
    for (option, network) in [
        (ExecutionOption::Iterative, true),
        (ExecutionOption::Iterative, false),
        (ExecutionOption::SingleMilp, true),
        (ExecutionOption::SingleMilp, false),
    ] {
        let case = format!("{option:?} network={network}");
        let mut state = MaxSwallowingState::new(&system).expect("fixture has full Hef.m");

        let result = run_simulation_with_state(&system, network, option, Some(&mut state), None)
            .map_err(|error| format!("{case}: {error}"))
            .expect("fixture simulation solves");

        assert!(
            !state.trace().is_empty(),
            "{case}: the run recorded no max swallowing trace, so the checker would pass vacuously"
        );
        assert_max_swallowing_trace_consistent(&system, &result.steps, state.trace());
    }
}

#[test]
fn max_swallowing_outcome_matches_final_trace_entry() {
    let system = max_swallowing_network_fixture(LineLimit::Binding);
    let bound_count = system.hydro_plants.len() * system.horizon.periods;
    for (option, network) in [
        (ExecutionOption::Iterative, true),
        (ExecutionOption::Iterative, false),
        (ExecutionOption::SingleMilp, true),
        (ExecutionOption::SingleMilp, false),
    ] {
        let case = format!("{option:?} network={network}");
        let mut state = MaxSwallowingState::new(&system).expect("fixture has full Hef.m");

        let result = run_simulation_with_state(&system, network, option, Some(&mut state), None)
            .map_err(|error| format!("{case}: {error}"))
            .expect("fixture simulation solves");

        let outcome = result
            .max_swallowing
            .as_ref()
            .expect("a run with max swallowing enabled carries the outcome");
        let last = state
            .trace()
            .last()
            .expect("a run with max swallowing enabled records a trace");

        assert_eq!(
            last.stage,
            IterationStage::LinearProgrammingCalculateCmo,
            "{case}: the last solve is not LP-CALC-CMO"
        );
        assert_eq!(
            outcome.used.len(),
            bound_count,
            "{case}: the outcome is vacuous, it does not hold one bound per plant and period"
        );
        assert!(
            bounds_equal(&system, &outcome.used, &last.used),
            "{case}: outcome.used is not what built the final LP-CALC-CMO"
        );
        assert!(
            bounds_equal(&system, &outcome.recomputed, &last.produced),
            "{case}: outcome.recomputed is not the max swallowing of the final LP-CALC-CMO solution"
        );
    }
}

#[test]
fn max_swallowing_bounds_match_between_network_and_no_network_paths() {
    let system = max_swallowing_network_fixture(LineLimit::NonBinding);
    let mut state_net = MaxSwallowingState::new(&system).expect("fixture has full Hef.m");
    let mut state_plain = MaxSwallowingState::new(&system).expect("fixture has full Hef.m");

    let net = run_simulation_with_state(
        &system,
        true,
        ExecutionOption::Iterative,
        Some(&mut state_net),
        None,
    )
    .expect("network path solves");
    let plain = run_simulation_with_state(
        &system,
        false,
        ExecutionOption::Iterative,
        Some(&mut state_plain),
        None,
    )
    .expect("no-network path solves");

    let net_lps = net
        .steps
        .iter()
        .filter(|step| step.stage == IterationStage::LinearProgramming)
        .count();
    assert!(
        net_lps == 1 && net.accumulated_flow_cuts == 0,
        "fixture no longer isolates the paths: the network run ran {net_lps} LP(s) and added {} \
         flow cut(s), expected 1 LP and 0 cuts",
        net.accumulated_flow_cuts
    );

    let labels = |steps: &[IterationReport]| -> Vec<String> {
        steps
            .iter()
            .map(|step| format!("{}#{}", step.stage.label(), step.iteration))
            .collect()
    };
    let expected = ["LP#1", "MILP#1", "LP-CALC-CMO#1"];
    assert_eq!(labels(&net.steps), expected, "network stage labels");
    assert_eq!(labels(&plain.steps), expected, "no-network stage labels");

    let net_trace = state_net.trace();
    let plain_trace = state_plain.trace();
    assert_eq!(
        net_trace.len(),
        plain_trace.len(),
        "the two paths recorded a different number of solves"
    );
    for (k, (net_entry, plain_entry)) in net_trace.iter().zip(plain_trace).enumerate() {
        assert!(
            bounds_close(&system, &net_entry.used, &plain_entry.used),
            "solve {k}: used bounds differ between paths by {} hm3",
            max_abs_diff(&system, &net_entry.used, &plain_entry.used)
        );
    }
    let net_last = net_trace.last().expect("network run recorded solves");
    let plain_last = plain_trace.last().expect("no-network run recorded solves");
    assert!(
        bounds_close(&system, &net_last.produced, &plain_last.produced),
        "final produced bounds differ between paths by {} hm3",
        max_abs_diff(&system, &net_last.produced, &plain_last.produced)
    );
}

/// A floor no dispatch can meet (`UTE1` peaks at 200 MW), so the first solve is infeasible and
/// the operational-limit slack re-solve runs. The infeasibility has nothing to do with max swallowing
/// rows, which carry no slack (ADR-017).
fn infeasible_thermal_floor() -> OperationalLimit {
    OperationalLimit {
        target: OperationalLimitTarget::ThermalPlant(ThermalPlantId(1)),
        plant_name: "UTE1".into(),
        variable: OperationalLimitVariable::Generation,
        start_period: 1,
        end_period: 3,
        lower_bound: Some(10_000.0),
        upper_bound: None,
    }
}

#[test]
fn relaxed_solve_stage_recalculates_once_on_returned_solution() {
    let mut system = max_swallowing_network_fixture(LineLimit::NonBinding);
    system.operational_limits = vec![infeasible_thermal_floor()];
    let dc_network = DcNetworkModel::from_system(&system).expect("fixture network is valid");
    let mut flow_buffers = FlowBuffers::new(&system, &dc_network);
    let cuts = BTreeSet::<FlowCutKey>::new();
    let mut state = MaxSwallowingState::new(&system).expect("fixture has full Hef.m");
    let mut steps = Vec::new();
    let mut network_infeasibilities = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();
    let mut solver = HighsSolver::new().expect("HiGHS instance");

    let StageSolution {
        solution,
        used_slacks,
        ..
    } = solve_stage(
        &system,
        &dc_network,
        SolveMode::LinearProgramming,
        &cuts,
        None,
        Some(&mut state),
        IterationStage::LinearProgramming,
        1,
        &mut steps,
        &mut network_infeasibilities,
        &mut operational_limit_infeasibilities,
        &mut flow_buffers,
        &mut solver,
    )
    .expect("the slack re-solve makes the stage feasible");

    assert!(used_slacks, "the first solve was not infeasible");
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].solution_status, "OPTIMAL_WITH_SLACK");
    assert_eq!(
        state.trace().len(),
        1,
        "R42: the infeasible first attempt must not count as a solve"
    );
    assert!(
        state.trace()[0].objective == solution.objective,
        "R42: the trace saw {} but the returned relaxed solution has {}",
        state.trace()[0].objective,
        solution.objective
    );
    assert_max_swallowing_trace_consistent(&system, &steps, state.trace());
}

#[test]
fn relaxed_solve_stage_without_network_recalculates_once_on_returned_solution() {
    let mut system = max_swallowing_network_fixture(LineLimit::NonBinding);
    system.operational_limits = vec![infeasible_thermal_floor()];
    let mut state = MaxSwallowingState::new(&system).expect("fixture has full Hef.m");
    let mut steps = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();
    let mut solver = HighsSolver::new().expect("HiGHS instance");

    let StageSolution { solution, .. } = solve_stage_without_network(
        &system,
        SolveMode::LinearProgramming,
        None,
        Some(&mut state),
        IterationStage::LinearProgramming,
        1,
        &mut steps,
        &mut operational_limit_infeasibilities,
        &mut solver,
    )
    .expect("the slack re-solve makes the stage feasible");

    assert_eq!(steps.len(), 1);
    assert_eq!(
        steps[0].solution_status, "OPTIMAL_WITH_SLACK",
        "the first solve was not infeasible"
    );
    assert_eq!(
        state.trace().len(),
        1,
        "R42: the infeasible first attempt must not count as a solve"
    );
    assert!(
        state.trace()[0].objective == solution.objective,
        "R42: the trace saw {} but the returned relaxed solution has {}",
        state.trace()[0].objective,
        solution.objective
    );
    assert_max_swallowing_trace_consistent(&system, &steps, state.trace());
}

/// `max_swallowing_network_fixture(NonBinding)` with no thermal plant and a tailrace of 500 m:
/// - the forebay is at most 430 m, below the 500 m tailrace, so the net head is 0;
/// - `h_ef` = 65 > 0, so every max swallowing bound is 0;
/// - with no thermal plant, the 90 MW demand needs 90 hm3 of turbining per period.
///
/// It is feasible without max swallowing rows and infeasible with them.
fn max_swallowing_zero_fixture() -> System {
    let mut system = max_swallowing_network_fixture(LineLimit::NonBinding);
    system.thermal_plants = vec![];
    system.hydro_plants[0].tailrace_coefficients = Some([500.0, 0.0, 0.0, 0.0, 0.0]);
    system
}

/// `max_swallowing_network_fixture(NonBinding)` with no thermal plant and a 500 MW demand, which
/// exceeds what `Q_ef` = 100 hm3 can generate, with or without max swallowing rows.
fn infeasible_without_max_swallowing_fixture() -> System {
    let mut system = max_swallowing_network_fixture(LineLimit::NonBinding);
    system.thermal_plants = vec![];
    system.submarkets[0].demand_mw = vec![500.0; 3];
    system.buses[1].demand_mw = vec![500.0; 3];
    system
}

/// A generation cap that never binds; it only makes the slack guard true, so a failing
/// direct solve is followed by the slack re-solve.
fn hydro_generation_cap() -> OperationalLimit {
    OperationalLimit {
        target: OperationalLimitTarget::HydroPlant(HydroPlantId(1)),
        plant_name: "UHE-ENG".into(),
        variable: OperationalLimitVariable::Generation,
        start_period: 1,
        end_period: 3,
        lower_bound: None,
        upper_bound: Some(1000.0),
    }
}

/// What one stage call left behind: its result and the state the call touched.
struct StageRun {
    result: Result<(), SimulationError>,
    solve_count: u64,
    steps: Vec<IterationReport>,
    trace_len: usize,
    record_count: usize,
}

/// Runs iteration 1 of the LP stage on a fresh solver and fresh records, through
/// `solve_stage` (empty cuts) when `network` is true and `solve_stage_without_network`
/// otherwise, with max swallowing on or off.
fn run_stage(system: &System, network: bool, max_swallowing: bool) -> StageRun {
    let mut state = MaxSwallowingState::new(system).expect("fixture has full Hef.m");
    let mut steps = Vec::new();
    let mut network_infeasibilities = Vec::new();
    let mut operational_limit_infeasibilities = Vec::new();
    let mut solver = HighsSolver::new().expect("HiGHS instance");
    let max_swallowing = max_swallowing.then_some(&mut state);

    let result = if network {
        let dc_network = DcNetworkModel::from_system(system).expect("fixture network is valid");
        let mut flow_buffers = FlowBuffers::new(system, &dc_network);
        solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgramming,
            &BTreeSet::<FlowCutKey>::new(),
            None,
            max_swallowing,
            IterationStage::LinearProgramming,
            1,
            &mut steps,
            &mut network_infeasibilities,
            &mut operational_limit_infeasibilities,
            &mut flow_buffers,
            &mut solver,
        )
        .map(|_| ())
    } else {
        solve_stage_without_network(
            system,
            SolveMode::LinearProgramming,
            None,
            max_swallowing,
            IterationStage::LinearProgramming,
            1,
            &mut steps,
            &mut operational_limit_infeasibilities,
            &mut solver,
        )
        .map(|_| ())
    };

    StageRun {
        result,
        solve_count: solver.statistics().solve_count,
        steps,
        trace_len: state.trace().len(),
        record_count: network_infeasibilities.len() + operational_limit_infeasibilities.len(),
    }
}

#[test]
fn max_swallowing_infeasibility_names_exceeded_rows() {
    for (network, capped) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut system = max_swallowing_zero_fixture();
        if capped {
            system.operational_limits = vec![hydro_generation_cap()];
        }

        let run = run_stage(&system, network, true);
        let error = run.result.expect_err("stage must fail");

        assert!(
            matches!(
                &error,
                SimulationError::MaxSwallowingInfeasible {
                    stage: IterationStage::LinearProgramming,
                    iteration: 1,
                    rows,
                } if rows == &[
                    "engmax[p=UHE-ENG,t=1]",
                    "engmax[p=UHE-ENG,t=2]",
                    "engmax[p=UHE-ENG,t=3]",
                ]
            ),
            "network={network} capped={capped}: unexpected error {error:?}"
        );
        assert!(
            run.steps.is_empty(),
            "network={network} capped={capped}: the diagnosis pushed an IterationReport"
        );
        assert_eq!(
            run.trace_len, 0,
            "network={network} capped={capped}: the diagnosis called after_solve"
        );
        assert_eq!(
            run.record_count, 0,
            "network={network} capped={capped}: the diagnosis recorded an infeasibility"
        );
        assert_eq!(
            run.solve_count,
            if capped { 3 } else { 2 },
            "network={network} capped={capped}: solve count"
        );
    }
}

#[test]
fn unrelated_infeasibility_keeps_solver_error() {
    let system = infeasible_without_max_swallowing_fixture();
    for network in [true, false] {
        let run = run_stage(&system, network, true);
        let error = run.result.expect_err("stage must fail");

        assert!(
            matches!(
                error,
                SimulationError::Solver {
                    stage: IterationStage::LinearProgramming,
                    iteration: 1,
                    source: SolverError::Infeasible,
                }
            ),
            "network={network}: unexpected error {error:?}"
        );
        assert_eq!(
            run.solve_count, 2,
            "network={network}: direct solve plus one diagnosis"
        );
        assert!(
            run.steps.is_empty(),
            "network={network}: a failed stage pushed an IterationReport"
        );
    }
}

#[test]
fn disabled_max_swallowing_infeasibility_is_unchanged() {
    for network in [true, false] {
        let control = run_stage(&infeasible_without_max_swallowing_fixture(), network, false);
        let error = control.result.expect_err("control must fail");
        assert!(
            matches!(
                error,
                SimulationError::Solver {
                    stage: IterationStage::LinearProgramming,
                    iteration: 1,
                    source: SolverError::Infeasible,
                }
            ),
            "network={network}: unexpected error {error:?}"
        );
        assert_eq!(
            control.solve_count, 1,
            "network={network}: max swallowing off must not run a diagnosis"
        );

        let zero = run_stage(&max_swallowing_zero_fixture(), network, false);
        assert!(
            zero.result.is_ok(),
            "network={network}: the zero-bound fixture must be feasible without max swallowing: {:?}",
            zero.result
        );
    }
}

/// The LP model of `system` with a max swallowing row per (plant, period) built from `bounds`.
fn max_swallowing_model(system: &System, bounds: &MaxSwallowingBounds) -> Model {
    let mut model = Model::from_system(system, SolveMode::LinearProgramming);
    model
        .constraints
        .extend_with_max_swallowing(system, &Indexing::from_system(system), bounds)
        .expect("the bounds cover every max swallowing row");
    model
}

fn load(model: &Model, solver: &mut HighsSolver) {
    let template = model_to_lp_template(model).expect("the model converts");
    solver.load_model(template).expect("the model loads");
}

fn solve_loaded(solver: &mut HighsSolver) -> LpSolution {
    solver
        .solve(None)
        .expect("the model is feasible")
        .to_owned()
}

fn max_swallowing_rhs_bits(model: &Model) -> Vec<u64> {
    model
        .constraints
        .max_swallowing()
        .iter()
        .map(|row| row.rhs.to_bits())
        .collect()
}

#[test]
fn max_swallowing_patch_matches_rebuilt_model() {
    let system = max_swallowing_network_fixture(LineLimit::NonBinding);
    let bounds_a = MaxSwallowingState::new(&system)
        .expect("fixture has full Hef.m")
        .bounds()
        .clone();
    let mut bounds_b = MaxSwallowingBounds::default();
    for plant in 0..system.hydro_plants.len() {
        for period in 0..system.horizon.periods {
            let bound = bounds_a
                .get(plant, period)
                .expect("the state holds every bound");
            bounds_b.set(plant, period, 0.25 * bound);
        }
    }

    let mut patched = max_swallowing_model(&system, &bounds_a);
    let rows = RowLayout::from_constraints(&patched.constraints, system.horizon.periods)
        .expect("the model has a valid row layout");
    let mut patched_solver = threads_1_solver();
    load(&patched, &mut patched_solver);
    let rhs_a = max_swallowing_rhs_bits(&patched);
    let mut buffers = RowPatchBuffers::with_capacity(0);
    patch_max_swallowing_rows(&system, &mut patched, &rows, &bounds_b, &mut buffers)
        .expect("every bound is present");
    buffers
        .apply(&mut patched_solver)
        .expect("the solver accepts the patch");
    let patched_solution = solve_loaded(&mut patched_solver);

    let rebuilt = max_swallowing_model(&system, &bounds_b);
    let mut rebuilt_solver = threads_1_solver();
    load(&rebuilt, &mut rebuilt_solver);
    let rebuilt_solution = solve_loaded(&mut rebuilt_solver);

    let original = max_swallowing_model(&system, &bounds_a);
    let mut original_solver = threads_1_solver();
    load(&original, &mut original_solver);
    let original_solution = solve_loaded(&mut original_solver);

    let rhs_b = max_swallowing_rhs_bits(&rebuilt);
    assert_ne!(
        rhs_a, rhs_b,
        "fixture became vacuous: the bounds did not change"
    );
    assert!(
        original_solution.objective.to_bits() != rebuilt_solution.objective.to_bits(),
        "fixture became vacuous: the new bounds do not move the objective"
    );
    assert_eq!(max_swallowing_rhs_bits(&patched), rhs_b);
    let bits = |values: &[f64]| {
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        patched_solution.objective.to_bits(),
        rebuilt_solution.objective.to_bits()
    );
    assert_eq!(
        bits(&patched_solution.primal),
        bits(&rebuilt_solution.primal)
    );
    assert_eq!(bits(&patched_solution.dual), bits(&rebuilt_solution.dual));
}

#[test]
fn max_swallowing_patch_reports_missing_bound() {
    let system = max_swallowing_network_fixture(LineLimit::NonBinding);
    let bounds = MaxSwallowingState::new(&system)
        .expect("fixture has full Hef.m")
        .bounds()
        .clone();
    let mut model = max_swallowing_model(&system, &bounds);
    let rows = RowLayout::from_constraints(&model.constraints, system.horizon.periods)
        .expect("the model has a valid row layout");
    let mut incomplete = MaxSwallowingBounds::default();
    incomplete.set(0, 0, 1.0);

    let error = patch_max_swallowing_rows(
        &system,
        &mut model,
        &rows,
        &incomplete,
        &mut RowPatchBuffers::with_capacity(0),
    )
    .expect_err("the bound of period 1 is missing");

    assert!(
        matches!(
            &error,
            SimulationError::Model(ModelError::MissingMaxSwallowingBound { plant, period: 1 })
                if plant == "UHE-ENG"
        ),
        "unexpected error {error:?}"
    );
}

/// The LP cut loop of `system` with max swallowing on, on a fresh solver and a fresh state: the
/// report of each iteration, the cuts and the state, whose trace holds the bounds of each solve.
fn run_cut_loop_with_max_swallowing(
    system: &System,
) -> (
    Vec<IterationReport>,
    BTreeSet<FlowCutKey>,
    MaxSwallowingState,
) {
    let dc_network = DcNetworkModel::from_system(system).expect("fixture network is valid");
    let mut flow_buffers = FlowBuffers::new(system, &dc_network);
    let mut state = MaxSwallowingState::new(system).expect("fixture has full Hef.m");
    let mut cuts = BTreeSet::new();
    let mut steps = Vec::new();
    run_lp_cut_loop(
        system,
        &dc_network,
        &mut cuts,
        Some(&mut state),
        &mut steps,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut flow_buffers,
        &mut threads_1_solver(),
        &Sizing::from_system(system, true, true).expect("fixture sizes"),
    )
    .expect("the LP cut loop solves");
    (steps, cuts, state)
}

/// Objective of the LP stage over `cuts` with max swallowing rows built from `bounds`, loaded and
/// solved cold on a fresh solver.
fn cold_objective_with_max_swallowing(
    system: &System,
    cuts: &BTreeSet<FlowCutKey>,
    bounds: &MaxSwallowingBounds,
) -> f64 {
    let dc_network = DcNetworkModel::from_system(system).expect("fixture network is valid");
    let mut model = max_swallowing_model(system, bounds);
    add_flow_cuts(&mut model, system, cuts, &dc_network, false);
    let mut solver = threads_1_solver();
    load(&model, &mut solver);
    solve_loaded(&mut solver).objective
}

#[test]
fn incremental_cut_loop_with_max_swallowing_is_reproducible() {
    let system = max_swallowing_network_fixture(LineLimit::Binding);

    let (first_steps, first_cuts, _) = run_cut_loop_with_max_swallowing(&system);
    let (second_steps, second_cuts, _) = run_cut_loop_with_max_swallowing(&system);

    assert!(
        first_steps.len() > 1,
        "fixture became vacuous: the loop ran {} iteration, so nothing was patched",
        first_steps.len()
    );
    let objective_bits = |steps: &[IterationReport]| -> Vec<u64> {
        steps
            .iter()
            .map(|step| step.objective_value.to_bits())
            .collect()
    };
    assert_eq!(objective_bits(&first_steps), objective_bits(&second_steps));
    assert_eq!(first_cuts, second_cuts);
}

/// The objective is unique at the optimum, so a warm and a cold solve differ only by rounding: 4 ulp
/// (6e-16 relative) on the `v2_laco_de_cortes` golden, six orders of magnitude below this bound.
const INCREMENTAL_OBJECTIVE_REL_TOL: f64 = 1e-9;

/// 1000 times the bound above, so an objective solved with the first LP's bounds cannot pass it.
const STALE_BOUNDS_MIN_REL_GAP: f64 = 1e-6;

#[test]
fn incremental_cut_loop_with_max_swallowing_matches_cold_objective() {
    let mut system = max_swallowing_network_fixture(LineLimit::Binding);
    // Between the max swallowing of the first LP (74.4 hm3) and that of the second (below 73.5):
    // the first LP breaks the line limit, and in the second the bound is what limits the hydro.
    system.branches[0].thermal_limit_mw = 73.9;

    let (steps, cuts, state) = run_cut_loop_with_max_swallowing(&system);

    let trace = state.trace();
    assert!(
        steps.len() > 1,
        "fixture became vacuous: the loop ran {} iteration, so nothing was patched",
        steps.len()
    );
    let (first, last) = (&trace[0], &trace[trace.len() - 1]);
    let cold = cold_objective_with_max_swallowing(&system, &cuts, &last.used);
    let stale = cold_objective_with_max_swallowing(&system, &cuts, &first.used);
    assert!(
        (stale - cold).abs() > STALE_BOUNDS_MIN_REL_GAP * cold.abs(),
        "fixture became vacuous: the last LP does not depend on its bounds ({stale} vs {cold})"
    );
    let incremental = steps[steps.len() - 1].objective_value;
    assert!(
        (incremental - cold).abs() <= INCREMENTAL_OBJECTIVE_REL_TOL * cold.abs(),
        "incremental objective {incremental} vs cold {cold}"
    );
}
