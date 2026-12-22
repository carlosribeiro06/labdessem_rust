//! Solver abstraction layer for `labdessem`.
//!
//! Provides a unified interface for LP/MILP solving through the [`SolverInterface`] trait,
//! with [`HighsSolver`] as the primary backend.

#[forbid(unsafe_code)]
pub mod accessor;
#[forbid(unsafe_code)]
pub mod backends;
#[forbid(unsafe_code)]
pub mod basis_status;
#[forbid(unsafe_code)]
pub mod conversion;
#[forbid(unsafe_code)]
pub mod error;
#[allow(unsafe_code)]
pub(crate) mod highs_ffi;
#[forbid(unsafe_code)]
pub mod profile;
#[forbid(unsafe_code)]
pub mod statistics;
#[forbid(unsafe_code)]
pub mod trait_def;
#[forbid(unsafe_code)]
pub mod types;

pub use accessor::SolutionAccessor;
pub use backends::HighsSolver;
pub use basis_status::BasisStatus;
pub use conversion::model_to_lp_template;
pub use error::{SolverError, UnsupportedRowKind};
pub use profile::HighsProfile;
pub use statistics::SolverStatistics;
pub use trait_def::SolverInterface;
pub use types::{Basis, LpSolution, LpTemplate, RowBatch, SolutionView, VariableDomain};
