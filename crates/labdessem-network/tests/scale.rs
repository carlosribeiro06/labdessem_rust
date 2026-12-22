//! Scale test of the constant load shift: its time grows linearly with the number of buses.
//!
//! `constant_load_shift` once looked each bus up by id with a linear search inside the loop over
//! the PTDF row, which made one call quadratic in the buses. The fix is an index, and a search
//! that comes back adds no step to any instrumented loop, so a work counter cannot see it. The
//! test therefore compares the time of a fixed sweep between `n` and `4n` buses with a generous
//! bound.
//!
//! The kernels that expose a work counter are pinned by counter tests instead:
//! `row_transpose_work_is_linear` (CSC to row transposition) and `append_row_work_is_linear`
//! (appending rows) in `labdessem-solver`, `invert_work_matches_single_elimination_count`
//! (inversion by one elimination) and `compute_ptdf_work_is_incidence_nnz_times_buses` (PTDF
//! product) in this crate.

// tests: a panic is the failure report
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::hint::black_box;

use labdessem_core::{
    system::System,
    test_support::{
        scale::{assert_linear_growth, min_elapsed},
        synthetic::{SyntheticDims, synthetic_system},
    },
};
use labdessem_network::{DcNetworkModel, constant_load_shift};

const SEED: u64 = 7;
const BUSES_AT_N: usize = 150;
const REPETITIONS: usize = 7;
/// Rows swept at both sizes: scaling them with the buses would raise the linear ratio to 16.
const SWEPT_BRANCHES: usize = 64;

fn dims(buses: usize) -> SyntheticDims {
    SyntheticDims {
        buses,
        branches: buses + buses / 2,
        thermals: 4,
        hydros: 2,
        submarkets: 2,
        periods: 4,
        line_capacity_factor: 4.0,
    }
}

fn sweep(system: &System, network: &DcNetworkModel) -> f64 {
    let mut total = 0.0;
    for branch_idx in 0..SWEPT_BRANCHES {
        for period in 0..system.horizon.periods {
            total += constant_load_shift(system, network, branch_idx, period);
        }
    }
    total
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn constant_load_shift_time_grows_linearly_with_buses() {
    let small = synthetic_system(SEED, &dims(BUSES_AT_N));
    let large = synthetic_system(SEED, &dims(4 * BUSES_AT_N));
    // The PTDF assembly is cubic in the buses and stays out of the measured time.
    let small_network =
        DcNetworkModel::from_system(&small).expect("synthetic system has a DC network");
    let large_network =
        DcNetworkModel::from_system(&large).expect("synthetic system has a DC network");

    let at_n = min_elapsed(REPETITIONS, || {
        black_box(sweep(&small, &small_network));
    });
    let at_4n = min_elapsed(REPETITIONS, || {
        black_box(sweep(&large, &large_network));
    });

    assert_linear_growth("constant_load_shift", at_n, at_4n);
}
