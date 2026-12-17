//! Raw `highs-sys` calls on a `HiGHS` model (ADR-020).
//!
//! This is the only module of the crate that may contain unsafe code, and only raw `highs-sys`
//! calls belong here. Each one sits behind a safe function that checks what the call needs and
//! reports a failure as a [`SolverError`]; model logic and result handling stay outside.

use std::ffi::CStr;
use std::ptr;

use highs::{HighsModelStatus, Model, RowProblem};
use highs_sys::{
    Highs_addRows, Highs_changeColsBoundsBySet, Highs_changeRowsBoundsBySet, Highs_getBasis,
    Highs_getIntInfoValue, Highs_getModelStatus, Highs_getNumCol, Highs_getNumRow,
    Highs_getSolution, Highs_passLp, Highs_passMip, Highs_run, MATRIX_FORMAT_COLUMN_WISE,
    OBJECTIVE_SENSE_MINIMIZE, SOLUTION_STATUS_FEASIBLE, STATUS_OK, STATUS_WARNING,
};

pub(crate) use highs_sys::HighsInt;

use crate::SolverError;

fn failed(function: &str, status: HighsInt) -> SolverError {
    SolverError::InternalError {
        message: format!("{function} returned status {status}"),
        error_code: Some(status),
    }
}

fn size_mismatch(function: &str, buffer: &str, got: usize, expected: usize) -> SolverError {
    SolverError::InternalError {
        message: format!("{function}: {buffer} buffer has {got} entries, the model has {expected}"),
        error_code: None,
    }
}

/// Converts a size or an index to the `HiGHS` integer type.
pub(crate) fn to_int(value: usize) -> Result<HighsInt, SolverError> {
    HighsInt::try_from(value).map_err(|_| SolverError::InternalError {
        message: format!("{value} does not fit the HiGHS integer type"),
        error_code: None,
    })
}

/// A call that modifies the model succeeded when `HiGHS` answers OK or a warning.
///
/// `HiGHS` answers a warning for bounds with `lower > upper` and keeps them, to report the model
/// as infeasible when it is solved; the `highs` crate also takes a warning as success.
fn check(function: &str, status: HighsInt) -> Result<(), SolverError> {
    if status == STATUS_OK || status == STATUS_WARNING {
        Ok(())
    } else {
        Err(failed(function, status))
    }
}

fn check_len(function: &str, buffer: &str, got: usize, expected: usize) -> Result<(), SolverError> {
    if got == expected {
        Ok(())
    } else {
        Err(size_mismatch(function, buffer, got, expected))
    }
}

/// A linear program in column-wise form, borrowed from the caller's buffers.
///
/// The objective sense is minimise and the offset is zero. `integrality` holds one `HiGHS`
/// integrality code per column (0 continuous, 1 integer); its presence makes the model a MIP.
pub(crate) struct ColumnWiseLp<'a> {
    pub(crate) col_cost: &'a [f64],
    pub(crate) col_lower: &'a [f64],
    pub(crate) col_upper: &'a [f64],
    pub(crate) row_lower: &'a [f64],
    pub(crate) row_upper: &'a [f64],
    pub(crate) col_starts: &'a [HighsInt],
    pub(crate) row_indices: &'a [HighsInt],
    pub(crate) values: &'a [f64],
    pub(crate) integrality: Option<&'a [HighsInt]>,
}

/// A `HiGHS` instance that stays loaded between solves.
///
/// [`ResidentModel::run`] solves in place, so the next run continues from the basis `HiGHS` kept.
/// The status and the solution it holds are those of the last run that succeeded, so they are read
/// only after a `run` that returned `Ok`.
pub(crate) struct ResidentModel(Model);

// SAFETY: `ResidentModel` is the only owner of its HiGHS instance, every call goes through `&self`
// or `&mut self`, and the type is not `Sync`, so no reference or pointer to the instance exists on
// another thread while a call runs. A HiGHS instance has no thread affinity: `Highs` keeps no
// `thread_local` state and no pointer to the thread that created it (its constructor is
// `Highs() : callback_(this) {}` and its destructor only closes the log stream). Only the task
// scheduler that `Highs::run` initialises lazily on the calling thread is thread-local, and the
// instance does not refer to it. So the instance can be used and destroyed on a thread other than
// the one that created it.
unsafe impl Send for ResidentModel {}

