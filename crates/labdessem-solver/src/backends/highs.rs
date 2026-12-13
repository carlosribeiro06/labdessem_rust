//! `HiGHS` solver backend via the `highs` crate.

use std::time::Instant;

use fnv::{FnvBuildHasher, FnvHashMap};
use highs::{Col, HighsModelStatus, RowProblem, Sense};

use super::row_storage::RowStorage;
use crate::{
    Basis, BasisStatus, HighsProfile, LpTemplate, RowBatch, SolutionView, SolverError,
    SolverInterface, SolverStatistics, UnsupportedRowKind, VariableDomain, highs_ffi,
};

/// The `HiGHS` row a row's bounds map to, with its right-hand side.
#[derive(Debug, Clone, Copy, PartialEq)]
enum RowSense {
    Equal(f64),
    LessEqual(f64),
    GreaterEqual(f64),
}

/// Maps row `row`'s bounds to a single `HiGHS` row.
///
/// A range row would need two constraints and a free row none, either of which breaks the
/// one-to-one addressing of rows and duals (ADR-012), so both are rejected.
fn classify_row(row: usize, lower: f64, upper: f64) -> Result<RowSense, SolverError> {
    let has_lower = lower > f64::NEG_INFINITY;
    let has_upper = upper < f64::INFINITY;
    if (upper - lower).abs() < 1e-10 {
        Ok(RowSense::Equal(lower))
    } else if has_lower && has_upper {
        Err(SolverError::UnsupportedRow {
            row,
            kind: UnsupportedRowKind::Range,
        })
    } else if has_upper {
        Ok(RowSense::LessEqual(upper))
    } else if has_lower {
        Ok(RowSense::GreaterEqual(lower))
    } else {
        Err(SolverError::UnsupportedRow {
            row,
            kind: UnsupportedRowKind::Free,
        })
    }
}

/// The error for a `HiGHS` model status that the backend does not map to a typed variant.
fn unexpected_status(name: &str) -> SolverError {
    SolverError::InternalError {
        message: format!("An unexpected error occurred while running the optimizer: {name}."),
        error_code: None,
    }
}

/// `HiGHS` solver implementation via the `highs` crate.
///
/// Maintains internal buffers for zero-copy solution access through `SolutionView`.
///
/// # Cost model
///
/// This backend keeps no resident `HiGHS` model: the `highs` crate consumes the model when it
/// solves, so the `HiGHS` problem is rebuilt on every solve from a copy of the LP that the backend
/// owns. It makes no warm-start claim and its patch methods are not patches of a resident model.
///
/// - `load_model` writes the LP into the backend's copy (bounds, objective, column domains and a
///   row-wise copy of the matrix) and `add_rows` appends rows to it.
/// - `set_row_bounds`, `set_col_bounds` and `add_rows` change that copy and take effect in the
///   next `solve`; they do not patch a resident model.
/// - A basis passed to `solve` is not used: the basis is ignored. `get_basis` returns a
///   placeholder (every column `Lower`, every row `Basic`), not the basis of the last solve.
/// - Duals follow the `SolverInterface` convention (ADR-002, see `SolutionView::dual`): `solve`
///   negates the `HiGHS` dual of every `>=` row, which the backend hands to `HiGHS` as
///   `-expr <= -rhs`. A model with a binary column is solved as a MILP and publishes zero duals.
/// - A range row (two finite, different bounds) or a free row (no finite bound) is rejected with
///   [`SolverError::UnsupportedRow`] by `load_model` and `add_rows`, and by `solve` when
///   `set_row_bounds` turned a row into one.
pub struct HighsSolver {
    /// Column handles of the `HiGHS` problem being built (rebuilt on every solve)
    columns: Vec<Col>,

    /// Aligned with the rows: a `>=` row is handed to `HiGHS` as `-expr <= -rhs`, so the
    /// `HiGHS` dual of that row has the opposite sign and is negated on extraction
    row_dual_negated: Vec<bool>,

    /// Column indices in the order the published objective is summed (set by `load_model`)
    objective_order: Vec<usize>,

    /// Current column count
    num_cols: usize,

    /// Current row count
    num_rows: usize,

    /// Loaded template (cached for constraint iteration)
    template_cache: Option<LpTemplateCache>,

