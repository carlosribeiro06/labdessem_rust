//! `HiGHS` solver backend via the `highs` crate.

use std::ops::Range;
use std::time::Instant;

use fnv::{FnvBuildHasher, FnvHashMap};
use highs::HighsModelStatus;

use super::row_storage::RowStorage;
use crate::highs_ffi::{ColumnWiseLp, HighsInt, ResidentModel, to_int};
use crate::{
    Basis, BasisStatus, HighsProfile, LpTemplate, RowBatch, SolutionView, SolverError,
    SolverInterface, SolverStatistics, UnsupportedRowKind, VariableDomain, highs_ffi,
};

/// The `HiGHS` row a row's bounds map to, with its right-hand side.
#[derive(Debug, Clone, Copy, PartialEq)]
enum RowSense {
    Equal(f64),
    LessEqual(f64),
    GreaterEqual(f64),
}

impl RowSense {
    /// Whether the row is handed to `HiGHS` as `-expr <= -rhs`, so its `HiGHS` dual has the
    /// opposite sign.
    fn is_negated(self) -> bool {
        matches!(self, Self::GreaterEqual(_))
    }

    /// The bounds of the `HiGHS` row, in the form that produced the golden captures
    /// (`performance.md` section 5): the upper bound of a `<=` or `==` row with right-hand side `u`
    /// is `-(0.0 - u)`, so a zero is `-0.0`, and a `>=` row with right-hand side `l` is
    /// `-expr <= -l`.
    fn presented_bounds(self) -> (f64, f64) {
        match self {
            Self::Equal(rhs) => {
                let value = -(0.0 - rhs);
                (value, value)
            }
            Self::LessEqual(rhs) => (f64::NEG_INFINITY, -(0.0 - rhs)),
            Self::GreaterEqual(rhs) => (f64::NEG_INFINITY, -rhs),
        }
    }
}

/// Maps row `row`'s bounds to a single `HiGHS` row.
///
/// A range row would need two constraints and a free row none, either of which breaks the
/// one-to-one addressing of rows and duals (ADR-012), so both are rejected.
fn classify_row(row: usize, lower: f64, upper: f64) -> Result<RowSense, SolverError> {
    let has_lower = lower > f64::NEG_INFINITY;
    let has_upper = upper < f64::INFINITY;
    if (upper - lower).abs() < 1e-10 {
        Ok(RowSense::Equal(lower))
    } else if has_lower && has_upper {
        Err(SolverError::UnsupportedRow {
            row,
            kind: UnsupportedRowKind::Range,
        })
    } else if has_upper {
        Ok(RowSense::LessEqual(upper))
    } else if has_lower {
        Ok(RowSense::GreaterEqual(lower))
    } else {
        Err(SolverError::UnsupportedRow {
            row,
            kind: UnsupportedRowKind::Free,
        })
    }
}

/// The bounds `HiGHS` gets for a row declared with `(lower, upper)`, when the row was loaded
/// with the given negation.
///
/// A declaration of the sense the row was loaded with reaches `HiGHS` exactly as a fresh load
/// would present it. Any other declaration keeps the loaded form of the row: a negated row gets
/// `(-upper, -lower)`. A range or free declaration is kept the same way until `solve` rejects it.
fn presented_bounds(negated: bool, lower: f64, upper: f64) -> (f64, f64) {
    match classify_row(0, lower, upper) {
        Ok(sense) if sense.is_negated() == negated => sense.presented_bounds(),
        _ if negated => (-upper, -lower),
        _ => (lower, upper),
    }
}

/// The terms of a row as `HiGHS` gets them: adjacent terms on the same column are summed in
/// storage order starting at `0.0`, and the coefficients of a negated row are `0.0 - sum`.
fn presented_terms<'a>(
    cols: &'a [usize],
    vals: &'a [f64],
    negate: bool,
) -> impl Iterator<Item = (usize, f64)> + 'a {
    let mut next = 0;
    std::iter::from_fn(move || {
        let col = *cols.get(next)?;
        let mut sum = 0.0 + vals[next];
        next += 1;
        while cols.get(next) == Some(&col) {
            sum += vals[next];
            next += 1;
        }
        Some((col, if negate { 0.0 - sum } else { sum }))
    })
}

/// The range of `col_indices` and `values` that holds the row between two consecutive
/// `row_starts` of a validated batch, whose only possibly negative start is the first.
fn term_range(bounds: &[i32]) -> Result<Range<usize>, SolverError> {
    match (usize::try_from(bounds[0]), usize::try_from(bounds[1])) {
        (Ok(start), Ok(end)) => Ok(start..end),
        _ => Err(SolverError::InvalidRowBatch(
            "row_starts has a negative entry".to_string(),
        )),
    }
}

/// The error for a `HiGHS` model status that the backend does not map to a typed variant.
fn unexpected_status(name: &str) -> SolverError {
    SolverError::InternalError {
        message: format!("An unexpected error occurred while running the optimizer: {name}."),
        error_code: None,
    }
}

/// What a finished run of `HiGHS` with model status `status` means for the caller.
///
/// Only `Optimal` is a result. A run that stopped at a limit is an error even when `HiGHS` holds a
/// feasible point, because that point is not proven optimal. `iterations` runs only for the
/// iteration limit, so the other statuses never read the iteration count.
fn status_outcome(
    status: HighsModelStatus,
    elapsed_seconds: f64,
    iterations: impl FnOnce() -> Result<u64, SolverError>,
) -> Result<(), SolverError> {
    match status {
        HighsModelStatus::Optimal => Ok(()),
        HighsModelStatus::Infeasible | HighsModelStatus::UnboundedOrInfeasible => {
            Err(SolverError::Infeasible)
        }
        HighsModelStatus::Unbounded => Err(SolverError::Unbounded),
        HighsModelStatus::ReachedTimeLimit => {
            Err(SolverError::TimeLimitExceeded { elapsed_seconds })
        }
        HighsModelStatus::ReachedIterationLimit => Err(SolverError::IterationLimit {
            iterations: iterations()?,
        }),
        HighsModelStatus::Unknown => Err(SolverError::NumericalDifficulty {
            message: "HiGHS stopped without proving the result".to_string(),
        }),
        other => Err(unexpected_status(&format!("{other:?}"))),
    }
}

/// The simplex iterations of the last run, read from `HiGHS`.
fn simplex_iterations(model: &ResidentModel) -> Result<u64, SolverError> {
    let count = model.int_info(c"simplex_iteration_count")?;
    u64::try_from(count).map_err(|_| SolverError::InternalError {
        message: format!("simplex_iteration_count is {count}"),
        error_code: None,
    })
}

/// Checks that `lower` and `upper` have one bound per index of the patch.
fn check_patch_lengths(indices: &[usize], lower: &[f64], upper: &[f64]) -> Result<(), SolverError> {
    for (len, side) in [(lower.len(), "lower"), (upper.len(), "upper")] {
        if indices.len() != len {
            return Err(SolverError::InvalidBoundsPatch(format!(
                "{} indices for {len} {side} bounds",
                indices.len()
            )));
        }
    }
    Ok(())
}

fn no_model() -> SolverError {
    SolverError::InternalError {
        message: "no model loaded".to_string(),
        error_code: None,
    }
}

fn no_basis() -> SolverError {
    SolverError::InternalError {
        message: "no valid basis: the last solve must be an LP, and the model unchanged since"
            .to_string(),
        error_code: None,
    }
}

/// The basis status for a `HiGHS` code, which is an error outside 0 to 4.
fn basis_status(code: HighsInt) -> Result<BasisStatus, SolverError> {
    BasisStatus::from_highs_code(code).ok_or_else(|| SolverError::InternalError {
        message: format!("Highs_getBasis returned the unknown basis status code {code}"),
        error_code: Some(code),
    })
}

/// Puts `incoming` in `buffer` without shrinking it, and without allocating: copies when `buffer`
/// already holds `incoming.len()`, else adopts `incoming`, whose capacity is larger
fn refill_grow_only(buffer: &mut Vec<f64>, incoming: Vec<f64>) {
    if buffer.capacity() >= incoming.len() {
        buffer.clear();
        buffer.extend_from_slice(&incoming);
    } else {
        *buffer = incoming;
    }
}

/// `HiGHS` solver implementation via the `highs` crate.
///
/// Maintains internal buffers for zero-copy solution access through `SolutionView`.
///
/// # Resident model
///
/// The backend keeps one `HiGHS` instance for its whole life, so the model stays loaded between
/// solves (`solver-contract.md` section 2).
///
/// - `load_model` passes the whole LP to the instance, which drops the basis of the previous
///   model: one load per structural change, and the next `solve` starts cold.
/// - `set_row_bounds`, `set_col_bounds` and `add_rows` are applied to the instance, and the next
///   `solve` continues from the basis `HiGHS` kept.
/// - A basis passed to `solve` is ignored. `get_basis` reads the basis of the last LP from `HiGHS`
///   and returns an error when there is none: before the first solve, after a MILP, and after a
///   change of the model that was not solved yet. A `>=` row is handed to `HiGHS` negated, so its
///   `Lower` and `Upper` are swapped.
/// - Duals follow the `SolverInterface` convention (ADR-002, see `SolutionView::dual`): `solve`
///   negates the `HiGHS` dual of every `>=` row, which the backend hands to `HiGHS` as
///   `-expr <= -rhs`. A model with a binary column is solved as a MILP and publishes zero duals and
///   zero reduced costs.
/// - A range row (two finite, different bounds) or a free row (no finite bound) is rejected with
///   [`SolverError::UnsupportedRow`] by `load_model` and `add_rows`, and by `solve` when
///   `set_row_bounds` turned a row into one.
/// - A `HiGHS` error while `load_model` or `add_rows` changes the instance drops the loaded model:
///   later calls return `no model loaded` until the next successful `load_model`.
pub struct HighsSolver {
    /// The resident `HiGHS` instance
    model: ResidentModel,

