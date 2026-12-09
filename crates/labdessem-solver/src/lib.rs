//! Solver abstraction layer for `labdessem`.
//!
//! Callers solve LPs and MIPs through the [`SolverInterface`] trait. The backend is chosen at
//! compile time, one per binary: feature `highs` (the default) builds `HighsSolver`, feature
//! `cplex` builds `CplexSolver`. `ActiveSolver` and `ActiveProfile` name the backend of the
//! build, so callers never name a backend type. With neither feature only the backend-agnostic
//! types and the trait are built.

#[cfg(all(feature = "highs", feature = "cplex"))]
compile_error!(
    "labdessem-solver: features `highs` and `cplex` are mutually exclusive, one solver per \
     binary. Select CPLEX with `--no-default-features --features cplex`."
);

#[forbid(unsafe_code)]
pub mod accessor;
#[forbid(unsafe_code)]
pub mod backends;
#[forbid(unsafe_code)]
pub mod basis_status;
#[forbid(unsafe_code)]
pub mod conversion;
#[cfg(feature = "cplex")]
#[allow(unsafe_code)]
pub(crate) mod cplex_ffi;
#[forbid(unsafe_code)]
pub mod error;
#[forbid(unsafe_code)]
pub mod profile;
#[cfg(any(feature = "cplex", test))]
#[forbid(unsafe_code)]
pub(crate) mod sparse;
#[forbid(unsafe_code)]
pub mod statistics;
#[forbid(unsafe_code)]
pub mod trait_def;
#[forbid(unsafe_code)]
pub mod types;

pub use accessor::SolutionAccessor;
#[cfg(feature = "cplex")]
pub use backends::CplexSolver;
#[cfg(feature = "highs")]
pub use backends::HighsSolver;
pub use basis_status::BasisStatus;
pub use conversion::model_to_lp_template;
pub use error::SolverError;
#[cfg(feature = "highs")]
pub use profile::HighsProfile;
pub use profile::{
    CplexAdjustments, CplexAggregator, CplexDualPresolve, CplexLpMethod, CplexMipEmphasis,
    CplexNodeAlgorithm, CplexProbing, CplexScaling, LpMethod, LpMethods, SolverOptions,
    SolverPreset, StageProfiles,
};
#[cfg(feature = "cplex")]
pub use profile::{CplexParallelMode, CplexProfile, CplexSolutionType};
pub use statistics::{SolveReport, SolverStatistics};
pub use trait_def::SolverInterface;
pub use types::{Basis, LpSolution, LpTemplate, RowBatch, SolutionView, VariableDomain};

/// The solver backend of this build.
#[cfg(feature = "highs")]
pub type ActiveSolver = HighsSolver;
/// The solver backend of this build.
#[cfg(all(feature = "cplex", not(feature = "highs")))]
pub type ActiveSolver = CplexSolver;

/// The profile type of [`ActiveSolver`].
#[cfg(feature = "highs")]
pub type ActiveProfile = HighsProfile;
/// The profile type of [`ActiveSolver`].
#[cfg(all(feature = "cplex", not(feature = "highs")))]
pub type ActiveProfile = CplexProfile;

/// Name of the solver backend of this build (`"HiGHS"` or `"CPLEX"`).
#[cfg(any(feature = "highs", feature = "cplex"))]
#[must_use]
pub fn active_solver_name() -> &'static str {
    ActiveSolver::NAME
}

/// Version of the solver library of this build, when the backend can report it: the CPLEX
/// backend gives the version of the CPLEX headers it was compiled against; `good_lp` does not
/// expose the `HiGHS` version, so the `HiGHS` backend gives `None`.
#[cfg(any(feature = "highs", feature = "cplex"))]
#[must_use]
pub fn active_solver_version() -> Option<String> {
    ActiveSolver::version()
}