    /// Row-wise copy of the cached matrix (kept outside the cache so its capacity survives loads)
    rows: RowStorage,

    /// Internal primal buffer (length: `num_cols`)
    primal_buffer: Vec<f64>,

    /// Internal dual buffer (length: `num_rows`)
    dual_buffer: Vec<f64>,

    /// Internal reduced cost buffer (length: `num_cols`)
    reduced_cost_buffer: Vec<f64>,

    /// Last objective value
    last_objective: f64,

    /// Last iteration count
    last_iterations: u64,

    /// Last solve time
    last_solve_time: f64,

    /// Accumulated statistics
    statistics: SolverStatistics,

    /// Current profile
    profile: HighsProfile,
}

/// Cached template data for building constraints.
struct LpTemplateCache {
    row_lower: Vec<f64>,
    row_upper: Vec<f64>,
    col_lower: Vec<f64>,
    col_upper: Vec<f64>,
    objective: Vec<f64>,
    col_domains: Vec<VariableDomain>,
    num_cols: usize,
    num_rows: usize,
}

impl HighsSolver {
    /// Creates a new `HiGHS` solver with default profile.
    ///
    /// # Errors
    ///
    /// Returns an error if solver initialization fails (unlikely).
    pub fn new() -> Result<Self, SolverError> {
        Ok(Self {
            columns: Vec::new(),
            row_dual_negated: Vec::new(),
            objective_order: Vec::new(),
            num_cols: 0,
            num_rows: 0,
            template_cache: None,
            rows: RowStorage::default(),
            primal_buffer: Vec::new(),
            dual_buffer: Vec::new(),
            reduced_cost_buffer: Vec::new(),
            last_objective: 0.0,
            last_iterations: 0,
            last_solve_time: 0.0,
            statistics: SolverStatistics::default(),
            profile: HighsProfile::default(),
        })
    }

