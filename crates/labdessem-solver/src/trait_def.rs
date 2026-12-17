//! Solver interface trait definition.

use crate::{Basis, LpTemplate, RowBatch, SolutionView, SolverError, SolverStatistics};

/// Backend-agnostic interface for LP/MILP solvers.
///
/// Resolved via generic type parameter (monomorphization), not `dyn`,
/// for zero virtual dispatch overhead on the hot path.
///
/// Requires `Send` but not `Sync`: C solver handles maintain mutable
/// internal state that is not thread-safe.
///
/// A backend that does not keep the model resident documents that on its type and does not
/// claim warm start or patch semantics.
pub trait SolverInterface: Send {
    /// Backend-specific profile type for solver configuration.
    type Profile: Copy + PartialEq + Default + Send;

    /// Apply all profile options to the solver.
    ///
    /// Call before `load_model()` or when changing solver parameters.
    fn apply_profile(&mut self, profile: &Self::Profile);

    /// Load a pre-assembled LP, replacing any previous model.
    ///
    /// The template is consumed. After load, the solver is ready for `solve()`.
    ///
    /// The next `solve` after `load_model` starts cold: the backend carries no basis,
    /// factorization, solution or hot-start data of the previous model into it, and only a basis
    /// passed to `solve` warms it. Stages derived from duals (LP-CALC-CMO, ADR-015) rely on this.
    ///
    /// # Errors
    ///
    /// Returns `SolverError::InvalidTemplate` if the template fails `LpTemplate::validate`, and
    /// `SolverError::UnsupportedRow` if a row is a range or has no usable bound; the model loaded
    /// before the call stays loaded.
    fn load_model(&mut self, template: LpTemplate) -> Result<(), SolverError>;

    /// Add a batch of constraint rows to the current model.
    ///
    /// Used for iterative cut addition without rebuilding the entire model.
    /// The terms of each appended row are ordered by column ascending and, inside one column, in
    /// the order of the batch: the order `load_model` gives the same content.
    ///
    /// A backend that keeps the model resident applies the change to the loaded model; the next
    /// `solve` may start from the state of the previous `solve` of the same loaded model. Changes
    /// made after `load_model` and before its first `solve` leave that solve cold.
    ///
    /// # Errors
    ///
    /// Returns `SolverError::InvalidRowBatch` if the batch fails `RowBatch::validate` for the
    /// current column count, `SolverError::UnsupportedRow` if a row is a range or has no usable
    /// bound, and `SolverError::InternalError` if no model is loaded. In all three cases the model
    /// is unchanged.
    fn add_rows(&mut self, rows: &RowBatch) -> Result<(), SolverError>;

    /// Update row bounds at specified indices.
    ///
    /// A backend that keeps the model resident applies the change to the loaded model; the next
    /// `solve` may start from the state of the previous `solve` of the same loaded model. Changes
    /// made after `load_model` and before its first `solve` leave that solve cold.
    ///
    /// # Errors
    ///
    /// Returns `SolverError::InvalidBoundsPatch` if `lower` or `upper` is not as long as `indices`
    /// or an index is >= the current row count, and `SolverError::InternalError` if no model is
    /// loaded. In both cases the model is unchanged. A backend that keeps the model resident also
    /// returns `SolverError::InternalError` when it fails to apply the patch.
    fn set_row_bounds(
        &mut self,
        indices: &[usize],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), SolverError>;

    /// Update column bounds at specified indices.
    ///
    /// A backend that keeps the model resident applies the change to the loaded model; the next
    /// `solve` may start from the state of the previous `solve` of the same loaded model. Changes
    /// made after `load_model` and before its first `solve` leave that solve cold.
    ///
    /// # Errors
    ///
    /// Returns `SolverError::InvalidBoundsPatch` if `lower` or `upper` is not as long as `indices`
    /// or an index is >= the current column count, and `SolverError::InternalError` if no model is
    /// loaded. In both cases the model is unchanged. A backend that keeps the model resident also
    /// returns `SolverError::InternalError` when it fails to apply the patch.
    fn set_col_bounds(
        &mut self,
        indices: &[usize],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), SolverError>;

