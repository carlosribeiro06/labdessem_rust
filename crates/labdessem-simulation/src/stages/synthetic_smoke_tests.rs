//! Smoke test: the synthetic case solves end to end without slack (ADR-018).

use std::num::NonZeroU32;

use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};

use crate::run_simulation_with_max_swallowing;
use crate::workflow::ExecutionOption;

pub(super) const SMOKE_SEED: u64 = 19;
pub(super) const SMOKE_DIMS: SyntheticDims = SyntheticDims {
    buses: 30,
    branches: 45,
    thermals: 10,
    hydros: 4,
    submarkets: 2,
    periods: 24,
    line_capacity_factor: 2.0,
};

#[test]
fn synthetic_case_solves_without_slack() {
    let system = synthetic_system(SMOKE_SEED, &SMOKE_DIMS);
    let result = run_simulation_with_max_swallowing(
        &system,
        true,
        ExecutionOption::Iterative,
        false,
        NonZeroU32::new(1),
    )
    .expect("synthetic smoke case failed to solve");

    assert!(
        result.network_infeasibilities.is_empty(),
        "network infeasibilities: {}",
        result.network_infeasibilities.len()
    );
    assert!(
        result.operational_limit_infeasibilities.is_empty(),
        "operational limit infeasibilities: {}",
        result.operational_limit_infeasibilities.len()
    );
    for step in &result.steps {
        assert_eq!(
            step.solution_status,
            "OPTIMAL",
            "step {}",
            step.stage.label()
        );
        assert!(step.objective_value.is_finite());
    }
    assert!(
        result
            .steps
            .iter()
            .any(|step| step.stage.label() == "LP-CALC-CMO")
    );
    assert_eq!(
        result.cmo_values.len(),
        SMOKE_DIMS.submarkets * SMOKE_DIMS.periods
    );
    assert!(result.cmo_values.values().all(|value| value.is_finite()));
    assert!(result.accumulated_flow_cuts > 0);
}