    /// `threads` of the profile last applied to the instance (0 is the `HiGHS` default)
    applied_threads: u32,

    /// Row bounds changed since `solve` last checked that no row is a range or free
    bounds_dirty: bool,

    /// Aligned with the rows: a `>=` row is handed to `HiGHS` as `-expr <= -rhs`, so the
    /// `HiGHS` dual of that row has the opposite sign and is negated on extraction
    row_dual_negated: Vec<bool>,

    /// Column indices in the order the published objective is summed (set by `load_model`)
    objective_order: Vec<usize>,

    /// Current column count
    num_cols: usize,

    /// Current row count
    num_rows: usize,

    /// Loaded template (cached for constraint iteration)
    template_cache: Option<LpTemplateCache>,

    /// Row-wise copy of the loaded and appended rows, which gives the order of their terms (kept
    /// outside the cache so its capacity survives loads)
    rows: RowStorage,

    /// Declared row bounds of the loaded and appended rows, as the callers set them. Read only
    /// while `template_cache` is `Some`; kept outside the cache so their capacity survives loads
    declared_row_lower: Vec<f64>,
    declared_row_upper: Vec<f64>,

    /// Buffers of the arrays handed to `HiGHS`
    staging: Staging,

    /// Internal primal buffer (length: `num_cols`)
    primal_buffer: Vec<f64>,

    /// Internal dual buffer (length: `num_rows`)
    dual_buffer: Vec<f64>,

    /// Internal reduced cost buffer (length: `num_cols`)
    reduced_cost_buffer: Vec<f64>,

    /// Last objective value
    last_objective: f64,

    /// Last iteration count
    last_iterations: u64,

    /// Last solve time
    last_solve_time: f64,

    /// Accumulated statistics
    statistics: SolverStatistics,

    /// Current profile
    profile: HighsProfile,

    /// The `(rows, cols, nnz)` given to `with_capacity`; `(0, 0, 0)` for `new`
    reserved: (usize, usize, usize),
}

/// What `solve` needs of the loaded model besides the instance; `Some` marks a loaded model.
struct LpTemplateCache {
    /// `0.0 + c` of every column, the form `HiGHS` gets
    objective: Vec<f64>,

    has_binary: bool,
}

/// Grow-only buffers for the arrays handed to `HiGHS` (`memory.md` section 2): each operation
/// clears and refills the ones it uses.
struct Staging {
    row_lower: Vec<f64>,
    row_upper: Vec<f64>,
    starts: Vec<HighsInt>,
    indices: Vec<HighsInt>,
    values: Vec<f64>,
    cursor: Vec<usize>,
    integrality: Vec<HighsInt>,
    set: Vec<HighsInt>,
}

impl HighsSolver {
    /// Creates a new `HiGHS` solver with default profile, with no buffer reserved.
    ///
    /// # Errors
    ///
    /// Returns an error if solver initialization fails (unlikely).
    pub fn new() -> Result<Self, SolverError> {
        Self::with_capacity(0, 0, 0)
    }

    /// Creates a new `HiGHS` solver with default profile that reserves the Rust buffers of a model
    /// of up to `rows` rows (loaded plus appended), `cols` columns and `nnz` non-zeros (loaded plus
    /// appended), in that order, so that `load_model`, `add_rows` and `solve` of a model that fits
    /// do not grow them. `(0, 0, 0)` reserves nothing, as `new` does.
    ///
    /// Reserved, with the length each one is filled to:
    /// - `rows`: the declared row bounds, the dual sign flags, the dual buffer and the lower and
    ///   upper row bounds of the staging area;
    /// - `cols`: the objective order, the primal and reduced cost buffers and the integrality flags
    ///   of the staging area; the column counters of the staging area hold one entry more;
    /// - `max(rows, cols)`: the index set of the staging area; its starts hold one entry more;
    /// - `nnz`: the indices and values of the staging area;
    /// - the row-wise copy of the matrix: `rows + 1` row starts, `rows` counters, and `nnz` columns,
    ///   values and sort positions (an appended row can hold every non-zero).
    ///
    /// Not covered: the objective of the loaded model, which is the one of the template, adopted;
    /// and the temporary key map that `load_model` builds when `num_cols` changes (it sets the
    /// order of the published objective, which is part of the result contract). A model larger than
    /// the reservation fails a `debug_assert!` in tests and grows the buffers in release.
    ///
    /// # Errors
    ///
    /// Returns an error if solver initialization fails (unlikely).
    pub fn with_capacity(rows: usize, cols: usize, nnz: usize) -> Result<Self, SolverError> {
        let reserved = (rows, cols, nnz);
        let reserving = reserved != (0, 0, 0);
        // The start arrays hold one entry more than the lines they index; `new` has none
        let start_entry = usize::from(reserving);
        let lines = rows.max(cols);
        let mut row_storage = RowStorage::default();
        if reserving {
            row_storage.reserve(rows, nnz);
        }
        Ok(Self {
            model: ResidentModel::new()?,
            applied_threads: 0,
            bounds_dirty: false,
            row_dual_negated: Vec::with_capacity(rows),
            objective_order: Vec::with_capacity(cols),
            num_cols: 0,
            num_rows: 0,
            template_cache: None,
            rows: row_storage,
            declared_row_lower: Vec::with_capacity(rows),
            declared_row_upper: Vec::with_capacity(rows),
            staging: Staging {
                row_lower: Vec::with_capacity(rows),
                row_upper: Vec::with_capacity(rows),
                starts: Vec::with_capacity(lines + start_entry),
                indices: Vec::with_capacity(nnz),
                values: Vec::with_capacity(nnz),
                cursor: Vec::with_capacity(cols + start_entry),
                integrality: Vec::with_capacity(cols),
                set: Vec::with_capacity(lines),
            },
            primal_buffer: Vec::with_capacity(cols),
            dual_buffer: Vec::with_capacity(rows),
            reduced_cost_buffer: Vec::with_capacity(cols),
            last_objective: 0.0,
            last_iterations: 0,
            last_solve_time: 0.0,
            statistics: SolverStatistics::default(),
            profile: HighsProfile::default(),
            reserved,
        })
    }

    /// Whether a model of `rows` rows, `cols` columns and `nnz` non-zeros fits the reservation;
    /// always true when nothing is reserved.
    fn fits_reservation(&self, rows: usize, cols: usize, nnz: usize) -> bool {
        let (reserved_rows, reserved_cols, reserved_nnz) = self.reserved;
        self.reserved == (0, 0, 0)
            || (rows <= reserved_rows && cols <= reserved_cols && nnz <= reserved_nnz)
    }

