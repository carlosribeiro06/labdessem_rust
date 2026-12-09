//! Safe Rust surface of the C wrapper `csrc/cplex_wrapper.c`, the only code that calls CPLEX.
//!
//! This is the crate's single `unsafe` module (`tests/unsafe_scope.rs` keeps it so). It declares
//! the wrapper's functions and mirrors the wrapper's own codes. It never names a CPLEX constant:
//! the wrapper translates those with the real `cplex.h`. [`CplexHandle`] owns one CPLEX
//! environment and one problem and frees both on drop.
//!
//! Every call below is sound for any argument a safe caller can pass, for three reasons:
//! - each pointer comes from a live slice, and the count passed with it is that slice's length;
//! - matrices are checked with `LpTemplate::validate` / `RowBatch::validate` first, so their
//!   starts are monotone from 0 and their indices in range, and CPLEX reads only inside them;
//! - the wrapper checks, before CPLEX writes a whole solution or basis, that the counts it was
//!   given are the problem's own (`LDW_ERR_DIMENSIONS` otherwise), and CPLEX rejects row and
//!   column indices outside the problem (`CPXERR_INDEX_RANGE`) in every routine that takes them.

#![warn(clippy::undocumented_unsafe_blocks)]

use std::ffi::{CStr, CString, c_char, c_int, c_longlong};
use std::path::Path;
use std::ptr::{self, NonNull};

use crate::profile::{
    CPLEX_NO_LIMIT, CplexAggregator, CplexDualPresolve, CplexLpMethod, CplexMipEmphasis,
    CplexNodeAlgorithm, CplexParallelMode, CplexProbing, CplexScaling, CplexSolutionType,
};
use crate::sparse::MergeBuffers;
use crate::{LpTemplate, RowBatch, VariableDomain};

/// The wrapper's opaque `ldw_cplex`.
#[repr(C)]
struct RawHandle {
    _opaque: [u8; 0],
}

/// Mirrors of the codes `csrc/cplex_wrapper.h` fixes; `tests::codes_match_the_header` keeps the
/// two copies equal.
mod code {
    use std::ffi::c_int;

    pub(super) const OK: c_int = 0;
    pub(super) const ERR_CPLEX: c_int = 1;
    pub(super) const ERR_ROW_BOUNDS: c_int = 2;

    pub(super) const OUTCOME_OPTIMAL: c_int = 0;
    pub(super) const OUTCOME_INFEASIBLE: c_int = 1;
    pub(super) const OUTCOME_UNBOUNDED: c_int = 2;
    pub(super) const OUTCOME_INF_OR_UNBD: c_int = 3;
    pub(super) const OUTCOME_NUMERICAL: c_int = 4;
    pub(super) const OUTCOME_ITERATION_LIMIT: c_int = 5;
    pub(super) const OUTCOME_TIME_LIMIT: c_int = 6;
    pub(super) const OUTCOME_NOT_SOLVED: c_int = 7;
    pub(super) const OUTCOME_UNKNOWN: c_int = 8;
    pub(super) const OUTCOME_DET_TIME_LIMIT: c_int = 9;
    pub(super) const OUTCOME_TREE_MEMORY_LIMIT: c_int = 10;

    pub(super) const BASIS_LOWER: c_int = 0;
    pub(super) const BASIS_BASIC: c_int = 1;
    pub(super) const BASIS_UPPER: c_int = 2;
    pub(super) const BASIS_FREE: c_int = 3;
    pub(super) const BASIS_NONBASIC: c_int = 4;

    pub(super) const PARAM_THREADS: c_int = 0;
    pub(super) const PARAM_PARALLEL_MODE: c_int = 1;
    pub(super) const PARAM_FEASIBILITY_TOL: c_int = 2;
    pub(super) const PARAM_OPTIMALITY_TOL: c_int = 3;
    pub(super) const PARAM_MIP_REL_GAP: c_int = 4;
    pub(super) const PARAM_PRESOLVE: c_int = 5;
    pub(super) const PARAM_LP_METHOD: c_int = 6;
    pub(super) const PARAM_SCREEN_OUTPUT: c_int = 7;
    pub(super) const PARAM_ADVANCE: c_int = 8;
    pub(super) const PARAM_SOLUTION_TYPE: c_int = 9;
    pub(super) const PARAM_BARRIER_CONVERGE_TOL: c_int = 10;
    pub(super) const PARAM_SCALING: c_int = 11;
    pub(super) const PARAM_NUMERICAL_EMPHASIS: c_int = 12;
    pub(super) const PARAM_DUAL_PRESOLVE: c_int = 13;
    pub(super) const PARAM_AGGREGATOR: c_int = 14;
    pub(super) const PARAM_MIP_EMPHASIS: c_int = 15;
    pub(super) const PARAM_MIP_START_ALGORITHM: c_int = 16;
    pub(super) const PARAM_MIP_NODE_ALGORITHM: c_int = 17;
    pub(super) const PARAM_PROBING: c_int = 18;
    pub(super) const PARAM_INTEGRALITY_TOL: c_int = 19;
    pub(super) const PARAM_MIP_ABS_GAP: c_int = 20;
    pub(super) const PARAM_DET_TIME_LIMIT: c_int = 21;
    pub(super) const PARAM_TREE_MEMORY_LIMIT: c_int = 22;
    pub(super) const PARAM_WORK_MEMORY: c_int = 23;

    pub(super) const PARALLEL_DETERMINISTIC: c_int = 0;
    pub(super) const PARALLEL_OPPORTUNISTIC: c_int = 1;
    pub(super) const PARALLEL_AUTO: c_int = 2;

    pub(super) const LP_METHOD_AUTOMATIC: c_int = 0;
    pub(super) const LP_METHOD_PRIMAL: c_int = 1;
    pub(super) const LP_METHOD_DUAL: c_int = 2;
    pub(super) const LP_METHOD_NETWORK: c_int = 3;
    pub(super) const LP_METHOD_BARRIER: c_int = 4;
    pub(super) const LP_METHOD_SIFTING: c_int = 5;
    pub(super) const LP_METHOD_CONCURRENT: c_int = 6;

    pub(super) const MIP_EMPHASIS_BALANCED: c_int = 0;
    pub(super) const MIP_EMPHASIS_FEASIBILITY: c_int = 1;
    pub(super) const MIP_EMPHASIS_OPTIMALITY: c_int = 2;
    pub(super) const MIP_EMPHASIS_BEST_BOUND: c_int = 3;
    pub(super) const MIP_EMPHASIS_HIDDEN_FEASIBILITY: c_int = 4;
    pub(super) const MIP_EMPHASIS_HEURISTIC: c_int = 5;

    pub(super) const SOLUTION_TYPE_AUTOMATIC: c_int = 0;
    pub(super) const SOLUTION_TYPE_BASIC: c_int = 1;
    pub(super) const SOLUTION_TYPE_NONBASIC: c_int = 2;
}

