//! Simulation stages orchestration.

mod common;
mod helpers;
mod orchestration;
mod sizing;
mod solve;

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod cold_lp_calc_cmo_tests;

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod max_swallowing_tests;

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod price_contract_tests;

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod synthetic_smoke_tests;

pub use orchestration::{run_simulation, run_simulation_with_max_swallowing};
pub use sizing::Sizing;

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::expect_used)]
fn threads_1_solver() -> labdessem_solver::HighsSolver {
    use labdessem_solver::{HighsProfile, HighsSolver, SolverInterface};

    let mut solver = HighsSolver::new().expect("HiGHS instance");
    solver.apply_profile(&HighsProfile { threads: 1 });
    solver
}
