//! Solver backend implementations, one per feature; a build compiles exactly one.

#[cfg(feature = "cplex")]
pub mod cplex;
#[cfg(feature = "highs")]
pub mod highs;

#[cfg(feature = "cplex")]
pub use cplex::CplexSolver;
#[cfg(feature = "highs")]
pub use highs::HighsSolver;