    /// Passes a validated template to the instance, in the form that produced the golden captures
    /// (`performance.md` section 5):
    /// - the objective of a column is `0.0 + c`, so a `-0.0` becomes `0.0`;
    /// - the terms of a row on the same column are summed in storage order, starting at `0.0`;
    /// - a row is presented as [`RowSense::presented_bounds`] says;
    /// - the entries of a column are in row order.
    fn pass_template(&mut self, template: LpTemplate) -> Result<(), SolverError> {
        debug_assert!(
            self.fits_reservation(template.num_rows, template.num_cols, template.values.len()),
            "model exceeds the HighsSolver::with_capacity reservation: sizing bug"
        );
        let LpTemplate {
            num_cols,
            num_rows,
            col_starts,
            row_indices,
            values,
            mut col_lower,
            mut col_upper,
            mut objective,
            row_lower,
            row_upper,
            col_domains,
            ..
        } = template;

        self.rows
            .load_from_csc(num_rows, &col_starts, &row_indices, &values);

        for cost in &mut objective {
            // `-0.0 + 0.0` is `0.0`: the form of the objective in the golden captures
            *cost += 0.0;
        }

        let has_binary = col_domains.contains(&VariableDomain::Binary);
        let staging = &mut self.staging;
        staging.integrality.clear();
        if has_binary {
            for (col, domain) in col_domains.iter().enumerate() {
                let binary = *domain == VariableDomain::Binary;
                if binary {
                    col_lower[col] = 0.0;
                    col_upper[col] = 1.0;
                }
                staging.integrality.push(HighsInt::from(binary));
            }
        }

        // Rows, then a counting sort of their merged terms into columns: `cursor[col + 1]` counts
        // the entries of `col`, and the prefix sums are the column starts.
        staging.row_lower.clear();
        staging.row_upper.clear();
        staging.cursor.clear();
        staging.cursor.resize(num_cols + 1, 0);
        self.row_dual_negated.clear();
        for (row, (&lower, &upper)) in row_lower.iter().zip(&row_upper).enumerate() {
            let sense = classify_row(row, lower, upper)?;
            let (presented_lower, presented_upper) = sense.presented_bounds();
            staging.row_lower.push(presented_lower);
            staging.row_upper.push(presented_upper);
            self.row_dual_negated.push(sense.is_negated());
            let (cols, vals) = self.rows.row(row);
            for (col, _) in presented_terms(cols, vals, sense.is_negated()) {
                staging.cursor[col + 1] += 1;
            }
        }
        let mut total = 0;
        staging.starts.clear();
        for count in &mut staging.cursor {
            total += *count;
            *count = total;
            staging.starts.push(to_int(total)?);
        }

        staging.indices.clear();
        staging.indices.resize(total, 0);
        staging.values.clear();
        staging.values.resize(total, 0.0);
        for (row, &negated) in self.row_dual_negated.iter().enumerate() {
            let row_int = to_int(row)?;
            let (cols, vals) = self.rows.row(row);
            for (col, value) in presented_terms(cols, vals, negated) {
                let position = staging.cursor[col];
                staging.indices[position] = row_int;
                staging.values[position] = value;
                staging.cursor[col] = position + 1;
            }
        }

        self.model.pass_lp(&ColumnWiseLp {
            col_cost: &objective,
            col_lower: &col_lower,
            col_upper: &col_upper,
            row_lower: &staging.row_lower,
            row_upper: &staging.row_upper,
            col_starts: &staging.starts,
            row_indices: &staging.indices,
            values: &staging.values,
            integrality: has_binary.then_some(staging.integrality.as_slice()),
        })?;

        self.num_cols = num_cols;
        self.num_rows = num_rows;
        refill_grow_only(&mut self.declared_row_lower, row_lower);
        refill_grow_only(&mut self.declared_row_upper, row_upper);
        self.template_cache = Some(LpTemplateCache {
            objective,
            has_binary,
        });
        self.bounds_dirty = false;

        self.primal_buffer.resize(self.num_cols, 0.0);
        self.dual_buffer.resize(self.num_rows, 0.0);
        self.reduced_cost_buffer.resize(self.num_cols, 0.0);
        Ok(())
    }

    /// Appends the rows of a validated batch to the instance in one call.
    fn append_batch(&mut self, rows: &RowBatch) -> Result<(), SolverError> {
        let first = self.num_rows;
        let staging = &mut self.staging;
        staging.row_lower.clear();
        staging.row_upper.clear();
        staging.starts.clear();
        staging.indices.clear();
        staging.values.clear();
        for (i, bounds) in rows.row_starts.windows(2).enumerate() {
            let terms = term_range(bounds)?;
            self.rows
                .append_row(&rows.col_indices[terms.clone()], &rows.values[terms]);
            let sense = classify_row(first + i, rows.row_lower[i], rows.row_upper[i])?;
            let (lower, upper) = sense.presented_bounds();
            staging.row_lower.push(lower);
            staging.row_upper.push(upper);
            self.row_dual_negated.push(sense.is_negated());
            staging.starts.push(to_int(staging.indices.len())?);
            let (cols, vals) = self.rows.row(first + i);
            for (col, value) in presented_terms(cols, vals, sense.is_negated()) {
                staging.indices.push(to_int(col)?);
                staging.values.push(value);
            }
        }
        self.model.add_rows(
            &staging.row_lower,
            &staging.row_upper,
            &staging.starts,
            &staging.indices,
            &staging.values,
        )
    }

    /// Solves the resident model and fills the solution buffers.
    fn run(&mut self) -> Result<(), SolverError> {
        let Some(cache) = self.template_cache.as_ref() else {
            return Err(no_model());
        };
        let threads =
            HighsInt::try_from(self.profile.threads).map_err(|_| SolverError::InternalError {
                message: format!(
                    "threads {} does not fit the HiGHS int option",
                    self.profile.threads
                ),
                error_code: None,
            })?;
        if self.bounds_dirty {
            for (row, (&lower, &upper)) in self
                .declared_row_lower
                .iter()
                .zip(&self.declared_row_upper)
                .enumerate()
            {
                classify_row(row, lower, upper)?;
            }
            self.bounds_dirty = false;
        }

        let start = Instant::now();

        if self.profile.threads != self.applied_threads {
            self.model.set_threads(threads);
            self.applied_threads = self.profile.threads;
        }

        // The LP duals and reduced costs go straight into their buffers; a MILP publishes none.
        let use_binary = cache.has_binary;
        let row_dual = (!use_binary).then_some(self.dual_buffer.as_mut_slice());
        let reduced_costs = (!use_binary).then_some(self.reduced_cost_buffer.as_mut_slice());
        // The status and the solution are read only after a run that succeeded: after a failed
        // one `HiGHS` still holds those of the previous run.
        let outcome = self
            .model
            .run()
            .map_err(|error| {
                if highs_ffi::thread_count_conflicts(threads) {
                    SolverError::ThreadCountConflict {
                        requested: self.profile.threads,
                    }
                } else {
                    error
                }
            })
            .and_then(|()| {
                status_outcome(
                    self.model.model_status()?,
                    start.elapsed().as_secs_f64(),
                    || simplex_iterations(&self.model),
                )?;
                if highs_ffi::primal_solution_feasible(&self.model)? {
                    highs_ffi::read_solution(
                        &self.model,
                        &mut self.primal_buffer,
                        row_dual,
                        reduced_costs,
                    )?;
                    simplex_iterations(&self.model)
                } else {
                    Err(unexpected_status("NoSolutionFound"))
                }
            });

        let elapsed = start.elapsed().as_secs_f64();
        self.last_solve_time = elapsed;
        self.statistics.total_solve_time_seconds += elapsed;

        let iterations = outcome?;

        debug_assert_eq!(self.objective_order.len(), self.num_cols);
        self.last_objective = 0.0
            + self
                .objective_order
                .iter()
                .map(|&col| cache.objective[col] * self.primal_buffer[col])
                .sum::<f64>();

        if use_binary {
            self.dual_buffer.fill(0.0);
            self.reduced_cost_buffer.fill(0.0);
        } else {
            for (slot, &negated) in self.dual_buffer.iter_mut().zip(&self.row_dual_negated) {
                if negated {
                    *slot = -*slot;
                }
            }
        }

        self.last_iterations = iterations;
        self.statistics.total_iterations += iterations;
        self.statistics.success_count += 1;

        Ok(())
    }
}

impl SolverInterface for HighsSolver {
    type Profile = HighsProfile;

    fn apply_profile(&mut self, profile: &Self::Profile) {
        self.profile = *profile;
        // `threads` is sent to HiGHS in `solve`, when it differs from the value last applied.
    }

    fn load_model(&mut self, template: LpTemplate) -> Result<(), SolverError> {
        template.validate().map_err(SolverError::InvalidTemplate)?;
        for (row, (&lower, &upper)) in template
            .row_lower
            .iter()
            .zip(&template.row_upper)
            .enumerate()
        {
            classify_row(row, lower, upper)?;
        }

        let num_cols = template.num_cols;
        // The order depends only on `num_cols`: the iteration order of an `FnvHashMap` created
        // with that capacity and given the keys `0..num_cols` in order. It is part of the result
        // contract (`performance.md` section 5), so it is not replaced by column order.
        if self.objective_order.len() != num_cols {
            let mut keys: FnvHashMap<usize, ()> =
                FnvHashMap::with_capacity_and_hasher(num_cols, FnvBuildHasher::default());
            for col in 0..num_cols {
                keys.insert(col, ());
            }
            self.objective_order.clear();
            self.objective_order.extend(keys.keys().copied());
        }

        let outcome = self.pass_template(template);
        if outcome.is_err() {
            self.template_cache = None;
        }
        outcome
    }

    fn add_rows(&mut self, rows: &RowBatch) -> Result<(), SolverError> {
        rows.validate(self.num_cols)
            .map_err(SolverError::InvalidRowBatch)?;
        if self.template_cache.is_none() {
            return Err(no_model());
        }
        for (i, (bounds, (&lower, &upper))) in rows
            .row_starts
            .windows(2)
            .zip(rows.row_lower.iter().zip(&rows.row_upper))
            .enumerate()
        {
            term_range(bounds)?;
            classify_row(self.declared_row_lower.len() + i, lower, upper)?;
        }
        debug_assert!(
            self.fits_reservation(
                self.num_rows + rows.num_rows,
                self.num_cols,
                self.rows.nnz() + rows.values.len()
            ),
            "model exceeds the HighsSolver::with_capacity reservation: sizing bug"
        );

        if let Err(error) = self.append_batch(rows) {
            self.template_cache = None;
            return Err(error);
        }
        self.declared_row_lower.extend_from_slice(&rows.row_lower);
        self.declared_row_upper.extend_from_slice(&rows.row_upper);
        self.num_rows += rows.num_rows;
        self.dual_buffer.resize(self.num_rows, 0.0);
        Ok(())
    }

