//! Backend conformance: the `SolverInterface` contract, checked through `ActiveSolver` only.
//!
//! The same tests run on whichever backend the build selects:
//! `cargo test -p labdessem-solver` checks `HiGHS`;
//! `cargo test -p labdessem-solver --no-default-features --features cplex` checks CPLEX.
//! A test the `HiGHS` backend fails because of a pre-existing defect of that backend is ignored
//! under `highs` only, with the defect as the reason, and runs on every other backend.

#![cfg(any(feature = "highs", feature = "cplex"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp
)]

use labdessem_solver::{
    ActiveProfile, ActiveSolver, Basis, BasisStatus, LpMethod, LpTemplate, RowBatch, SolveReport,
    SolverError, SolverInterface, VariableDomain, active_solver_name,
};

const TOL: f64 = 1e-6;
const INF: f64 = f64::INFINITY;

fn solver() -> ActiveSolver {
    ActiveSolver::new().expect("the solver starts")
}

/// One thread and no presolve, so a solve runs the simplex from its start and the iteration
/// count measures that run alone.
fn simplex_only() -> ActiveProfile {
    ActiveProfile {
        threads: 1,
        #[cfg(feature = "highs")]
        presolve: 0,
        #[cfg(not(feature = "highs"))]
        presolve: false,
        ..ActiveProfile::default()
    }
}

fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < TOL,
        "{what}: expected {expected}, got {actual}"
    );
}

fn assert_all_close(actual: &[f64], expected: &[f64], what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}: length");
    for (i, (&a, &e)) in actual.iter().zip(expected).enumerate() {
        assert_close(a, e, &format!("{what}[{i}]"));
    }
}

/// An LP from dense rows `(coefficients, lower, upper)`, minimizing `objective` over columns
/// with bounds `columns`.
fn model(objective: &[f64], columns: &[(f64, f64)], rows: &[(&[f64], f64, f64)]) -> LpTemplate {
    let num_cols = objective.len();
    let mut col_starts = vec![0];
    let mut row_indices = Vec::new();
    let mut values = Vec::new();
    for j in 0..num_cols {
        for (i, (coefficients, _, _)) in rows.iter().enumerate() {
            if coefficients[j] != 0.0 {
                row_indices.push(i32::try_from(i).unwrap());
                values.push(coefficients[j]);
            }
        }
        col_starts.push(i32::try_from(values.len()).unwrap());
    }
    LpTemplate {
        num_cols,
        num_rows: rows.len(),
        num_nz: values.len(),
        col_starts,
        row_indices,
        values,
        col_lower: columns.iter().map(|c| c.0).collect(),
        col_upper: columns.iter().map(|c| c.1).collect(),
        objective: objective.to_vec(),
        row_lower: rows.iter().map(|r| r.1).collect(),
        row_upper: rows.iter().map(|r| r.2).collect(),
        col_domains: vec![VariableDomain::Continuous; num_cols],
    }
}

/// min -x0 + 2 x1 + x2 s.t. x0 <= 4, x1 >= 3, x0 + x1 + x2 = 10, 0 <= x <= 100.
/// Optimum x = (4, 3, 3), objective 5; all three rows bind.
fn three_senses_lp() -> LpTemplate {
    model(
        &[-1.0, 2.0, 1.0],
        &[(0.0, 100.0); 3],
        &[
            (&[1.0, 0.0, 0.0], -INF, 4.0),
            (&[0.0, 1.0, 0.0], 3.0, INF),
            (&[1.0, 1.0, 1.0], 10.0, 10.0),
        ],
    )
}

/// A feasible, bounded LP with 30 columns and 20 rows of both senses, from a fixed
/// pseudo-random sequence.
fn mid_size_lp() -> LpTemplate {
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as f64 / f64::from(1u32 << 31)
    };
    let (num_cols, num_rows) = (30, 20);
    let objective: Vec<f64> = (0..num_cols).map(|_| 1.0 + 9.0 * next()).collect();
    let dense: Vec<Vec<f64>> = (0..num_rows)
        .map(|_| {
            (0..num_cols)
                .map(|_| {
                    let draw = next();
                    if draw < 0.6 { 0.0 } else { 1.0 + 4.0 * draw }
                })
                .collect()
        })
        .collect();
    let rows: Vec<(&[f64], f64, f64)> = dense
        .iter()
        .enumerate()
        .map(|(i, coefficients)| {
            let reach: f64 = coefficients.iter().sum();
            if i % 4 == 3 {
                (coefficients.as_slice(), -INF, 6.0 * reach)
            } else {
                (coefficients.as_slice(), 0.4 * reach, INF)
            }
        })
        .collect();
    model(&objective, &vec![(0.0, 10.0); num_cols], &rows)
}

// ---------------------------------------------------------------------------------------------
// Load and solve
// ---------------------------------------------------------------------------------------------

#[test]
fn solve_simple_bounded_lp() {
    // min x s.t. 1 <= x <= 10, no rows
    let mut s = solver();
    s.load_model(&model(&[1.0], &[(1.0, 10.0)], &[]));
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, 1.0, "objective");
    assert_close(sol.primal[0], 1.0, "x");
}