// SAFETY: these declarations match `csrc/cplex_wrapper.h` parameter for parameter (`int` is
// `c_int`, `long long` is `c_longlong`, `char` is `c_char`, `ldw_cplex` is the opaque
// `RawHandle`), and build.rs compiles that wrapper into this crate.
unsafe extern "C" {
    fn ldw_cplex_version(
        version: *mut c_int,
        release: *mut c_int,
        modification: *mut c_int,
        fix: *mut c_int,
    );
    fn ldw_cplex_open(out: *mut *mut RawHandle) -> c_int;
    fn ldw_cplex_close(h: *mut RawHandle);
    fn ldw_cplex_open_log(h: *mut RawHandle, path: *const c_char) -> c_int;
    fn ldw_cplex_log_note(h: *mut RawHandle, line: *const c_char);
    fn ldw_cplex_log_status(h: *mut RawHandle) -> c_int;
    fn ldw_cplex_error_code(h: *const RawHandle) -> c_int;
    fn ldw_cplex_message(h: *const RawHandle) -> *const c_char;
    fn ldw_cplex_set_int(h: *mut RawHandle, param: c_int, value: c_int) -> c_int;
    fn ldw_cplex_set_double(h: *mut RawHandle, param: c_int, value: f64) -> c_int;
    #[cfg(test)]
    fn ldw_cplex_get_int(h: *mut RawHandle, param: c_int, value: *mut c_int) -> c_int;
    #[cfg(test)]
    fn ldw_cplex_get_double(h: *mut RawHandle, param: c_int, value: *mut f64) -> c_int;
    fn ldw_cplex_copy_lp(
        h: *mut RawHandle,
        num_cols: c_int,
        num_rows: c_int,
        objective: *const f64,
        col_starts: *const c_int,
        row_indices: *const c_int,
        values: *const f64,
        col_lower: *const f64,
        col_upper: *const f64,
        row_lower: *const f64,
        row_upper: *const f64,
        binary: *const u8,
        matcnt: *mut c_int,
        lb: *mut f64,
        ub: *mut f64,
        ctype: *mut c_char,
        sense: *mut c_char,
        rhs: *mut f64,
        rngval: *mut f64,
        bad_row: *mut c_int,
    ) -> c_int;
    fn ldw_cplex_add_rows(
        h: *mut RawHandle,
        num_rows: c_int,
        row_starts: *const c_int,
        col_indices: *const c_int,
        values: *const f64,
        row_lower: *const f64,
        row_upper: *const f64,
        sense: *mut c_char,
        rhs: *mut f64,
        rngval: *mut f64,
        range_rows: *mut c_int,
        bad_row: *mut c_int,
    ) -> c_int;
    fn ldw_cplex_chg_row_bounds(
        h: *mut RawHandle,
        count: c_int,
        indices: *const c_int,
        lower: *const f64,
        upper: *const f64,
        sense: *mut c_char,
        rhs: *mut f64,
        rngval: *mut f64,
        range_rows: *mut c_int,
        bad_row: *mut c_int,
    ) -> c_int;
    fn ldw_cplex_chg_col_bounds(
        h: *mut RawHandle,
        count: c_int,
        indices: *const c_int,
        lower: *const f64,
        upper: *const f64,
        pair_index: *mut c_int,
        lu: *mut c_char,
        bd: *mut f64,
    ) -> c_int;
    fn ldw_cplex_optimize(
        h: *mut RawHandle,
        is_mip: c_int,
        outcome: *mut c_int,
        status: *mut c_int,
        simplex_iterations: *mut c_longlong,
        barrier_iterations: *mut c_longlong,
        basic: *mut c_int,
        deterministic_ticks: *mut f64,
    ) -> c_int;
    fn ldw_cplex_mip_progress(
        h: *mut RawHandle,
        nodes: *mut c_longlong,
        has_gap: *mut c_int,
        gap: *mut f64,
    ) -> c_int;
    fn ldw_cplex_get_solution(
        h: *mut RawHandle,
        num_cols: c_int,
        num_rows: c_int,
        with_duals: c_int,
        objective: *mut f64,
        x: *mut f64,
        pi: *mut f64,
        dj: *mut f64,
        sense: *mut c_char,
    ) -> c_int;
    fn ldw_cplex_get_basis(
        h: *mut RawHandle,
        num_cols: c_int,
        num_rows: c_int,
        cstat: *mut c_int,
        rstat: *mut c_int,
        sense: *mut c_char,
    ) -> c_int;
    fn ldw_cplex_copy_basis(
        h: *mut RawHandle,
        num_cols: c_int,
        num_rows: c_int,
        cstat: *mut c_int,
        rstat: *mut c_int,
        sense: *mut c_char,
    ) -> c_int;
}

/// A failed wrapper call: its message, and CPLEX's error code when CPLEX raised it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FfiError {
    pub(crate) message: String,
    pub(crate) code: Option<i32>,
}

impl FfiError {
    fn new(message: String) -> Self {
        Self {
            message,
            code: None,
        }
    }
}

/// One CPLEX parameter the backend sets, with its value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Setting {
    Threads(u32),
    ParallelMode(CplexParallelMode),
    FeasibilityTolerance(f64),
    OptimalityTolerance(f64),
    MipRelativeGap(f64),
    Presolve(bool),
    LpMethod(CplexLpMethod),
    SolutionType(CplexSolutionType),
    ScreenOutput(bool),
    /// `CPXPARAM_Advance` at 1 (use the installed basis) or 0 (ignore all starting information).
    Advance(bool),
    BarrierConvergenceTolerance(f64),
    Scaling(CplexScaling),
    NumericalEmphasis(bool),
    DualPresolve(CplexDualPresolve),
    Aggregator(CplexAggregator),
    MipEmphasis(CplexMipEmphasis),
    MipStartAlgorithm(CplexLpMethod),
    MipNodeAlgorithm(CplexNodeAlgorithm),
    Probing(CplexProbing),
    IntegralityTolerance(f64),
    MipAbsoluteGap(f64),
    /// `None` sets CPLEX's no-limit value.
    DeterministicTimeLimit(Option<f64>),
    /// `None` sets CPLEX's no-limit value.
    TreeMemoryLimit(Option<f64>),
    WorkMemory(f64),
}

/// What the CPLEX solution status says about a solve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Optimal,
    Infeasible,
    Unbounded,
    InfeasibleOrUnbounded,
    Numerical,
    IterationLimit,
    TimeLimit,
    /// The deterministic time limit stopped the solve.
    DeterministicTimeLimit,
    /// The tree memory limit stopped the MIP solve.
    TreeMemoryLimit,
    /// A known status that stops short of an answer (aborts, limits labdessem does not set,
    /// CPLEX failures, feasible but not proved optimal).
    NotSolved,
    /// A status the wrapper does not know.
    Unknown,
}

/// The result of one `CPXlpopt`/`CPXmipopt` run.
#[derive(Debug, Clone)]
pub(crate) struct Optimized {
    pub(crate) outcome: Outcome,
    /// The raw CPLEX solution status.
    pub(crate) status: i32,
    /// CPLEX's text for `status`.
    pub(crate) status_text: String,
    /// Simplex iterations of this run: `CPXgetmipitcnt` for a MIP; for an LP `CPXgetitcnt`, which
    /// after the barrier counts the crossover's iterations.
    pub(crate) simplex_iterations: u64,
    /// Barrier iterations of this run (`CPXgetbaritcnt`): 0 when an LP was solved by simplex,
    /// `None` for a MIP.
    pub(crate) barrier_iterations: Option<u64>,
    /// Whether the outcome is optimal and the solution basic (`CPXsolninfo`), so that it has a
    /// basis to read.
    pub(crate) basic: bool,
    /// Deterministic time of this run, in ticks: the difference of `CPXgetdettime` around it.
    pub(crate) deterministic_ticks: f64,
    /// Branch-and-bound progress of a MIP run; `None` for an LP.
    pub(crate) mip: Option<MipProgress>,
}

/// Where the branch and bound of one `CPXmipopt` run ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MipProgress {
    /// Nodes processed (`CPXgetnodecnt`).
    pub(crate) nodes: u64,
    /// Relative gap of the incumbent (`CPXgetmiprelgap`); `None` without an incumbent.
    pub(crate) relative_gap: Option<f64>,
}

/// Owns one CPLEX environment and one problem object, and the scratch arrays the wrapper fills.
pub(crate) struct CplexHandle {
    raw: NonNull<RawHandle>,
    scratch: Scratch,
}

// SAFETY: the handle exclusively owns its CPLEX environment and problem; no other pointer to
// them exists. CPLEX allows an environment to be used from any thread, one thread at a time,
// which `&mut self` on every call that touches CPLEX guarantees; moving the handle to another
// thread moves that sole access with it. `CplexHandle` is not `Sync`.
unsafe impl Send for CplexHandle {}

/// Grow-only buffers lent to the wrapper; sized at `load_model` and reused by every later call.
#[derive(Default)]
struct Scratch {
    ints: [Vec<c_int>; 2],
    chars: [Vec<c_char>; 2],
    doubles: [Vec<f64>; 4],
    flags: Vec<u8>,
    /// A note for the log, NUL-terminated.
    text: Vec<u8>,
    /// The matrix of a model or row batch with repeated entries summed, which CPLEX requires.
    merge: MergeBuffers,
}

