//! Solver error types.

use std::{error::Error, fmt};

use labdessem_model::VarRef;

/// Why a row cannot be sent to the solver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedRowKind {
    /// Two finite, different bounds.
    Range,
    /// No usable bound.
    Free,
}

/// Terminal failure modes from a solve attempt.
#[derive(Debug, Clone)]
pub enum SolverError {
    /// LP has no feasible solution.
    Infeasible,

    /// Objective is unbounded (no finite optimum).
    Unbounded,

    /// The solver ended without being able to prove the result.
    NumericalDifficulty {
        /// Description of the numerical issue.
        message: String,
    },

    /// Wall-clock time limit exceeded.
    TimeLimitExceeded {
        /// Elapsed time in seconds before termination.
        elapsed_seconds: f64,
    },

    /// Simplex iteration limit exceeded.
    IterationLimit {
        /// Number of iterations performed.
        iterations: u64,
    },

    /// Internal solver error.
    InternalError {
        /// Error description from the solver.
        message: String,
        /// Solver-specific error code, if available.
        error_code: Option<i32>,
    },

    /// Offered basis is inconsistent with LP structure.
    BasisInconsistent,

    /// Offered basis has different row count than current LP.
    BasisRowCountMismatch {
        /// Expected number of rows.
        expected: usize,
        /// Actual number of rows in basis.
        got: usize,
    },

    /// I/O error from underlying system.
    Io(String),

    /// The LP template failed `LpTemplate::validate`; carries its message.
    InvalidTemplate(String),

    /// The row batch failed `RowBatch::validate`; carries its message.
    InvalidRowBatch(String),

    /// A bounds patch has slices of different lengths or an index past the end; carries the reason.
    InvalidBoundsPatch(String),

    /// A row is a range or has no usable bound, which the backend does not support.
    UnsupportedRow {
        /// Index of the row in the model.
        row: usize,
        /// What is wrong with the row.
        kind: UnsupportedRowKind,
    },

    /// A constraint term refers to a variable whose index is past the end of its family.
    UnknownVariable {
        /// Index of the row holding the term.
        row: usize,
        /// The variable the term refers to.
        var: VarRef,
    },

    /// An objective term refers to a variable whose index is past the end of its family.
    UnknownObjectiveVariable {
        /// The variable the term refers to.
        var: VarRef,
    },

    /// `HiGHS` already runs with another thread count on the calling OS thread.
    ///
    /// `HiGHS` fixes its thread pool on the first solve of each OS thread. The solver stays usable
    /// with the count of that pool, or on another OS thread.
    ThreadCountConflict {
        /// The `HighsProfile::threads` the solve asked for.
        requested: u32,
    },
}

impl fmt::Display for SolverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Infeasible => write!(f, "LP is infeasible"),
            Self::Unbounded => write!(f, "LP is unbounded"),
            Self::NumericalDifficulty { message } => {
                write!(f, "numerical difficulty: {message}")
            }
            Self::TimeLimitExceeded { elapsed_seconds } => {
                write!(f, "time limit exceeded after {elapsed_seconds:.2}s")
            }
            Self::IterationLimit { iterations } => {
                write!(f, "iteration limit exceeded after {iterations} iterations")
            }
            Self::InternalError {
                message,
                error_code,
            } => {
                if let Some(code) = error_code {
                    write!(f, "internal solver error (code {code}): {message}")
                } else {
                    write!(f, "internal solver error: {message}")
                }
            }
            Self::BasisInconsistent => write!(f, "basis is inconsistent with LP structure"),
            Self::BasisRowCountMismatch { expected, got } => {
                write!(
                    f,
                    "basis row count mismatch: expected {expected}, got {got}"
                )
            }
            Self::Io(message) => write!(f, "I/O error: {message}"),
            Self::InvalidTemplate(message) => write!(f, "invalid LP template: {message}"),
            Self::InvalidRowBatch(message) => write!(f, "invalid row batch: {message}"),
            Self::InvalidBoundsPatch(message) => write!(f, "invalid bounds patch: {message}"),
            Self::UnsupportedRow {
                row,
                kind: UnsupportedRowKind::Range,
            } => write!(
                f,
                "row {row} has two finite, different bounds (range row), which the HiGHS backend does not support"
            ),
            Self::UnsupportedRow {
                row,
                kind: UnsupportedRowKind::Free,
            } => write!(f, "row {row} has no usable bound (free row)"),
            Self::UnknownVariable { row, var } => {
                write!(f, "unknown variable {var:?} in row {row}")
            }
            Self::UnknownObjectiveVariable { var } => {
                write!(f, "unknown variable {var:?} in the objective")
            }
            Self::ThreadCountConflict { requested } => write!(
                f,
                "HiGHS already runs with another thread count on this OS thread, so it cannot use {requested}; keep one count per OS thread"
            ),
        }
    }
}