#[test]
fn solve_two_var_lp() {
    // min x + 2y s.t. x + y >= 1, 0 <= x, y <= 100. Optimal: x = 1, y = 0.
    let mut s = solver();
    s.load_model(&model(
        &[1.0, 2.0],
        &[(0.0, 100.0); 2],
        &[(&[1.0, 1.0], 1.0, INF)],
    ));
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, 1.0, "objective");
    assert_all_close(sol.primal, &[1.0, 0.0], "x");
}

#[test]
fn load_model_replaces_the_previous_model() {
    let mut s = solver();
    s.load_model(&mid_size_lp());
    s.solve(None).expect("first model");
    s.load_model(&three_senses_lp());
    let sol = s.solve(None).expect("second model");
    assert_close(sol.objective, 5.0, "objective");
    assert_eq!(sol.primal.len(), 3);
    assert_eq!(sol.dual.len(), 3);
}

#[test]
fn solve_without_a_model_is_an_error() {
    let mut s = solver();
    assert!(matches!(
        s.solve(None),
        Err(SolverError::InternalError { .. })
    ));
}

#[test]
fn the_solve_report_is_the_last_solves_and_has_no_mip_progress_for_an_lp() {
    let mut s = solver();
    assert_eq!(s.last_solve_report(), SolveReport::default());

    s.load_model(&mid_size_lp());
    let seconds = s.solve(None).expect("LP solves").solve_time_seconds;
    let lp = s.last_solve_report();
    assert_eq!(lp.solve_time_seconds, seconds);
    assert_eq!((lp.mip_nodes, lp.mip_relative_gap), (None, None));

    s.load_model(&binary_lp());
    let seconds = s.solve(None).expect("MIP solves").solve_time_seconds;
    let mip = s.last_solve_report();
    assert_eq!(mip.solve_time_seconds, seconds);
    assert_eq!(mip.barrier_iterations, None);
}

#[test]
fn infinite_bounds_are_unbounded_sides() {
    // x0 free, x1 in [0, inf): min x0 + x1 s.t. x0 >= -3. Optimum (-3, 0).
    let mut s = solver();
    s.load_model(&model(
        &[1.0, 1.0],
        &[(-INF, INF), (0.0, INF)],
        &[(&[1.0, 0.0], -3.0, INF)],
    ));
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, -3.0, "objective");
    assert_all_close(sol.primal, &[-3.0, 0.0], "x");
}

/// min x0 + x1, 0 <= x <= 10, with each matrix coefficient given as repeated entries:
/// r0: x0 + x1 + x0 >= 4 (2 x0 + x1), r1: x0 + 3 x1 - 3 x1 <= 1.5 (x0 alone).
/// Optimum x = (1.5, 1), objective 2.5, duals [-1, -1].
fn repeated_entries_lp() -> LpTemplate {
    LpTemplate {
        num_cols: 2,
        num_rows: 2,
        num_nz: 6,
        col_starts: vec![0, 3, 6],
        row_indices: vec![0, 1, 0, 0, 1, 1],
        values: vec![1.0, 1.0, 1.0, 1.0, 3.0, -3.0],
        col_lower: vec![0.0; 2],
        col_upper: vec![10.0; 2],
        objective: vec![1.0, 1.0],
        row_lower: vec![4.0, -INF],
        row_upper: vec![INF, 1.5],
        col_domains: vec![VariableDomain::Continuous; 2],
    }
}

#[test]
fn repeated_entries_of_a_column_add_up() {
    // Keeping one entry of each pair instead gives x0 + x1 >= 4 (objective 4) or a non-zero x1
    // coefficient in r1.
    let mut s = solver();
    s.load_model(&repeated_entries_lp());
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, 2.5, "objective");
    assert_all_close(sol.primal, &[1.5, 1.0], "x");
    assert_all_close(sol.dual, &[-1.0, -1.0], "dual");
}

// ---------------------------------------------------------------------------------------------
// Duals and reduced costs
// ---------------------------------------------------------------------------------------------

#[test]
fn duals_are_those_of_the_le_form_of_each_row() {
    // Rates of change of the objective: r0 (x0 <= 4) -2, r1 (x1 >= 3) +1 written as
    // -x1 <= -3 gives -1, r2 (equality) +1.
    let mut s = solver();
    s.load_model(&three_senses_lp());
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, 5.0, "objective");
    assert_all_close(sol.primal, &[4.0, 3.0, 3.0], "x");
    assert_all_close(sol.dual, &[-2.0, -1.0, 1.0], "dual");
}

