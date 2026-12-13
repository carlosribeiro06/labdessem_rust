//! Raw `highs-sys` calls on a solved `HiGHS` model (ADR-020).
//!
//! This is the only module of the crate that may contain unsafe code, and only raw `highs-sys`
//! calls belong here. Each one sits behind a safe function that checks what the call needs and
//! reports a failure as a [`SolverError`]; model logic and result handling stay outside.

use std::ptr;

use highs::SolvedModel;
use highs_sys::{
    Highs_getIntInfoValue, Highs_getNumCol, Highs_getNumRow, Highs_getSolution, HighsInt,
    SOLUTION_STATUS_FEASIBLE, STATUS_OK,
};

use crate::SolverError;

fn failed(function: &str, status: HighsInt) -> SolverError {
    SolverError::InternalError {
        message: format!("{function} returned status {status}"),
        error_code: Some(status),
    }
}

fn size_mismatch(buffer: &str, got: usize, expected: usize) -> SolverError {
    SolverError::InternalError {
        message: format!(
            "Highs_getSolution: {buffer} buffer has {got} entries, the model has {expected}"
        ),
        error_code: None,
    }
}

/// Whether `HiGHS` holds a feasible primal solution for the solved model.
pub(crate) fn primal_solution_feasible(model: &SolvedModel) -> Result<bool, SolverError> {
    let mut solution_status: HighsInt = -1;
    // SAFETY: `model.as_ptr()` is the live HiGHS instance owned by `model`, which stays borrowed
    // for the whole call. The name is a NUL-terminated C string literal that HiGHS reads only
    // during the call, and `solution_status` is a valid, aligned, writable `HighsInt` that HiGHS
    // writes once.
    let status = unsafe {
        Highs_getIntInfoValue(
            model.as_ptr(),
            c"primal_solution_status".as_ptr(),
            &raw mut solution_status,
        )
    };
    if status != STATUS_OK {
        return Err(failed("Highs_getIntInfoValue", status));
    }
    Ok(solution_status == SOLUTION_STATUS_FEASIBLE)
}

/// Copies the primal solution into `primal` and, when given, the row duals into `row_dual`.
///
/// Both buffers are zeroed first, because `HiGHS` writes nothing when it holds no solution.
/// `HiGHS` reports the duals of its own model: the caller applies the sign convention.
///
/// # Errors
///
/// Returns [`SolverError::InternalError`], without writing to any buffer, if a buffer does not
/// have exactly one entry per column (`primal`) or per row (`row_dual`) of the model, or if
/// `HiGHS` returns a status other than OK.
pub(crate) fn read_solution(
    model: &SolvedModel,
    primal: &mut [f64],
    row_dual: Option<&mut [f64]>,
) -> Result<(), SolverError> {
    let handle = model.as_ptr();
    // SAFETY: `handle` is the live HiGHS instance owned by `model`, which stays borrowed for the
    // whole call. Both getters only read the model dimensions.
    let (num_col, num_row) = unsafe { (Highs_getNumCol(handle), Highs_getNumRow(handle)) };
    let num_col = usize::try_from(num_col).map_err(|_| failed("Highs_getNumCol", num_col))?;
    let num_row = usize::try_from(num_row).map_err(|_| failed("Highs_getNumRow", num_row))?;

    if primal.len() != num_col {
        return Err(size_mismatch("primal", primal.len(), num_col));
    }
    if let Some(dual) = row_dual.as_deref()
        && dual.len() != num_row
    {
        return Err(size_mismatch("row dual", dual.len(), num_row));
    }

    primal.fill(0.0);
    let row_dual_ptr = row_dual.map_or(ptr::null_mut(), |dual| {
        dual.fill(0.0);
        dual.as_mut_ptr()
    });
    // SAFETY: `handle` is the live HiGHS instance owned by `model`, which stays borrowed for the
    // whole call, and the call does not retain any pointer. HiGHS copies at most
    // `solution.col_value.size()` entries into `col_value` and `solution.row_dual.size()` entries
    // into `row_dual`, each either 0 (no solution) or the model's column or row count. `primal` is
    // valid for writes of `num_col` entries and `row_dual_ptr` is valid for writes of `num_row`
    // entries, because both lengths were checked above. The other two pointers are null, which
    // HiGHS skips, and the two buffers are distinct slices.
    let status = unsafe {
        Highs_getSolution(
            handle,
            primal.as_mut_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            row_dual_ptr,
        )
    };
    if status != STATUS_OK {
        return Err(failed("Highs_getSolution", status));
    }
    Ok(())
}
