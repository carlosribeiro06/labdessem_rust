//! Integration tests for `HighsSolver`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use labdessem_solver::{
    Basis, HighsProfile, HighsSolver, LpTemplate, RowBatch, SolverError, SolverInterface,
    VariableDomain,
};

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

fn binary_lp() -> LpTemplate {
    // min x s.t. x binary
    // Optimal: x = 0, obj = 0
    LpTemplate {
        num_cols: 1,
        num_rows: 0,
        num_nz: 0,
        col_starts: vec![0, 0],
        row_indices: vec![],
        values: vec![],
        col_lower: vec![0.0],
        col_upper: vec![1.0],
        objective: vec![1.0],
        row_lower: vec![],
        row_upper: vec![],
        col_domains: vec![VariableDomain::Binary],
    }
}

fn two_var_lp() -> LpTemplate {
    // min x + 2y s.t. x + y >= 1, x,y >= 0
    // Optimal: x = 1, y = 0, obj = 1
    LpTemplate {
        num_cols: 2,
        num_rows: 1,
        num_nz: 2,
        col_starts: vec![0, 1, 2],
        row_indices: vec![0, 0],
        values: vec![1.0, 1.0],
        col_lower: vec![0.0, 0.0],
        col_upper: vec![100.0, 100.0],
        objective: vec![1.0, 2.0],
        row_lower: vec![1.0],
        row_upper: vec![f64::INFINITY],
        col_domains: vec![VariableDomain::Continuous; 2],
    }
}

fn infeasible_lp() -> LpTemplate {
    // min x s.t. x >= 10, x <= 5 (infeasible)
    LpTemplate {
        num_cols: 1,
        num_rows: 0,
        num_nz: 0,
        col_starts: vec![0, 0],
        row_indices: vec![],
        values: vec![],
        col_lower: vec![10.0],
        col_upper: vec![5.0],
        objective: vec![1.0],
        row_lower: vec![],
        row_upper: vec![],
        col_domains: vec![VariableDomain::Continuous],
    }
}

#[test]
fn solve_simple_bounded_lp() {
    let mut solver = HighsSolver::new().expect("should create solver");
    solver
        .load_model(simple_bounded_lp())
        .expect("valid template");

    let sol = solver.solve(None).expect("should solve");

    assert!(
        (sol.objective - 1.0).abs() < 1e-6,
        "objective should be 1.0, got {}",
        sol.objective
    );
    assert!(
        (sol.primal[0] - 1.0).abs() < 1e-6,
        "x should be 1.0, got {}",
        sol.primal[0]
    );
}

#[test]
fn solve_binary_lp() {
    let mut solver = HighsSolver::new().expect("should create solver");
    solver.load_model(binary_lp()).expect("valid template");

    let sol = solver.solve(None).expect("should solve");

    assert!(
        sol.objective.abs() < 1e-6,
        "objective should be 0.0, got {}",
        sol.objective
    );
    assert!(
        sol.primal[0].abs() < 1e-6,
        "x should be 0.0, got {}",
        sol.primal[0]
    );
}

#[test]
fn solve_two_var_lp() {
    let mut solver = HighsSolver::new().expect("should create solver");
    solver.load_model(two_var_lp()).expect("valid template");

    let sol = solver.solve(None).expect("should solve");

    assert!(
        (sol.objective - 1.0).abs() < 1e-6,
        "objective should be 1.0, got {}",
        sol.objective
    );
    assert!(
        sol.primal[0] >= 0.99,
        "x should be ~1.0, got {}",
        sol.primal[0]
    );
}

#[test]
fn solve_infeasible_returns_error() {
    let mut solver = HighsSolver::new().expect("should create solver");
    solver.load_model(infeasible_lp()).expect("valid template");

    let result = solver.solve(None);

    assert!(result.is_err(), "infeasible LP should return error");
}

#[test]
fn statistics_accumulate_across_solves() {
    let mut solver = HighsSolver::new().expect("should create solver");
    solver
        .load_model(simple_bounded_lp())
        .expect("valid template");

    let _ = solver.solve(None).expect("first solve");
    let _ = solver.solve(None).expect("second solve");

    let stats = solver.statistics();
    assert_eq!(stats.solve_count, 2, "should have 2 solve calls");
    assert_eq!(stats.success_count, 2, "should have 2 successes");
    assert!(
        stats.total_solve_time_seconds > 0.0,
        "should have accumulated time"
    );
}