#[test]
fn a_row_changing_sense_changes_its_dual_sign_rule() {
    // min x0 - x1, 0 <= x <= 10; r0 on x0, r1 on x1.
    let mut s = solver();
    s.load_model(&model(
        &[1.0, -1.0],
        &[(0.0, 10.0); 2],
        &[(&[1.0, 0.0], 2.0, INF), (&[0.0, 1.0], -INF, 20.0)],
    ));
    let sol = s.solve(None).expect(">= binding");
    assert_close(sol.objective, -8.0, "objective, r0: x0 >= 2");
    assert_all_close(sol.dual, &[-1.0, 0.0], "dual, r0: x0 >= 2");

    s.set_row_bounds(&[1], &[-INF], &[4.0]);
    let sol = s.solve(None).expect("<= binding");
    assert_close(sol.objective, -2.0, "objective, r1: x1 <= 4");
    assert_all_close(sol.dual, &[-1.0, -1.0], "dual, r1: x1 <= 4");

    s.set_row_bounds(&[0], &[3.0], &[3.0]);
    let sol = s.solve(None).expect("equality");
    assert_close(sol.objective, -1.0, "objective, r0: x0 = 3");
    assert_all_close(sol.dual, &[1.0, -1.0], "dual, r0: x0 = 3");

    s.set_row_bounds(&[0], &[-INF], &[5.0]);
    let sol = s.solve(None).expect("<= slack");
    assert_close(sol.objective, -4.0, "objective, r0: x0 <= 5");
    assert_all_close(sol.dual, &[0.0, -1.0], "dual, r0: x0 <= 5");

    s.set_row_bounds(&[0], &[1.0], &[INF]);
    let sol = s.solve(None).expect(">= binding again");
    assert_close(sol.objective, -3.0, "objective, r0: x0 >= 1");
    assert_all_close(sol.dual, &[-1.0, -1.0], "dual, r0: x0 >= 1");
}

#[test]
fn ranged_row_binding_at_its_upper_bound() {
    // min -x0 s.t. 1 <= x0 + x1 <= 4: x0 = 4, the upper side binds, dual -1.
    let mut s = solver();
    s.load_model(&model(
        &[-1.0, 0.0],
        &[(0.0, 10.0); 2],
        &[(&[1.0, 1.0], 1.0, 4.0)],
    ));
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, -4.0, "objective");
    assert_all_close(sol.dual, &[-1.0], "dual");
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: a ranged row keeps only its upper bound"
)]
fn ranged_row_binding_at_its_lower_bound() {
    // min x0 + x1 s.t. 1 <= x0 + x1 <= 4: the lower side binds. Its rate of change is +1;
    // written as -(x0 + x1) <= -1 the dual is -1.
    let mut s = solver();
    s.load_model(&model(
        &[1.0, 1.0],
        &[(0.0, 10.0); 2],
        &[(&[1.0, 1.0], 1.0, 4.0)],
    ));
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, 1.0, "objective");
    assert_all_close(sol.dual, &[-1.0], "dual");
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: a row with no finite bound is dropped, which \
              shifts the duals of the rows after it"
)]
fn a_row_without_finite_bounds_keeps_its_index() {
    // r0 is free; r1 (x0 >= 2) binds with dual -1 and must stay at index 1.
    let mut s = solver();
    s.load_model(&model(
        &[1.0],
        &[(0.0, 10.0)],
        &[(&[1.0], -INF, INF), (&[1.0], 2.0, INF)],
    ));
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, 2.0, "objective");
    assert_all_close(sol.dual, &[0.0, -1.0], "dual");
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: reduced costs are reported as zero"
)]
fn reduced_costs_are_the_solvers() {
    // min 2 x0 + x1 s.t. x0 + x1 >= 3: x = (0, 3); x0 at its lower bound has reduced cost
    // 2 - 1 = 1, the basic x1 has 0.
    let mut s = solver();
    s.load_model(&model(
        &[2.0, 1.0],
        &[(0.0, 10.0); 2],
        &[(&[1.0, 1.0], 3.0, INF)],
    ));
    let sol = s.solve(None).expect("should solve");
    assert_all_close(sol.primal, &[0.0, 3.0], "x");
    assert_all_close(sol.reduced_costs, &[1.0, 0.0], "reduced costs");
}

// ---------------------------------------------------------------------------------------------
// Edits of the resident model
// ---------------------------------------------------------------------------------------------

#[test]
fn add_rows_tightens_objective() {
    let mut s = solver();
    s.load_model(&model(&[1.0, 1.0], &[(0.0, 100.0); 2], &[]));
    let sol = s.solve(None).expect("first solve");
    assert_close(sol.objective, 0.0, "objective without rows");

    // x + y >= 5
    s.add_rows(&RowBatch {
        num_rows: 1,
        row_starts: vec![0, 2],
        col_indices: vec![0, 1],
        values: vec![1.0, 1.0],
        row_lower: vec![5.0],
        row_upper: vec![INF],
    });
    let sol = s.solve(None).expect("second solve");
    assert_close(sol.objective, 5.0, "objective with x + y >= 5");
    assert_all_close(sol.dual, &[-1.0], "dual of the appended row");
}

#[test]
fn add_rows_appends_after_existing_rows() {
    let mut s = solver();
    s.load_model(&three_senses_lp());
    s.solve(None).expect("before");
    // x2 <= 2 forces x0 + x1 >= 8 through the equality: x1 = 4, x2 = 2.
    s.add_rows(&RowBatch {
        num_rows: 2,
        row_starts: vec![0, 1, 2],
        col_indices: vec![2, 0],
        values: vec![1.0, 1.0],
        row_lower: vec![-INF, -INF],
        row_upper: vec![2.0, 50.0],
    });
    let sol = s.solve(None).expect("after");
    assert_eq!(sol.dual.len(), 5);
    assert_all_close(sol.primal, &[4.0, 4.0, 2.0], "x");
    assert_close(sol.objective, 6.0, "objective");
    assert_close(sol.dual[4], 0.0, "dual of the slack appended row");
}