/// The first `len` entries of `buffer`, growing it if needed (it never shrinks).
fn grown<T: Copy + Default>(buffer: &mut Vec<T>, len: usize) -> &mut [T] {
    if buffer.len() < len {
        buffer.resize(len, T::default());
    }
    &mut buffer[..len]
}

/// `n` as a C `int`, the index type of the CPLEX callable library.
fn c_count(n: usize, what: &str) -> Result<c_int, FfiError> {
    c_int::try_from(n).map_err(|_| {
        FfiError::new(format!(
            "{n} {what} exceed CPLEX's index range (at most {} per call)",
            c_int::MAX
        ))
    })
}

/// A count CPLEX reported, which cannot be negative.
fn count(what: &str, n: c_longlong) -> Result<u64, FfiError> {
    u64::try_from(n).map_err(|_| FfiError::new(format!("CPLEX reported {n} {what}")))
}

/// Version of the CPLEX headers the wrapper was compiled against, as `V.R.M.F`.
pub(crate) fn version() -> String {
    let (mut version, mut release, mut modification, mut fix) = (0, 0, 0, 0);
    // SAFETY: four valid, exclusive out-pointers; the function only writes through them.
    unsafe {
        ldw_cplex_version(
            &raw mut version,
            &raw mut release,
            &raw mut modification,
            &raw mut fix,
        );
    }
    format!("{version}.{release}.{modification}.{fix}")
}

fn parallel_code(mode: CplexParallelMode) -> c_int {
    match mode {
        CplexParallelMode::Deterministic => code::PARALLEL_DETERMINISTIC,
        CplexParallelMode::Opportunistic => code::PARALLEL_OPPORTUNISTIC,
        CplexParallelMode::Auto => code::PARALLEL_AUTO,
    }
}

fn lp_method_code(method: CplexLpMethod) -> c_int {
    match method {
        CplexLpMethod::Automatic => code::LP_METHOD_AUTOMATIC,
        CplexLpMethod::Primal => code::LP_METHOD_PRIMAL,
        CplexLpMethod::Dual => code::LP_METHOD_DUAL,
        CplexLpMethod::Network => code::LP_METHOD_NETWORK,
        CplexLpMethod::Barrier => code::LP_METHOD_BARRIER,
        CplexLpMethod::Sifting => code::LP_METHOD_SIFTING,
        CplexLpMethod::Concurrent => code::LP_METHOD_CONCURRENT,
    }
}

fn node_algorithm_code(method: CplexNodeAlgorithm) -> c_int {
    match method {
        CplexNodeAlgorithm::Automatic => code::LP_METHOD_AUTOMATIC,
        CplexNodeAlgorithm::Primal => code::LP_METHOD_PRIMAL,
        CplexNodeAlgorithm::Dual => code::LP_METHOD_DUAL,
        CplexNodeAlgorithm::Network => code::LP_METHOD_NETWORK,
        CplexNodeAlgorithm::Barrier => code::LP_METHOD_BARRIER,
        CplexNodeAlgorithm::Sifting => code::LP_METHOD_SIFTING,
    }
}

fn mip_emphasis_code(emphasis: CplexMipEmphasis) -> c_int {
    match emphasis {
        CplexMipEmphasis::Balanced => code::MIP_EMPHASIS_BALANCED,
        CplexMipEmphasis::Feasibility => code::MIP_EMPHASIS_FEASIBILITY,
        CplexMipEmphasis::Optimality => code::MIP_EMPHASIS_OPTIMALITY,
        CplexMipEmphasis::BestBound => code::MIP_EMPHASIS_BEST_BOUND,
        CplexMipEmphasis::HiddenFeasibility => code::MIP_EMPHASIS_HIDDEN_FEASIBILITY,
        CplexMipEmphasis::Heuristic => code::MIP_EMPHASIS_HEURISTIC,
    }
}

/// The number IBM documents for `scaling` (`cplex.h` names none).
fn scaling_value(scaling: CplexScaling) -> c_int {
    match scaling {
        CplexScaling::None => -1,
        CplexScaling::Equilibration => 0,
        CplexScaling::Aggressive => 1,
    }
}

/// The number IBM documents for `dual` (`cplex.h` names none).
fn dual_presolve_value(dual: CplexDualPresolve) -> c_int {
    match dual {
        CplexDualPresolve::Off => -1,
        CplexDualPresolve::Automatic => 0,
        CplexDualPresolve::On => 1,
    }
}

/// The number IBM documents for `probing` (`cplex.h` names none).
fn probing_value(probing: CplexProbing) -> c_int {
    match probing {
        CplexProbing::Off => -1,
        CplexProbing::Automatic => 0,
        CplexProbing::Moderate => 1,
        CplexProbing::Aggressive => 2,
        CplexProbing::VeryAggressive => 3,
    }
}

/// The number IBM documents for `aggregator`: -1 automatic, 0 off, or the passes.
fn aggregator_value(aggregator: CplexAggregator) -> Result<c_int, FfiError> {
    match aggregator {
        CplexAggregator::Automatic => Ok(-1),
        CplexAggregator::Off => Ok(0),
        CplexAggregator::Passes(passes) => c_int::try_from(passes.get()).map_err(|_| {
            FfiError::new(format!(
                "aggregator passes = {passes} exceeds CPLEX's range (at most {})",
                c_int::MAX
            ))
        }),
    }
}

/// A limit as CPLEX takes it: its value, or CPLEX's no-limit value for `None`.
fn limit_value(limit: Option<f64>) -> f64 {
    limit.unwrap_or(CPLEX_NO_LIMIT)
}

fn solution_type_code(solution_type: CplexSolutionType) -> c_int {
    match solution_type {
        CplexSolutionType::Automatic => code::SOLUTION_TYPE_AUTOMATIC,
        CplexSolutionType::Basic => code::SOLUTION_TYPE_BASIC,
        CplexSolutionType::NonBasic => code::SOLUTION_TYPE_NONBASIC,
    }
}

fn outcome_from_code(outcome: c_int) -> Result<Outcome, FfiError> {
    match outcome {
        code::OUTCOME_OPTIMAL => Ok(Outcome::Optimal),
        code::OUTCOME_INFEASIBLE => Ok(Outcome::Infeasible),
        code::OUTCOME_UNBOUNDED => Ok(Outcome::Unbounded),
        code::OUTCOME_INF_OR_UNBD => Ok(Outcome::InfeasibleOrUnbounded),
        code::OUTCOME_NUMERICAL => Ok(Outcome::Numerical),
        code::OUTCOME_ITERATION_LIMIT => Ok(Outcome::IterationLimit),
        code::OUTCOME_TIME_LIMIT => Ok(Outcome::TimeLimit),
        code::OUTCOME_DET_TIME_LIMIT => Ok(Outcome::DeterministicTimeLimit),
        code::OUTCOME_TREE_MEMORY_LIMIT => Ok(Outcome::TreeMemoryLimit),
        code::OUTCOME_NOT_SOLVED => Ok(Outcome::NotSolved),
        code::OUTCOME_UNKNOWN => Ok(Outcome::Unknown),
        other => Err(FfiError::new(format!(
            "the CPLEX wrapper returned outcome code {other}, which this build does not know"
        ))),
    }
}

/// The `BasisStatus` discriminant of a wrapper basis code.
fn basis_status_from_code(status: c_int) -> Result<crate::BasisStatus, FfiError> {
    use crate::BasisStatus;
    match status {
        code::BASIS_LOWER => Ok(BasisStatus::Lower),
        code::BASIS_BASIC => Ok(BasisStatus::Basic),
        code::BASIS_UPPER => Ok(BasisStatus::Upper),
        code::BASIS_FREE => Ok(BasisStatus::Free),
        code::BASIS_NONBASIC => Ok(BasisStatus::NonBasic),
        other => Err(FfiError::new(format!(
            "the CPLEX wrapper returned basis code {other}, which this build does not know"
        ))),
    }
}