    /// Builds the `HiGHS` problem from the cached template and solves it.
    ///
    /// The problem reaches `HiGHS` in the form that produced the golden captures, because these
    /// details change result bits (`performance.md` section 5):
    /// - the objective of a column is `0.0 + c`, so a `-0.0` becomes `0.0`;
    /// - the terms of a row on the same column are summed in storage order, starting at `0.0`;
    /// - the upper bound of a `<=` or `==` row with right-hand side `u` is `-(0.0 - u)`, so a zero
    ///   is `-0.0`;
    /// - a `>=` row with right-hand side `l` is `-expr <= -l`, with coefficients `0.0 - m`;
    /// - the published objective is summed in `objective_order`.
    fn build_and_solve(&mut self, use_binary: bool) -> Result<(), SolverError> {
        let cache = self
            .template_cache
            .as_ref()
            .ok_or_else(|| SolverError::InternalError {
                message: "no model loaded".to_string(),
                error_code: None,
            })?;

        // 0 is left unset so HiGHS keeps its automatic default.
        let threads = match self.profile.threads {
            0 => None,
            count => Some(
                i32::try_from(count).map_err(|_| SolverError::InternalError {
                    message: format!("threads {count} does not fit the HiGHS int option"),
                    error_code: None,
                })?,
            ),
        };

        let start = Instant::now();

        let mut problem = RowProblem::new();
        self.columns.clear();
        for col in 0..cache.num_cols {
            let is_binary = use_binary && cache.col_domains[col] == VariableDomain::Binary;
            let (lower, upper) = if is_binary {
                (0.0, 1.0)
            } else {
                (cache.col_lower[col], cache.col_upper[col])
            };
            self.columns.push(problem.add_column_with_integrality(
                0.0 + cache.objective[col],
                lower..upper,
                is_binary,
            ));
        }

        // Build rows from the row-wise copy of the matrix
        self.row_dual_negated.clear();
        for row in 0..cache.num_rows {
            let sense = classify_row(row, cache.row_lower[row], cache.row_upper[row])?;
            let negate = matches!(sense, RowSense::GreaterEqual(_));

            let (cols, vals) = self.rows.row(row);
            let columns = &self.columns;
            let mut next = 0;
            let terms = std::iter::from_fn(|| {
                let col = *cols.get(next)?;
                let mut sum = 0.0 + vals[next];
                next += 1;
                while cols.get(next) == Some(&col) {
                    sum += vals[next];
                    next += 1;
                }
                Some((columns[col], if negate { 0.0 - sum } else { sum }))
            });

            match sense {
                RowSense::Equal(rhs) => {
                    let value = -(0.0 - rhs);
                    problem.add_row(value..=value, terms);
                }
                RowSense::LessEqual(rhs) => problem.add_row(..=-(0.0 - rhs), terms),
                RowSense::GreaterEqual(rhs) => problem.add_row(..=-rhs, terms),
            }
            self.row_dual_negated.push(negate);
        }

        let mut model = problem.optimise(Sense::Minimise);
        if let Some(threads) = threads {
            model.set_option("threads", threads);
        }
        let solved = model.solve();

        // The LP duals go straight into `dual_buffer`; a MILP publishes none.
        let row_dual = (!use_binary).then_some(self.dual_buffer.as_mut_slice());
        let outcome = match solved.status() {
            HighsModelStatus::Infeasible | HighsModelStatus::UnboundedOrInfeasible => {
                Err(SolverError::Infeasible)
            }
            HighsModelStatus::Unbounded => Err(SolverError::Unbounded),
            HighsModelStatus::NotSet => Err(unexpected_status("NotSet")),
            HighsModelStatus::LoadError => Err(unexpected_status("LoadError")),
            HighsModelStatus::ModelError => Err(unexpected_status("ModelError")),
            HighsModelStatus::PresolveError => Err(unexpected_status("PresolveError")),
            HighsModelStatus::SolveError => Err(unexpected_status("SolveError")),
            HighsModelStatus::PostsolveError => Err(unexpected_status("PostsolveError")),
            HighsModelStatus::ModelEmpty => Err(unexpected_status("ModelEmpty")),
            HighsModelStatus::ReachedTimeLimit
            | HighsModelStatus::ReachedSolutionLimit
            | HighsModelStatus::ReachedInterrupt
            | HighsModelStatus::ReachedIterationLimit
            | HighsModelStatus::ReachedMemoryLimit
            | HighsModelStatus::Optimal
            | HighsModelStatus::ObjectiveBound
            | HighsModelStatus::ObjectiveTarget => {
                match highs_ffi::primal_solution_feasible(&solved) {
                    Ok(true) => {
                        highs_ffi::read_solution(&solved, &mut self.primal_buffer, row_dual)
                    }
                    Ok(false) => Err(unexpected_status("NoSolutionFound")),
                    Err(error) => Err(error),
                }
            }
            _ => Err(unexpected_status("Unknown")),
        };

        let elapsed = start.elapsed().as_secs_f64();
        self.last_solve_time = elapsed;
        self.statistics.total_solve_time_seconds += elapsed;

        outcome.inspect_err(|_| self.statistics.failure_count += 1)?;

        debug_assert_eq!(self.objective_order.len(), cache.num_cols);
        self.last_objective = 0.0
            + self
                .objective_order
                .iter()
                .map(|&col| (0.0 + cache.objective[col]) * self.primal_buffer[col])
                .sum::<f64>();

        if use_binary {
            self.dual_buffer.fill(0.0);
        } else {
            for (slot, &negated) in self.dual_buffer.iter_mut().zip(&self.row_dual_negated) {
                if negated {
                    *slot = -*slot;
                }
            }
        }

        // The backend does not read reduced costs or iterations from HiGHS: zeros.
        self.reduced_cost_buffer.fill(0.0);
        self.last_iterations = 0;
        self.statistics.success_count += 1;
        self.statistics.first_try_successes += 1;

        Ok(())
    }
}

impl SolverInterface for HighsSolver {
    type Profile = HighsProfile;

    fn apply_profile(&mut self, profile: &Self::Profile) {
        self.profile = *profile;
        // Only `threads` reaches HiGHS (in `build_and_solve`, when non-zero). The
        // other fields are stored but not applied: forwarding them would change
        // results, and some do not match HiGHS's options (`presolve` is a string
        // option in HiGHS, and its `simplex_scale_strategy` codes differ from the
        // ones documented on `HighsProfile`).
    }