#[test]
fn repeated_entries_of_an_appended_row_add_up() {
    // r2: x1 + 2 x0 + x1 - 2 x0 >= 3, that is 2 x1 >= 3. With r0 (2 x0 + x1 >= 4) and r1
    // (x0 <= 1.5) the optimum is x = (1.25, 1.5), objective 2.75; duals [-0.5, 0, -0.25].
    let mut s = solver();
    s.load_model(&repeated_entries_lp());
    s.solve(None).expect("before");
    s.add_rows(&RowBatch {
        num_rows: 1,
        row_starts: vec![0, 4],
        col_indices: vec![1, 0, 1, 0],
        values: vec![1.0, 2.0, 1.0, -2.0],
        row_lower: vec![3.0],
        row_upper: vec![INF],
    });
    let sol = s.solve(None).expect("after");
    assert_close(sol.objective, 2.75, "objective");
    assert_all_close(sol.primal, &[1.25, 1.5], "x");
    assert_all_close(sol.dual, &[-0.5, 0.0, -0.25], "dual");
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: a ranged row keeps only its upper bound"
)]
fn ranged_rows_follow_their_bound_edits() {
    // min x0 + 2 x1, 0 <= x <= 10. Each step changes how r0 or r1 is stored: >= to ranged,
    // a new ranged row, ranged to <=, ranged to equality.
    let mut s = solver();
    s.load_model(&model(
        &[1.0, 2.0],
        &[(0.0, 10.0); 2],
        &[(&[1.0, 1.0], 2.0, INF)],
    ));
    let sol = s.solve(None).expect("r0: x0 + x1 >= 2");
    assert_close(sol.objective, 2.0, "objective, r0: x0 + x1 >= 2");
    assert_all_close(sol.dual, &[-1.0], "dual, r0: x0 + x1 >= 2");

    s.set_row_bounds(&[0], &[5.0], &[7.0]);
    let sol = s.solve(None).expect("r0 in [5, 7]");
    assert_close(sol.objective, 5.0, "objective, r0 in [5, 7]");
    assert_all_close(sol.dual, &[-1.0], "dual, r0 in [5, 7]");

    // r1: -3 <= x1 - x0 <= 8 binds at its lower side: x = (4, 1).
    s.add_rows(&RowBatch {
        num_rows: 1,
        row_starts: vec![0, 2],
        col_indices: vec![0, 1],
        values: vec![-1.0, 1.0],
        row_lower: vec![-3.0],
        row_upper: vec![8.0],
    });
    let sol = s.solve(None).expect("r1 in [-3, 8]");
    assert_close(sol.objective, 6.0, "objective, r1 in [-3, 8]");
    assert_all_close(sol.primal, &[4.0, 1.0], "x, r1 in [-3, 8]");
    assert_all_close(sol.dual, &[-1.5, -0.5], "dual, r1 in [-3, 8]");

    s.set_row_bounds(&[1], &[-INF], &[8.0]);
    let sol = s.solve(None).expect("r1: x1 - x0 <= 8");
    assert_close(sol.objective, 5.0, "objective, r1: x1 - x0 <= 8");
    assert_all_close(sol.dual, &[-1.0, 0.0], "dual, r1: x1 - x0 <= 8");

    s.set_row_bounds(&[0], &[6.0], &[6.0]);
    let sol = s.solve(None).expect("r0: x0 + x1 = 6");
    assert_close(sol.objective, 6.0, "objective, r0: x0 + x1 = 6");
    assert_all_close(sol.dual, &[1.0, 0.0], "dual, r0: x0 + x1 = 6");
}

#[test]
fn set_col_bounds_changes_solution() {
    let mut s = solver();
    s.load_model(&model(&[1.0], &[(1.0, 10.0)], &[]));
    assert_close(s.solve(None).expect("first").objective, 1.0, "objective");
    s.set_col_bounds(&[0], &[5.0], &[10.0]);
    assert_close(s.solve(None).expect("second").objective, 5.0, "objective");
    s.set_col_bounds(&[0], &[-INF], &[INF]);
    s.set_row_bounds(&[], &[], &[]);
    s.set_col_bounds(&[0], &[-2.0], &[INF]);
    assert_close(s.solve(None).expect("third").objective, -2.0, "objective");
}

// ---------------------------------------------------------------------------------------------
// MIP
// ---------------------------------------------------------------------------------------------

fn binary_lp() -> LpTemplate {
    // min -2 x0 - x1 s.t. x0 + x1 <= 1.5, x binary: x = (1, 0), objective -2.
    let mut template = model(&[-2.0, -1.0], &[(0.0, 1.0); 2], &[(&[1.0, 1.0], -INF, 1.5)]);
    template.col_domains = vec![VariableDomain::Binary; 2];
    template
}