fn basis_code(status: crate::BasisStatus) -> c_int {
    use crate::BasisStatus;
    match status {
        BasisStatus::Lower => code::BASIS_LOWER,
        BasisStatus::Basic => code::BASIS_BASIC,
        BasisStatus::Upper => code::BASIS_UPPER,
        BasisStatus::Free => code::BASIS_FREE,
        BasisStatus::NonBasic => code::BASIS_NONBASIC,
    }
}

impl CplexHandle {
    /// Opens a CPLEX environment (checking out a license) and an empty problem.
    pub(crate) fn open() -> Result<Self, FfiError> {
        let mut raw = ptr::null_mut();
        // SAFETY: `raw` is a valid, exclusive out-pointer; the wrapper stores a handle or NULL.
        let rc = unsafe { ldw_cplex_open(&raw mut raw) };
        let Some(raw) = NonNull::new(raw) else {
            return Err(FfiError::new(
                "out of memory allocating the CPLEX handle".to_string(),
            ));
        };
        // Built before the check so that a failed open is closed by `Drop`.
        let handle = Self {
            raw,
            scratch: Scratch::default(),
        };
        handle.check(rc)?;
        Ok(handle)
    }

    /// Sends every CPLEX message from now on to the file at `path`, created or truncated, each
    /// one written and flushed as it arrives. The error gives the reason, not the path.
    pub(crate) fn open_log(&mut self, path: &Path) -> Result<(), FfiError> {
        let c_path = CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| FfiError::new("the path holds a NUL byte".to_string()))?;
        // SAFETY: live, exclusively borrowed handle; `c_path` is NUL-terminated and outlives the
        // call, and the wrapper keeps its own copy of it.
        let rc = unsafe { ldw_cplex_open_log(self.raw.as_ptr(), c_path.as_ptr()) };
        self.check(rc)
    }

    /// Writes `note` and a newline to the log, flushed, or nothing without a log. A NUL byte
    /// ends the note there. A failed write shows in the next [`CplexHandle::log_status`].
    pub(crate) fn log_note(&mut self, note: &str) {
        let text = &mut self.scratch.text;
        text.clear();
        text.extend_from_slice(note.as_bytes());
        text.push(0);
        let Ok(line) = CStr::from_bytes_until_nul(text) else {
            return;
        };
        // SAFETY: live, exclusively borrowed handle; `line` is NUL-terminated and outlives the
        // call, which only reads it.
        unsafe { ldw_cplex_log_note(self.raw.as_ptr(), line.as_ptr()) };
    }

    /// `Ok` while every write to the log has succeeded, or without a log; after a failed one,
    /// the reason of the first failure.
    pub(crate) fn log_status(&mut self) -> Result<(), FfiError> {
        // SAFETY: live, exclusively borrowed handle.
        let rc = unsafe { ldw_cplex_log_status(self.raw.as_ptr()) };
        self.check(rc)
    }

    /// `Ok` for `LDW_OK`; otherwise the wrapper's message, with CPLEX's code for `LDW_ERR_CPLEX`.
    fn check(&self, rc: c_int) -> Result<(), FfiError> {
        if rc == code::OK {
            return Ok(());
        }
        // SAFETY: `self.raw` is live. Both calls only read the handle; the message pointer is a
        // NUL-terminated buffer inside it, copied here before any other call can change it.
        let (message, cplex_code) = unsafe {
            let message = CStr::from_ptr(ldw_cplex_message(self.raw.as_ptr()))
                .to_string_lossy()
                .into_owned();
            (message, ldw_cplex_error_code(self.raw.as_ptr()))
        };
        Err(FfiError {
            message,
            code: (rc == code::ERR_CPLEX && cplex_code != 0).then_some(cplex_code),
        })
    }

    /// Sets one CPLEX parameter.
    pub(crate) fn set(&mut self, setting: Setting) -> Result<(), FfiError> {
        let raw = self.raw.as_ptr();
        let (param, value) = match setting {
            Setting::Threads(threads) => (code::PARAM_THREADS, c_count_threads(threads)?),
            Setting::ParallelMode(mode) => (code::PARAM_PARALLEL_MODE, parallel_code(mode)),
            Setting::Presolve(on) => (code::PARAM_PRESOLVE, c_int::from(on)),
            Setting::LpMethod(method) => (code::PARAM_LP_METHOD, lp_method_code(method)),
            Setting::SolutionType(solution_type) => {
                (code::PARAM_SOLUTION_TYPE, solution_type_code(solution_type))
            }
            Setting::ScreenOutput(on) => (code::PARAM_SCREEN_OUTPUT, c_int::from(on)),
            Setting::Advance(on) => (code::PARAM_ADVANCE, c_int::from(on)),
            Setting::Scaling(scaling) => (code::PARAM_SCALING, scaling_value(scaling)),
            Setting::NumericalEmphasis(on) => (code::PARAM_NUMERICAL_EMPHASIS, c_int::from(on)),
            Setting::DualPresolve(dual) => (code::PARAM_DUAL_PRESOLVE, dual_presolve_value(dual)),
            Setting::Aggregator(aggregator) => {
                (code::PARAM_AGGREGATOR, aggregator_value(aggregator)?)
            }
            Setting::MipEmphasis(emphasis) => {
                (code::PARAM_MIP_EMPHASIS, mip_emphasis_code(emphasis))
            }
            Setting::MipStartAlgorithm(method) => {
                (code::PARAM_MIP_START_ALGORITHM, lp_method_code(method))
            }
            Setting::MipNodeAlgorithm(method) => {
                (code::PARAM_MIP_NODE_ALGORITHM, node_algorithm_code(method))
            }
            Setting::Probing(probing) => (code::PARAM_PROBING, probing_value(probing)),
            Setting::FeasibilityTolerance(value) => {
                return self.set_double(code::PARAM_FEASIBILITY_TOL, value);
            }
            Setting::OptimalityTolerance(value) => {
                return self.set_double(code::PARAM_OPTIMALITY_TOL, value);
            }
            Setting::MipRelativeGap(value) => {
                return self.set_double(code::PARAM_MIP_REL_GAP, value);
            }
            Setting::BarrierConvergenceTolerance(value) => {
                return self.set_double(code::PARAM_BARRIER_CONVERGE_TOL, value);
            }
            Setting::IntegralityTolerance(value) => {
                return self.set_double(code::PARAM_INTEGRALITY_TOL, value);
            }
            Setting::MipAbsoluteGap(value) => {
                return self.set_double(code::PARAM_MIP_ABS_GAP, value);
            }
            Setting::DeterministicTimeLimit(limit) => {
                return self.set_double(code::PARAM_DET_TIME_LIMIT, limit_value(limit));
            }
            Setting::TreeMemoryLimit(limit) => {
                return self.set_double(code::PARAM_TREE_MEMORY_LIMIT, limit_value(limit));
            }
            Setting::WorkMemory(value) => return self.set_double(code::PARAM_WORK_MEMORY, value),
        };
        // SAFETY: `raw` is live and exclusively borrowed through `&mut self`; plain values only.
        let rc = unsafe { ldw_cplex_set_int(raw, param, value) };
        self.check(rc)
    }

    fn set_double(&mut self, param: c_int, value: f64) -> Result<(), FfiError> {
        // SAFETY: the handle is live and exclusively borrowed; plain values only.
        let rc = unsafe { ldw_cplex_set_double(self.raw.as_ptr(), param, value) };
        self.check(rc)
    }

    /// Reads back from CPLEX every parameter a `CplexProfile` sets.
    #[cfg(test)]
    pub(crate) fn read_profile(&mut self) -> Result<crate::CplexProfile, FfiError> {
        const MODES: [CplexParallelMode; 3] = [
            CplexParallelMode::Deterministic,
            CplexParallelMode::Opportunistic,
            CplexParallelMode::Auto,
        ];
        const METHODS: [CplexLpMethod; 7] = [
            CplexLpMethod::Automatic,
            CplexLpMethod::Primal,
            CplexLpMethod::Dual,
            CplexLpMethod::Network,
            CplexLpMethod::Barrier,
            CplexLpMethod::Sifting,
            CplexLpMethod::Concurrent,
        ];
        const SOLUTION_TYPES: [CplexSolutionType; 3] = [
            CplexSolutionType::Automatic,
            CplexSolutionType::Basic,
            CplexSolutionType::NonBasic,
        ];
        const SCALINGS: [CplexScaling; 3] = [
            CplexScaling::None,
            CplexScaling::Equilibration,
            CplexScaling::Aggressive,
        ];
        const DUAL_PRESOLVES: [CplexDualPresolve; 3] = [
            CplexDualPresolve::Automatic,
            CplexDualPresolve::Off,
            CplexDualPresolve::On,
        ];
        const EMPHASES: [CplexMipEmphasis; 6] = [
            CplexMipEmphasis::Balanced,
            CplexMipEmphasis::Feasibility,
            CplexMipEmphasis::Optimality,
            CplexMipEmphasis::BestBound,
            CplexMipEmphasis::HiddenFeasibility,
            CplexMipEmphasis::Heuristic,
        ];
        const NODE_ALGORITHMS: [CplexNodeAlgorithm; 6] = [
            CplexNodeAlgorithm::Automatic,
            CplexNodeAlgorithm::Primal,
            CplexNodeAlgorithm::Dual,
            CplexNodeAlgorithm::Network,
            CplexNodeAlgorithm::Barrier,
            CplexNodeAlgorithm::Sifting,
        ];
        const PROBINGS: [CplexProbing; 5] = [
            CplexProbing::Off,
            CplexProbing::Automatic,
            CplexProbing::Moderate,
            CplexProbing::Aggressive,
            CplexProbing::VeryAggressive,
        ];
        let unknown = |what: &str, value: c_int| FfiError::new(format!("{what}: code {value}"));
        let limit = |value: f64| (value < CPLEX_NO_LIMIT).then_some(value);
        let threads = self.get_int(code::PARAM_THREADS)?;
        let mode = self.get_int(code::PARAM_PARALLEL_MODE)?;
        let method = self.get_int(code::PARAM_LP_METHOD)?;
        let solution_type = self.get_int(code::PARAM_SOLUTION_TYPE)?;
        let scaling = self.get_int(code::PARAM_SCALING)?;
        let dual_presolve = self.get_int(code::PARAM_DUAL_PRESOLVE)?;
        let aggregator = self.get_int(code::PARAM_AGGREGATOR)?;
        let emphasis = self.get_int(code::PARAM_MIP_EMPHASIS)?;
        let start = self.get_int(code::PARAM_MIP_START_ALGORITHM)?;
        let node = self.get_int(code::PARAM_MIP_NODE_ALGORITHM)?;
        let probing = self.get_int(code::PARAM_PROBING)?;
        Ok(crate::CplexProfile {
            threads: u32::try_from(threads).map_err(|_| unknown("threads", threads))?,
            parallel_mode: MODES
                .into_iter()
                .find(|&m| parallel_code(m) == mode)
                .ok_or_else(|| unknown("parallel mode", mode))?,
            feasibility_tolerance: self.get_double(code::PARAM_FEASIBILITY_TOL)?,
            optimality_tolerance: self.get_double(code::PARAM_OPTIMALITY_TOL)?,
            mip_relative_gap: self.get_double(code::PARAM_MIP_REL_GAP)?,
            presolve: self.get_int(code::PARAM_PRESOLVE)? != 0,
            lp_method: METHODS
                .into_iter()
                .find(|&m| lp_method_code(m) == method)
                .ok_or_else(|| unknown("LP method", method))?,
            solution_type: SOLUTION_TYPES
                .into_iter()
                .find(|&t| solution_type_code(t) == solution_type)
                .ok_or_else(|| unknown("solution type", solution_type))?,
            screen_output: self.get_int(code::PARAM_SCREEN_OUTPUT)? != 0,
            barrier_convergence_tolerance: self.get_double(code::PARAM_BARRIER_CONVERGE_TOL)?,
            scaling: SCALINGS
                .into_iter()
                .find(|&s| scaling_value(s) == scaling)
                .ok_or_else(|| unknown("scaling", scaling))?,
            numerical_emphasis: self.get_int(code::PARAM_NUMERICAL_EMPHASIS)? != 0,
            dual_presolve: DUAL_PRESOLVES
                .into_iter()
                .find(|&d| dual_presolve_value(d) == dual_presolve)
                .ok_or_else(|| unknown("dual presolve", dual_presolve))?,
            aggregator: match aggregator {
                -1 => CplexAggregator::Automatic,
                0 => CplexAggregator::Off,
                passes => u32::try_from(passes)
                    .ok()
                    .and_then(std::num::NonZeroU32::new)
                    .map(CplexAggregator::Passes)
                    .ok_or_else(|| unknown("aggregator", passes))?,
            },
            mip_emphasis: EMPHASES
                .into_iter()
                .find(|&e| mip_emphasis_code(e) == emphasis)
                .ok_or_else(|| unknown("MIP emphasis", emphasis))?,
            mip_start_algorithm: METHODS
                .into_iter()
                .find(|&m| lp_method_code(m) == start)
                .ok_or_else(|| unknown("MIP start algorithm", start))?,
            mip_node_algorithm: NODE_ALGORITHMS
                .into_iter()
                .find(|&m| node_algorithm_code(m) == node)
                .ok_or_else(|| unknown("MIP node algorithm", node))?,
            probing: PROBINGS
                .into_iter()
                .find(|&p| probing_value(p) == probing)
                .ok_or_else(|| unknown("probing", probing))?,
            integrality_tolerance: self.get_double(code::PARAM_INTEGRALITY_TOL)?,
            mip_absolute_gap: self.get_double(code::PARAM_MIP_ABS_GAP)?,
            deterministic_time_limit: limit(self.get_double(code::PARAM_DET_TIME_LIMIT)?),
            tree_memory_limit: limit(self.get_double(code::PARAM_TREE_MEMORY_LIMIT)?),
            work_memory: self.get_double(code::PARAM_WORK_MEMORY)?,
        })
    }

    /// Reads back `CPXPARAM_Advance`: whether the next optimize uses the installed basis.
    #[cfg(test)]
    pub(crate) fn read_advance(&mut self) -> Result<bool, FfiError> {
        Ok(self.get_int(code::PARAM_ADVANCE)? != 0)
    }

    #[cfg(test)]
    fn get_int(&mut self, param: c_int) -> Result<c_int, FfiError> {
        let mut value: c_int = 0;
        // SAFETY: live, exclusively borrowed handle; `value` is a valid out-pointer.
        let rc = unsafe { ldw_cplex_get_int(self.raw.as_ptr(), param, &raw mut value) };
        self.check(rc)?;
        Ok(value)
    }

    #[cfg(test)]
    fn get_double(&mut self, param: c_int) -> Result<f64, FfiError> {
        let mut value = 0.0;
        // SAFETY: live, exclusively borrowed handle; `value` is a valid out-pointer.
        let rc = unsafe { ldw_cplex_get_double(self.raw.as_ptr(), param, &raw mut value) };
        self.check(rc)?;
        Ok(value)
    }

    /// Replaces the problem with `template` (minimized). Returns whether it is a MIP, which it is
    /// when a column is binary. A row repeated within a column is loaded as the sum of its
    /// entries, which `CPXcopylp` would otherwise reject.
    pub(crate) fn copy_lp(&mut self, template: &LpTemplate) -> Result<bool, FfiError> {
        template
            .validate()
            .map_err(|e| FfiError::new(format!("invalid LpTemplate: {e}")))?;
        let num_cols = c_count(template.num_cols, "columns")?;
        let num_rows = c_count(template.num_rows, "rows")?;
        let (cols, rows) = (template.num_cols, template.num_rows);
        let (col_starts, row_indices, values) = self
            .scratch
            .merge
            .merge(
                &template.col_starts,
                &template.row_indices,
                &template.values,
                rows,
            )
            .map_err(|e| FfiError::new(format!("invalid LpTemplate: {e}")))?;

        let is_mip = template.col_domains.contains(&VariableDomain::Binary);
        let flags = grown(&mut self.scratch.flags, cols);
        for (flag, domain) in flags.iter_mut().zip(&template.col_domains) {
            *flag = u8::from(*domain == VariableDomain::Binary);
        }
        let binary = if is_mip { flags.as_ptr() } else { ptr::null() };

        let [matcnt, _] = &mut self.scratch.ints;
        let [ctype, sense] = &mut self.scratch.chars;
        let [lb, ub, rhs, rngval] = &mut self.scratch.doubles;
        let mut bad_row: c_int = 0;
        // SAFETY: the handle is live and exclusively borrowed. `validate` passed, so every bound
        // and objective array has the length the counts imply; `merge` succeeded, so `col_starts`
        // holds `num_cols + 1` starts monotone from 0 to `row_indices.len() == values.len()`, with
        // row indices below `num_rows`, each at most once per column. Each scratch slice holds the
        // `num_cols` or `num_rows` entries the wrapper writes; `binary` is NULL or `num_cols`
        // flags.
        let rc = unsafe {
            ldw_cplex_copy_lp(
                self.raw.as_ptr(),
                num_cols,
                num_rows,
                template.objective.as_ptr(),
                col_starts.as_ptr(),
                row_indices.as_ptr(),
                values.as_ptr(),
                template.col_lower.as_ptr(),
                template.col_upper.as_ptr(),
                template.row_lower.as_ptr(),
                template.row_upper.as_ptr(),
                binary,
                grown(matcnt, cols).as_mut_ptr(),
                grown(lb, cols).as_mut_ptr(),
                grown(ub, cols).as_mut_ptr(),
                grown(ctype, cols).as_mut_ptr(),
                grown(sense, rows).as_mut_ptr(),
                grown(rhs, rows).as_mut_ptr(),
                grown(rngval, rows).as_mut_ptr(),
                &raw mut bad_row,
            )
        };
        if rc == code::ERR_ROW_BOUNDS {
            return Err(row_bounds_error(
                bad_row,
                &template.row_lower,
                &template.row_upper,
                |i| format!("row {i}"),
            ));
        }
        self.check(rc)?;
        Ok(is_mip)
    }

    /// Appends `rows`; `num_cols` is the column count of the resident problem. A column repeated
    /// within a row is added as the sum of its entries, which `CPXaddrows` would otherwise reject.
    pub(crate) fn add_rows(&mut self, rows: &RowBatch, num_cols: usize) -> Result<(), FfiError> {
        rows.validate(num_cols)
            .map_err(|e| FfiError::new(format!("invalid RowBatch: {e}")))?;
        let count = c_count(rows.num_rows, "rows")?;
        let n = rows.num_rows;
        let (row_starts, col_indices, values) = self
            .scratch
            .merge
            .merge(&rows.row_starts, &rows.col_indices, &rows.values, num_cols)
            .map_err(|e| FfiError::new(format!("invalid RowBatch: {e}")))?;

        let [_, range_rows] = &mut self.scratch.ints;
        let [sense, _] = &mut self.scratch.chars;
        let [_, _, rhs, rngval] = &mut self.scratch.doubles;
        let mut bad_row: c_int = 0;
        // SAFETY: live, exclusively borrowed handle. `validate` passed, so the bound arrays hold
        // `n` entries; `merge` succeeded, so `row_starts` holds `n + 1` starts monotone from 0 to
        // `col_indices.len() == values.len()`, with column indices below `num_cols`, each at most
        // once per row. Each scratch slice holds the `n` entries the wrapper writes. CPLEX also
        // rejects a column index outside the problem.
        let rc = unsafe {
            ldw_cplex_add_rows(
                self.raw.as_ptr(),
                count,
                row_starts.as_ptr(),
                col_indices.as_ptr(),
                values.as_ptr(),
                rows.row_lower.as_ptr(),
                rows.row_upper.as_ptr(),
                grown(sense, n).as_mut_ptr(),
                grown(rhs, n).as_mut_ptr(),
                grown(rngval, n).as_mut_ptr(),
                grown(range_rows, n).as_mut_ptr(),
                &raw mut bad_row,
            )
        };
        if rc == code::ERR_ROW_BOUNDS {
            return Err(row_bounds_error(
                bad_row,
                &rows.row_lower,
                &rows.row_upper,
                |i| format!("row {i} of the appended batch"),
            ));
        }
        self.check(rc)
    }

    /// Sets the bounds of rows `indices`, changing their sense where needed. Nothing changes when
    /// a row's bounds admit no value.
    pub(crate) fn chg_row_bounds(
        &mut self,
        indices: &[usize],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), FfiError> {
        let n = check_lengths(indices, lower, upper)?;
        let count = c_count(n, "row bounds")?;

        let [c_indices, range_rows] = &mut self.scratch.ints;
        let c_indices = to_c_indices(indices, grown(c_indices, n))?;
        let [sense, _] = &mut self.scratch.chars;
        let [_, _, rhs, rngval] = &mut self.scratch.doubles;
        let mut bad_row: c_int = 0;
        // SAFETY: live, exclusively borrowed handle. `indices`, `lower` and `upper` all hold `n`
        // entries (checked above) and every scratch slice holds the `n` entries the wrapper
        // writes. CPLEX rejects an index outside the problem.
        let rc = unsafe {
            ldw_cplex_chg_row_bounds(
                self.raw.as_ptr(),
                count,
                c_indices.as_ptr(),
                lower.as_ptr(),
                upper.as_ptr(),
                grown(sense, n).as_mut_ptr(),
                grown(rhs, n).as_mut_ptr(),
                grown(rngval, n).as_mut_ptr(),
                grown(range_rows, n).as_mut_ptr(),
                &raw mut bad_row,
            )
        };
        if rc == code::ERR_ROW_BOUNDS {
            return Err(row_bounds_error(bad_row, lower, upper, |i| {
                format!("row {}", indices[i])
            }));
        }
        self.check(rc)
    }

    /// Sets the bounds of columns `indices`.
    pub(crate) fn chg_col_bounds(
        &mut self,
        indices: &[usize],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), FfiError> {
        let n = check_lengths(indices, lower, upper)?;
        let count = c_count(n, "column bounds")?;
        let pairs = n.checked_mul(2).ok_or_else(|| {
            FfiError::new(format!("{n} column bounds exceed CPLEX's index range"))
        })?;
        c_count(pairs, "column bound entries")?;

        let [c_indices, pair_index] = &mut self.scratch.ints;
        let c_indices = to_c_indices(indices, grown(c_indices, n))?;
        let [lu, _] = &mut self.scratch.chars;
        let [bd, _, _, _] = &mut self.scratch.doubles;
        // SAFETY: live, exclusively borrowed handle. `indices`, `lower` and `upper` hold `n`
        // entries (checked above); the scratch slices hold the `2 n` entries the wrapper writes,
        // and `2 n` fits a C int. CPLEX rejects an index outside the problem.
        let rc = unsafe {
            ldw_cplex_chg_col_bounds(
                self.raw.as_ptr(),
                count,
                c_indices.as_ptr(),
                lower.as_ptr(),
                upper.as_ptr(),
                grown(pair_index, pairs).as_mut_ptr(),
                grown(lu, pairs).as_mut_ptr(),
                grown(bd, pairs).as_mut_ptr(),
            )
        };
        self.check(rc)
    }

    /// Runs `CPXmipopt` (`is_mip`) or `CPXlpopt` on the resident problem.
    pub(crate) fn optimize(&mut self, is_mip: bool) -> Result<Optimized, FfiError> {
        let (mut outcome, mut status, mut basic): (c_int, c_int, c_int) = (0, 0, 0);
        let (mut simplex, mut barrier): (c_longlong, c_longlong) = (0, 0);
        let mut ticks = 0.0_f64;
        // SAFETY: live, exclusively borrowed handle; six valid out-pointers.
        let rc = unsafe {
            ldw_cplex_optimize(
                self.raw.as_ptr(),
                c_int::from(is_mip),
                &raw mut outcome,
                &raw mut status,
                &raw mut simplex,
                &raw mut barrier,
                &raw mut basic,
                &raw mut ticks,
            )
        };
        self.check(rc)?;
        let simplex_iterations = count("simplex iterations", simplex)?;
        let barrier_iterations = if is_mip {
            None
        } else {
            Some(count("barrier iterations", barrier)?)
        };
        let mip = if is_mip {
            Some(self.mip_progress()?)
        } else {
            None
        };
        // SAFETY: live handle; the status text is a NUL-terminated buffer inside it, copied now.
        let status_text = unsafe { CStr::from_ptr(ldw_cplex_message(self.raw.as_ptr())) }
            .to_string_lossy()
            .into_owned();
        Ok(Optimized {
            outcome: outcome_from_code(outcome)?,
            status,
            status_text,
            simplex_iterations,
            barrier_iterations,
            basic: basic != 0,
            deterministic_ticks: ticks,
            mip,
        })
    }

    /// Reads where the branch and bound of the last `CPXmipopt` run ended.
    fn mip_progress(&mut self) -> Result<MipProgress, FfiError> {
        let (mut nodes, mut has_gap, mut gap): (c_longlong, c_int, f64) = (0, 0, 0.0);
        // SAFETY: live, exclusively borrowed handle; three valid out-pointers.
        let rc = unsafe {
            ldw_cplex_mip_progress(
                self.raw.as_ptr(),
                &raw mut nodes,
                &raw mut has_gap,
                &raw mut gap,
            )
        };
        self.check(rc)?;
        Ok(MipProgress {
            nodes: count("branch-and-bound nodes", nodes)?,
            relative_gap: (has_gap != 0).then_some(gap),
        })
    }

    /// Reads the objective and `x` of the last optimal solve, and with `duals` also the duals
    /// (labdessem's sign convention) into `pi` and the reduced costs into `dj`.
    pub(crate) fn get_solution(
        &mut self,
        duals: bool,
        x: &mut [f64],
        pi: &mut [f64],
        dj: &mut [f64],
    ) -> Result<f64, FfiError> {
        if dj.len() != x.len() {
            return Err(FfiError::new(format!(
                "{} reduced costs for {} columns",
                dj.len(),
                x.len()
            )));
        }
        let num_cols = c_count(x.len(), "columns")?;
        let num_rows = c_count(pi.len(), "rows")?;
        let [sense, _] = &mut self.scratch.chars;
        let sense = grown(sense, pi.len());
        let mut objective = 0.0;
        // SAFETY: live, exclusively borrowed handle. `x` and `dj` hold `num_cols` entries, `pi`
        // and `sense` hold `num_rows`; the wrapper writes nothing unless those are the problem's
        // counts (LDW_ERR_DIMENSIONS).
        let rc = unsafe {
            ldw_cplex_get_solution(
                self.raw.as_ptr(),
                num_cols,
                num_rows,
                c_int::from(duals),
                &raw mut objective,
                x.as_mut_ptr(),
                pi.as_mut_ptr(),
                dj.as_mut_ptr(),
                sense.as_mut_ptr(),
            )
        };
        self.check(rc)?;
        Ok(objective)
    }

    /// Reads the basis of the last LP solve into `col_status`/`row_status`.
    pub(crate) fn get_basis(
        &mut self,
        col_status: &mut [crate::BasisStatus],
        row_status: &mut [crate::BasisStatus],
    ) -> Result<(), FfiError> {
        let (cols, rows) = (col_status.len(), row_status.len());
        let num_cols = c_count(cols, "columns")?;
        let num_rows = c_count(rows, "rows")?;
        let [cstat, rstat] = &mut self.scratch.ints;
        let (cstat, rstat) = (grown(cstat, cols), grown(rstat, rows));
        let [sense, _] = &mut self.scratch.chars;
        // SAFETY: live, exclusively borrowed handle. `cstat` holds `num_cols` entries, `rstat`
        // and the sense scratch `num_rows`; the wrapper writes nothing unless those are the
        // problem's counts (LDW_ERR_DIMENSIONS).
        let rc = unsafe {
            ldw_cplex_get_basis(
                self.raw.as_ptr(),
                num_cols,
                num_rows,
                cstat.as_mut_ptr(),
                rstat.as_mut_ptr(),
                grown(sense, rows).as_mut_ptr(),
            )
        };
        self.check(rc)?;
        let [cstat, rstat] = &self.scratch.ints;
        for (status, &c) in col_status.iter_mut().zip(&cstat[..cols]) {
            *status = basis_status_from_code(c)?;
        }
        for (status, &c) in row_status.iter_mut().zip(&rstat[..rows]) {
            *status = basis_status_from_code(c)?;
        }
        Ok(())
    }

    /// Installs a starting basis; it takes effect while `Setting::Advance(true)` is applied.
    pub(crate) fn copy_basis(
        &mut self,
        col_status: &[crate::BasisStatus],
        row_status: &[crate::BasisStatus],
    ) -> Result<(), FfiError> {
        let (cols, rows) = (col_status.len(), row_status.len());
        let num_cols = c_count(cols, "columns")?;
        let num_rows = c_count(rows, "rows")?;
        let [cstat, rstat] = &mut self.scratch.ints;
        let (cstat, rstat) = (grown(cstat, cols), grown(rstat, rows));
        for (c, &status) in cstat.iter_mut().zip(col_status) {
            *c = basis_code(status);
        }
        for (c, &status) in rstat.iter_mut().zip(row_status) {
            *c = basis_code(status);
        }
        let [sense, _] = &mut self.scratch.chars;
        // SAFETY: live, exclusively borrowed handle. `cstat` holds `num_cols` entries, `rstat`
        // and the sense scratch `num_rows`; the wrapper reads or writes nothing more, and only
        // after checking those are the problem's counts (LDW_ERR_DIMENSIONS).
        let rc = unsafe {
            ldw_cplex_copy_basis(
                self.raw.as_ptr(),
                num_cols,
                num_rows,
                cstat.as_mut_ptr(),
                rstat.as_mut_ptr(),
                grown(sense, rows).as_mut_ptr(),
            )
        };
        self.check(rc)
    }

    /// Grows the scratch arrays to what a model of this size needs, so later patches and reads
    /// of the same model do not allocate.
    pub(crate) fn reserve(&mut self, num_cols: usize, num_rows: usize) {
        let most = num_cols.max(num_rows);
        let pairs = num_cols.saturating_mul(2);
        for ints in &mut self.scratch.ints {
            grown(ints, most.max(pairs));
        }
        for chars in &mut self.scratch.chars {
            grown(chars, most.max(pairs));
        }
        for doubles in &mut self.scratch.doubles {
            grown(doubles, most.max(pairs));
        }
        grown(&mut self.scratch.flags, num_cols);
    }
}

