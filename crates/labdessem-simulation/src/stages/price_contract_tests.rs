//! Price contract tests: the published CMB is the change of the objective per MW of bus load,
//! whichever flow cut binds and however the branch is oriented, and the CMO is the demand-weighted
//! average of the CMB of every bus of the submarket, the swing bus included (ADR-002, ADR-003).

use labdessem_core::ids::{BusId, SubmarketId};
use labdessem_core::system::System;
use labdessem_core::test_support::two_bus_congested_system;

use crate::workflow::ExecutionOption;

use super::run_simulation;

/// Load added to and removed from bus 2 (and its submarket) around the base case, in MW.
const FD_STEP_MW: f64 = 0.5;

/// Absolute tolerance of the central difference, in R$/MW. The objective is piecewise linear
/// in the load, so the difference is exact up to solver tolerance: the HiGHS feasibility
/// tolerance (1e-7) times the largest cost involved (100 R$/MW), over `2 * FD_STEP_MW`, is
/// about 1e-5; 1e-4 leaves a margin.
const FD_ABSOLUTE_TOLERANCE: f64 = 1e-4;

/// Largest relative gap between the CMB of the two branch orientations. They are different
/// LPs, with possibly different pivots, and the optimal vertex is non-degenerate, so the duals
/// are unique and only round-off separates them.
const ORIENTATION_RELATIVE_TOLERANCE: f64 = 1e-9;

/// Thermal 2 (200 R$/MWh) is marginal at bus 2 for one internal period of 0.5 h.
const EXPECTED_CMB_R_PER_MW: f64 = 100.0;

/// Thermal 1 (50 R$/MWh) is marginal at the angle-reference bus for one internal period of 0.5 h.
const EXPECTED_SWING_CMB_R_PER_MW: f64 = 25.0;

/// Demand-weighted CMO of the submarket: (50 MW * 25 + 150 MW * 100) / 200 MW, over 0.5 h.
const EXPECTED_CMO_R_PER_MWH: f64 = 162.5;

/// The CMO is a weighted mean of values that carry the solver tolerance, so only round-off
/// separates it from the closed form.
const CMO_ABSOLUTE_TOLERANCE: f64 = 1e-6;

const SWING_BUS: BusId = BusId(1);
const BUS_2: BusId = BusId(2);

fn run(system: &System) -> crate::results::IterativeSimulationResult {
    run_simulation(system, true, ExecutionOption::Iterative).expect("fixture simulation solves")
}

fn cmb_of_bus_2(system: &System, period: usize) -> f64 {
    run(system)
        .cmb_records
        .iter()
        .find(|record| record.bus_id == BUS_2 && record.period == period)
        .expect("the congested fixture publishes a CMB for bus 2")
        .cmb
}

fn objective_with_extra_load_on_bus(
    system: &System,
    bus_id: BusId,
    period: usize,
    extra_mw: f64,
) -> f64 {
    let mut perturbed = system.clone();
    perturbed
        .buses
        .iter_mut()
        .find(|bus| bus.id == bus_id)
        .expect("the fixture has the bus")
        .demand_mw[period] += extra_mw;
    perturbed.submarkets[0].demand_mw[period] += extra_mw;
    run(&perturbed).cmo_solution.objective
}

fn assert_cmb_matches_finite_difference(branch_from_reference: bool) {
    let system = two_bus_congested_system(branch_from_reference);
    for period in 0..system.horizon.periods {
        let upper = objective_with_extra_load_on_bus(&system, BUS_2, period, FD_STEP_MW);
        let lower = objective_with_extra_load_on_bus(&system, BUS_2, period, -FD_STEP_MW);
        let finite_difference = (upper - lower) / (2.0 * FD_STEP_MW);
        let cmb = cmb_of_bus_2(&system, period);

        assert!(
            (finite_difference - EXPECTED_CMB_R_PER_MW).abs() < FD_ABSOLUTE_TOLERANCE,
            "period {period}: fixture is wrong, finite difference {finite_difference}, expected {EXPECTED_CMB_R_PER_MW}"
        );
        assert!(
            (cmb - finite_difference).abs() < FD_ABSOLUTE_TOLERANCE,
            "period {period}: CMB {cmb} differs from the finite difference {finite_difference}"
        );
    }
}

#[test]
fn cmb_matches_finite_difference_when_upper_cut_binds() {
    assert_cmb_matches_finite_difference(true);
}

#[test]
fn cmb_matches_finite_difference_when_lower_cut_binds() {
    assert_cmb_matches_finite_difference(false);
}

#[test]
fn cmb_records_include_the_swing_bus() {
    let system = two_bus_congested_system(true);
    let records = run(&system).cmb_records;
    for period in 0..system.horizon.periods {
        let upper = objective_with_extra_load_on_bus(&system, SWING_BUS, period, FD_STEP_MW);
        let lower = objective_with_extra_load_on_bus(&system, SWING_BUS, period, -FD_STEP_MW);
        let finite_difference = (upper - lower) / (2.0 * FD_STEP_MW);
        let cmb = records
            .iter()
            .find(|record| record.bus_id == SWING_BUS && record.period == period)
            .expect("the swing bus has a CMB record in every internal period")
            .cmb;

        assert!(
            (finite_difference - EXPECTED_SWING_CMB_R_PER_MW).abs() < FD_ABSOLUTE_TOLERANCE,
            "period {period}: fixture is wrong, finite difference {finite_difference}, expected {EXPECTED_SWING_CMB_R_PER_MW}"
        );
        assert!(
            (cmb - finite_difference).abs() < FD_ABSOLUTE_TOLERANCE,
            "period {period}: swing CMB {cmb} differs from the finite difference {finite_difference}"
        );
    }
}

#[test]
fn cmo_is_demand_weighted_over_all_buses() {
    let system = two_bus_congested_system(true);
    let result = run(&system);
    for period in 0..system.horizon.periods {
        let cmo = result.cmo_values[&(SubmarketId(1), period)];

        assert!(
            (cmo - EXPECTED_CMO_R_PER_MWH).abs() <= CMO_ABSOLUTE_TOLERANCE,
            "period {period}: CMO {cmo} differs from the demand-weighted {EXPECTED_CMO_R_PER_MWH}"
        );
    }
}

#[test]
fn cmb_is_invariant_to_branch_orientation() {
    let from_reference = two_bus_congested_system(true);
    let to_reference = two_bus_congested_system(false);
    for period in 0..from_reference.horizon.periods {
        let upper = cmb_of_bus_2(&from_reference, period);
        let lower = cmb_of_bus_2(&to_reference, period);

        assert!(
            (upper - lower).abs() <= ORIENTATION_RELATIVE_TOLERANCE * upper.abs().max(lower.abs()),
            "period {period}: CMB {upper} with the branch 1->2 differs from {lower} with 2->1"
        );
    }
}