#[test]
fn solve_binary_lp() {
    // min x, x binary: x = 0.
    let mut template = model(&[1.0], &[(0.0, 1.0)], &[]);
    template.col_domains = vec![VariableDomain::Binary];
    let mut s = solver();
    s.load_model(&template);
    let sol = s.solve(None).expect("should solve");
    assert_close(sol.objective, 0.0, "objective");
    assert_close(sol.primal[0], 0.0, "x");
}

#[test]
fn mip_has_zero_duals_and_a_later_lp_has_duals_again() {
    let mut s = solver();
    s.load_model(&binary_lp());
    let sol = s.solve(None).expect("MIP");
    assert_close(sol.objective, -2.0, "MIP objective");
    assert_all_close(sol.primal, &[1.0, 0.0], "MIP x");
    assert!(
        sol.dual.iter().all(|&d| d == 0.0),
        "MIP duals {:?}",
        sol.dual
    );
    assert!(sol.reduced_costs.iter().all(|&d| d == 0.0));

    s.load_model(&three_senses_lp());
    let sol = s.solve(None).expect("LP after MIP");
    assert_all_close(sol.dual, &[-2.0, -1.0, 1.0], "dual after reload");
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: a binary column ignores its bounds"
)]
fn binary_column_bounds_are_honored() {
    let mut s = solver();
    s.load_model(&binary_lp());
    s.set_col_bounds(&[0], &[0.0], &[0.0]);
    let sol = s.solve(None).expect("x0 fixed at 0");
    assert_close(sol.objective, -1.0, "objective");
    assert_all_close(sol.primal, &[0.0, 1.0], "x");
}

// ---------------------------------------------------------------------------------------------
// Status mapping
// ---------------------------------------------------------------------------------------------

#[test]
fn crossed_column_bounds_are_infeasible() {
    let mut s = solver();
    s.load_model(&model(&[1.0], &[(10.0, 5.0)], &[]));
    assert!(matches!(s.solve(None), Err(SolverError::Infeasible)));
}

#[test]
fn contradictory_rows_are_infeasible() {
    // x0 + x1 >= 10 and x0 + x1 <= 5
    let mut s = solver();
    s.load_model(&model(
        &[1.0, 1.0],
        &[(0.0, 100.0); 2],
        &[(&[1.0, 1.0], 10.0, INF), (&[1.0, 1.0], -INF, 5.0)],
    ));
    assert!(matches!(s.solve(None), Err(SolverError::Infeasible)));
    let stats = s.statistics();
    assert_eq!((stats.solve_count, stats.failure_count), (1, 1));
}

#[test]
fn unbounded_objective_is_unbounded() {
    // min -x0 - x1 s.t. x0 - x1 <= 1, x >= 0: x0 = x1 grows without limit.
    let mut s = solver();
    s.load_model(&model(
        &[-1.0, -1.0],
        &[(0.0, INF); 2],
        &[(&[1.0, -1.0], -INF, 1.0)],
    ));
    assert!(matches!(s.solve(None), Err(SolverError::Unbounded)));
}

// ---------------------------------------------------------------------------------------------
// Determinism, statistics, basis, identity
// ---------------------------------------------------------------------------------------------

fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|v| v.to_bits()).collect()
}

#[test]
fn fresh_instances_give_bit_identical_results() {
    let template = mid_size_lp();
    let run = || {
        let mut s = solver();
        s.load_model(&template);
        let sol = s.solve(None).expect("should solve");
        (
            sol.objective.to_bits(),
            bits(sol.primal),
            bits(sol.dual),
            bits(sol.reduced_costs),
        )
    };
    let first = run();
    assert_eq!(first, run());
    assert_eq!(first, run());
}

#[test]
fn a_cold_resolve_repeats_the_first_solve_bit_for_bit() {
    let mut s = solver();
    s.load_model(&mid_size_lp());
    let first = s.solve(None).expect("first").to_owned();
    let second = s.solve(None).expect("second").to_owned();
    assert_eq!(first.objective.to_bits(), second.objective.to_bits());
    assert_eq!(bits(&first.primal), bits(&second.primal));
    assert_eq!(bits(&first.dual), bits(&second.dual));
}

#[test]
fn statistics_accumulate_across_solves() {
    let mut s = solver();
    s.load_model(&mid_size_lp());
    let first = s.solve(None).expect("first").iterations;
    let second = s.solve(None).expect("second").iterations;
    let stats = s.statistics();
    assert_eq!(stats.solve_count, 2);
    assert_eq!(stats.success_count, 2);
    assert_eq!(stats.failure_count, 0);
    assert_eq!(stats.total_iterations, first + second);
    assert!(stats.total_solve_time_seconds > 0.0);
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: iteration counts are reported as zero"
)]
fn iterations_are_measured() {
    let mut s = solver();
    s.apply_profile(&simplex_only());
    s.load_model(&mid_size_lp());
    let iterations = s.solve(None).expect("should solve").iterations;
    assert!(iterations > 0, "a 30 x 20 LP needs simplex iterations");
}

