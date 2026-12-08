//! `HiGHS`-specific tests: options of `HighsProfile` and how `HiGHS` reacts to them.
//!
//! The backend-independent contract is checked in `conformance.rs`; this file needs the `highs`
//! feature (`required-features` in `Cargo.toml`).

use labdessem_solver::{HighsProfile, HighsSolver, LpTemplate, SolverInterface, VariableDomain};

fn simple_bounded_lp() -> LpTemplate {
    // min x s.t. x >= 1, x <= 10
    LpTemplate {
        num_cols: 1,
        num_rows: 0,
        num_nz: 0,
        col_starts: vec![0, 0],
        row_indices: vec![],
        values: vec![],
        col_lower: vec![1.0],
        col_upper: vec![10.0],
        objective: vec![1.0],
        row_lower: vec![],
        row_upper: vec![],
        col_domains: vec![VariableDomain::Continuous],
    }
}

#[test]
fn custom_tolerances_apply() {
    let mut solver = HighsSolver::new().expect("should create solver");

    let profile = HighsProfile {
        primal_feasibility_tolerance: 1e-8,
        dual_feasibility_tolerance: 1e-8,
        ..Default::default()
    };
    solver.apply_profile(&profile);

    solver.load_model(&simple_bounded_lp());
    let sol = solver
        .solve(None)
        .expect("should solve with custom profile");
    assert!((sol.objective - 1.0).abs() < 1e-6);
}

#[test]
#[allow(clippy::expect_used)]
fn profile_threads_reach_highs() {
    // HiGHS sizes its thread pool on the first solve of an OS thread and rejects a
    // later solve on that thread asking for a different non-zero `threads`; the
    // `highs` crate turns that rejection into a panic. Hitting it proves the value
    // is forwarded. Solving on a dedicated thread turns that panic into a value the
    // test can check, after the expected successes.
    let worker = std::thread::spawn(|| {
        let mut solver = HighsSolver::new().expect("should create solver");
        solver.load_model(&simple_bounded_lp());

        solver.apply_profile(&HighsProfile {
            threads: 2,
            ..HighsProfile::default()
        });
        for attempt in ["first", "repeated"] {
            let objective = solver
                .solve(None)
                .expect("the same thread count is accepted on every solve")
                .objective;
            assert!(
                (objective - 1.0).abs() < 1e-6,
                "{attempt} solve with 2 threads: objective {objective}"
            );
        }

        solver.apply_profile(&HighsProfile {
            threads: 3,
            ..HighsProfile::default()
        });
        let _ = solver.solve(None);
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
#[allow(clippy::expect_used)]
#[should_panic(expected = "An error was encountered in HiGHS")]
fn profile_threads_above_i32_max_panic() {
    // `good_lp` passes `threads` to HiGHS as an `i32`, so 2^31 wraps to a negative
    // value; HiGHS rejects it as out of range and the `highs` crate panics while
    // setting the option, before HiGHS creates any thread.
    let mut solver = HighsSolver::new().expect("should create solver");
    solver.load_model(&simple_bounded_lp());
    solver.apply_profile(&HighsProfile {
        threads: 1 << 31,
        ..HighsProfile::default()
    });
    let _ = solver.solve(None);
}