impl ResidentModel {
    /// Creates a quiet instance that holds an empty model.
    pub(crate) fn new() -> Result<Self, SolverError> {
        Model::try_new(RowProblem::new())
            .map(Self)
            .map_err(|status| SolverError::InternalError {
                message: format!("HiGHS could not create an empty model: {status:?}"),
                error_code: None,
            })
    }

    /// Sets the `threads` option (0 lets `HiGHS` choose).
    pub(crate) fn set_threads(&mut self, threads: HighsInt) {
        self.0.set_option("threads", threads);
    }

    /// Runs `HiGHS` on the loaded model.
    ///
    /// # Errors
    ///
    /// Returns [`SolverError::InternalError`] if `HiGHS` returns an error status. `HiGHS` fixes
    /// its thread pool on the first run of each OS thread and returns an error for a later run on
    /// that thread with another `threads`. The instance stays usable after an error.
    pub(crate) fn run(&mut self) -> Result<(), SolverError> {
        // SAFETY: `self.0.as_mut_ptr()` is the live HiGHS instance owned by `self`, borrowed
        // mutably for the whole call.
        let status = unsafe { Highs_run(self.0.as_mut_ptr()) };
        check("Highs_run", status)
    }

    /// The model status of the last run.
    pub(crate) fn model_status(&self) -> Result<HighsModelStatus, SolverError> {
        // SAFETY: `self.0.as_ptr()` is the live HiGHS instance owned by `self`, borrowed for the
        // whole call. The call only reads the status.
        let code = unsafe { Highs_getModelStatus(self.0.as_ptr()) };
        HighsModelStatus::try_from(code).map_err(|_| failed("Highs_getModelStatus", code))
    }

    /// The value of the integer info `name` of the last run.
    pub(crate) fn int_info(&self, name: &CStr) -> Result<HighsInt, SolverError> {
        let mut value: HighsInt = -1;
        // SAFETY: `self.0.as_ptr()` is the live HiGHS instance owned by `self`, borrowed for the
        // whole call. `name` is a NUL-terminated C string that HiGHS reads only during the call,
        // and `value` is a valid, aligned, writable `HighsInt` that HiGHS writes once.
        let status =
            unsafe { Highs_getIntInfoValue(self.0.as_ptr(), name.as_ptr(), &raw mut value) };
        if status != STATUS_OK {
            return Err(failed("Highs_getIntInfoValue", status));
        }
        Ok(value)
    }