    fn set_row_bounds(
        &mut self,
        indices: &[usize],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), SolverError> {
        check_patch_lengths(indices, lower, upper)?;
        if self.template_cache.is_none() {
            return Err(no_model());
        }
        if let Some(&idx) = indices.iter().find(|&&idx| idx >= self.num_rows) {
            return Err(SolverError::InvalidBoundsPatch(format!(
                "row index {idx} is out of range for {} rows",
                self.num_rows
            )));
        }
        let staging = &mut self.staging;
        staging.set.clear();
        staging.row_lower.clear();
        staging.row_upper.clear();
        for (i, &idx) in indices.iter().enumerate() {
            let (presented_lower, presented_upper) =
                presented_bounds(self.row_dual_negated[idx], lower[i], upper[i]);
            staging.set.push(to_int(idx)?);
            staging.row_lower.push(presented_lower);
            staging.row_upper.push(presented_upper);
        }
        self.model
            .change_rows_bounds(&staging.set, &staging.row_lower, &staging.row_upper)?;

        for (i, &idx) in indices.iter().enumerate() {
            self.declared_row_lower[idx] = lower[i];
            self.declared_row_upper[idx] = upper[i];
        }
        self.bounds_dirty = true;
        Ok(())
    }

    fn set_col_bounds(
        &mut self,
        indices: &[usize],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<(), SolverError> {
        check_patch_lengths(indices, lower, upper)?;
        if self.template_cache.is_none() {
            return Err(no_model());
        }
        if let Some(&idx) = indices.iter().find(|&&idx| idx >= self.num_cols) {
            return Err(SolverError::InvalidBoundsPatch(format!(
                "column index {idx} is out of range for {} columns",
                self.num_cols
            )));
        }
        let staging = &mut self.staging;
        staging.set.clear();
        for &idx in indices {
            staging.set.push(to_int(idx)?);
        }
        self.model.change_cols_bounds(&staging.set, lower, upper)
    }

    /// Solves the resident model, which continues from the basis `HiGHS` kept after the last solve
    /// of the same loaded model.
    ///
    /// `basis` is ignored.
    fn solve(&mut self, _basis: Option<&Basis>) -> Result<SolutionView<'_>, SolverError> {
        self.statistics.solve_count += 1;

        self.run()
            .inspect_err(|_| self.statistics.failure_count += 1)?;

        Ok(SolutionView {
            objective: self.last_objective,
            primal: &self.primal_buffer,
            dual: &self.dual_buffer,
            reduced_costs: &self.reduced_cost_buffer,
            iterations: self.last_iterations,
            solve_time_seconds: self.last_solve_time,
        })
    }

    fn get_basis(&mut self, out: &mut Basis) -> Result<(), SolverError> {
        if self.template_cache.is_none() {
            return Err(no_model());
        }
        // HiGHS invalidates the info after a change of the model, which fails this read, and a MILP
        // leaves 0; in both its basis is not that of an LP solve.
        if !matches!(self.model.int_info(c"basis_validity"), Ok(1)) {
            return Err(no_basis());
        }

        let staging = &mut self.staging;
        staging.integrality.clear();
        staging.integrality.resize(self.num_cols, 0);
        staging.set.clear();
        staging.set.resize(self.num_rows, 0);
        self.model
            .basis_codes(&mut staging.integrality, &mut staging.set)?;

        for &code in staging.integrality.iter().chain(&staging.set) {
            basis_status(code)?;
        }

        out.resize(self.num_cols, self.num_rows);
        for (status, &code) in out.col_status.iter_mut().zip(&staging.integrality) {
            *status = basis_status(code)?;
        }
        for (status, &code) in out.row_status.iter_mut().zip(&staging.set) {
            *status = basis_status(code)?;
        }
        Ok(())
    }

    fn statistics(&self) -> SolverStatistics {
        self.statistics.clone()
    }