impl Drop for CplexHandle {
    fn drop(&mut self) {
        // SAFETY: `self.raw` came from `ldw_cplex_open`, is owned by this value alone and is
        // closed exactly once, here.
        unsafe {
            ldw_cplex_close(self.raw.as_ptr());
        }
    }
}

/// The error for a row the wrapper rejected: `bad_row` is its position in `lower`/`upper`, and
/// `name` turns that position into the row's description.
fn row_bounds_error(
    bad_row: c_int,
    lower: &[f64],
    upper: &[f64],
    name: impl Fn(usize) -> String,
) -> FfiError {
    let bounds = usize::try_from(bad_row)
        .ok()
        .and_then(|i| Some((i, *lower.get(i)?, *upper.get(i)?)));
    match bounds {
        Some((i, l, u)) => FfiError::new(format!(
            "{}: bounds [{l}, {u}] admit no value; CPLEX received no change",
            name(i)
        )),
        None => FfiError::new(format!(
            "the CPLEX wrapper rejected the row bounds at position {bad_row}"
        )),
    }
}

fn c_count_threads(threads: u32) -> Result<c_int, FfiError> {
    c_int::try_from(threads).map_err(|_| {
        FfiError::new(format!(
            "threads = {threads} exceeds CPLEX's range (at most {})",
            c_int::MAX
        ))
    })
}