#[test]
fn get_basis_returns_correct_dimensions() {
    let mut s = solver();
    s.load_model(&three_senses_lp());
    s.solve(None).expect("should solve");
    let mut basis = Basis::new(0, 0);
    s.get_basis(&mut basis);
    assert_eq!(basis.col_status.len(), 3);
    assert_eq!(basis.row_status.len(), 3);
    let basic = basis
        .col_status
        .iter()
        .chain(&basis.row_status)
        .filter(|&&b| b == BasisStatus::Basic)
        .count();
    assert_eq!(basic, 3, "a basis has one basic entry per row");
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: get_basis returns the slack basis"
)]
fn get_basis_reports_where_each_row_sits() {
    // At (4, 3, 3) every column is strictly inside its bounds, so all three are basic and the
    // three binding rows are not: r0 (x0 <= 4) at its upper bound, r1 (x1 >= 3) at its lower.
    let mut s = solver();
    s.load_model(&three_senses_lp());
    s.solve(None).expect("should solve");
    let mut basis = Basis::new(0, 0);
    s.get_basis(&mut basis);
    assert_eq!(basis.col_status, vec![BasisStatus::Basic; 3]);
    assert_eq!(basis.row_status[0], BasisStatus::Upper);
    assert_eq!(basis.row_status[1], BasisStatus::Lower);
    assert_ne!(basis.row_status[2], BasisStatus::Basic);

    // A ranged row at its upper side.
    s.load_model(&model(
        &[-1.0, 0.0],
        &[(0.0, 10.0); 2],
        &[(&[1.0, 1.0], 1.0, 4.0)],
    ));
    s.solve(None).expect("should solve");
    s.get_basis(&mut basis);
    assert_eq!(basis.row_status, vec![BasisStatus::Upper]);
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defects: a ranged row keeps only its upper bound, \
              get_basis returns the slack basis and a basis passed to solve is ignored"
)]
fn a_ranged_row_basis_restarts_without_iterations() {
    // min -x0 + x1 + x2, 0 <= x <= 10, r0: 1 <= x0 + x2 <= 4, r1: 2 <= x1 + x2 <= 6. The unique
    // optimum x = (4, 2, 0) has x0, x1 basic, x2 at its lower bound, r0 at its upper side and
    // r1 at its lower side.
    let template = model(
        &[-1.0, 1.0, 1.0],
        &[(0.0, 10.0); 3],
        &[(&[1.0, 0.0, 1.0], 1.0, 4.0), (&[0.0, 1.0, 1.0], 2.0, 6.0)],
    );
    let mut s = solver();
    s.apply_profile(&simplex_only());
    s.load_model(&template);
    let sol = s.solve(None).expect("cold");
    assert_close(sol.objective, -2.0, "objective");
    assert_all_close(sol.primal, &[4.0, 2.0, 0.0], "x");
    assert_all_close(sol.dual, &[-1.0, -1.0], "dual");
    assert!(sol.iterations > 0, "a cold start needs iterations");
    let mut basis = Basis::new(0, 0);
    s.get_basis(&mut basis);
    assert_eq!(
        basis.col_status,
        vec![BasisStatus::Basic, BasisStatus::Basic, BasisStatus::Lower]
    );
    assert_eq!(
        basis.row_status,
        vec![BasisStatus::Upper, BasisStatus::Lower]
    );

    let mut fresh = solver();
    fresh.apply_profile(&simplex_only());
    fresh.load_model(&template);
    let sol = fresh.solve(Some(&basis)).expect("from the basis");
    assert_close(sol.objective, -2.0, "objective from the basis");
    assert_eq!(
        sol.iterations, 0,
        "the optimal basis needs no iteration; a ranged row's status reached the solver at the \
         wrong side (see the row codes of the backend's copy-basis path)"
    );
}

#[test]
fn a_basis_from_get_basis_restarts_to_the_same_optimum() {
    let mut s = solver();
    s.load_model(&mid_size_lp());
    let cold = s.solve(None).expect("cold").objective;
    let mut basis = Basis::new(0, 0);
    s.get_basis(&mut basis);
    let warm = s.solve(Some(&basis)).expect("warm").objective;
    assert_close(warm, cold, "objective from the basis");
    assert_eq!(s.statistics().basis_offered, 1);
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: a basis passed to solve is ignored"
)]
fn a_basis_of_the_wrong_size_is_rejected() {
    let mut s = solver();
    s.load_model(&three_senses_lp());
    assert!(matches!(
        s.solve(Some(&Basis::new(3, 4))),
        Err(SolverError::BasisRowCountMismatch {
            expected: 3,
            got: 4
        })
    ));
    assert!(matches!(
        s.solve(Some(&Basis::new(2, 3))),
        Err(SolverError::BasisInconsistent)
    ));
    let stats = s.statistics();
    assert_eq!(stats.basis_consistency_failures, 2);
    assert_eq!(stats.basis_offered, 0);
}

#[test]
fn the_default_profile_applies() {
    let mut s = solver();
    s.apply_profile(&ActiveProfile::default());
    s.load_model(&three_senses_lp());
    assert_close(s.solve(None).expect("solve").objective, 5.0, "objective");
}