    fn name(&self) -> &'static str {
        "HiGHS"
    }

    fn solver_name_version(&self) -> String {
        // The `highs` crate does not expose the HiGHS version
        "HiGHS (via highs crate)".to_string()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::LpSolution;

    fn simple_bounded_lp() -> LpTemplate {
        // min x s.t. x >= 1, x <= 10
        LpTemplate {
            num_cols: 1,
            num_rows: 0,
            num_nz: 0,
            col_starts: vec![0, 0],
            row_indices: vec![],
            values: vec![],
            col_lower: vec![1.0],
            col_upper: vec![10.0],
            objective: vec![1.0],
            row_lower: vec![],
            row_upper: vec![],
            col_domains: vec![VariableDomain::Continuous],
        }
    }

    fn two_var_lp() -> LpTemplate {
        // min x + 2y s.t. x + y >= 1, x,y >= 0, x,y <= 10
        // Optimal: x=1, y=0, obj=1
        LpTemplate {
            num_cols: 2,
            num_rows: 1,
            num_nz: 2,
            col_starts: vec![0, 1, 2],
            row_indices: vec![0, 0],
            values: vec![1.0, 1.0],
            col_lower: vec![0.0, 0.0],
            col_upper: vec![10.0, 10.0],
            objective: vec![1.0, 2.0],
            row_lower: vec![1.0],
            row_upper: vec![f64::INFINITY],
            col_domains: vec![VariableDomain::Continuous; 2],
        }
    }

    /// Half-width of the rhs shift of the finite difference.
    const DUAL_FD_STEP: f64 = 0.5;

    /// The objective is piecewise linear in the rhs, so the central difference over a step
    /// that crosses no breakpoint is exact up to solver tolerance: HiGHS's default primal and
    /// dual feasibility tolerance (1e-7) divided by `2 * DUAL_FD_STEP`, with margin.
    const DUAL_FD_TOLERANCE: f64 = 1e-6;

    /// Solves the loaded model with row 0 bounded by `bounds_at(rhs)` and returns the objective.
    fn objective_at(solver: &mut HighsSolver, bounds_at: fn(f64) -> (f64, f64), rhs: f64) -> f64 {
        let (lower, upper) = bounds_at(rhs);
        solver
            .set_row_bounds(&[0], &[lower], &[upper])
            .expect("fixture patch");
        solver.solve(None).expect("should solve").objective
    }

    /// Checks that `dual[0]` is `expected` and the central finite difference of the objective
    /// with respect to the declared rhs of row 0.
    fn assert_row_dual_matches_finite_difference(
        template: LpTemplate,
        bounds_at: fn(f64) -> (f64, f64),
        rhs: f64,
        expected: f64,
    ) {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(template).expect("valid template");
        let dual = solver.solve(None).expect("should solve").dual[0];

        let upper = objective_at(&mut solver, bounds_at, rhs + DUAL_FD_STEP);
        let lower = objective_at(&mut solver, bounds_at, rhs - DUAL_FD_STEP);
        let finite_difference = (upper - lower) / (2.0 * DUAL_FD_STEP);

        assert!(
            (finite_difference - expected).abs() < DUAL_FD_TOLERANCE,
            "fixture is wrong: finite difference {finite_difference}, expected {expected}"
        );
        assert!(
            (dual - finite_difference).abs() < DUAL_FD_TOLERANCE,
            "dual {dual} differs from the finite difference {finite_difference}"
        );
    }

    #[test]
    fn ge_row_dual_matches_finite_difference() {
        // min x + 2y s.t. x + y >= 1: d(objective)/d(rhs) = 1
        assert_row_dual_matches_finite_difference(
            two_var_lp(),
            |rhs| (rhs, f64::INFINITY),
            1.0,
            1.0,
        );
    }

    #[test]
    fn le_row_dual_matches_finite_difference() {
        // min -x s.t. x <= 3: d(objective)/d(rhs) = -1
        let template = LpTemplate {
            num_cols: 1,
            num_rows: 1,
            num_nz: 1,
            col_starts: vec![0, 1],
            row_indices: vec![0],
            values: vec![1.0],
            col_lower: vec![0.0],
            col_upper: vec![10.0],
            objective: vec![-1.0],
            row_lower: vec![f64::NEG_INFINITY],
            row_upper: vec![3.0],
            col_domains: vec![VariableDomain::Continuous],
        };
        assert_row_dual_matches_finite_difference(
            template,
            |rhs| (f64::NEG_INFINITY, rhs),
            3.0,
            -1.0,
        );
    }

    #[test]
    fn eq_row_dual_matches_finite_difference() {
        // min x + 2y s.t. x + y == 2: d(objective)/d(rhs) = 1
        let template = LpTemplate {
            row_lower: vec![2.0],
            row_upper: vec![2.0],
            ..two_var_lp()
        };
        assert_row_dual_matches_finite_difference(template, |rhs| (rhs, rhs), 2.0, 1.0);
    }

    #[test]
    fn read_solution_rejects_short_buffer() {
        const SENTINEL: f64 = 7.0;

        // min x + 2y s.t. x + y >= 1: two columns, one row
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        solver.solve(None).expect("should solve");
        let model = &solver.model;

        let mut short_primal = [SENTINEL; 1];
        let mut row_dual = [SENTINEL; 1];
        let error =
            crate::highs_ffi::read_solution(model, &mut short_primal, Some(&mut row_dual), None)
                .expect_err("a primal buffer shorter than the column count must be rejected");
        assert!(
            matches!(&error, SolverError::InternalError { message, .. } if message.contains("Highs_getSolution")),
            "expected InternalError naming Highs_getSolution, got {error:?}"
        );
        assert_eq!(
            short_primal, [SENTINEL; 1],
            "the short buffer must stay untouched"
        );
        assert_eq!(
            row_dual, [SENTINEL; 1],
            "no buffer is written when one is rejected"
        );

        let mut primal = [SENTINEL; 2];
        let mut long_row_dual = [SENTINEL; 2];
        crate::highs_ffi::read_solution(model, &mut primal, Some(&mut long_row_dual), None)
            .expect_err("a row dual buffer longer than the row count must be rejected");
        assert_eq!(primal, [SENTINEL; 2]);

        let mut row_dual = [SENTINEL; 1];
        let mut short_reduced_costs = [SENTINEL; 1];
        let error = crate::highs_ffi::read_solution(
            model,
            &mut primal,
            Some(&mut row_dual),
            Some(&mut short_reduced_costs),
        )
        .expect_err("a reduced cost buffer shorter than the column count must be rejected");
        assert!(
            matches!(&error, SolverError::InternalError { message, .. } if message.contains("reduced cost")),
            "expected InternalError naming the reduced cost buffer, got {error:?}"
        );
        assert_eq!(primal, [SENTINEL; 2]);
        assert_eq!(row_dual, [SENTINEL; 1]);
        assert_eq!(short_reduced_costs, [SENTINEL; 1]);

        let mut reduced_costs = [SENTINEL; 2];
        crate::highs_ffi::read_solution(
            model,
            &mut primal,
            Some(&mut row_dual),
            Some(&mut reduced_costs),
        )
        .expect("buffers of the model size are read");
        // Optimal vertex x = 1, y = 0. The row is handed to HiGHS as `-x - y <= -1`, so the dual
        // `read_solution` returns is -1; the reduced costs are those of the HiGHS model, 0 for the
        // basic `x` and 2 - 1 = 1 for `y`. Exact up to HiGHS's feasibility tolerance (1e-7).
        for (got, expected) in [
            (primal[0], 1.0),
            (primal[1], 0.0),
            (row_dual[0], -1.0),
            (reduced_costs[0], 0.0),
            (reduced_costs[1], 1.0),
        ] {
            assert!(
                (got - expected).abs() < 1e-6,
                "got {got}, expected {expected}"
            );
        }
    }

    #[test]
    fn highs_solver_new() {
        let solver = HighsSolver::new().expect("should create solver");
        assert_eq!(solver.name(), "HiGHS");
    }

    #[test]
    fn highs_solver_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<HighsSolver>();
    }

    #[test]
    fn highs_solver_load_simple_model() {
        let mut solver = HighsSolver::new().unwrap();
        let template = simple_bounded_lp();
        solver.load_model(template).expect("valid template");
        assert_eq!(solver.num_cols, 1);
        assert_eq!(solver.num_rows, 0);
    }

    #[test]
    fn load_model_rejects_invalid_template_and_keeps_previous_model() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(simple_bounded_lp())
            .expect("valid template");
        let objective_before = solver.solve(None).expect("should solve").objective;

        let invalid = LpTemplate {
            col_starts: vec![0],
            ..two_var_lp()
        };
        let message = invalid.validate().expect_err("fixture must be invalid");
        let error = solver
            .load_model(invalid)
            .expect_err("invalid template must be rejected");
        assert!(
            matches!(&error, SolverError::InvalidTemplate(got) if *got == message),
            "expected InvalidTemplate({message:?}), got {error:?}"
        );

        assert_eq!(solver.num_cols, 1);
        assert_eq!(solver.num_rows, 0);
        let objective_after = solver.solve(None).expect("should solve").objective;
        assert_eq!(objective_after.to_bits(), objective_before.to_bits());
    }

    #[test]
    fn add_rows_rejects_invalid_batch_and_keeps_model() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        let before = solver.solve(None).expect("should solve").to_owned();

        let invalid = RowBatch {
            num_rows: 1,
            row_starts: vec![0, 1],
            col_indices: vec![2],
            values: vec![1.0],
            row_lower: vec![5.0],
            row_upper: vec![f64::INFINITY],
        };
        let message = invalid.validate(2).expect_err("fixture must be invalid");
        let error = solver
            .add_rows(&invalid)
            .expect_err("invalid batch must be rejected");
        assert!(
            matches!(&error, SolverError::InvalidRowBatch(got) if *got == message),
            "expected InvalidRowBatch({message:?}), got {error:?}"
        );

        let after = solver.solve(None).expect("should solve");
        assert_eq!(after.dual.len(), before.dual.len());
        assert_eq!(after.objective.to_bits(), before.objective.to_bits());
    }

    /// `x + y >= 1` (row 0) and a second row `x + y` with the given bounds (row 1).
    fn two_row_lp(row1_lower: f64, row1_upper: f64) -> LpTemplate {
        LpTemplate {
            num_rows: 2,
            num_nz: 4,
            col_starts: vec![0, 2, 4],
            row_indices: vec![0, 1, 0, 1],
            values: vec![1.0; 4],
            row_lower: vec![1.0, row1_lower],
            row_upper: vec![f64::INFINITY, row1_upper],
            ..two_var_lp()
        }
    }

    #[test]
    fn load_model_rejects_range_and_free_rows() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        let objective_before = solver.solve(None).expect("should solve").objective;

        for (lower, upper, expected) in [
            (1.0, 2.0, UnsupportedRowKind::Range),
            (f64::NEG_INFINITY, f64::INFINITY, UnsupportedRowKind::Free),
        ] {
            let error = solver
                .load_model(two_row_lp(lower, upper))
                .expect_err("unsupported row must be rejected");
            assert!(
                matches!(&error, SolverError::UnsupportedRow { row: 1, kind } if *kind == expected),
                "expected UnsupportedRow {{ row: 1, kind: {expected:?} }}, got {error:?}"
            );

            assert_eq!(solver.num_rows, 1);
            let objective_after = solver.solve(None).expect("should solve").objective;
            assert_eq!(objective_after.to_bits(), objective_before.to_bits());
        }
    }

    #[test]
    fn add_rows_rejects_range_row() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        let before = solver.solve(None).expect("should solve").to_owned();

        let batch = RowBatch {
            num_rows: 2,
            row_starts: vec![0, 1, 2],
            col_indices: vec![0, 1],
            values: vec![1.0, 1.0],
            row_lower: vec![f64::NEG_INFINITY, 1.0],
            row_upper: vec![5.0, 2.0],
        };
        batch.validate(2).expect("fixture is valid");
        let error = solver
            .add_rows(&batch)
            .expect_err("range row must be rejected");
        assert!(
            matches!(
                &error,
                SolverError::UnsupportedRow {
                    row: 2,
                    kind: UnsupportedRowKind::Range
                }
            ),
            "expected UnsupportedRow {{ row: 2, kind: Range }}, got {error:?}"
        );

        assert_eq!(solver.num_rows, 1);
        let after = solver.solve(None).expect("should solve");
        assert_eq!(after.dual.len(), before.dual.len());
        assert_eq!(after.objective.to_bits(), before.objective.to_bits());
    }

    #[test]
    fn solve_rejects_range_row_created_by_set_row_bounds() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(two_row_lp(f64::NEG_INFINITY, 3.0))
            .expect("valid template");

        solver
            .set_row_bounds(&[1], &[1.0], &[2.0])
            .expect("fixture patch");
        let error = solver.solve(None).expect_err("range row must be rejected");
        assert!(
            matches!(
                &error,
                SolverError::UnsupportedRow {
                    row: 1,
                    kind: UnsupportedRowKind::Range
                }
            ),
            "expected UnsupportedRow {{ row: 1, kind: Range }}, got {error:?}"
        );
        let stats = solver.statistics();
        assert_eq!(stats.success_count, 0);
        assert_eq!(stats.failure_count, 1);

        solver
            .set_row_bounds(&[1], &[f64::NEG_INFINITY], &[3.0])
            .expect("fixture patch");
        solver.solve(None).expect("restored row solves");
    }

    #[test]
    fn failure_count_covers_every_error() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(two_row_lp(f64::NEG_INFINITY, 3.0))
            .expect("valid template");
        solver.solve(None).expect("first solve");

        solver
            .set_row_bounds(&[1], &[1.0], &[2.0])
            .expect("fixture patch");
        solver.solve(None).expect_err("range row must be rejected");

        let stats = solver.statistics();
        assert_eq!(stats.solve_count, 2);
        assert_eq!(stats.success_count, 1);
        assert_eq!(stats.failure_count, 1);
    }

    #[test]
    fn classify_row_keeps_equality_tolerance() {
        assert!(matches!(
            classify_row(0, 1.0, 1.0 + 5e-11),
            Ok(RowSense::Equal(rhs)) if rhs.to_bits() == 1.0_f64.to_bits()
        ));
        assert!(matches!(
            classify_row(4, 1.0, 1.0 + 2e-10),
            Err(SolverError::UnsupportedRow {
                row: 4,
                kind: UnsupportedRowKind::Range
            })
        ));
    }

    #[test]
    fn classify_row_maps_each_bound_pattern() {
        const INF: f64 = f64::INFINITY;
        assert_eq!(classify_row(0, 2.0, 2.0).ok(), Some(RowSense::Equal(2.0)));
        assert_eq!(
            classify_row(0, -INF, 3.0).ok(),
            Some(RowSense::LessEqual(3.0))
        );
        assert_eq!(
            classify_row(0, 1.0, INF).ok(),
            Some(RowSense::GreaterEqual(1.0))
        );
        for (lower, upper) in [(-INF, INF), (f64::NAN, f64::NAN)] {
            assert!(matches!(
                classify_row(5, lower, upper),
                Err(SolverError::UnsupportedRow {
                    row: 5,
                    kind: UnsupportedRowKind::Free
                })
            ));
        }
    }

    #[test]
    fn add_rows_without_model_returns_internal_error() {
        let mut solver = HighsSolver::new().unwrap();
        let batch = RowBatch {
            num_rows: 1,
            row_starts: vec![0, 0],
            col_indices: vec![],
            values: vec![],
            row_lower: vec![0.0],
            row_upper: vec![1.0],
        };
        batch.validate(0).expect("fixture is valid for 0 columns");

        let error = solver.add_rows(&batch).expect_err("no model is loaded");
        assert!(
            matches!(
                &error,
                SolverError::InternalError { message, error_code: None } if message == "no model loaded"
            ),
            "expected InternalError(no model loaded), got {error:?}"
        );
        assert_eq!(solver.num_rows, 0);
        assert_eq!(solver.dual_buffer.len(), 0);
        assert!(solver.template_cache.is_none());
    }

    #[test]
    fn solve_simple_lp() {
        let mut solver = HighsSolver::new().unwrap();
        let template = simple_bounded_lp();
        solver.load_model(template).expect("valid template");

        let sol = solver.solve(None).expect("should solve");

        assert!(
            (sol.objective - 1.0).abs() < 1e-6,
            "objective should be 1.0"
        );
        assert!(
            (sol.primal[0] - 1.0).abs() < 1e-6,
            "x should be at lower bound 1.0"
        );
    }

    #[test]
    fn solve_two_var_lp() {
        let mut solver = HighsSolver::new().unwrap();
        let template = two_var_lp();
        solver.load_model(template).expect("valid template");

        let sol = solver.solve(None).expect("should solve");

        assert!(
            (sol.objective - 1.0).abs() < 1e-6,
            "objective should be 1.0, got {}",
            sol.objective
        );
        assert!(sol.primal[0] >= 0.99, "x should be ~1.0");
    }

    #[test]
    fn solve_tracks_statistics() {
        let mut solver = HighsSolver::new().unwrap();
        let template = simple_bounded_lp();
        solver.load_model(template).expect("valid template");

        let _ = solver.solve(None).unwrap();
        let stats = solver.statistics();

        assert_eq!(stats.solve_count, 1);
        assert_eq!(stats.success_count, 1);
        assert!(stats.total_solve_time_seconds > 0.0);
    }

    #[test]
    fn solver_name_version() {
        let solver = HighsSolver::new().unwrap();
        assert!(solver.solver_name_version().contains("HiGHS"));
    }

    #[test]
    fn get_basis_returns_valid_sizes() {
        let mut solver = HighsSolver::new().unwrap();
        let template = two_var_lp();
        solver.load_model(template).expect("valid template");
        let _ = solver.solve(None).unwrap();

        let mut basis = Basis::new(0, 0);
        solver.get_basis(&mut basis).unwrap();

        assert_eq!(basis.col_status.len(), 2);
        assert_eq!(basis.row_status.len(), 1);
    }

    #[test]
    fn get_basis_reads_the_basis_of_the_last_lp() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(two_var_lp()).expect("valid template");
        solver.solve(None).expect("should solve");

        let mut basis = Basis {
            col_status: vec![BasisStatus::Upper; 3],
            row_status: vec![BasisStatus::Basic; 3],
        };
        solver
            .get_basis(&mut basis)
            .expect("a solved LP has a basis");

        assert_eq!(basis.col_status, [BasisStatus::Basic, BasisStatus::Lower]);
        // The `>=` row is handed to HiGHS negated, so which bound it sits at is not asserted
        assert_eq!(basis.row_status.len(), 1);
        assert_ne!(basis.row_status[0], BasisStatus::Basic);
    }

    #[test]
    fn get_basis_follows_the_rows_added_after_a_solve() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        solver.solve(None).expect("first solve");
        let mut basis = Basis::new(0, 0);
        solver
            .get_basis(&mut basis)
            .expect("a solved LP has a basis");
        assert_eq!((basis.col_status.len(), basis.row_status.len()), (3, 3));

        solver.add_rows(&base_batch()).expect("valid batch");
        solver.solve(None).expect("solve after add_rows");
        solver
            .get_basis(&mut basis)
            .expect("the solve after add_rows has a basis");

        assert_eq!((basis.col_status.len(), basis.row_status.len()), (3, 6));
    }

    fn assert_no_basis(solver: &mut HighsSolver) {
        let mut out = Basis::new(3, 4);
        out.col_status[1] = BasisStatus::Basic;
        out.row_status[2] = BasisStatus::Upper;
        let (cols, rows) = (out.col_status.clone(), out.row_status.clone());

        let error = solver
            .get_basis(&mut out)
            .expect_err("there is no valid basis");

        assert!(
            matches!(
                &error,
                SolverError::InternalError { message, error_code: None }
                    if message == "no valid basis: the last solve must be an LP, and the model unchanged since"
            ),
            "got {error:?}"
        );
        assert_eq!(out.col_status, cols);
        assert_eq!(out.row_status, rows);
    }

    #[test]
    fn get_basis_without_a_valid_basis_is_an_error() {
        let mut before_solve = HighsSolver::new().unwrap();
        before_solve
            .load_model(two_var_lp())
            .expect("valid template");
        assert_no_basis(&mut before_solve);

        let mut after_mip = HighsSolver::new().unwrap();
        after_mip
            .load_model(mixed_integer_lp())
            .expect("valid template");
        after_mip.solve(None).expect("should solve");
        assert_no_basis(&mut after_mip);

        let mut after_patch = HighsSolver::new().unwrap();
        after_patch
            .load_model(two_var_lp())
            .expect("valid template");
        after_patch.solve(None).expect("should solve");
        after_patch
            .set_col_bounds(&[0], &[0.0], &[5.0])
            .expect("valid patch");
        assert_no_basis(&mut after_patch);
    }

    #[test]
    fn get_basis_without_a_model_is_an_error() {
        let error = HighsSolver::new()
            .unwrap()
            .get_basis(&mut Basis::new(0, 0))
            .expect_err("no model is loaded");

        assert!(
            matches!(
                &error,
                SolverError::InternalError { message, error_code: None } if message == "no model loaded"
            ),
            "got {error:?}"
        );
    }

    const INF: f64 = f64::INFINITY;

    /// Three columns (costs 1, 1, 2, bounds `[0, 10]`) whose matrix is given as `(row, col, value)`
    /// triples. Each column keeps its triples in the order they appear, so a repeated `(row, col)`
    /// is a repeated entry of the column.
    fn mixed_lp(
        triples: &[(usize, usize, f64)],
        row_lower: Vec<f64>,
        row_upper: Vec<f64>,
    ) -> LpTemplate {
        let num_cols = 3;
        let mut col_starts = vec![0];
        let mut row_indices = Vec::new();
        let mut values = Vec::new();
        for col in 0..num_cols {
            for &(row, _, value) in triples.iter().filter(|triple| triple.1 == col) {
                row_indices.push(i32::try_from(row).expect("row fits i32"));
                values.push(value);
            }
            col_starts.push(i32::try_from(row_indices.len()).expect("nnz fits i32"));
        }
        LpTemplate {
            num_cols,
            num_rows: row_lower.len(),
            num_nz: values.len(),
            col_starts,
            row_indices,
            values,
            col_lower: vec![0.0; num_cols],
            col_upper: vec![10.0; num_cols],
            objective: vec![1.0, 1.0, 2.0],
            row_lower,
            row_upper,
            col_domains: vec![VariableDomain::Continuous; num_cols],
        }
    }

    /// Row 0: `x0 + x1 + x2 >= 3`, row 1: `x0 - x2 <= 4`, row 2: `x1 + x2 == 3`. Rows 0 and 2 are
    /// both binding at the optimum `(0, 3, 0)`, which is degenerate.
    const BASE_TRIPLES: [(usize, usize, f64); 7] = [
        (0, 0, 1.0),
        (0, 1, 1.0),
        (0, 2, 1.0),
        (1, 0, 1.0),
        (1, 2, -1.0),
        (2, 1, 1.0),
        (2, 2, 1.0),
    ];

    fn base_lp() -> LpTemplate {
        mixed_lp(&BASE_TRIPLES, vec![3.0, -INF, 3.0], vec![INF, 4.0, 3.0])
    }

    /// Rows 3 to 5 on top of the base rows: `x0 + 0.75 x2 + 0.75 x2 >= 2` (columns out of order,
    /// column 2 twice), `x1 <= 2` and `x0 + x1 <= 6`.
    const BATCH_TRIPLES: [(usize, usize, f64); 6] = [
        (3, 2, 0.75),
        (3, 0, 1.0),
        (3, 2, 0.75),
        (4, 1, 1.0),
        (5, 0, 1.0),
        (5, 1, 1.0),
    ];

    fn base_batch() -> RowBatch {
        RowBatch {
            num_rows: 3,
            row_starts: vec![0, 3, 4, 6],
            col_indices: vec![2, 0, 2, 1, 0, 1],
            values: vec![0.75, 1.0, 0.75, 1.0, 1.0, 1.0],
            row_lower: vec![2.0, -INF, -INF],
            row_upper: vec![INF, 2.0, 6.0],
        }
    }

    fn base_lp_with_batch_rows() -> LpTemplate {
        let triples: Vec<_> = BASE_TRIPLES.iter().chain(&BATCH_TRIPLES).copied().collect();
        mixed_lp(
            &triples,
            vec![3.0, -INF, 3.0, 2.0, -INF, -INF],
            vec![INF, 4.0, 3.0, INF, 2.0, 6.0],
        )
    }

    /// `min -3 x - y` with `x` binary, `y` in `[0, 10]` and `2 x + y <= 4`: optimum `(1, 2)`.
    fn mixed_integer_lp() -> LpTemplate {
        LpTemplate {
            num_cols: 2,
            num_rows: 1,
            num_nz: 2,
            col_starts: vec![0, 1, 2],
            row_indices: vec![0, 0],
            values: vec![2.0, 1.0],
            col_lower: vec![0.0, 0.0],
            col_upper: vec![5.0, 10.0],
            objective: vec![-3.0, -1.0],
            row_lower: vec![-INF],
            row_upper: vec![4.0],
            col_domains: vec![VariableDomain::Binary, VariableDomain::Continuous],
        }
    }

    fn bits(values: &[f64]) -> Vec<u64> {
        values.iter().map(|value| value.to_bits()).collect()
    }

    fn assert_same_bits(got: &LpSolution, expected: &LpSolution) {
        assert_eq!(got.objective.to_bits(), expected.objective.to_bits());
        assert_eq!(bits(&got.primal), bits(&expected.primal));
        assert_eq!(bits(&got.dual), bits(&expected.dual));
        assert_eq!(bits(&got.reduced_costs), bits(&expected.reduced_costs));
        assert_eq!(got.iterations, expected.iterations);
    }

    fn fresh_solve(template: LpTemplate) -> LpSolution {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(template).expect("valid template");
        solver.solve(None).expect("should solve").to_owned()
    }

    /// `min -x - 2y` with `x + y <= 4`, `x + 3y <= 6` and `0 <= x, y <= 3`: optimum `(3, 1)`, with
    /// `x` nonbasic at its upper bound.
    fn upper_bounded_lp() -> LpTemplate {
        LpTemplate {
            num_cols: 2,
            num_rows: 2,
            num_nz: 4,
            col_starts: vec![0, 2, 4],
            row_indices: vec![0, 1, 0, 1],
            values: vec![1.0, 1.0, 1.0, 3.0],
            col_lower: vec![0.0, 0.0],
            col_upper: vec![3.0, 3.0],
            objective: vec![-1.0, -2.0],
            row_lower: vec![-INF, -INF],
            row_upper: vec![4.0, 6.0],
            col_domains: vec![VariableDomain::Continuous; 2],
        }
    }

    #[test]
    fn lp_iterations_and_reduced_costs_are_measured() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(upper_bounded_lp())
            .expect("valid template");

        let first = solver.solve(None).expect("should solve").to_owned();
        assert_eq!(first.iterations, 1);
        // Reduced cost of `x`: -1 - 1 * (-2/3), where -2/3 is the dual of `x + 3y <= 6`.
        assert_eq!(first.reduced_costs.len(), 2);
        for (&got, expected) in first.reduced_costs.iter().zip([-1.0 / 3.0, 0.0]) {
            assert!(
                (got - expected).abs() < 1e-9,
                "got {got}, expected {expected}"
            );
        }

        let second = solver.solve(None).expect("should solve").to_owned();
        assert_eq!(second.iterations, 0, "the basis is already optimal");
        assert_eq!(bits(&second.reduced_costs), bits(&first.reduced_costs));
        assert_eq!(solver.statistics().total_iterations, 1);
    }

    #[test]
    fn milp_publishes_zero_reduced_costs() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(upper_bounded_lp())
            .expect("valid template");
        let lp = solver.solve(None).expect("should solve").to_owned();
        assert!(
            lp.reduced_costs.iter().any(|&cost| cost != 0.0),
            "the LP must leave reduced costs in the buffer"
        );

        solver
            .load_model(mixed_integer_lp())
            .expect("valid template");
        let milp = solver.solve(None).expect("should solve").to_owned();
        assert_eq!(milp.reduced_costs, vec![0.0; 2]);
    }

    #[test]
    fn resident_patch_before_first_solve_matches_fresh_load() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        solver
            .set_col_bounds(&[2, 0], &[0.5, 0.25], &[6.0, 8.0])
            .expect("fixture patch");
        solver
            .set_row_bounds(&[2, 0, 1], &[4.0, 3.5, -INF], &[4.0, INF, 5.0])
            .expect("fixture patch");
        let patched = solver.solve(None).expect("should solve").to_owned();

        let fresh = fresh_solve(LpTemplate {
            col_lower: vec![0.25, 0.0, 0.5],
            col_upper: vec![8.0, 10.0, 6.0],
            row_lower: vec![3.5, -INF, 4.0],
            row_upper: vec![INF, 5.0, 4.0],
            ..base_lp()
        });
        assert_same_bits(&patched, &fresh);
    }

    #[test]
    fn resident_load_after_history_matches_fresh_solver() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        solver.solve(None).expect("first solve");
        solver
            .set_col_bounds(&[1], &[0.0], &[2.5])
            .expect("fixture patch");
        solver
            .set_row_bounds(&[0, 2], &[2.5, 3.0], &[INF, 3.0])
            .expect("fixture patch");
        solver.add_rows(&base_batch()).expect("valid batch");
        solver.solve(None).expect("solve after the patches");

        for template in [
            two_var_lp(),
            mixed_integer_lp(),
            base_lp(),
            base_lp_with_batch_rows(),
        ] {
            solver.load_model(template.clone()).expect("valid template");
            let reloaded = solver.solve(None).expect("should solve").to_owned();
            assert_same_bits(&reloaded, &fresh_solve(template));
        }
    }

    #[test]
    fn resident_add_rows_after_solve_keeps_fresh_objective() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        solver.solve(None).expect("first solve");
        solver.add_rows(&base_batch()).expect("valid batch");
        let appended = solver.solve(None).expect("solve after add_rows").objective;

        let fresh = fresh_solve(base_lp_with_batch_rows()).objective;
        // Same LP reached from a different starting basis: objective equal up to the solver's
        // feasibility tolerance, scaled by the objective (`solver-contract.md` section 4).
        assert!(
            (appended - fresh).abs() <= 1e-9 * fresh.abs().max(1.0),
            "objective {appended} differs from the fresh load {fresh}"
        );
    }

    #[test]
    fn invalid_bounds_patch_is_an_error_and_keeps_the_model() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        let before = solver.solve(None).expect("first solve").objective;

        // The rows and columns before the bad one would move the objective if they were applied.
        let errors = [
            solver.set_row_bounds(&[0, 1], &[3.0], &[INF, 4.0]),
            solver.set_col_bounds(&[0], &[5.0], &[10.0, 10.0]),
            solver.set_row_bounds(&[0, 3], &[9.0, 3.0], &[INF, INF]),
            solver.set_col_bounds(&[0, 3], &[5.0, 0.0], &[10.0, 1.0]),
        ]
        .map(|result| result.expect_err("invalid patch").to_string());
        assert_eq!(
            errors,
            [
                "invalid bounds patch: 2 indices for 1 lower bounds",
                "invalid bounds patch: 1 indices for 2 upper bounds",
                "invalid bounds patch: row index 3 is out of range for 3 rows",
                "invalid bounds patch: column index 3 is out of range for 3 columns",
            ]
        );

        let after = solver
            .solve(None)
            .expect("solve after the rejected patches")
            .objective;
        assert_eq!(after.to_bits(), before.to_bits());
    }

    #[test]
    fn bounds_patch_without_model_is_an_error() {
        let mut solver = HighsSolver::new().unwrap();
        for error in [
            solver
                .set_row_bounds(&[0], &[0.0], &[1.0])
                .expect_err("no model"),
            solver
                .set_col_bounds(&[0], &[0.0], &[1.0])
                .expect_err("no model"),
        ] {
            assert!(
                matches!(&error, SolverError::InternalError { message, .. } if message == "no model loaded"),
                "expected InternalError(no model loaded), got {error:?}"
            );
        }
    }

    #[test]
    fn patch_failure_in_highs_is_returned_by_the_patch() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        let before = solver.solve(None).expect("first solve").objective;

        let error = solver
            .set_col_bounds(&[1, 1], &[0.0, 0.0], &[5.0, 5.0])
            .expect_err("HiGHS rejects a repeated column index");
        assert!(
            matches!(&error, SolverError::InternalError { message, .. } if message.contains("Highs_changeColsBoundsBySet")),
            "expected InternalError naming Highs_changeColsBoundsBySet, got {error:?}"
        );

        let after = solver.solve(None).expect("the solve has no error left");
        assert!((after.objective - before).abs() <= 1e-9 * before.abs().max(1.0));
    }

    #[test]
    fn row_patch_failure_in_highs_keeps_the_declared_row_bounds() {
        let template = base_lp();
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(template.clone()).expect("valid template");

        let error = solver
            .set_row_bounds(&[1, 1], &[0.0, 0.0], &[5.0, 5.0])
            .expect_err("HiGHS rejects a repeated row index");
        assert!(
            matches!(&error, SolverError::InternalError { message, .. } if message.contains("Highs_changeRowsBoundsBySet")),
            "expected InternalError naming Highs_changeRowsBoundsBySet, got {error:?}"
        );

        assert_eq!(solver.declared_row_lower, template.row_lower);
        assert_eq!(solver.declared_row_upper, template.row_upper);
    }

    #[test]
    fn every_highs_status_has_an_outcome() {
        use std::cell::Cell;

        enum Expected {
            Done,
            Infeasible,
            Unbounded,
            TimeLimit,
            IterationLimit,
            NumericalDifficulty,
            Internal(&'static str),
        }
        use Expected::{
            Done, Infeasible, IterationLimit, NumericalDifficulty, TimeLimit, Unbounded,
        };
        use HighsModelStatus as Status;

        const ELAPSED: f64 = 2.5;
        const ITERATIONS: u64 = 7;
        let table: [(Status, Expected); 19] = [
            (Status::NotSet, Expected::Internal("NotSet")),
            (Status::LoadError, Expected::Internal("LoadError")),
            (Status::ModelError, Expected::Internal("ModelError")),
            (Status::PresolveError, Expected::Internal("PresolveError")),
            (Status::SolveError, Expected::Internal("SolveError")),
            (Status::PostsolveError, Expected::Internal("PostsolveError")),
            (Status::ModelEmpty, Expected::Internal("ModelEmpty")),
            (Status::Optimal, Done),
            (Status::Infeasible, Infeasible),
            (Status::UnboundedOrInfeasible, Infeasible),
            (Status::Unbounded, Unbounded),
            (Status::ObjectiveBound, Expected::Internal("ObjectiveBound")),
            (
                Status::ObjectiveTarget,
                Expected::Internal("ObjectiveTarget"),
            ),
            (Status::ReachedTimeLimit, TimeLimit),
            (Status::ReachedIterationLimit, IterationLimit),
            (Status::Unknown, NumericalDifficulty),
            (
                Status::ReachedSolutionLimit,
                Expected::Internal("ReachedSolutionLimit"),
            ),
            (
                Status::ReachedInterrupt,
                Expected::Internal("ReachedInterrupt"),
            ),
            (
                Status::ReachedMemoryLimit,
                Expected::Internal("ReachedMemoryLimit"),
            ),
        ];

        for (code, (status, expected)) in (0..).zip(&table) {
            assert_eq!(Status::try_from(code), Ok(*status), "code {code}");

            let reads = Cell::new(0);
            let outcome = status_outcome(*status, ELAPSED, || {
                reads.set(reads.get() + 1);
                Ok(ITERATIONS)
            });
            let as_expected = match (expected, &outcome) {
                (Done, Ok(()))
                | (Infeasible, Err(SolverError::Infeasible))
                | (Unbounded, Err(SolverError::Unbounded))
                | (NumericalDifficulty, Err(SolverError::NumericalDifficulty { .. })) => true,
                (TimeLimit, Err(SolverError::TimeLimitExceeded { elapsed_seconds })) => {
                    elapsed_seconds.to_bits() == ELAPSED.to_bits()
                }
                (IterationLimit, Err(SolverError::IterationLimit { iterations })) => {
                    *iterations == ITERATIONS
                }
                (Expected::Internal(name), Err(SolverError::InternalError { message, .. })) => {
                    message.contains(name)
                }
                _ => false,
            };
            assert!(as_expected, "{status:?}: got {outcome:?}");
            assert_eq!(
                reads.get(),
                u32::from(matches!(expected, IterationLimit)),
                "{status:?}: the iteration count is read only for the iteration limit"
            );
        }
        assert!(
            Status::try_from(19).is_err(),
            "a new status needs a row in the table"
        );

        let unreadable = status_outcome(Status::ReachedIterationLimit, ELAPSED, || {
            Err(SolverError::BasisInconsistent)
        });
        assert!(matches!(unreadable, Err(SolverError::BasisInconsistent)));
    }

    #[test]
    fn iteration_limit_is_an_error_even_with_a_feasible_point() {
        let mut solver = HighsSolver::new().unwrap();
        solver
            .load_model(upper_bounded_lp())
            .expect("valid template");
        solver.model.set_str_option("presolve", "off");
        solver.model.set_int_option("simplex_iteration_limit", 1);

        let error = solver
            .solve(None)
            .map(|_| ())
            .expect_err("the solve stops at the iteration limit");

        assert!(
            matches!(error, SolverError::IterationLimit { iterations: 1 }),
            "expected IterationLimit {{ iterations: 1 }}, got {error:?}"
        );
        let statistics = solver.statistics();
        assert_eq!(statistics.failure_count, 1);
        assert!(statistics.total_solve_time_seconds > 0.0);
    }

    #[test]
    fn solver_moves_between_threads_and_keeps_solving() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        let first = solver.solve(None).expect("first solve").objective;

        let (mut solver, second) = std::thread::spawn(move || {
            solver
                .set_col_bounds(&[0], &[0.0], &[5.0])
                .expect("fixture patch");
            let objective = solver
                .solve(None)
                .expect("solve on another thread")
                .objective;
            (solver, objective)
        })
        .join()
        .expect("the worker does not panic");
        assert!((second - first).abs() <= 1e-9 * first.abs().max(1.0));

        let third = solver.solve(None).expect("solve back on the first thread");
        assert!((third.objective - first).abs() <= 1e-9 * first.abs().max(1.0));
    }

    #[test]
    fn load_model_failure_in_highs_drops_the_loaded_model() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");

        let mut broken = base_lp();
        broken.col_lower[0] = f64::INFINITY;
        let error = solver
            .load_model(broken)
            .expect_err("HiGHS rejects a column whose lower bound is +inf");
        assert!(
            matches!(&error, SolverError::InternalError { message, .. } if message.contains("Highs_passLp")),
            "expected InternalError naming Highs_passLp, got {error:?}"
        );

        for error in [
            solver.solve(None).map(|_| ()).expect_err("no model"),
            solver.add_rows(&base_batch()).expect_err("no model"),
            solver
                .set_row_bounds(&[0], &[0.0], &[1.0])
                .expect_err("no model"),
            solver
                .set_col_bounds(&[0], &[0.0], &[1.0])
                .expect_err("no model"),
        ] {
            assert!(
                matches!(&error, SolverError::InternalError { message, .. } if message == "no model loaded"),
                "expected InternalError(no model loaded), got {error:?}"
            );
        }
        solver
            .load_model(base_lp())
            .expect("a valid template loads again");
        solver.solve(None).expect("and solves");
    }

    #[test]
    fn declared_row_bounds_keep_capacity_across_loads() {
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(base_lp()).expect("valid template");
        solver.add_rows(&base_batch()).expect("valid batch");
        let kept = (
            solver.declared_row_lower.capacity(),
            solver.declared_row_upper.capacity(),
        );

        let mut broken = base_lp();
        broken.col_lower[0] = f64::INFINITY;
        solver
            .load_model(broken)
            .expect_err("HiGHS rejects a column whose lower bound is +inf");
        solver.load_model(base_lp()).expect("valid template again");

        assert!(solver.declared_row_lower.capacity() >= kept.0);
        assert!(solver.declared_row_upper.capacity() >= kept.1);
        assert_eq!(solver.declared_row_lower, [3.0, -INF, 3.0]);
        assert_eq!(solver.declared_row_upper, [INF, 4.0, 3.0]);
    }

    #[test]
    fn set_row_bounds_with_flipped_sense_keeps_the_declared_dual_sign() {
        // min -x - 2y with x, y in [0, 10], loaded as `x + y >= 1` and patched to `x + y <= 3`.
        let loaded = LpTemplate {
            objective: vec![-1.0, -2.0],
            ..two_var_lp()
        };
        let mut solver = HighsSolver::new().unwrap();
        solver.load_model(loaded.clone()).expect("valid template");
        solver.solve(None).expect("first solve");
        solver
            .set_row_bounds(&[0], &[-INF], &[3.0])
            .expect("fixture patch");
        let patched = solver.solve(None).expect("should solve").to_owned();

        let fresh = fresh_solve(LpTemplate {
            row_lower: vec![-INF],
            row_upper: vec![3.0],
            ..loaded
        });
        assert!((fresh.dual[0] + 2.0).abs() < 1e-9, "fixture is wrong");
        for (got, expected) in [
            (patched.objective, fresh.objective),
            (patched.primal[0], fresh.primal[0]),
            (patched.primal[1], fresh.primal[1]),
            (patched.dual[0], fresh.dual[0]),
        ] {
            assert!(
                (got - expected).abs() < 1e-9,
                "got {got}, expected {expected}"
            );
        }
    }
}
