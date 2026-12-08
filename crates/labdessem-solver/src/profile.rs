//! Solver profile configuration: one profile type per backend.

/// Configuration profile for `HiGHS` solver options.
///
/// Implements the bounds required by `SolverInterface::Profile`:
/// `Copy + PartialEq + Default + Send`.
#[cfg(feature = "highs")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HighsProfile {
    /// Primal feasibility tolerance (default: 1e-7).
    pub primal_feasibility_tolerance: f64,

    /// Dual feasibility tolerance (default: 1e-7).
    pub dual_feasibility_tolerance: f64,

    /// Simplex iteration limit (0 = solver heuristic).
    pub simplex_iteration_limit: u32,

    /// Scaling strategy (0 = off, 1 = equilibration, 2 = max value).
    pub simplex_scale_strategy: i32,

    /// Time limit in seconds (0 = unlimited).
    pub time_limit: f64,

    /// Presolve mode (0 = off, 1 = on, 2 = choose).
    pub presolve: i32,

    /// Output log to console (0 = off, 1 = on).
    pub output_flag: bool,

    /// Number of threads `HiGHS` uses (0 = automatic: half the logical CPUs,
    /// rounded up).
    ///
    /// `HiGHS` sizes its thread pool on the first solve of each OS thread and
    /// keeps it: a later solve on the same OS thread whose non-zero value
    /// differs from that size (the automatic one included) makes `HiGHS` fail,
    /// which the `highs` crate turns into a panic. 0 never conflicts.
    ///
    /// `HiGHS` takes the value as an `i32`: one above `i32::MAX` is out of
    /// range, and the `highs` crate panics while setting it. A large value
    /// that the system cannot start `threads - 1` worker threads for aborts
    /// the process on the first solve.
    pub threads: u32,
}

#[cfg(feature = "highs")]
impl Default for HighsProfile {
    fn default() -> Self {
        Self {
            primal_feasibility_tolerance: 1e-7,
            dual_feasibility_tolerance: 1e-7,
            simplex_iteration_limit: 0,
            simplex_scale_strategy: 1, // equilibration scaling
            time_limit: 0.0,           // unlimited
            presolve: 2,               // let HiGHS choose
            output_flag: false,        // suppress solver output
            threads: 0,                // automatic
        }
    }
}

/// How CPLEX schedules its threads (`CPXPARAM_Parallel`).
#[cfg(feature = "cplex")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexParallelMode {
    /// The same model, parameters and thread count give the same search path and result on
    /// every run. labdessem's default.
    #[default]
    Deterministic,
    /// Threads synchronize less: often faster, but results may vary between runs.
    Opportunistic,
    /// CPLEX chooses between the two (CPLEX's own default).
    Auto,
}

/// Algorithm CPLEX uses for an LP and for the LP relaxations of a MIP (`CPXPARAM_LPMethod`).
#[cfg(feature = "cplex")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexLpMethod {
    /// CPLEX chooses (its default).
    #[default]
    Automatic,
    /// Primal simplex.
    Primal,
    /// Dual simplex.
    Dual,
    /// Network simplex.
    Network,
    /// Barrier.
    Barrier,
    /// Sifting.
    Sifting,
    /// Several algorithms at once; the first to finish wins.
    Concurrent,
}

/// Configuration profile for CPLEX.
///
/// Every field is forwarded to CPLEX: the backend sets each one explicitly at the first solve
/// and, afterwards, the fields that changed since the profile it last applied. Defaults are
/// CPLEX's documented defaults, except [`parallel_mode`](Self::parallel_mode), which is
/// deterministic so that two runs of the same case give the same result.
///
/// Implements the bounds required by `SolverInterface::Profile`:
/// `Copy + PartialEq + Default + Send`.
#[cfg(feature = "cplex")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CplexProfile {
    /// Threads CPLEX may use (`CPXPARAM_Threads`); 0 lets CPLEX choose (its default). A value
    /// above `i32::MAX` is out of CPLEX's range: the next solve returns
    /// `SolverError::InternalError`.
    pub threads: u32,

    /// Thread scheduling (`CPXPARAM_Parallel`). Default: deterministic.
    pub parallel_mode: CplexParallelMode,

    /// Primal feasibility tolerance of the simplex (`CPXPARAM_Simplex_Tolerances_Feasibility`).
    /// Default 1e-6; CPLEX accepts 1e-9 to 1e-1.
    pub feasibility_tolerance: f64,

    /// Reduced-cost (optimality) tolerance of the simplex
    /// (`CPXPARAM_Simplex_Tolerances_Optimality`). Default 1e-6; CPLEX accepts 1e-9 to 1e-1.
    pub optimality_tolerance: f64,

    /// Relative MIP gap at which a MIP solve stops (`CPXPARAM_MIP_Tolerances_MIPGap`).
    /// Default 1e-4.
    pub mip_relative_gap: f64,

    /// Presolve (`CPXPARAM_Preprocessing_Presolve`). Default on.
    pub presolve: bool,

    /// LP algorithm (`CPXPARAM_LPMethod`). Default automatic.
    pub lp_method: CplexLpMethod,

    /// CPLEX's log on standard output (`CPXPARAM_ScreenOutput`). Default off.
    pub screen_output: bool,
}

#[cfg(feature = "cplex")]
impl Default for CplexProfile {
    fn default() -> Self {
        Self {
            threads: 0,
            parallel_mode: CplexParallelMode::Deterministic,
            feasibility_tolerance: 1e-6,
            optimality_tolerance: 1e-6,
            mip_relative_gap: 1e-4,
            presolve: true,
            lp_method: CplexLpMethod::Automatic,
            screen_output: false,
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "highs")]
    use super::HighsProfile;

    #[test]
    #[cfg(feature = "highs")]
    fn profile_is_copy() {
        let p1 = HighsProfile::default();
        let p2 = p1; // Copy
        assert_eq!(p1, p2);
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<HighsProfile>();
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_default_tolerances() {
        let p = HighsProfile::default();
        assert!(p.primal_feasibility_tolerance < 1e-6);
        assert!(p.dual_feasibility_tolerance < 1e-6);
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_default_values() {
        let p = HighsProfile::default();
        assert_eq!(p.simplex_iteration_limit, 0);
        assert_eq!(p.simplex_scale_strategy, 1);
        assert!((p.time_limit - 0.0).abs() < f64::EPSILON);
        assert_eq!(p.presolve, 2);
        assert!(!p.output_flag);
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_default_threads_is_automatic() {
        // 0 is HiGHS's "automatic" and the only value the backend does not forward.
        assert_eq!(HighsProfile::default().threads, 0);
    }

    #[test]
    #[cfg(feature = "cplex")]
    fn cplex_profile_defaults_are_cplex_defaults_but_deterministic() {
        use super::{CplexLpMethod, CplexParallelMode, CplexProfile};

        let profile = CplexProfile::default();
        assert_eq!(profile.threads, 0);
        assert_eq!(profile.parallel_mode, CplexParallelMode::Deterministic);
        assert_eq!(profile.feasibility_tolerance, 1e-6);
        assert_eq!(profile.optimality_tolerance, 1e-6);
        assert_eq!(profile.mip_relative_gap, 1e-4);
        assert!(profile.presolve);
        assert_eq!(profile.lp_method, CplexLpMethod::Automatic);
        assert!(!profile.screen_output);
    }
}