fn check_lengths(indices: &[usize], lower: &[f64], upper: &[f64]) -> Result<usize, FfiError> {
    if lower.len() == indices.len() && upper.len() == indices.len() {
        Ok(indices.len())
    } else {
        Err(FfiError::new(format!(
            "{} indices with {} lower and {} upper bounds",
            indices.len(),
            lower.len(),
            upper.len()
        )))
    }
}

/// Copies `indices` into `out` as C ints.
fn to_c_indices<'a>(indices: &[usize], out: &'a mut [c_int]) -> Result<&'a [c_int], FfiError> {
    for (c, &index) in out.iter_mut().zip(indices) {
        *c = c_int::try_from(index)
            .map_err(|_| FfiError::new(format!("index {index} exceeds CPLEX's index range")))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::code;

    /// The Rust mirror and `csrc/cplex_wrapper.h` must give every code the same value.
    #[test]
    fn codes_match_the_header() {
        let header = include_str!("../csrc/cplex_wrapper.h");
        let mirrored = [
            ("LDW_OK", code::OK),
            ("LDW_ERR_CPLEX", code::ERR_CPLEX),
            ("LDW_ERR_ROW_BOUNDS", code::ERR_ROW_BOUNDS),
            ("LDW_OUTCOME_OPTIMAL", code::OUTCOME_OPTIMAL),
            ("LDW_OUTCOME_INFEASIBLE", code::OUTCOME_INFEASIBLE),
            ("LDW_OUTCOME_UNBOUNDED", code::OUTCOME_UNBOUNDED),
            ("LDW_OUTCOME_INF_OR_UNBD", code::OUTCOME_INF_OR_UNBD),
            ("LDW_OUTCOME_NUMERICAL", code::OUTCOME_NUMERICAL),
            ("LDW_OUTCOME_ITERATION_LIMIT", code::OUTCOME_ITERATION_LIMIT),
            ("LDW_OUTCOME_TIME_LIMIT", code::OUTCOME_TIME_LIMIT),
            ("LDW_OUTCOME_NOT_SOLVED", code::OUTCOME_NOT_SOLVED),
            ("LDW_OUTCOME_UNKNOWN", code::OUTCOME_UNKNOWN),
            ("LDW_OUTCOME_DET_TIME_LIMIT", code::OUTCOME_DET_TIME_LIMIT),
            (
                "LDW_OUTCOME_TREE_MEMORY_LIMIT",
                code::OUTCOME_TREE_MEMORY_LIMIT,
            ),
            ("LDW_BASIS_LOWER", code::BASIS_LOWER),
            ("LDW_BASIS_BASIC", code::BASIS_BASIC),
            ("LDW_BASIS_UPPER", code::BASIS_UPPER),
            ("LDW_BASIS_FREE", code::BASIS_FREE),
            ("LDW_BASIS_NONBASIC", code::BASIS_NONBASIC),
            ("LDW_PARAM_THREADS", code::PARAM_THREADS),
            ("LDW_PARAM_PARALLEL_MODE", code::PARAM_PARALLEL_MODE),
            ("LDW_PARAM_FEASIBILITY_TOL", code::PARAM_FEASIBILITY_TOL),
            ("LDW_PARAM_OPTIMALITY_TOL", code::PARAM_OPTIMALITY_TOL),
            ("LDW_PARAM_MIP_REL_GAP", code::PARAM_MIP_REL_GAP),
            ("LDW_PARAM_PRESOLVE", code::PARAM_PRESOLVE),
            ("LDW_PARAM_LP_METHOD", code::PARAM_LP_METHOD),
            ("LDW_PARAM_SCREEN_OUTPUT", code::PARAM_SCREEN_OUTPUT),
            ("LDW_PARAM_ADVANCE", code::PARAM_ADVANCE),
            ("LDW_PARAM_SOLUTION_TYPE", code::PARAM_SOLUTION_TYPE),
            (
                "LDW_PARAM_BARRIER_CONVERGE_TOL",
                code::PARAM_BARRIER_CONVERGE_TOL,
            ),
            ("LDW_PARAM_SCALING", code::PARAM_SCALING),
            (
                "LDW_PARAM_NUMERICAL_EMPHASIS",
                code::PARAM_NUMERICAL_EMPHASIS,
            ),
            ("LDW_PARAM_DUAL_PRESOLVE", code::PARAM_DUAL_PRESOLVE),
            ("LDW_PARAM_AGGREGATOR", code::PARAM_AGGREGATOR),
            ("LDW_PARAM_MIP_EMPHASIS", code::PARAM_MIP_EMPHASIS),
            (
                "LDW_PARAM_MIP_START_ALGORITHM",
                code::PARAM_MIP_START_ALGORITHM,
            ),
            (
                "LDW_PARAM_MIP_NODE_ALGORITHM",
                code::PARAM_MIP_NODE_ALGORITHM,
            ),
            ("LDW_PARAM_PROBING", code::PARAM_PROBING),
            ("LDW_PARAM_INTEGRALITY_TOL", code::PARAM_INTEGRALITY_TOL),
            ("LDW_PARAM_MIP_ABS_GAP", code::PARAM_MIP_ABS_GAP),
            ("LDW_PARAM_DET_TIME_LIMIT", code::PARAM_DET_TIME_LIMIT),
            ("LDW_PARAM_TREE_MEMORY_LIMIT", code::PARAM_TREE_MEMORY_LIMIT),
            ("LDW_PARAM_WORK_MEMORY", code::PARAM_WORK_MEMORY),
            ("LDW_MIP_EMPHASIS_BALANCED", code::MIP_EMPHASIS_BALANCED),
            (
                "LDW_MIP_EMPHASIS_FEASIBILITY",
                code::MIP_EMPHASIS_FEASIBILITY,
            ),
            ("LDW_MIP_EMPHASIS_OPTIMALITY", code::MIP_EMPHASIS_OPTIMALITY),
            ("LDW_MIP_EMPHASIS_BEST_BOUND", code::MIP_EMPHASIS_BEST_BOUND),
            (
                "LDW_MIP_EMPHASIS_HIDDEN_FEASIBILITY",
                code::MIP_EMPHASIS_HIDDEN_FEASIBILITY,
            ),
            ("LDW_MIP_EMPHASIS_HEURISTIC", code::MIP_EMPHASIS_HEURISTIC),
            ("LDW_PARALLEL_DETERMINISTIC", code::PARALLEL_DETERMINISTIC),
            ("LDW_PARALLEL_OPPORTUNISTIC", code::PARALLEL_OPPORTUNISTIC),
            ("LDW_PARALLEL_AUTO", code::PARALLEL_AUTO),
            ("LDW_LP_METHOD_AUTOMATIC", code::LP_METHOD_AUTOMATIC),
            ("LDW_LP_METHOD_PRIMAL", code::LP_METHOD_PRIMAL),
            ("LDW_LP_METHOD_DUAL", code::LP_METHOD_DUAL),
            ("LDW_LP_METHOD_NETWORK", code::LP_METHOD_NETWORK),
            ("LDW_LP_METHOD_BARRIER", code::LP_METHOD_BARRIER),
            ("LDW_LP_METHOD_SIFTING", code::LP_METHOD_SIFTING),
            ("LDW_LP_METHOD_CONCURRENT", code::LP_METHOD_CONCURRENT),
            ("LDW_SOLUTION_TYPE_AUTOMATIC", code::SOLUTION_TYPE_AUTOMATIC),
            ("LDW_SOLUTION_TYPE_BASIC", code::SOLUTION_TYPE_BASIC),
            ("LDW_SOLUTION_TYPE_NONBASIC", code::SOLUTION_TYPE_NONBASIC),
        ];
        for (name, value) in mirrored {
            assert!(
                header.contains(&format!("{name} = {value},")),
                "{name} is not {value} in csrc/cplex_wrapper.h"
            );
        }
    }
}