    /// Solve the LP, optionally warm-starting from a basis.
    ///
    /// Returns a view borrowing solver-internal buffers. The view is valid
    /// until the next `&mut self` call.
    ///
    /// # Arguments
    ///
    /// * `basis` - Optional warm-start basis. If provided and compatible,
    ///   the solver uses it as a starting point. A backend may ignore the
    ///   basis; one that does says so in its type documentation (for example
    ///   [`HighsSolver`](crate::HighsSolver)).
    ///
    /// # Errors
    ///
    /// Returns `SolverError` on terminal failure conditions:
    /// - `Infeasible`: No feasible solution exists
    /// - `Unbounded`: Objective is unbounded
    /// - `NumericalDifficulty`: The solver ended without being able to prove the result
    /// - `TimeLimitExceeded`: Wall-clock time limit exceeded
    /// - `IterationLimit`: Simplex iteration limit exceeded
    /// - `InternalError`: Unexpected solver error
    fn solve(&mut self, basis: Option<&Basis>) -> Result<SolutionView<'_>, SolverError>;

    /// Extract current basis into caller-owned buffer.
    ///
    /// Resizes `out` if necessary to match current model dimensions.
    /// Call after a successful `solve()` to capture the basis for warm-start.
    ///
    /// The status of a row is the one of the model handed to the solver. A backend that hands a
    /// row over in another form than it was declared says so in its type documentation: with
    /// [`HighsSolver`](crate::HighsSolver), a `>=` row is handed over negated, so `Lower` and
    /// `Upper` appear swapped on it.
    ///
    /// # Errors
    ///
    /// Returns `SolverError` when there is no basis of a solved LP to read, or when the model
    /// changed after the solve, and leaves `out` as it was.
    fn get_basis(&mut self, out: &mut Basis) -> Result<(), SolverError>;

    /// Return accumulated solve statistics.
    ///
    /// Statistics are cumulative over the solver instance lifetime.
    fn statistics(&self) -> SolverStatistics;

    /// Return backend name (e.g., `"HiGHS"`).
    fn name(&self) -> &'static str;

    /// Return backend name and version (e.g., `"HiGHS 1.8.1"`).
    fn solver_name_version(&self) -> String;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::BasisStatus;

    #[derive(Debug, Clone, Copy, PartialEq, Default)]
    struct MockProfile {
        time_limit: Option<f64>,
    }

    struct NoopSolver {
        num_cols: usize,
        num_rows: usize,
        primal: Vec<f64>,
        dual: Vec<f64>,
        reduced_costs: Vec<f64>,
        stats: SolverStatistics,
    }

    impl NoopSolver {
        fn new() -> Self {
            Self {
                num_cols: 0,
                num_rows: 0,
                primal: Vec::new(),
                dual: Vec::new(),
                reduced_costs: Vec::new(),
                stats: SolverStatistics::default(),
            }
        }
    }

    fn check_patch(
        indices: &[usize],
        lower: &[f64],
        upper: &[f64],
        count: usize,
    ) -> Result<(), SolverError> {
        if indices.len() != lower.len()
            || indices.len() != upper.len()
            || indices.iter().any(|&idx| idx >= count)
        {
            return Err(SolverError::InvalidBoundsPatch(
                "lengths differ or an index is out of range".to_string(),
            ));
        }
        Ok(())
    }

    impl SolverInterface for NoopSolver {
        type Profile = MockProfile;

        fn apply_profile(&mut self, _profile: &Self::Profile) {}

        fn load_model(&mut self, template: LpTemplate) -> Result<(), SolverError> {
            template.validate().map_err(SolverError::InvalidTemplate)?;
            self.num_cols = template.num_cols;
            self.num_rows = template.num_rows;
            self.primal = vec![0.0; template.num_cols];
            self.dual = vec![0.0; template.num_rows];
            self.reduced_costs = vec![0.0; template.num_cols];
            Ok(())
        }

        fn add_rows(&mut self, rows: &RowBatch) -> Result<(), SolverError> {
            rows.validate(self.num_cols)
                .map_err(SolverError::InvalidRowBatch)?;
            self.num_rows += rows.num_rows;
            self.dual.resize(self.num_rows, 0.0);
            Ok(())
        }