impl Error for SolverError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solver_error_display_infeasible() {
        let err = SolverError::Infeasible;
        assert_eq!(err.to_string(), "LP is infeasible");
    }

    #[test]
    fn solver_error_display_unbounded() {
        let err = SolverError::Unbounded;
        assert_eq!(err.to_string(), "LP is unbounded");
    }

    #[test]
    fn solver_error_display_numerical() {
        let err = SolverError::NumericalDifficulty {
            message: "scaling failed".into(),
        };
        let s = err.to_string();
        assert!(s.contains("numerical difficulty"));
        assert!(s.contains("scaling failed"));
    }

    #[test]
    fn solver_error_display_time_limit() {
        let err = SolverError::TimeLimitExceeded {
            elapsed_seconds: 123.456,
        };
        let s = err.to_string();
        assert!(s.contains("time limit"));
        assert!(s.contains("123.46"));
    }

    #[test]
    fn solver_error_display_iteration_limit() {
        let err = SolverError::IterationLimit { iterations: 50000 };
        let s = err.to_string();
        assert!(s.contains("iteration limit"));
        assert!(s.contains("50000"));
    }

    #[test]
    fn solver_error_display_internal_with_code() {
        let err = SolverError::InternalError {
            message: "memory allocation failed".into(),
            error_code: Some(-1),
        };
        let s = err.to_string();
        assert!(s.contains("internal solver error"));
        assert!(s.contains("code -1"));
        assert!(s.contains("memory allocation failed"));
    }

    #[test]
    fn solver_error_display_internal_without_code() {
        let err = SolverError::InternalError {
            message: "unknown failure".into(),
            error_code: None,
        };
        let s = err.to_string();
        assert!(s.contains("internal solver error"));
        assert!(s.contains("unknown failure"));
        assert!(!s.contains("code"));
    }

    #[test]
    fn solver_error_display_basis_inconsistent() {
        let err = SolverError::BasisInconsistent;
        assert!(err.to_string().contains("inconsistent"));
    }

    #[test]
    fn solver_error_display_basis_row_mismatch() {
        let err = SolverError::BasisRowCountMismatch {
            expected: 100,
            got: 50,
        };
        let s = err.to_string();
        assert!(s.contains("100"));
        assert!(s.contains("50"));
    }

    #[test]
    fn solver_error_display_io() {
        let err = SolverError::Io("file not found".into());
        let s = err.to_string();
        assert!(s.contains("I/O error"));
        assert!(s.contains("file not found"));
    }

    #[test]
    fn solver_error_display_invalid_template() {
        let err = SolverError::InvalidTemplate("col_starts length 1 != num_cols + 1 (2)".into());
        assert_eq!(
            err.to_string(),
            "invalid LP template: col_starts length 1 != num_cols + 1 (2)"
        );
    }

    #[test]
    fn solver_error_display_invalid_row_batch() {
        let err = SolverError::InvalidRowBatch("col_indices[0] (2) out of range [0, 2)".into());
        assert_eq!(
            err.to_string(),
            "invalid row batch: col_indices[0] (2) out of range [0, 2)"
        );
    }

    #[test]
    fn solver_error_display_invalid_bounds_patch() {
        let err = SolverError::InvalidBoundsPatch("3 indices for 2 lower bounds".into());
        assert_eq!(
            err.to_string(),
            "invalid bounds patch: 3 indices for 2 lower bounds"
        );
    }

    #[test]
    fn solver_error_display_unsupported_row() {
        let range = SolverError::UnsupportedRow {
            row: 3,
            kind: UnsupportedRowKind::Range,
        };
        assert_eq!(
            range.to_string(),
            "row 3 has two finite, different bounds (range row), which the HiGHS backend does not support"
        );
        let free = SolverError::UnsupportedRow {
            row: 7,
            kind: UnsupportedRowKind::Free,
        };
        assert_eq!(free.to_string(), "row 7 has no usable bound (free row)");
    }

    #[test]
    fn solver_error_is_std_error() {
        fn assert_error<E: std::error::Error>() {}
        assert_error::<SolverError>();
    }

    #[test]
    fn solver_error_is_clone() {
        let err = SolverError::Infeasible;
        let cloned = err.clone();
        assert_eq!(err.to_string(), cloned.to_string());
    }
}