#[test]
fn one_thread_profile_applies() {
    let mut s = solver();
    s.apply_profile(&ActiveProfile {
        threads: 1,
        ..ActiveProfile::default()
    });
    s.load_model(&three_senses_lp());
    assert_close(s.solve(None).expect("solve").objective, 5.0, "objective");
}

#[test]
fn solver_name_and_version() {
    let s = solver();
    assert_eq!(s.name(), active_solver_name());
    assert!(s.solver_name_version().starts_with(active_solver_name()));
}

#[test]
fn solver_moves_between_threads() {
    let mut s = solver();
    s.load_model(&three_senses_lp());
    let objective = std::thread::spawn(move || s.solve(None).expect("solve").objective)
        .join()
        .expect("worker");
    assert_close(objective, 5.0, "objective");
}

// ---------------------------------------------------------------------------------------------
// LP methods (`metodo_pl`)
// ---------------------------------------------------------------------------------------------

/// The LP methods the backend of this build offers; `HiGHS` rejects the barrier ones.
#[cfg(feature = "highs")]
const OFFERED_LP_METHODS: [LpMethod; 1] = [LpMethod::Automatic];
#[cfg(not(feature = "highs"))]
const OFFERED_LP_METHODS: [LpMethod; 3] = [
    LpMethod::Automatic,
    LpMethod::BarrierWithCrossover,
    LpMethod::BarrierWithoutCrossover,
];

/// Relative tolerance within which the LP methods agree on objectives and (unique) duals. The
/// barrier stops once its relative complementarity gap is below its convergence tolerance
/// (CPLEX's `CPXPARAM_Barrier_ConvergeTol`, 1e-8 by default); 1e-6 leaves two orders of
/// magnitude of margin, and stays far below any difference a wrong answer would make.
const METHOD_REL_TOL: f64 = 1e-6;

fn is_barrier(method: LpMethod) -> bool {
    matches!(
        method,
        LpMethod::BarrierWithCrossover | LpMethod::BarrierWithoutCrossover
    )
}

/// `profile` with `method` for its LPs.
fn with_method(profile: ActiveProfile, method: LpMethod) -> ActiveProfile {
    profile
        .with_lp_method(method)
        .expect("the backend offers every method of OFFERED_LP_METHODS")
}

fn assert_method_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= METHOD_REL_TOL * expected.abs().max(1.0),
        "{what}: expected {expected}, got {actual}"
    );
}

#[test]
fn the_barrier_methods_are_offered_by_cplex_only() {
    for method in [
        LpMethod::BarrierWithCrossover,
        LpMethod::BarrierWithoutCrossover,
    ] {
        let offered = ActiveProfile::default().with_lp_method(method);
        if cfg!(feature = "highs") {
            assert!(
                matches!(offered, Err(SolverError::UnsupportedLpMethod { .. })),
                "{method}"
            );
        } else {
            assert!(offered.is_ok(), "{method}");
        }
    }
}

#[test]
fn every_lp_method_reaches_the_same_optimum() {
    for template in [three_senses_lp(), mid_size_lp()] {
        let mut reference = solver();
        reference.load_model(&template);
        let expected = reference.solve(None).expect("automatic").to_owned();
        for method in OFFERED_LP_METHODS {
            let mut s = solver();
            s.apply_profile(&with_method(ActiveProfile::default(), method));
            s.load_model(&template);
            let sol = s.solve(None).expect("should solve");
            assert_method_close(sol.objective, expected.objective, &format!("{method}"));
        }
    }
}

/// Bounds of row `row` of [`three_senses_lp`] with the right-hand side `b` of its `a·x <= b`
/// form moved by `delta`: `x0 <= 4` moves its upper bound, `x1 >= 3` (`-x1 <= -3`) its lower
/// bound the other way, and the equality both.
fn three_senses_row_bounds(row: usize, delta: f64) -> (f64, f64) {
    match row {
        0 => (-INF, 4.0 + delta),
        1 => (3.0 - delta, INF),
        2 => (10.0 + delta, 10.0 + delta),
        _ => panic!("three_senses_lp has 3 rows"),
    }
}

/// Optimal objective of the resident [`three_senses_lp`] with row `row` moved by `delta`; the
/// row is put back afterwards.
fn objective_with_row_moved(s: &mut ActiveSolver, row: usize, delta: f64) -> f64 {
    let (lower, upper) = three_senses_row_bounds(row, delta);
    s.set_row_bounds(&[row], &[lower], &[upper]);
    let objective = s.solve(None).expect("the moved LP solves").objective;
    let (lower, upper) = three_senses_row_bounds(row, 0.0);
    s.set_row_bounds(&[row], &[lower], &[upper]);
    objective
}

/// Step of the finite differences. `three_senses_lp` is non-degenerate (x0, x1 and x2 basic and
/// strictly inside their bounds, every row binding with a non-zero dual), so its duals are
/// unique, and moving one right-hand side by 0.5 moves x2 = 3 by 0.5 at most: the optimal basis
/// stays optimal and the objective is linear in between, so the central difference is the
/// dual, up to rounding.
const FINITE_DIFFERENCE_STEP: f64 = 0.5;