    /// Copies the basis status code of every column into `cols` and of every row into `rows`.
    ///
    /// The codes are those of the last run only while the info `basis_validity` is 1: `HiGHS`
    /// answers OK in every other state and writes the codes it holds, which can be stale or unset.
    ///
    /// # Errors
    ///
    /// Returns [`SolverError::InternalError`], without writing to any buffer, if `cols` does not
    /// have one entry per column or `rows` one per row of the model, or if `HiGHS` returns a status
    /// other than OK.
    pub(crate) fn basis_codes(
        &self,
        cols: &mut [HighsInt],
        rows: &mut [HighsInt],
    ) -> Result<(), SolverError> {
        const FUNCTION: &str = "Highs_getBasis";
        let handle = self.0.as_ptr();
        // SAFETY: `handle` is the live HiGHS instance owned by `self`, borrowed for the whole
        // call. Both getters only read the model dimensions.
        let (num_col, num_row) = unsafe { (Highs_getNumCol(handle), Highs_getNumRow(handle)) };
        let num_col = usize::try_from(num_col).map_err(|_| failed("Highs_getNumCol", num_col))?;
        let num_row = usize::try_from(num_row).map_err(|_| failed("Highs_getNumRow", num_row))?;
        check_len(FUNCTION, "column status", cols.len(), num_col)?;
        check_len(FUNCTION, "row status", rows.len(), num_row)?;

        // SAFETY: `handle` is the live HiGHS instance owned by `self`, borrowed for the whole
        // call, and the call does not retain any pointer. HiGHS copies `basis.col_status.size()`
        // entries into `cols` and `basis.row_status.size()` entries into `rows`. Those sizes are
        // the model's column and row counts: every call that changes the model ends in
        // `returnFromHighs`, which resizes both vectors to them (`forceHighsSolutionBasisSize`,
        // HiGHS 1.11.0). `cols` is valid for writes of `num_col` entries and `rows` of `num_row`
        // entries, because the lengths were checked above, and the two are distinct slices.
        let status = unsafe { Highs_getBasis(handle, cols.as_mut_ptr(), rows.as_mut_ptr()) };
        if status != STATUS_OK {
            return Err(failed(FUNCTION, status));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_int_option(&mut self, name: &str, value: HighsInt) {
        self.0.set_option(name, value);
    }

    #[cfg(test)]
    pub(crate) fn set_str_option(&mut self, name: &str, value: &str) {
        self.0.set_option(name, value);
    }

    /// Replaces the whole model, and drops the basis and solution of the previous one.
    pub(crate) fn pass_lp(&mut self, lp: &ColumnWiseLp<'_>) -> Result<(), SolverError> {
        let num_col = lp.col_cost.len();
        let num_row = lp.row_lower.len();
        let num_nz = lp.values.len();
        let function = if lp.integrality.is_some() {
            "Highs_passMip"
        } else {
            "Highs_passLp"
        };
        check_len(function, "column lower bound", lp.col_lower.len(), num_col)?;
        check_len(function, "column upper bound", lp.col_upper.len(), num_col)?;
        check_len(function, "row upper bound", lp.row_upper.len(), num_row)?;
        check_len(function, "column start", lp.col_starts.len(), num_col + 1)?;
        check_len(function, "row index", lp.row_indices.len(), num_nz)?;
        if let Some(integrality) = lp.integrality {
            check_len(function, "integrality", integrality.len(), num_col)?;
        }
        let (num_col_int, num_row_int, num_nz_int) =
            (to_int(num_col)?, to_int(num_row)?, to_int(num_nz)?);

        let handle = self.0.as_mut_ptr();
        // SAFETY: `handle` is the live HiGHS instance owned by `self`, borrowed mutably for the
        // whole call. In both arms HiGHS reads the arrays during the call only and copies them,
        // so it retains no pointer. The lengths were checked above: the column arrays hold
        // `num_col` entries (`col_starts` one more), the row bound arrays `num_row`, the
        // index and value arrays `num_nz`, and `integrality`, when passed, `num_col`. The values
        // are validated by HiGHS on its copies.
        let status = match lp.integrality {
            Some(integrality) => unsafe {
                Highs_passMip(
                    handle,
                    num_col_int,
                    num_row_int,
                    num_nz_int,
                    MATRIX_FORMAT_COLUMN_WISE,
                    OBJECTIVE_SENSE_MINIMIZE,
                    0.0,
                    lp.col_cost.as_ptr(),
                    lp.col_lower.as_ptr(),
                    lp.col_upper.as_ptr(),
                    lp.row_lower.as_ptr(),
                    lp.row_upper.as_ptr(),
                    lp.col_starts.as_ptr(),
                    lp.row_indices.as_ptr(),
                    lp.values.as_ptr(),
                    integrality.as_ptr(),
                )
            },
            None => unsafe {
                Highs_passLp(
                    handle,
                    num_col_int,
                    num_row_int,
                    num_nz_int,
                    MATRIX_FORMAT_COLUMN_WISE,
                    OBJECTIVE_SENSE_MINIMIZE,
                    0.0,
                    lp.col_cost.as_ptr(),
                    lp.col_lower.as_ptr(),
                    lp.col_upper.as_ptr(),
                    lp.row_lower.as_ptr(),
                    lp.row_upper.as_ptr(),
                    lp.col_starts.as_ptr(),
                    lp.row_indices.as_ptr(),
                    lp.values.as_ptr(),
                )
            },
        };
        check(function, status)
    }

    /// Sets the bounds of the columns in `set`, which keeps the basis `HiGHS` holds.
    pub(crate) fn change_cols_bounds(
        &mut self,
        set: &[HighsInt],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), SolverError> {
        const FUNCTION: &str = "Highs_changeColsBoundsBySet";
        check_len(FUNCTION, "lower bound", lower.len(), set.len())?;
        check_len(FUNCTION, "upper bound", upper.len(), set.len())?;
        let count = to_int(set.len())?;
        // SAFETY: `self.0.as_mut_ptr()` is the live HiGHS instance owned by `self`, borrowed
        // mutably for the whole call. HiGHS reads `count` entries of each of the three arrays,
        // and the lengths of `lower` and `upper` were checked against `set` above. It copies the
        // arrays, so it retains no pointer, and it validates the indices on its copy.
        let status = unsafe {
            Highs_changeColsBoundsBySet(
                self.0.as_mut_ptr(),
                count,
                set.as_ptr(),
                lower.as_ptr(),
                upper.as_ptr(),
            )
        };
        check(FUNCTION, status)
    }

    /// Sets the bounds of the rows in `set`, which keeps the basis `HiGHS` holds.
    pub(crate) fn change_rows_bounds(
        &mut self,
        set: &[HighsInt],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), SolverError> {
        const FUNCTION: &str = "Highs_changeRowsBoundsBySet";
        check_len(FUNCTION, "lower bound", lower.len(), set.len())?;
        check_len(FUNCTION, "upper bound", upper.len(), set.len())?;
        let count = to_int(set.len())?;
        // SAFETY: `self.0.as_mut_ptr()` is the live HiGHS instance owned by `self`, borrowed
        // mutably for the whole call. HiGHS reads `count` entries of each of the three arrays,
        // and the lengths of `lower` and `upper` were checked against `set` above. It copies the
        // arrays, so it retains no pointer, and it validates the indices on its copy.
        let status = unsafe {
            Highs_changeRowsBoundsBySet(
                self.0.as_mut_ptr(),
                count,
                set.as_ptr(),
                lower.as_ptr(),
                upper.as_ptr(),
            )
        };
        check(FUNCTION, status)
    }

    /// Appends rows in row-wise form, which keeps the basis `HiGHS` holds.
    ///
    /// `starts` holds the offset of each row in `indices` and `values`, without a trailing entry.
    pub(crate) fn add_rows(
        &mut self,
        lower: &[f64],
        upper: &[f64],
        starts: &[HighsInt],
        indices: &[HighsInt],
        values: &[f64],
    ) -> Result<(), SolverError> {
        const FUNCTION: &str = "Highs_addRows";
        let num_new_row = lower.len();
        check_len(FUNCTION, "row upper bound", upper.len(), num_new_row)?;
        check_len(FUNCTION, "row start", starts.len(), num_new_row)?;
        check_len(FUNCTION, "index", indices.len(), values.len())?;
        let (num_new_row_int, num_new_nz_int) = (to_int(num_new_row)?, to_int(values.len())?);
        // SAFETY: `self.0.as_mut_ptr()` is the live HiGHS instance owned by `self`, borrowed
        // mutably for the whole call. HiGHS reads `num_new_row` entries of the bound and start
        // arrays and `num_new_nz` entries of the index and value arrays, and the lengths were
        // checked above. It copies the arrays, so it retains no pointer, and it validates the
        // starts and indices on its copies.
        let status = unsafe {
            Highs_addRows(
                self.0.as_mut_ptr(),
                num_new_row_int,
                lower.as_ptr(),
                upper.as_ptr(),
                num_new_nz_int,
                starts.as_ptr(),
                indices.as_ptr(),
                values.as_ptr(),
            )
        };
        check(FUNCTION, status)
    }
}

/// Whether `HiGHS` refuses `threads` on the calling OS thread because its thread pool has another
/// size.
///
/// `HiGHS` answers a failed run with a bare error status, so the cause is found by running an
/// empty model with `threads` on this OS thread: it fails exactly when the pool has another size.
/// 0 never conflicts, and an instance that cannot be created reports no conflict. Call it only
/// after a failed run, because it costs one instance and one run.
pub(crate) fn thread_count_conflicts(threads: HighsInt) -> bool {
    if threads == 0 {
        return false;
    }
    let Ok(mut probe) = ResidentModel::new() else {
        return false;
    };
    probe.set_threads(threads);
    probe.run().is_err()
}

/// Whether `HiGHS` holds a feasible primal solution for the model.
pub(crate) fn primal_solution_feasible(model: &ResidentModel) -> Result<bool, SolverError> {
    Ok(model.int_info(c"primal_solution_status")? == SOLUTION_STATUS_FEASIBLE)
}

/// Copies the primal solution into `primal` and, when given, the row duals into `row_dual` and the
/// reduced costs into `reduced_costs`.
///
/// Every buffer is zeroed first, because `HiGHS` writes nothing when it holds no solution.
/// `HiGHS` reports the duals of its own model: the caller applies the sign convention.
///
/// # Errors
///
/// Returns [`SolverError::InternalError`], without writing to any buffer, if a buffer does not
/// have exactly one entry per column (`primal`, `reduced_costs`) or per row (`row_dual`) of the
/// model, or if `HiGHS` returns a status other than OK.
pub(crate) fn read_solution(
    model: &ResidentModel,
    primal: &mut [f64],
    row_dual: Option<&mut [f64]>,
    reduced_costs: Option<&mut [f64]>,
) -> Result<(), SolverError> {
    let handle = model.0.as_ptr();
    // SAFETY: `handle` is the live HiGHS instance owned by `model`, which stays borrowed for the
    // whole call. Both getters only read the model dimensions.
    let (num_col, num_row) = unsafe { (Highs_getNumCol(handle), Highs_getNumRow(handle)) };
    let num_col = usize::try_from(num_col).map_err(|_| failed("Highs_getNumCol", num_col))?;
    let num_row = usize::try_from(num_row).map_err(|_| failed("Highs_getNumRow", num_row))?;

    if primal.len() != num_col {
        return Err(size_mismatch(
            "Highs_getSolution",
            "primal",
            primal.len(),
            num_col,
        ));
    }
    if let Some(dual) = row_dual.as_deref()
        && dual.len() != num_row
    {
        return Err(size_mismatch(
            "Highs_getSolution",
            "row dual",
            dual.len(),
            num_row,
        ));
    }
    if let Some(costs) = reduced_costs.as_deref()
        && costs.len() != num_col
    {
        return Err(size_mismatch(
            "Highs_getSolution",
            "reduced cost",
            costs.len(),
            num_col,
        ));
    }

    primal.fill(0.0);
    let row_dual_ptr = row_dual.map_or(ptr::null_mut(), |dual| {
        dual.fill(0.0);
        dual.as_mut_ptr()
    });
    let reduced_costs_ptr = reduced_costs.map_or(ptr::null_mut(), |costs| {
        costs.fill(0.0);
        costs.as_mut_ptr()
    });
    // SAFETY: `handle` is the live HiGHS instance owned by `model`, which stays borrowed for the
    // whole call, and the call does not retain any pointer. HiGHS copies at most
    // `solution.col_value.size()` entries into `col_value`, `solution.col_dual.size()` entries
    // into `col_dual` and `solution.row_dual.size()` entries into `row_dual`, each either 0 (no
    // solution) or the model's column or row count. `primal` and `reduced_costs_ptr` are valid for
    // writes of `num_col` entries and `row_dual_ptr` is valid for writes of `num_row` entries,
    // because the lengths were checked above. The row value pointer is null, which HiGHS skips,
    // and the three buffers are distinct slices.
    let status = unsafe {
        Highs_getSolution(
            handle,
            primal.as_mut_ptr(),
            reduced_costs_ptr,
            ptr::null_mut(),
            row_dual_ptr,
        )
    };
    if status != STATUS_OK {
        return Err(failed("Highs_getSolution", status));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{ResidentModel, thread_count_conflicts};

    #[test]
    fn thread_count_conflicts_only_with_another_count() {
        // The pool belongs to the OS thread, so the test runs on a fresh one.
        std::thread::spawn(|| {
            let mut model = ResidentModel::new().expect("empty model");
            model.set_threads(2);
            model.run().expect("the first run fixes the pool at 2");

            assert!(thread_count_conflicts(3));
            assert!(!thread_count_conflicts(2));
            assert!(!thread_count_conflicts(0));
        })
        .join()
        .expect("the worker does not panic");
    }
}