    fn load_model(&mut self, template: LpTemplate) -> Result<(), SolverError> {
        template.validate().map_err(SolverError::InvalidTemplate)?;
        for (row, (&lower, &upper)) in template
            .row_lower
            .iter()
            .zip(&template.row_upper)
            .enumerate()
        {
            classify_row(row, lower, upper)?;
        }

        let LpTemplate {
            num_cols,
            num_rows,
            col_starts,
            row_indices,
            values,
            col_lower,
            col_upper,
            objective,
            row_lower,
            row_upper,
            col_domains,
            ..
        } = template;

        self.num_cols = num_cols;
        self.num_rows = num_rows;

        // The order depends only on `num_cols`: the iteration order of an `FnvHashMap` created
        // with that capacity and given the keys `0..num_cols` in order. It is part of the result
        // contract (`performance.md` section 5), so it is not replaced by column order.
        if self.objective_order.len() != num_cols {
            let mut keys: FnvHashMap<usize, ()> =
                FnvHashMap::with_capacity_and_hasher(num_cols, FnvBuildHasher::default());
            for col in 0..num_cols {
                keys.insert(col, ());
            }
            self.objective_order.clear();
            self.objective_order.extend(keys.keys().copied());
        }

        self.rows
            .load_from_csc(num_rows, &col_starts, &row_indices, &values);
        self.template_cache = Some(LpTemplateCache {
            row_lower,
            row_upper,
            col_lower,
            col_upper,
            objective,
            col_domains,
            num_cols,
            num_rows,
        });

        // Resize buffers
        self.primal_buffer.resize(self.num_cols, 0.0);
        self.dual_buffer.resize(self.num_rows, 0.0);
        self.reduced_cost_buffer.resize(self.num_cols, 0.0);
        Ok(())
    }

    fn add_rows(&mut self, rows: &RowBatch) -> Result<(), SolverError> {
        rows.validate(self.num_cols)
            .map_err(SolverError::InvalidRowBatch)?;
        let cache = self
            .template_cache
            .as_mut()
            .ok_or_else(|| SolverError::InternalError {
                message: "no model loaded".to_string(),
                error_code: None,
            })?;
        for (i, (&lower, &upper)) in rows.row_lower.iter().zip(&rows.row_upper).enumerate() {
            classify_row(cache.num_rows + i, lower, upper)?;
        }

        cache.row_lower.extend_from_slice(&rows.row_lower);
        cache.row_upper.extend_from_slice(&rows.row_upper);
        for bounds in rows.row_starts.windows(2) {
            let terms = bounds[0] as usize..bounds[1] as usize;
            self.rows
                .append_row(&rows.col_indices[terms.clone()], &rows.values[terms]);
        }
        cache.num_rows += rows.num_rows;

        self.num_rows += rows.num_rows;
        self.dual_buffer.resize(self.num_rows, 0.0);
        Ok(())
    }

    fn set_row_bounds(&mut self, indices: &[usize], lower: &[f64], upper: &[f64]) {
        assert_eq!(indices.len(), lower.len());
        assert_eq!(indices.len(), upper.len());

        if let Some(cache) = &mut self.template_cache {
            for (i, &idx) in indices.iter().enumerate() {
                assert!(idx < cache.num_rows, "row index out of range");
                cache.row_lower[idx] = lower[i];
                cache.row_upper[idx] = upper[i];
            }
        }
    }

    fn set_col_bounds(&mut self, indices: &[usize], lower: &[f64], upper: &[f64]) {
        assert_eq!(indices.len(), lower.len());
        assert_eq!(indices.len(), upper.len());

        if let Some(cache) = &mut self.template_cache {
            for (i, &idx) in indices.iter().enumerate() {
                assert!(idx < cache.num_cols, "column index out of range");
                cache.col_lower[idx] = lower[i];
                cache.col_upper[idx] = upper[i];
            }
        }
    }

    /// Rebuilds the `HiGHS` problem from the backend's copy of the LP and solves it.
    ///
    /// `basis` is not used: the basis is ignored. A `Some` still counts in
    /// [`SolverStatistics::basis_offered`].
    fn solve(&mut self, basis: Option<&Basis>) -> Result<SolutionView<'_>, SolverError> {
        self.statistics.solve_count += 1;

        if basis.is_some() {
            self.statistics.basis_offered += 1;
        }

        // Check if any variables are binary
        let has_binary = self
            .template_cache
            .as_ref()
            .is_some_and(|c| c.col_domains.contains(&VariableDomain::Binary));

        self.build_and_solve(has_binary)?;

