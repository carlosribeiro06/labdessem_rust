//! Solver profile configuration.

/// The options `HighsSolver` forwards to `HiGHS`.
///
/// Tolerances, scaling, presolve and limits stay at the `HiGHS` default of the
/// version locked in `Cargo.lock`. The console output stays off, because the
/// `highs` crate turns it off when it creates the instance.
///
/// Implements the bounds required by `SolverInterface::Profile`:
/// `Copy + PartialEq + Default + Send`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HighsProfile {
    /// Number of threads `HiGHS` uses (0 = automatic: half the logical CPUs,
    /// rounded up).
    ///
    /// `HiGHS` sizes its thread pool on the first solve of each OS thread and
    /// keeps it: a later solve on the same OS thread whose non-zero value
    /// differs from that size (the automatic one included) makes
    /// `HighsSolver::solve` return `SolverError::ThreadCountConflict`. 0 never
    /// conflicts.
    ///
    /// `HiGHS` takes the value as an `i32`: one above `i32::MAX` is out of
    /// range, and `HighsSolver::solve` returns `SolverError::InternalError`. A
    /// large value that the system cannot start `threads - 1` worker threads
    /// for aborts the process on the first solve.
    pub threads: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_is_copy() {
        let p1 = HighsProfile::default();
        let p2 = p1; // Copy
        assert_eq!(p1, p2);
    }

    #[test]
    fn profile_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<HighsProfile>();
    }

    #[test]
    fn profile_default_threads_is_automatic() {
        // 0 is HiGHS's "automatic" and the only value the backend does not forward.
        assert_eq!(HighsProfile::default().threads, 0);
    }
}