        fn set_row_bounds(
            &mut self,
            indices: &[usize],
            lower: &[f64],
            upper: &[f64],
        ) -> Result<(), SolverError> {
            check_patch(indices, lower, upper, self.num_rows)
        }

        fn set_col_bounds(
            &mut self,
            indices: &[usize],
            lower: &[f64],
            upper: &[f64],
        ) -> Result<(), SolverError> {
            check_patch(indices, lower, upper, self.num_cols)
        }

        fn solve(&mut self, _basis: Option<&Basis>) -> Result<SolutionView<'_>, SolverError> {
            self.stats.solve_count += 1;
            self.stats.success_count += 1;

            Ok(SolutionView {
                objective: 0.0,
                primal: &self.primal,
                dual: &self.dual,
                reduced_costs: &self.reduced_costs,
                iterations: 0,
                solve_time_seconds: 0.0,
            })
        }

        fn get_basis(&mut self, out: &mut Basis) -> Result<(), SolverError> {
            out.resize(self.num_cols, self.num_rows);
            out.col_status.fill(BasisStatus::Lower);
            out.row_status.fill(BasisStatus::Basic);
            Ok(())
        }

        fn statistics(&self) -> SolverStatistics {
            self.stats.clone()
        }

        fn name(&self) -> &'static str {
            "Noop"
        }

        fn solver_name_version(&self) -> String {
            "Noop 0.0.0".to_string()
        }
    }

    #[test]
    fn noop_solver_implements_trait() {
        fn assert_send<T: Send>() {}
        fn accepts<S: SolverInterface>(_: &S) {}

        assert_send::<NoopSolver>();
        let solver = NoopSolver::new();
        accepts(&solver);
    }

    #[test]
    fn noop_solver_name() {
        let solver = NoopSolver::new();
        assert_eq!(solver.name(), "Noop");
        assert_eq!(solver.solver_name_version(), "Noop 0.0.0");
    }

    #[test]
    fn noop_solver_load_and_solve() {
        use crate::VariableDomain;

        let mut solver = NoopSolver::new();

        let template = LpTemplate {
            num_cols: 2,
            num_rows: 1,
            num_nz: 2,
            col_starts: vec![0, 1, 2],
            row_indices: vec![0, 0],
            values: vec![1.0, 1.0],
            col_lower: vec![0.0, 0.0],
            col_upper: vec![1.0, 1.0],
            objective: vec![1.0, 2.0],
            row_lower: vec![0.0],
            row_upper: vec![1.0],
            col_domains: vec![VariableDomain::Continuous; 2],
        };

        solver.load_model(template).expect("valid template");

        let result = solver.solve(None);
        assert!(result.is_ok());

        let stats = solver.statistics();
        assert_eq!(stats.solve_count, 1);
        assert_eq!(stats.success_count, 1);
    }

    #[test]
    fn noop_solver_get_basis() {
        use crate::VariableDomain;

        let mut solver = NoopSolver::new();

        let template = LpTemplate {
            num_cols: 3,
            num_rows: 2,
            num_nz: 0,
            col_starts: vec![0, 0, 0, 0],
            row_indices: vec![],
            values: vec![],
            col_lower: vec![0.0; 3],
            col_upper: vec![1.0; 3],
            objective: vec![0.0; 3],
            row_lower: vec![0.0; 2],
            row_upper: vec![1.0; 2],
            col_domains: vec![VariableDomain::Continuous; 3],
        };

        solver.load_model(template).expect("valid template");
        let _ = solver.solve(None);

        let mut basis = Basis::new(0, 0);
        solver.get_basis(&mut basis).expect("the noop basis");

        assert_eq!(basis.col_status.len(), 3);
        assert_eq!(basis.row_status.len(), 2);
    }

    #[test]
    fn profile_has_required_bounds() {
        fn assert_profile_bounds<P: Copy + PartialEq + Default + Send>() {}
        assert_profile_bounds::<MockProfile>();
    }
}