#[test]
fn add_rows_tightens_objective() {
    let mut solver = HighsSolver::new().expect("should create solver");

    // Start with x + y >= 0 (unconstrained except bounds)
    let template = LpTemplate {
        num_cols: 2,
        num_rows: 0,
        num_nz: 0,
        col_starts: vec![0, 0, 0],
        row_indices: vec![],
        values: vec![],
        col_lower: vec![0.0, 0.0],
        col_upper: vec![100.0, 100.0],
        objective: vec![1.0, 1.0], // min x + y
        row_lower: vec![],
        row_upper: vec![],
        col_domains: vec![VariableDomain::Continuous; 2],
    };
    solver.load_model(template).expect("valid template");

    let sol1 = solver.solve(None).expect("first solve");
    assert!(sol1.objective.abs() < 1e-6, "unrestricted: obj should be 0");

    // Add constraint x + y >= 5
    let batch = RowBatch {
        num_rows: 1,
        row_starts: vec![0, 2],
        col_indices: vec![0, 1],
        values: vec![1.0, 1.0],
        row_lower: vec![5.0],
        row_upper: vec![f64::INFINITY],
    };
    solver.add_rows(&batch).expect("add rows");

    let sol2 = solver.solve(None).expect("second solve");
    assert!(
        (sol2.objective - 5.0).abs() < 1e-6,
        "with constraint: obj should be 5.0, got {}",
        sol2.objective
    );
}

/// Builds the CSC arrays from `(row, col, value)` triples, keeping each column's entries in the
/// order they appear, which is the order `load_model` gives a row's terms inside one column.
fn csc_from_triples(
    num_cols: usize,
    triples: &[(usize, usize, f64)],
) -> (Vec<i32>, Vec<i32>, Vec<f64>) {
    let mut col_starts = vec![0];
    let mut row_indices = Vec::new();
    let mut values = Vec::new();
    for col in 0..num_cols {
        for &(row, _, value) in triples.iter().filter(|triple| triple.1 == col) {
            row_indices.push(i32::try_from(row).expect("row fits i32"));
            values.push(value);
        }
        col_starts.push(i32::try_from(row_indices.len()).expect("nnz fits i32"));
    }
    (col_starts, row_indices, values)
}

#[test]
fn add_rows_matches_load_model_with_rows_bits() {
    // min x0 + 2 x1 + 3 x2 + 1.5 x3, x0 and x1 in [0, 1], x2 and x3 in [0, 100]
    // row 0: x0 + x1 + x3 >= 1
    // row 1: 0.7 x0 + 1.3 x1 + (0.1 + 0.2 + 0.3) x2 >= 2.5, listed with its columns out of order
    // and column 2 three times: the sum 0.1 + 0.2 + 0.3 depends on the order of its terms.
    let num_cols = 4;
    let base = [(0, 0, 1.0), (0, 1, 1.0), (0, 3, 1.0)];
    let batch_terms = [
        (1, 2, 0.1),
        (1, 0, 0.7),
        (1, 2, 0.2),
        (1, 1, 1.3),
        (1, 2, 0.3),
    ];
    let template = |num_rows: usize, triples: &[(usize, usize, f64)], row_lower: Vec<f64>| {
        let (col_starts, row_indices, values) = csc_from_triples(num_cols, triples);
        LpTemplate {
            num_cols,
            num_rows,
            num_nz: values.len(),
            col_starts,
            row_indices,
            values,
            col_lower: vec![0.0; num_cols],
            col_upper: vec![1.0, 1.0, 100.0, 100.0],
            objective: vec![1.0, 2.0, 3.0, 1.5],
            row_lower,
            row_upper: vec![f64::INFINITY; num_rows],
            col_domains: vec![VariableDomain::Continuous; num_cols],
        }
    };

    let mut appended = HighsSolver::new().expect("should create solver");
    appended
        .load_model(template(1, &base, vec![1.0]))
        .expect("valid template");
    let batch = RowBatch {
        num_rows: 1,
        row_starts: vec![0, 5],
        col_indices: batch_terms
            .iter()
            .map(|t| i32::try_from(t.1).expect("col fits i32"))
            .collect(),
        values: batch_terms.iter().map(|t| t.2).collect(),
        row_lower: vec![2.5],
        row_upper: vec![f64::INFINITY],
    };
    appended.add_rows(&batch).expect("add rows");
    let appended = appended
        .solve(None)
        .expect("solve after add_rows")
        .to_owned();

    let all: Vec<_> = base.iter().chain(&batch_terms).copied().collect();
    let mut loaded = HighsSolver::new().expect("should create solver");
    loaded
        .load_model(template(2, &all, vec![1.0, 2.5]))
        .expect("valid template");
    let loaded = loaded
        .solve(None)
        .expect("solve of the full template")
        .to_owned();

    assert!(
        (loaded.dual[1] - 5.0).abs() < 1e-6,
        "the appended row must bind, got dual {}",
        loaded.dual[1]
    );
    assert_eq!(
        appended.objective.to_bits(),
        loaded.objective.to_bits(),
        "objective"
    );
    let bits = |values: &[f64]| values.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&appended.primal), bits(&loaded.primal), "primal");
    assert_eq!(bits(&appended.dual), bits(&loaded.dual), "dual");
}