        Ok(SolutionView {
            objective: self.last_objective,
            primal: &self.primal_buffer,
            dual: &self.dual_buffer,
            reduced_costs: &self.reduced_cost_buffer,
            iterations: self.last_iterations,
            solve_time_seconds: self.last_solve_time,
        })
    }

    fn get_basis(&mut self, out: &mut Basis) {
        out.resize(self.num_cols, self.num_rows);

        // The backend keeps no resident model to read a basis from
        // Fill with Lower status as placeholder
        out.col_status.fill(BasisStatus::Lower);
        out.row_status.fill(BasisStatus::Basic);
    }

    fn statistics(&self) -> SolverStatistics {
        self.statistics.clone()
    }

    fn name(&self) -> &'static str {
        "HiGHS"
    }

    fn solver_name_version(&self) -> String {
        // The `highs` crate does not expose the HiGHS version
        "HiGHS (via highs crate)".to_string()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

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

    fn two_var_lp() -> LpTemplate {
        // min x + 2y s.t. x + y >= 1, x,y >= 0, x,y <= 10
        // Optimal: x=1, y=0, obj=1
        LpTemplate {
            num_cols: 2,
            num_rows: 1,
            num_nz: 2,
            col_starts: vec![0, 1, 2],
            row_indices: vec![0, 0],
            values: vec![1.0, 1.0],
            col_lower: vec![0.0, 0.0],
            col_upper: vec![10.0, 10.0],
            objective: vec![1.0, 2.0],
            row_lower: vec![1.0],
            row_upper: vec![f64::INFINITY],
            col_domains: vec![VariableDomain::Continuous; 2],
        }
    }

    /// Half-width of the rhs shift of the finite difference.
    const DUAL_FD_STEP: f64 = 0.5;

    /// The objective is piecewise linear in the rhs, so the central difference over a step
    /// that crosses no breakpoint is exact up to solver tolerance: HiGHS's default primal and
    /// dual feasibility tolerance (1e-7) divided by `2 * DUAL_FD_STEP`, with margin.
    const DUAL_FD_TOLERANCE: f64 = 1e-6;

    /// Solves the loaded model with row 0 bounded by `bounds_at(rhs)` and returns the objective.
    fn objective_at(solver: &mut HighsSolver, bounds_at: fn(f64) -> (f64, f64), rhs: f64) -> f64 {
        let (lower, upper) = bounds_at(rhs);
        solver.set_row_bounds(&[0], &[lower], &[upper]);
        solver.solve(None).expect("should solve").objective
    }

    /// Checks that `dual[0]` is `expected` and the central finite difference of the objective
    /// with respect to the declared rhs of row 0.
    fn assert_row_dual_matches_finite_difference(
        template: LpTemplate,
        bounds_at: fn(f64) -> (f64, f64),
        rhs: f64,
        expected: f64,
    ) {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(template).expect("valid template");
        let dual = solver.solve(None).expect("should solve").dual[0];

        let upper = objective_at(&mut solver, bounds_at, rhs + DUAL_FD_STEP);
        let lower = objective_at(&mut solver, bounds_at, rhs - DUAL_FD_STEP);
        let finite_difference = (upper - lower) / (2.0 * DUAL_FD_STEP);

        assert!(
            (finite_difference - expected).abs() < DUAL_FD_TOLERANCE,
            "fixture is wrong: finite difference {finite_difference}, expected {expected}"
        );
        assert!(
            (dual - finite_difference).abs() < DUAL_FD_TOLERANCE,
            "dual {dual} differs from the finite difference {finite_difference}"
        );
    }

    #[test]
    fn ge_row_dual_matches_finite_difference() {
        // min x + 2y s.t. x + y >= 1: d(objective)/d(rhs) = 1
        assert_row_dual_matches_finite_difference(
            two_var_lp(),
            |rhs| (rhs, f64::INFINITY),
            1.0,
            1.0,
        );
    }

    #[test]
    fn le_row_dual_matches_finite_difference() {
        // min -x s.t. x <= 3: d(objective)/d(rhs) = -1
        let template = LpTemplate {
            num_cols: 1,
            num_rows: 1,
            num_nz: 1,
            col_starts: vec![0, 1],
            row_indices: vec![0],
            values: vec![1.0],
            col_lower: vec![0.0],
            col_upper: vec![10.0],
            objective: vec![-1.0],
            row_lower: vec![f64::NEG_INFINITY],
            row_upper: vec![3.0],
            col_domains: vec![VariableDomain::Continuous],
        };
        assert_row_dual_matches_finite_difference(
            template,
            |rhs| (f64::NEG_INFINITY, rhs),
            3.0,
            -1.0,
        );
    }

    #[test]
    fn eq_row_dual_matches_finite_difference() {
        // min x + 2y s.t. x + y == 2: d(objective)/d(rhs) = 1
        let template = LpTemplate {
            row_lower: vec![2.0],
            row_upper: vec![2.0],
            ..two_var_lp()
        };
        assert_row_dual_matches_finite_difference(template, |rhs| (rhs, rhs), 2.0, 1.0);
    }

    #[test]
    fn read_solution_rejects_short_buffer() {
        const SENTINEL: f64 = 7.0;

        // min x + 2y s.t. x + y >= 1: two columns, one row
        let mut problem = RowProblem::new();
        let x = problem.add_column(1.0, 0.0..10.0);
        let y = problem.add_column(2.0, 0.0..10.0);
        problem.add_row(1.0.., [(x, 1.0), (y, 1.0)]);
        let solved = problem.optimise(Sense::Minimise).solve();

        let mut short_primal = [SENTINEL; 1];
        let mut row_dual = [SENTINEL; 1];
        let error =
            crate::highs_ffi::read_solution(&solved, &mut short_primal, Some(&mut row_dual))
                .expect_err("a primal buffer shorter than the column count must be rejected");
        assert!(
            matches!(&error, SolverError::InternalError { message, .. } if message.contains("Highs_getSolution")),
            "expected InternalError naming Highs_getSolution, got {error:?}"
        );
        assert_eq!(
            short_primal, [SENTINEL; 1],
            "the short buffer must stay untouched"
        );
        assert_eq!(
            row_dual, [SENTINEL; 1],
            "no buffer is written when one is rejected"
        );

        let mut primal = [SENTINEL; 2];
        let mut long_row_dual = [SENTINEL; 2];
        crate::highs_ffi::read_solution(&solved, &mut primal, Some(&mut long_row_dual))
            .expect_err("a row dual buffer longer than the row count must be rejected");
        assert_eq!(primal, [SENTINEL; 2]);

        let mut row_dual = [SENTINEL; 1];
        crate::highs_ffi::read_solution(&solved, &mut primal, Some(&mut row_dual))
            .expect("buffers of the model size are read");
        // Optimal vertex x = 1, y = 0 with dual 1: exact up to HiGHS's feasibility tolerance (1e-7).
        for (got, expected) in [(primal[0], 1.0), (primal[1], 0.0), (row_dual[0], 1.0)] {
            assert!(
                (got - expected).abs() < 1e-6,
                "got {got}, expected {expected}"
            );
        }
    }

    #[test]
    fn highs_solver_new() {
        let solver = HighsSolver::new().expect("should create solver");
        assert_eq!(solver.name(), "HiGHS");
    }

    #[test]
    fn highs_solver_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<HighsSolver>();
    }

    #[test]
    fn highs_solver_load_simple_model() {
        let mut solver = HighsSolver::new().unwrap();
        let template = simple_bounded_lp();
        solver.load_model(template).expect("valid template");
        assert_eq!(solver.num_cols, 1);
        assert_eq!(solver.num_rows, 0);
    }

    #[test]
    fn load_model_rejects_invalid_template_and_keeps_previous_model() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(simple_bounded_lp())
            .expect("valid template");
        let objective_before = solver.solve(None).expect("should solve").objective;

        let invalid = LpTemplate {
            col_starts: vec![0],
            ..two_var_lp()
        };
        let message = invalid.validate().expect_err("fixture must be invalid");
        let error = solver
            .load_model(invalid)
            .expect_err("invalid template must be rejected");
        assert!(
            matches!(&error, SolverError::InvalidTemplate(got) if *got == message),
            "expected InvalidTemplate({message:?}), got {error:?}"
        );

        assert_eq!(solver.num_cols, 1);
        assert_eq!(solver.num_rows, 0);
        let objective_after = solver.solve(None).expect("should solve").objective;
        assert_eq!(objective_after.to_bits(), objective_before.to_bits());
    }

    #[test]
    fn add_rows_rejects_invalid_batch_and_keeps_model() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        let before = solver.solve(None).expect("should solve").to_owned();

        let invalid = RowBatch {
            num_rows: 1,
            row_starts: vec![0, 1],
            col_indices: vec![2],
            values: vec![1.0],
            row_lower: vec![5.0],
            row_upper: vec![f64::INFINITY],
        };
        let message = invalid.validate(2).expect_err("fixture must be invalid");
        let error = solver
            .add_rows(&invalid)
            .expect_err("invalid batch must be rejected");
        assert!(
            matches!(&error, SolverError::InvalidRowBatch(got) if *got == message),
            "expected InvalidRowBatch({message:?}), got {error:?}"
        );

        let after = solver.solve(None).expect("should solve");
        assert_eq!(after.dual.len(), before.dual.len());
        assert_eq!(after.objective.to_bits(), before.objective.to_bits());
    }

    /// `x + y >= 1` (row 0) and a second row `x + y` with the given bounds (row 1).
    fn two_row_lp(row1_lower: f64, row1_upper: f64) -> LpTemplate {
        LpTemplate {
            num_rows: 2,
            num_nz: 4,
            col_starts: vec![0, 2, 4],
            row_indices: vec![0, 1, 0, 1],
            values: vec![1.0; 4],
            row_lower: vec![1.0, row1_lower],
            row_upper: vec![f64::INFINITY, row1_upper],
            ..two_var_lp()
        }
    }

    #[test]
    fn load_model_rejects_range_and_free_rows() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        let objective_before = solver.solve(None).expect("should solve").objective;

        for (lower, upper, expected) in [
            (1.0, 2.0, UnsupportedRowKind::Range),
            (f64::NEG_INFINITY, f64::INFINITY, UnsupportedRowKind::Free),
        ] {
            let error = solver
                .load_model(two_row_lp(lower, upper))
                .expect_err("unsupported row must be rejected");
            assert!(
                matches!(&error, SolverError::UnsupportedRow { row: 1, kind } if *kind == expected),
                "expected UnsupportedRow {{ row: 1, kind: {expected:?} }}, got {error:?}"
            );

            assert_eq!(solver.num_rows, 1);
            let objective_after = solver.solve(None).expect("should solve").objective;
            assert_eq!(objective_after.to_bits(), objective_before.to_bits());
        }
    }

    #[test]
    fn add_rows_rejects_range_row() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        let before = solver.solve(None).expect("should solve").to_owned();

        let batch = RowBatch {
            num_rows: 2,
            row_starts: vec![0, 1, 2],
            col_indices: vec![0, 1],
            values: vec![1.0, 1.0],
            row_lower: vec![f64::NEG_INFINITY, 1.0],
            row_upper: vec![5.0, 2.0],
        };
        batch.validate(2).expect("fixture is valid");
        let error = solver
            .add_rows(&batch)
            .expect_err("range row must be rejected");
        assert!(
            matches!(
                &error,
                SolverError::UnsupportedRow {
                    row: 2,
                    kind: UnsupportedRowKind::Range
                }
            ),
            "expected UnsupportedRow {{ row: 2, kind: Range }}, got {error:?}"
        );

        assert_eq!(solver.num_rows, 1);
        let after = solver.solve(None).expect("should solve");
        assert_eq!(after.dual.len(), before.dual.len());
        assert_eq!(after.objective.to_bits(), before.objective.to_bits());
    }

    #[test]
    fn solve_rejects_range_row_created_by_set_row_bounds() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(two_row_lp(f64::NEG_INFINITY, 3.0))
            .expect("valid template");

        solver.set_row_bounds(&[1], &[1.0], &[2.0]);
        let error = solver.solve(None).expect_err("range row must be rejected");
        assert!(
            matches!(
                &error,
                SolverError::UnsupportedRow {
                    row: 1,
                    kind: UnsupportedRowKind::Range
                }
            ),
            "expected UnsupportedRow {{ row: 1, kind: Range }}, got {error:?}"
        );
        let stats = solver.statistics();
        assert_eq!(stats.success_count, 0);
        assert_eq!(stats.failure_count, 0);

        solver.set_row_bounds(&[1], &[f64::NEG_INFINITY], &[3.0]);
        solver.solve(None).expect("restored row solves");
    }

    #[test]
    fn classify_row_keeps_equality_tolerance() {
        assert!(matches!(
            classify_row(0, 1.0, 1.0 + 5e-11),
            Ok(RowSense::Equal(rhs)) if rhs.to_bits() == 1.0_f64.to_bits()
        ));
        assert!(matches!(
            classify_row(4, 1.0, 1.0 + 2e-10),
            Err(SolverError::UnsupportedRow {
                row: 4,
                kind: UnsupportedRowKind::Range
            })
        ));
    }

    #[test]
    fn classify_row_maps_each_bound_pattern() {
        const INF: f64 = f64::INFINITY;
        assert_eq!(classify_row(0, 2.0, 2.0).ok(), Some(RowSense::Equal(2.0)));
        assert_eq!(
            classify_row(0, -INF, 3.0).ok(),
            Some(RowSense::LessEqual(3.0))
        );
        assert_eq!(
            classify_row(0, 1.0, INF).ok(),
            Some(RowSense::GreaterEqual(1.0))
        );
        for (lower, upper) in [(-INF, INF), (f64::NAN, f64::NAN)] {
            assert!(matches!(
                classify_row(5, lower, upper),
                Err(SolverError::UnsupportedRow {
                    row: 5,
                    kind: UnsupportedRowKind::Free
                })
            ));
        }
    }

    #[test]
    fn add_rows_without_model_returns_internal_error() {
        let mut solver = HighsSolver::new().unwrap();
        let batch = RowBatch {
            num_rows: 1,
            row_starts: vec![0, 0],
            col_indices: vec![],
            values: vec![],
            row_lower: vec![0.0],
            row_upper: vec![1.0],
        };
        batch.validate(0).expect("fixture is valid for 0 columns");

        let error = solver.add_rows(&batch).expect_err("no model is loaded");
        assert!(
            matches!(
                &error,
                SolverError::InternalError { message, error_code: None } if message == "no model loaded"
            ),
            "expected InternalError(no model loaded), got {error:?}"
        );
        assert_eq!(solver.num_rows, 0);
        assert_eq!(solver.dual_buffer.len(), 0);
        assert!(solver.template_cache.is_none());
    }

    #[test]
    fn solve_simple_lp() {
        let mut solver = HighsSolver::new().unwrap();
        let template = simple_bounded_lp();
        solver.load_model(template).expect("valid template");

        let sol = solver.solve(None).expect("should solve");

        assert!(
            (sol.objective - 1.0).abs() < 1e-6,
            "objective should be 1.0"
        );
        assert!(
            (sol.primal[0] - 1.0).abs() < 1e-6,
            "x should be at lower bound 1.0"
        );
    }

    #[test]
    fn solve_two_var_lp() {
        let mut solver = HighsSolver::new().unwrap();
        let template = two_var_lp();
        solver.load_model(template).expect("valid template");

        let sol = solver.solve(None).expect("should solve");

        assert!(
            (sol.objective - 1.0).abs() < 1e-6,
            "objective should be 1.0, got {}",
            sol.objective
        );
        assert!(sol.primal[0] >= 0.99, "x should be ~1.0");
    }

    #[test]
    fn solve_tracks_statistics() {
        let mut solver = HighsSolver::new().unwrap();
        let template = simple_bounded_lp();
        solver.load_model(template).expect("valid template");

        let _ = solver.solve(None).unwrap();
        let stats = solver.statistics();

        assert_eq!(stats.solve_count, 1);
        assert_eq!(stats.success_count, 1);
        assert!(stats.total_solve_time_seconds > 0.0);
    }

    #[test]
    fn solver_name_version() {
        let solver = HighsSolver::new().unwrap();
        assert!(solver.solver_name_version().contains("HiGHS"));
    }

    #[test]
    fn get_basis_returns_valid_sizes() {
        let mut solver = HighsSolver::new().unwrap();
        let template = two_var_lp();
        solver.load_model(template).expect("valid template");
        let _ = solver.solve(None).unwrap();

        let mut basis = Basis::new(0, 0);
        solver.get_basis(&mut basis);

        assert_eq!(basis.col_status.len(), 2);
        assert_eq!(basis.row_status.len(), 1);
    }
}
