//! Solver performance statistics.

/// What the backend reports about one `solve` call, successful or not
/// ([`crate::SolverInterface::last_solve_report`]).
///
/// A field is `None` when the backend cannot supply it, when it does not apply to the problem
/// (MIP fields after an LP), or when the solver never ran in that call (the call failed before
/// it). Counts and times are those of the whole call: a presolve retry adds its own.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SolveReport {
    /// Wall-clock seconds the backend measured around its solver run(s); 0 when the solver never
    /// ran in the call.
    pub solve_time_seconds: f64,
    /// Deterministic time of the solver run(s), in the solver's ticks (CPLEX).
    pub deterministic_ticks: Option<f64>,
    /// Simplex iterations: an LP's (after the barrier, the crossover's), or every simplex
    /// iteration of a MIP's branch and bound.
    pub simplex_iterations: Option<u64>,
    /// Barrier iterations of an LP.
    pub barrier_iterations: Option<u64>,
    /// Branch-and-bound nodes of a MIP.
    pub mip_nodes: Option<u64>,
    /// Relative gap between a MIP's incumbent and its best bound when the solve ended; `None`
    /// without an incumbent.
    pub mip_relative_gap: Option<f64>,
}

/// Accumulated metrics from solver operations.
///
/// All counters are monotonically increasing over the lifetime of a solver instance.
/// Used for performance diagnosis and warm-start effectiveness tracking.
#[derive(Debug, Clone, Default)]
pub struct SolverStatistics {
    /// Total number of `solve()` calls.
    pub solve_count: u64,

    /// Solves that returned `Ok` (optimal found).
    pub success_count: u64,

    /// Solves that returned `Err` (terminal failure).
    pub failure_count: u64,

    /// Total iterations across all solves, each counted as [`crate::SolutionView::iterations`]
    /// counts it.
    pub total_iterations: u64,

    /// Total retry attempts (for future retry escalation).
    pub retry_count: u64,

    /// Cumulative wall-clock time in solver (seconds).
    pub total_solve_time_seconds: f64,

    /// Solves that succeeded on first attempt (no retry).
    pub first_try_successes: u64,

    /// Number of warm-start basis offers.
    pub basis_offered: u64,

    /// Basis offers rejected for inconsistency.
    pub basis_consistency_failures: u64,
}

impl SolverStatistics {
    /// Copy all fields from `src` into `self`.
    pub fn copy_from(&mut self, src: &Self) {
        self.solve_count = src.solve_count;
        self.success_count = src.success_count;
        self.failure_count = src.failure_count;
        self.total_iterations = src.total_iterations;
        self.retry_count = src.retry_count;
        self.total_solve_time_seconds = src.total_solve_time_seconds;
        self.first_try_successes = src.first_try_successes;
        self.basis_offered = src.basis_offered;
        self.basis_consistency_failures = src.basis_consistency_failures;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_default_is_zero() {
        let stats = SolverStatistics::default();
        assert_eq!(stats.solve_count, 0);
        assert_eq!(stats.success_count, 0);
        assert_eq!(stats.failure_count, 0);
        assert_eq!(stats.total_iterations, 0);
        assert_eq!(stats.retry_count, 0);
        assert!((stats.total_solve_time_seconds - 0.0).abs() < f64::EPSILON);
        assert_eq!(stats.first_try_successes, 0);
        assert_eq!(stats.basis_offered, 0);
        assert_eq!(stats.basis_consistency_failures, 0);
    }

    #[test]
    fn statistics_copy_from() {
        let mut dst = SolverStatistics::default();
        let src = SolverStatistics {
            solve_count: 10,
            success_count: 9,
            failure_count: 1,
            total_iterations: 500,
            retry_count: 2,
            total_solve_time_seconds: 1.5,
            first_try_successes: 8,
            basis_offered: 5,
            basis_consistency_failures: 1,
        };

        dst.copy_from(&src);

        assert_eq!(dst.solve_count, 10);
        assert_eq!(dst.success_count, 9);
        assert_eq!(dst.failure_count, 1);
        assert_eq!(dst.total_iterations, 500);
        assert_eq!(dst.retry_count, 2);
        assert!((dst.total_solve_time_seconds - 1.5).abs() < f64::EPSILON);
        assert_eq!(dst.first_try_successes, 8);
        assert_eq!(dst.basis_offered, 5);
        assert_eq!(dst.basis_consistency_failures, 1);
    }

    #[test]
    fn solve_report_default_reports_nothing() {
        assert_eq!(
            SolveReport::default(),
            SolveReport {
                solve_time_seconds: 0.0,
                deterministic_ticks: None,
                simplex_iterations: None,
                barrier_iterations: None,
                mip_nodes: None,
                mip_relative_gap: None,
            }
        );
    }

    #[test]
    fn statistics_is_clone() {
        let src = SolverStatistics {
            solve_count: 42,
            ..Default::default()
        };
        let cloned = src.clone();
        assert_eq!(cloned.solve_count, 42);
    }
}