#[test]
fn every_lp_method_gives_the_duals_finite_differences_give() {
    for method in OFFERED_LP_METHODS {
        let mut s = solver();
        s.apply_profile(&with_method(ActiveProfile::default(), method));
        s.load_model(&three_senses_lp());
        let duals = s.solve(None).expect("should solve").dual.to_vec();
        for (row, &dual) in duals.iter().enumerate() {
            let up = objective_with_row_moved(&mut s, row, FINITE_DIFFERENCE_STEP);
            let down = objective_with_row_moved(&mut s, row, -FINITE_DIFFERENCE_STEP);
            let rate = (up - down) / (2.0 * FINITE_DIFFERENCE_STEP);
            assert_method_close(dual, rate, &format!("{method}: dual of row {row}"));
        }
        for (row, (&dual, expected)) in duals.iter().zip([-2.0, -1.0, 1.0]).enumerate() {
            assert_method_close(dual, expected, &format!("{method}: dual of row {row}"));
        }
    }
}

#[test]
fn every_lp_method_tells_infeasible_from_unbounded() {
    // The row-based status tests above, by every method, with presolve on: a presolve that
    // cannot tell the two apart is retried without it.
    for method in OFFERED_LP_METHODS {
        let profile = with_method(ActiveProfile::default(), method);
        let mut s = solver();
        s.apply_profile(&profile);
        s.load_model(&model(
            &[1.0, 1.0],
            &[(0.0, 100.0); 2],
            &[(&[1.0, 1.0], 10.0, INF), (&[1.0, 1.0], -INF, 5.0)],
        ));
        assert!(
            matches!(s.solve(None), Err(SolverError::Infeasible)),
            "{method}: contradictory rows"
        );
        s.load_model(&model(
            &[-1.0, -1.0],
            &[(0.0, INF); 2],
            &[(&[1.0, -1.0], -INF, 1.0)],
        ));
        assert!(
            matches!(s.solve(None), Err(SolverError::Unbounded)),
            "{method}: unbounded objective"
        );
    }
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: iteration counts are reported as zero"
)]
fn the_iterations_of_every_lp_method_are_measured() {
    // Without crossover CPLEX's simplex count is 0: only the barrier iterations count the work.
    for method in OFFERED_LP_METHODS {
        let mut s = solver();
        s.apply_profile(&with_method(simplex_only(), method));
        s.load_model(&mid_size_lp());
        let iterations = s.solve(None).expect("should solve").iterations;
        assert!(iterations > 0, "{method}: a 30 x 20 LP needs iterations");
        assert_eq!(s.statistics().total_iterations, iterations, "{method}");
    }
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: get_basis returns the slack basis"
)]
fn only_a_basic_solution_has_a_basis() {
    // Presolve off, so the solve runs the method itself. The optimal basis of
    // `three_senses_lp` has its three columns basic; without crossover there is no basis, and
    // `get_basis` writes the slack basis.
    for method in OFFERED_LP_METHODS {
        let mut s = solver();
        s.apply_profile(&with_method(simplex_only(), method));
        s.load_model(&three_senses_lp());
        s.solve(None).expect("should solve");
        let mut basis = Basis::new(0, 0);
        s.get_basis(&mut basis);
        if method == LpMethod::BarrierWithoutCrossover {
            assert_eq!(basis.col_status, vec![BasisStatus::Lower; 3], "{method}");
            assert_eq!(basis.row_status, vec![BasisStatus::Basic; 3], "{method}");
        } else {
            assert_eq!(basis.col_status, vec![BasisStatus::Basic; 3], "{method}");
        }
    }
}

#[test]
fn a_basis_is_offered_to_a_simplex_start_only() {
    let mut source = solver();
    source.load_model(&three_senses_lp());
    source.solve(None).expect("should solve");
    let mut basis = Basis::new(0, 0);
    source.get_basis(&mut basis);

    for method in OFFERED_LP_METHODS {
        let mut s = solver();
        s.apply_profile(&with_method(ActiveProfile::default(), method));
        s.load_model(&three_senses_lp());
        let objective = s.solve(Some(&basis)).expect("should solve").objective;
        assert_method_close(objective, 5.0, &format!("{method}"));
        let offered = u64::from(!is_barrier(method));
        assert_eq!(s.statistics().basis_offered, offered, "{method}");
    }
}

#[test]
#[cfg_attr(
    feature = "highs",
    ignore = "pre-existing HiGHS backend defect: a basis passed to solve is ignored"
)]
fn every_lp_method_rejects_a_basis_of_the_wrong_size() {
    for method in OFFERED_LP_METHODS {
        let mut s = solver();
        s.apply_profile(&with_method(ActiveProfile::default(), method));
        s.load_model(&three_senses_lp());
        assert!(
            matches!(
                s.solve(Some(&Basis::new(3, 4))),
                Err(SolverError::BasisRowCountMismatch {
                    expected: 3,
                    got: 4
                })
            ),
            "{method}"
        );
        assert_eq!(s.statistics().basis_consistency_failures, 1, "{method}");
    }
}