#[test]
fn set_col_bounds_changes_solution() {
    let mut solver = HighsSolver::new().expect("should create solver");
    solver
        .load_model(simple_bounded_lp())
        .expect("valid template");

    let sol1 = solver.solve(None).expect("first solve");
    assert!((sol1.objective - 1.0).abs() < 1e-6);

    // Tighten lower bound
    solver
        .set_col_bounds(&[0], &[5.0], &[10.0])
        .expect("fixture patch");

    let sol2 = solver.solve(None).expect("second solve");
    assert!(
        (sol2.objective - 5.0).abs() < 1e-6,
        "with tighter bound: obj should be 5.0, got {}",
        sol2.objective
    );
}

#[test]
fn apply_profile_does_not_crash() {
    let mut solver = HighsSolver::new().expect("should create solver");

    let profile = HighsProfile {
        primal_feasibility_tolerance: 1e-8,
        dual_feasibility_tolerance: 1e-8,
        ..Default::default()
    };
    solver.apply_profile(&profile);

    solver
        .load_model(simple_bounded_lp())
        .expect("valid template");
    let sol = solver
        .solve(None)
        .expect("should solve with custom profile");
    assert!((sol.objective - 1.0).abs() < 1e-6);
}

#[test]
fn profile_threads_reach_highs() {
    // HiGHS sizes its thread pool on the first solve of an OS thread and rejects a
    // later solve on that thread asking for a different non-zero `threads`. Hitting
    // that rejection proves the value is forwarded. The pool belongs to the OS thread,
    // so the solves run on a dedicated one, and the solver stays usable afterwards.
    let worker = std::thread::spawn(|| {
        let mut solver = HighsSolver::new().expect("should create solver");
        solver
            .load_model(simple_bounded_lp())
            .expect("valid template");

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
        let rejected = solver
            .solve(None)
            .map(|_| ())
            .expect_err("a different thread count on the same OS thread must be rejected");

        solver.apply_profile(&HighsProfile {
            threads: 2,
            ..HighsProfile::default()
        });
        let objective = solver
            .solve(None)
            .expect("the solver keeps solving with the thread count of the pool")
            .objective;
        (rejected, objective, solver.statistics())
    });

    let (rejected, objective, statistics) = worker.join().expect("the worker does not panic");
    assert!(
        matches!(&rejected, SolverError::ThreadCountConflict { requested: 3 }),
        "expected ThreadCountConflict, got {rejected:?}"
    );
    assert_eq!(
        rejected.to_string(),
        "HiGHS already runs with another thread count on this OS thread, so it cannot use 3; keep one count per OS thread"
    );
    assert!(
        (objective - 1.0).abs() < 1e-6,
        "solve after the rejection: objective {objective}"
    );
    assert_eq!(statistics.failure_count, 1);
    assert_eq!(statistics.success_count, 3);
}

#[test]
fn profile_threads_above_i32_max_returns_error() {
    // HiGHS takes `threads` as an `i32`: the count is checked before any HiGHS call.
    let mut solver = HighsSolver::new().expect("should create solver");
    solver
        .load_model(simple_bounded_lp())
        .expect("valid template");
    solver.apply_profile(&HighsProfile {
        threads: 1 << 31,
        ..HighsProfile::default()
    });
    let error = solver
        .solve(None)
        .expect_err("a thread count above i32::MAX must be rejected");
    assert!(
        matches!(
            &error,
            SolverError::InternalError { message, error_code: None } if message.contains("threads")
        ),
        "expected InternalError mentioning threads, got {error:?}"
    );
}

#[test]
fn get_basis_returns_correct_dimensions() {
    let mut solver = HighsSolver::new().expect("should create solver");
    solver.load_model(two_var_lp()).expect("valid template");
    let _ = solver.solve(None).expect("should solve");

    let mut basis = Basis::new(0, 0);
    solver
        .get_basis(&mut basis)
        .expect("a solved LP has a basis");

    assert_eq!(basis.col_status.len(), 2, "should have 2 column statuses");
    assert_eq!(basis.row_status.len(), 1, "should have 1 row status");
}

#[test]
fn solver_name_and_version() {
    let solver = HighsSolver::new().expect("should create solver");

    assert_eq!(solver.name(), "HiGHS");
    assert!(solver.solver_name_version().contains("HiGHS"));
}
