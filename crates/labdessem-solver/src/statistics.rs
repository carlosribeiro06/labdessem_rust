//! Solver performance statistics.

/// Accumulated metrics from solver operations.
///
/// All counters are monotonically increasing over the lifetime of a solver instance, and
/// `solve_count == success_count + failure_count` after every `solve`.
///
/// Only what is read from the solver or measured around a call belongs here: a counter for an
/// event that does not happen in a backend is not a field of this struct.
#[derive(Debug, Clone, Default)]
pub struct SolverStatistics {
    /// Total number of `solve()` calls.
    pub solve_count: u64,

    /// Solves that returned `Ok` (optimal found).
    pub success_count: u64,

    /// Solves that returned `Err`, including those refused before the solver ran.
    pub failure_count: u64,

    /// Simplex iterations summed over the solves that returned `Ok`.
    pub total_iterations: u64,

    /// Cumulative wall-clock time in solver (seconds).
    pub total_solve_time_seconds: f64,
}

#[cfg(test)]
mod tests {
    use super::SolverStatistics;

    #[test]
    fn statistics_default_is_zero() {
        let stats = SolverStatistics::default();
        assert_eq!(stats.solve_count, 0);
        assert_eq!(stats.success_count, 0);
        assert_eq!(stats.failure_count, 0);
        assert_eq!(stats.total_iterations, 0);
        assert!((stats.total_solve_time_seconds - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn statistics_is_clone() {
        let src = SolverStatistics {
            solve_count: 10,
            success_count: 9,
            failure_count: 1,
            total_iterations: 500,
            total_solve_time_seconds: 1.5,
        };

        let cloned = src.clone();
        assert_eq!(cloned.solve_count, 10);
        assert_eq!(cloned.success_count, 9);
        assert_eq!(cloned.failure_count, 1);
        assert_eq!(cloned.total_iterations, 500);
        assert!((cloned.total_solve_time_seconds - 1.5).abs() < f64::EPSILON);

        let mut dst = SolverStatistics::default();
        dst.clone_from(&src);
        assert_eq!(dst.solve_count, 10);
        assert_eq!(dst.failure_count, 1);
        assert!((dst.total_solve_time_seconds - 1.5).abs() < f64::EPSILON);
    }
}
