//! CPLEX solver backend through the C wrapper in `csrc/` (see `crate::cplex_ffi`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::cplex_ffi::{self, CplexHandle, FfiError, Optimized, Outcome, Setting};
use crate::profile::CPLEX_NO_LIMIT;
use crate::{
    Basis, BasisStatus, CplexLpMethod, CplexProfile, LpTemplate, RowBatch, SolutionView,
    SolveReport, SolverError, SolverInterface, SolverStatistics,
};

/// CPLEX solver: one CPLEX environment and one resident problem per instance.
///
/// - **Resident model.** `load_model` copies the template into a fresh CPLEX problem once
///   (`CPXcopylp`, plus `CPXcopyctype` when a column is binary). `add_rows`, `set_row_bounds` and
///   `set_col_bounds` edit that problem in place, and `solve` rebuilds nothing.
/// - **Cold start unless a basis is given.** `solve(None)` sets `CPXPARAM_Advance` to 0, so CPLEX
///   ignores every basis earlier solves left. `solve(Some(basis))` installs the basis with
///   `CPXcopybase` and sets `CPXPARAM_Advance` to 1, except for an LP solved by the barrier
///   (`lp_method` `Barrier`), which does not start from a basis: there the basis is checked
///   against the model and ignored, the solve is cold, and `basis_offered` does not count it.
/// - **Profile.** Every [`CplexProfile`] field is set explicitly at the first solve; later solves
///   set only the fields that changed since then.
/// - **Status.** Every CPLEX solution status maps to a result. `INForUNBD` (presolve could not
///   tell infeasible from unbounded) is solved once more with presolve off, counted in
///   `retry_count`; if CPLEX still cannot tell, the solve returns `Infeasible`, as the `HiGHS`
///   backend does. The deterministic time limit and the tree memory limit end a solve with
///   their own errors (`DeterministicTimeLimitExceeded`, `TreeMemoryLimitExceeded`). A status
///   CPLEX did not document when this was written becomes `InternalError` carrying its code.
/// - **MIP.** A MIP has no duals: after one, `dual` and `reduced_costs` are all zero.
/// - **Basis.** Only a basic solution (`CPXsolninfo`) has a basis for `get_basis`: a MIP's and
///   a barrier solution without crossover (`solution_type` `NonBasic`) have none.
/// - **Statistics** are read from CPLEX or measured around the optimize calls. The iterations of
///   an LP solve are its simplex iterations (`CPXgetitcnt`, which after the barrier counts the
///   crossover's) plus its barrier iterations (`CPXgetbaritcnt`); those of a MIP solve are
///   `CPXgetmipitcnt`. A presolve retry adds its own.
/// - **Solve report.** `last_solve_report` supplies every field once an optimize call ran: wall
///   time and deterministic ticks (`CPXgetdettime`) around the optimize calls, simplex and (LP)
///   barrier iterations as above, and for a MIP its nodes (`CPXgetnodecnt`) and, when it has an
///   incumbent, its relative gap (`CPXgetmiprelgap`). A presolve retry adds its time, ticks,
///   iterations and nodes; the gap is the retry's.
/// - **Log.** [`CplexSolver::for_run`] sends CPLEX's whole log (its results, warning, error and
///   log channels) to [`CplexSolver::LOG_FILE`] in the run's output directory, each message
///   written and flushed as it arrives, so the file follows the run; `log_note` writes the
///   caller's lines among them. [`CplexSolver::new`] keeps no log. Once a write to the log
///   fails, every later `solve` returns `Io` naming the file.
/// - **Errors outside `solve`.** `load_model`, `add_rows`, `set_row_bounds` and `set_col_bounds`
///   cannot return an error. When CPLEX rejects one (or a row's bounds admit no value), the
///   resident model is no longer the caller's: every later `solve` returns that error, until a
///   `load_model` succeeds.
pub struct CplexSolver {
    handle: CplexHandle,
    num_cols: usize,
    num_rows: usize,
    is_mip: bool,
    /// Why the resident model cannot be solved, when it cannot.
    model_error: Option<SolverError>,
    /// Profile requested through `apply_profile`, applied at the next solve.
    profile: CplexProfile,
    /// Profile CPLEX holds; `None` before the first solve and after a failed parameter change.
    applied: Option<CplexProfile>,
    /// `CPXPARAM_Advance` as last set; `None` when unknown.
    advance: Option<bool>,
    /// Whether the last solve ended optimal on an LP of the current structure, so that CPLEX
    /// holds its basis.
    basis_available: bool,
    objective: f64,
    primal: Vec<f64>,
    dual: Vec<f64>,
    reduced_costs: Vec<f64>,
    last_iterations: u64,
    /// What the last `solve` call reported, filled by its optimize runs.
    report: SolveReport,
    statistics: SolverStatistics,
    /// The file [`CplexSolver::for_run`] sends CPLEX's log to; `None` without a log.
    log_path: Option<PathBuf>,
}

/// File name of the log [`CplexSolver::for_run`] writes.
const LOG_FILE_NAME: &str = "cplex.log";

fn internal(error: FfiError) -> SolverError {
    SolverError::InternalError {
        message: error.message,
        error_code: error.code,
    }
}

/// A log at `path` that cannot be created or written, for the reason the wrapper gives.
fn log_failure(path: Option<&Path>, error: &FfiError) -> SolverError {
    let path = path.map_or_else(String::new, |path| format!(" {}", path.display()));
    SolverError::Io(format!("CPLEX log{path}: {}", error.message))
}

fn no_model() -> SolverError {
    SolverError::InternalError {
        message: "no model loaded".to_string(),
        error_code: None,
    }
}

/// Every parameter `profile` sets, in a fixed order. Destructuring makes a new field a compile
/// error here until it is forwarded.
fn settings(profile: &CplexProfile) -> [Setting; 23] {
    let CplexProfile {
        threads,
        parallel_mode,
        feasibility_tolerance,
        optimality_tolerance,
        mip_relative_gap,
        presolve,
        lp_method,
        solution_type,
        screen_output,
        barrier_convergence_tolerance,
        scaling,
        numerical_emphasis,
        dual_presolve,
        aggregator,
        mip_emphasis,
        mip_start_algorithm,
        mip_node_algorithm,
        probing,
        integrality_tolerance,
        mip_absolute_gap,
        deterministic_time_limit,
        tree_memory_limit,
        work_memory,
    } = *profile;
    [
        Setting::Threads(threads),
        Setting::ParallelMode(parallel_mode),
        Setting::FeasibilityTolerance(feasibility_tolerance),
        Setting::OptimalityTolerance(optimality_tolerance),
        Setting::MipRelativeGap(mip_relative_gap),
        Setting::Presolve(presolve),
        Setting::LpMethod(lp_method),
        Setting::SolutionType(solution_type),
        Setting::ScreenOutput(screen_output),
        Setting::BarrierConvergenceTolerance(barrier_convergence_tolerance),
        Setting::Scaling(scaling),
        Setting::NumericalEmphasis(numerical_emphasis),
        Setting::DualPresolve(dual_presolve),
        Setting::Aggregator(aggregator),
        Setting::MipEmphasis(mip_emphasis),
        Setting::MipStartAlgorithm(mip_start_algorithm),
        Setting::MipNodeAlgorithm(mip_node_algorithm),
        Setting::Probing(probing),
        Setting::IntegralityTolerance(integrality_tolerance),
        Setting::MipAbsoluteGap(mip_absolute_gap),
        Setting::DeterministicTimeLimit(deterministic_time_limit),
        Setting::TreeMemoryLimit(tree_memory_limit),
        Setting::WorkMemory(work_memory),
    ]
}

impl CplexSolver {
    /// Backend name, as [`SolverInterface::name`] returns it.
    pub const NAME: &'static str = "CPLEX";

    /// The file a run's solver log goes to in the run's output directory.
    pub const LOG_FILE: Option<&'static str> = Some(LOG_FILE_NAME);

    /// Opens CPLEX, as [`CplexSolver::new`], for a run whose outputs go to `output_dir`, and
    /// sends its log to [`CplexSolver::LOG_FILE`] there, created or truncated.
    ///
    /// # Errors
    ///
    /// As [`CplexSolver::new`], and `Io` naming the log file when it cannot be created.
    pub fn for_run(output_dir: &Path) -> Result<Self, SolverError> {
        let mut solver = Self::new()?;
        let path = output_dir.join(LOG_FILE_NAME);
        solver
            .handle
            .open_log(&path)
            .map_err(|error| log_failure(Some(&path), &error))?;
        solver.log_path = Some(path);
        Ok(solver)
    }

    /// `Io` naming the log once a write to it has failed.
    fn check_log(&mut self) -> Result<(), SolverError> {
        self.handle
            .log_status()
            .map_err(|error| log_failure(self.log_path.as_deref(), &error))
    }

    /// Opens a CPLEX environment (checking out a license) with the default profile.
    ///
    /// # Errors
    ///
    /// Returns `InternalError` with CPLEX's message and code when CPLEX cannot start, e.g.
    /// without a valid license.
    pub fn new() -> Result<Self, SolverError> {
        Ok(Self {
            handle: CplexHandle::open().map_err(internal)?,
            num_cols: 0,
            num_rows: 0,
            is_mip: false,
            model_error: Some(no_model()),
            profile: CplexProfile::default(),
            applied: None,
            advance: None,
            basis_available: false,
            objective: 0.0,
            primal: Vec::new(),
            dual: Vec::new(),
            reduced_costs: Vec::new(),
            last_iterations: 0,
            report: SolveReport::default(),
            statistics: SolverStatistics::default(),
            log_path: None,
        })
    }

    /// Version of the CPLEX library this binary links, as `V.R.M.F`.
    pub fn version() -> Option<String> {
        Some(cplex_ffi::version())
    }

    /// Sets the fields of the requested profile that differ from the applied one (all of them
    /// the first time).
    fn sync_profile(&mut self) -> Result<(), FfiError> {
        let wanted = settings(&self.profile);
        let previous = self.applied.take().map(|p| settings(&p));
        for (i, setting) in wanted.into_iter().enumerate() {
            if previous.is_none_or(|p| p[i] != setting) {
                self.handle.set(setting)?;
            }
        }
        self.applied = Some(self.profile);
        Ok(())
    }

    fn set_advance(&mut self, on: bool) -> Result<(), FfiError> {
        if self.advance != Some(on) {
            self.advance = None;
            self.handle.set(Setting::Advance(on))?;
            self.advance = Some(on);
        }
        Ok(())
    }

    /// Cold start for `None`; otherwise checks `basis` against the model and installs it, unless
    /// the barrier solves this LP: then the start is cold too.
    fn install_basis(&mut self, basis: Option<&Basis>) -> Result<(), SolverError> {
        let Some(basis) = basis else {
            return self.set_advance(false).map_err(internal);
        };
        if basis.row_status.len() != self.num_rows {
            self.statistics.basis_consistency_failures += 1;
            return Err(SolverError::BasisRowCountMismatch {
                expected: self.num_rows,
                got: basis.row_status.len(),
            });
        }
        if basis.col_status.len() != self.num_cols {
            self.statistics.basis_consistency_failures += 1;
            return Err(SolverError::BasisInconsistent);
        }
        if !self.is_mip && self.profile.lp_method == CplexLpMethod::Barrier {
            return self.set_advance(false).map_err(internal);
        }
        self.handle
            .copy_basis(&basis.col_status, &basis.row_status)
            .map_err(internal)?;
        self.set_advance(true).map_err(internal)?;
        self.statistics.basis_offered += 1;
        Ok(())
    }

    /// One optimize run, timed and added into `report`.
    fn optimize(&mut self) -> Result<Optimized, SolverError> {
        let start = Instant::now();
        let result = self.handle.optimize(self.is_mip);
        self.report.solve_time_seconds += start.elapsed().as_secs_f64();
        let run = result.map_err(internal)?;
        add_run(&mut self.report, &run);
        Ok(run)
    }

    /// Re-solves with presolve off, then restores the profile's presolve.
    fn optimize_without_presolve(&mut self) -> Result<Optimized, SolverError> {
        self.applied = None;
        self.handle
            .set(Setting::Presolve(false))
            .map_err(internal)?;
        let run = self.optimize();
        self.handle.set(Setting::Presolve(true)).map_err(internal)?;
        self.applied = Some(self.profile);
        run
    }

    /// Solves the resident model into the solution buffers.
    fn solve_resident(&mut self, basis: Option<&Basis>) -> Result<(), SolverError> {
        self.check_log()?;
        if let Some(error) = &self.model_error {
            return Err(error.clone());
        }
        self.sync_profile().map_err(internal)?;
        self.install_basis(basis)?;

        let mut run = self.optimize()?;
        let mut iterations = run_iterations(&run);
        let retried = run.outcome == Outcome::InfeasibleOrUnbounded && self.profile.presolve;
        if retried {
            self.statistics.retry_count += 1;
            run = self.optimize_without_presolve()?;
            iterations += run_iterations(&run);
        }
        self.last_iterations = iterations;
        self.statistics.total_iterations += iterations;
        self.check_log()?;

        if let Some(error) = outcome_error(
            &run,
            iterations,
            self.report.solve_time_seconds,
            &self.profile,
        ) {
            return Err(error);
        }

        self.objective = self
            .handle
            .get_solution(
                !self.is_mip,
                &mut self.primal,
                &mut self.dual,
                &mut self.reduced_costs,
            )
            .map_err(internal)?;
        if self.is_mip {
            self.dual.fill(0.0);
            self.reduced_costs.fill(0.0);
        }
        self.statistics.success_count += 1;
        if !retried {
            self.statistics.first_try_successes += 1;
        }
        self.basis_available = !self.is_mip && run.basic;
        Ok(())
    }
}

/// The error an optimize run under `profile` ends with, or `None` when it is optimal.
/// `iterations` and `elapsed_seconds` are the solve's, retry included.
fn outcome_error(
    run: &Optimized,
    iterations: u64,
    elapsed_seconds: f64,
    profile: &CplexProfile,
) -> Option<SolverError> {
    Some(match run.outcome {
        Outcome::Optimal => return None,
        Outcome::Infeasible | Outcome::InfeasibleOrUnbounded => SolverError::Infeasible,
        Outcome::Unbounded => SolverError::Unbounded,
        Outcome::Numerical => SolverError::NumericalDifficulty {
            message: format!("CPLEX status {}: {}", run.status, run.status_text),
        },
        Outcome::IterationLimit => SolverError::IterationLimit { iterations },
        Outcome::TimeLimit => SolverError::TimeLimitExceeded { elapsed_seconds },
        Outcome::DeterministicTimeLimit => SolverError::DeterministicTimeLimitExceeded {
            limit_ticks: profile.deterministic_time_limit.unwrap_or(CPLEX_NO_LIMIT),
        },
        Outcome::TreeMemoryLimit => SolverError::TreeMemoryLimitExceeded {
            limit_megabytes: profile.tree_memory_limit.unwrap_or(CPLEX_NO_LIMIT),
        },
        Outcome::NotSolved => SolverError::InternalError {
            message: format!("CPLEX stopped without a solution: {}", run.status_text),
            error_code: Some(run.status),
        },
        Outcome::Unknown => SolverError::InternalError {
            message: format!("unrecognized CPLEX status: {}", run.status_text),
            error_code: Some(run.status),
        },
    })
}

/// Adds one optimize run to the report of its solve: ticks, iterations and nodes add up, and the
/// gap is the run's.
fn add_run(report: &mut SolveReport, run: &Optimized) {
    *report.deterministic_ticks.get_or_insert(0.0) += run.deterministic_ticks;
    *report.simplex_iterations.get_or_insert(0) += run.simplex_iterations;
    if let Some(barrier) = run.barrier_iterations {
        *report.barrier_iterations.get_or_insert(0) += barrier;
    }
    if let Some(mip) = run.mip {
        *report.mip_nodes.get_or_insert(0) += mip.nodes;
        report.mip_relative_gap = mip.relative_gap;
    }
}

/// The iterations of one optimize run: its simplex iterations plus, for an LP, its barrier
/// iterations.
fn run_iterations(run: &Optimized) -> u64 {
    run.simplex_iterations + run.barrier_iterations.unwrap_or(0)
}

impl SolverInterface for CplexSolver {
    type Profile = CplexProfile;

    /// Records `profile`; the next `solve` sets in CPLEX the fields that changed.
    fn apply_profile(&mut self, profile: &Self::Profile) {
        self.profile = *profile;
    }

    fn load_model(&mut self, template: &LpTemplate) {
        self.basis_available = false;
        self.num_cols = template.num_cols;
        self.num_rows = template.num_rows;
        match self.handle.copy_lp(template) {
            Ok(is_mip) => {
                self.is_mip = is_mip;
                self.model_error = None;
            }
            Err(error) => self.model_error = Some(internal(error)),
        }
        self.handle.reserve(self.num_cols, self.num_rows);
        self.primal.resize(self.num_cols, 0.0);
        self.dual.resize(self.num_rows, 0.0);
        self.reduced_costs.resize(self.num_cols, 0.0);
    }

    fn add_rows(&mut self, rows: &RowBatch) {
        self.basis_available = false;
        if self.model_error.is_none()
            && let Err(error) = self.handle.add_rows(rows, self.num_cols)
        {
            self.model_error = Some(internal(error));
        }
        self.num_rows += rows.num_rows;
        self.handle.reserve(self.num_cols, self.num_rows);
        self.dual.resize(self.num_rows, 0.0);
    }

    fn set_row_bounds(&mut self, indices: &[usize], lower: &[f64], upper: &[f64]) {
        assert_eq!(indices.len(), lower.len());
        assert_eq!(indices.len(), upper.len());
        for &idx in indices {
            assert!(idx < self.num_rows, "row index out of range");
        }
        if self.model_error.is_none()
            && let Err(error) = self.handle.chg_row_bounds(indices, lower, upper)
        {
            self.model_error = Some(internal(error));
        }
    }

    fn set_col_bounds(&mut self, indices: &[usize], lower: &[f64], upper: &[f64]) {
        assert_eq!(indices.len(), lower.len());
        assert_eq!(indices.len(), upper.len());
        for &idx in indices {
            assert!(idx < self.num_cols, "column index out of range");
        }
        if self.model_error.is_none()
            && let Err(error) = self.handle.chg_col_bounds(indices, lower, upper)
        {
            self.model_error = Some(internal(error));
        }
    }

    /// Writes `note` to the log [`CplexSolver::for_run`] opened, or nothing without one.
    fn log_note(&mut self, note: &str) {
        self.handle.log_note(note);
    }

    /// Solves the resident model. On an LP solved by the barrier (`lp_method` `Barrier`), a
    /// `basis` of the model's size is ignored: the barrier does not start from a basis, so the
    /// solve is cold and `basis_offered` does not count it.
    fn solve(&mut self, basis: Option<&Basis>) -> Result<SolutionView<'_>, SolverError> {
        self.statistics.solve_count += 1;
        self.basis_available = false;
        self.last_iterations = 0;
        self.report = SolveReport::default();
        let result = self.solve_resident(basis);
        self.statistics.total_solve_time_seconds += self.report.solve_time_seconds;
        if let Err(error) = result {
            self.statistics.failure_count += 1;
            return Err(error);
        }
        Ok(SolutionView {
            objective: self.objective,
            primal: &self.primal,
            dual: &self.dual,
            reduced_costs: &self.reduced_costs,
            iterations: self.last_iterations,
            solve_time_seconds: self.report.solve_time_seconds,
        })
    }

    /// Writes CPLEX's basis after an optimal LP solve with a basic solution. After a MIP, a
    /// barrier solve without crossover (`solution_type` `NonBasic`), a failed solve, a structural
    /// change (`load_model`, `add_rows`) or a CPLEX error, there is no basis to read, and `out`
    /// gets the slack basis instead: every column `Lower`, every row `Basic`.
    fn get_basis(&mut self, out: &mut Basis) {
        out.resize(self.num_cols, self.num_rows);
        if self.basis_available
            && self
                .handle
                .get_basis(&mut out.col_status, &mut out.row_status)
                .is_ok()
        {
            return;
        }
        out.col_status.fill(BasisStatus::Lower);
        out.row_status.fill(BasisStatus::Basic);
    }

    fn statistics(&self) -> SolverStatistics {
        self.statistics.clone()
    }

    /// See the type documentation's solve report.
    fn last_solve_report(&self) -> SolveReport {
        self.report
    }

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn solver_name_version(&self) -> String {
        format!("{} {}", Self::NAME, cplex_ffi::version())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::num::NonZeroU32;

    use super::{CplexSolver, add_run, outcome_error};
    use crate::cplex_ffi::{MipProgress, Optimized, Outcome};
    use crate::{
        CplexAggregator, CplexDualPresolve, CplexLpMethod, CplexMipEmphasis, CplexNodeAlgorithm,
        CplexParallelMode, CplexProbing, CplexProfile, CplexScaling, CplexSolutionType, LpMethod,
        LpTemplate, SolveReport, SolverError, SolverInterface, VariableDomain,
    };

    /// min x0 + x1 s.t. x0 + x1 >= 2, 0 <= x <= 10.
    fn small_lp() -> LpTemplate {
        LpTemplate {
            num_cols: 2,
            num_rows: 1,
            num_nz: 2,
            col_starts: vec![0, 1, 2],
            row_indices: vec![0, 0],
            values: vec![1.0, 1.0],
            col_lower: vec![0.0; 2],
            col_upper: vec![10.0; 2],
            objective: vec![1.0, 1.0],
            row_lower: vec![2.0],
            row_upper: vec![f64::INFINITY],
            col_domains: vec![VariableDomain::Continuous; 2],
        }
    }

    #[test]
    fn a_run_writes_the_cplex_log_as_it_goes() {
        let dir = tempfile::tempdir().unwrap();
        let mut solver = CplexSolver::for_run(dir.path()).unwrap();
        let note = "==== labdessem: LP #01 ====";
        solver.log_note(note);
        solver.load_model(&small_lp());
        solver.solve(None).unwrap();

        // Read while the solver is still open: what CPLEX wrote is on disk already.
        let log = std::fs::read_to_string(dir.path().join("cplex.log")).unwrap();
        let (_, after_note) = log
            .split_once(&format!("{note}\n"))
            .unwrap_or_else(|| panic!("the note is not a line of the log:\n{log}"));
        assert!(
            !after_note.trim().is_empty(),
            "CPLEX wrote nothing after the note:\n{log}"
        );
        drop(solver);
    }

    #[test]
    fn a_log_that_cannot_be_created_fails_naming_it() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let Err(SolverError::Io(message)) = CplexSolver::for_run(&missing) else {
            panic!("a log in a missing directory must fail with Io");
        };
        let log = missing.join("cplex.log");
        assert!(message.contains(&log.display().to_string()), "{message}");
    }

    #[test]
    fn a_solver_without_a_log_takes_notes_and_writes_nothing() {
        let mut solver = CplexSolver::new().unwrap();
        solver.log_note("==== labdessem: LP #01 ====");
        solver.load_model(&small_lp());
        assert!((solver.solve(None).unwrap().objective - 2.0).abs() < 1e-9);
    }

    #[test]
    fn default_profile_is_set_explicitly() {
        // CPLEX's own default parallel mode is Auto; reading back Deterministic proves the
        // backend set the profile rather than inheriting CPLEX's defaults.
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&small_lp());
        solver.solve(None).unwrap();
        assert_eq!(
            solver.handle.read_profile().unwrap(),
            CplexProfile::default()
        );
    }

    #[test]
    fn every_profile_field_reaches_cplex() {
        let profile = CplexProfile {
            threads: 2,
            parallel_mode: CplexParallelMode::Opportunistic,
            feasibility_tolerance: 1e-7,
            optimality_tolerance: 1e-8,
            mip_relative_gap: 1e-3,
            presolve: false,
            lp_method: CplexLpMethod::Dual,
            solution_type: CplexSolutionType::Basic,
            screen_output: true,
            barrier_convergence_tolerance: 1e-7,
            scaling: CplexScaling::Aggressive,
            numerical_emphasis: true,
            dual_presolve: CplexDualPresolve::Off,
            aggregator: CplexAggregator::Passes(NonZeroU32::new(3).unwrap()),
            mip_emphasis: CplexMipEmphasis::HiddenFeasibility,
            mip_start_algorithm: CplexLpMethod::Barrier,
            mip_node_algorithm: CplexNodeAlgorithm::Primal,
            probing: CplexProbing::Off,
            integrality_tolerance: 1e-6,
            mip_absolute_gap: 1e-3,
            deterministic_time_limit: Some(1e6),
            tree_memory_limit: Some(512.0),
            work_memory: 1024.0,
        };
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&small_lp());
        solver.apply_profile(&profile);
        solver.solve(None).unwrap();
        assert_eq!(solver.handle.read_profile().unwrap(), profile);

        // A later change is applied by delta.
        let changed = CplexProfile {
            threads: 1,
            ..profile
        };
        solver.apply_profile(&changed);
        solver.solve(None).unwrap();
        assert_eq!(solver.handle.read_profile().unwrap(), changed);
    }

    #[test]
    fn the_lp_method_reaches_cplex_and_the_milp_profile_restores_the_defaults() {
        let mut milp = small_lp();
        milp.col_domains = vec![VariableDomain::Binary; 2];
        milp.col_upper = vec![1.0; 2];
        let mut solver = CplexSolver::new().unwrap();
        for (method, lp_method, solution_type) in [
            (
                LpMethod::BarrierWithCrossover,
                CplexLpMethod::Barrier,
                CplexSolutionType::Basic,
            ),
            (
                LpMethod::BarrierWithoutCrossover,
                CplexLpMethod::Barrier,
                CplexSolutionType::NonBasic,
            ),
        ] {
            // The order of a run: an LP stage, then the MILP stage with the default profile.
            let lp_profile = CplexProfile::default().with_lp_method(method).unwrap();
            solver.apply_profile(&lp_profile);
            solver.load_model(&small_lp());
            solver.solve(None).unwrap();
            let read = solver.handle.read_profile().unwrap();
            assert_eq!(
                (read.lp_method, read.solution_type),
                (lp_method, solution_type)
            );
            assert_eq!(read, lp_profile);

            solver.apply_profile(&CplexProfile::default());
            solver.load_model(&milp);
            solver.solve(None).unwrap();
            assert_eq!(
                solver.handle.read_profile().unwrap(),
                CplexProfile::default()
            );
        }
    }

    #[test]
    fn the_presolve_retry_keeps_the_barrier_profile() {
        // As in `presolve_is_restored_after_a_solve`, with the barrier.
        let mut template = small_lp();
        template.col_upper = vec![0.0; 2];
        for method in [
            LpMethod::BarrierWithCrossover,
            LpMethod::BarrierWithoutCrossover,
        ] {
            let profile = CplexProfile::default().with_lp_method(method).unwrap();
            let mut solver = CplexSolver::new().unwrap();
            solver.apply_profile(&profile);
            solver.load_model(&template);
            assert!(matches!(solver.solve(None), Err(SolverError::Infeasible)));
            assert!(solver.statistics().retry_count <= 1);
            assert_eq!(solver.handle.read_profile().unwrap(), profile);
        }
    }

    #[test]
    fn each_limit_ends_a_solve_with_its_own_error() {
        let profile = CplexProfile {
            deterministic_time_limit: Some(5e5),
            tree_memory_limit: Some(512.0),
            ..CplexProfile::default()
        };
        let run = |outcome| Optimized {
            outcome,
            status: 0,
            status_text: String::new(),
            simplex_iterations: 0,
            barrier_iterations: None,
            basic: false,
            deterministic_ticks: 0.0,
            mip: None,
        };
        let error = |outcome| outcome_error(&run(outcome), 7, 1.5, &profile);
        match error(Outcome::DeterministicTimeLimit) {
            Some(SolverError::DeterministicTimeLimitExceeded { limit_ticks }) => {
                assert_eq!(limit_ticks, 5e5);
            }
            other => panic!("deterministic time limit gave {other:?}"),
        }
        match error(Outcome::TreeMemoryLimit) {
            Some(SolverError::TreeMemoryLimitExceeded { limit_megabytes }) => {
                assert_eq!(limit_megabytes, 512.0);
            }
            other => panic!("tree memory limit gave {other:?}"),
        }
        assert!(matches!(
            error(Outcome::TimeLimit),
            Some(SolverError::TimeLimitExceeded { .. })
        ));
        assert!(error(Outcome::Optimal).is_none());
    }

    #[test]
    fn a_deterministic_time_limit_of_zero_stops_a_mip_with_its_own_error() {
        // No work is allowed, so CPLEX stops at its first check of the limit, with status
        // CPXMIP_DETTIME_LIM_INFEAS. Presolve is off so that it cannot solve the MIP outright.
        let mut milp = small_lp();
        milp.col_domains = vec![VariableDomain::Binary; 2];
        milp.col_upper = vec![1.0; 2];
        let mut solver = CplexSolver::new().unwrap();
        solver.apply_profile(&CplexProfile {
            deterministic_time_limit: Some(0.0),
            presolve: false,
            ..CplexProfile::default()
        });
        solver.load_model(&milp);
        assert!(matches!(
            solver.solve(None),
            Err(SolverError::DeterministicTimeLimitExceeded { .. })
        ));
    }

    /// An optimal run with these counts.
    fn optimal_run(
        simplex_iterations: u64,
        barrier_iterations: Option<u64>,
        deterministic_ticks: f64,
        mip: Option<MipProgress>,
    ) -> Optimized {
        Optimized {
            outcome: Outcome::Optimal,
            status: 1,
            status_text: String::new(),
            simplex_iterations,
            barrier_iterations,
            basic: false,
            deterministic_ticks,
            mip,
        }
    }

    #[test]
    fn a_retry_adds_its_counts_to_the_report_and_leaves_its_own_gap() {
        let mut lp = SolveReport::default();
        add_run(&mut lp, &optimal_run(3, Some(2), 1.5, None));
        add_run(&mut lp, &optimal_run(4, Some(0), 2.0, None));
        assert_eq!(
            lp,
            SolveReport {
                solve_time_seconds: 0.0,
                deterministic_ticks: Some(3.5),
                simplex_iterations: Some(7),
                barrier_iterations: Some(2),
                mip_nodes: None,
                mip_relative_gap: None,
            }
        );

        let mut mip = SolveReport::default();
        let progress = |nodes, relative_gap| MipProgress {
            nodes,
            relative_gap,
        };
        add_run(
            &mut mip,
            &optimal_run(10, None, 1.0, Some(progress(5, Some(0.1)))),
        );
        add_run(
            &mut mip,
            &optimal_run(20, None, 1.0, Some(progress(6, None))),
        );
        assert_eq!(
            mip,
            SolveReport {
                solve_time_seconds: 0.0,
                deterministic_ticks: Some(2.0),
                simplex_iterations: Some(30),
                barrier_iterations: None,
                mip_nodes: Some(11),
                mip_relative_gap: None,
            }
        );
    }

    #[test]
    fn an_lp_solve_reports_its_time_ticks_and_iterations_and_no_mip_progress() {
        let mut solver = CplexSolver::new().unwrap();
        assert_eq!(solver.last_solve_report(), SolveReport::default());
        solver.load_model(&small_lp());
        let seconds = solver.solve(None).unwrap().solve_time_seconds;

        let report = solver.last_solve_report();
        assert_eq!(report.solve_time_seconds, seconds);
        assert!(report.deterministic_ticks.is_some_and(|ticks| ticks >= 0.0));
        assert!(report.simplex_iterations.is_some());
        assert!(report.barrier_iterations.is_some());
        assert_eq!((report.mip_nodes, report.mip_relative_gap), (None, None));
    }

    #[test]
    fn a_mip_solve_reports_its_nodes_and_its_gap_only_with_an_incumbent() {
        let mut milp = small_lp();
        milp.col_domains = vec![VariableDomain::Binary; 2];
        milp.col_upper = vec![1.0; 2];
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&milp);
        solver.solve(None).unwrap();
        let optimal = solver.last_solve_report();
        assert!(optimal.mip_nodes.is_some());
        assert!(optimal.mip_relative_gap.is_some_and(|gap| gap >= 0.0));
        assert_eq!(optimal.barrier_iterations, None);

        // As in `a_deterministic_time_limit_of_zero_stops_a_mip_with_its_own_error`: stopped
        // before an incumbent, the solve still reports what ran.
        solver.apply_profile(&CplexProfile {
            deterministic_time_limit: Some(0.0),
            presolve: false,
            ..CplexProfile::default()
        });
        assert!(solver.solve(None).is_err());
        let stopped = solver.last_solve_report();
        assert!(stopped.deterministic_ticks.is_some());
        assert!(stopped.mip_nodes.is_some());
        assert_eq!(stopped.mip_relative_gap, None);
    }

    #[test]
    fn a_solve_that_fails_before_cplex_runs_reports_nothing() {
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&small_lp());
        solver.solve(None).unwrap();
        let wrong_size = crate::Basis::new(2, 5);
        assert!(solver.solve(Some(&wrong_size)).is_err());
        assert_eq!(solver.last_solve_report(), SolveReport::default());
    }

    #[test]
    fn threads_above_i32_max_is_an_error_not_a_panic() {
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&small_lp());
        solver.apply_profile(&CplexProfile {
            threads: 1 << 31,
            ..CplexProfile::default()
        });
        assert!(matches!(
            solver.solve(None),
            Err(SolverError::InternalError { .. })
        ));
    }

    #[test]
    fn solve_without_basis_turns_advanced_start_off() {
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&small_lp());
        solver.solve(None).unwrap();
        assert!(!solver.handle.read_advance().unwrap());

        let mut basis = crate::Basis::new(0, 0);
        solver.get_basis(&mut basis);
        solver.solve(Some(&basis)).unwrap();
        assert!(solver.handle.read_advance().unwrap());
        assert_eq!(solver.statistics().basis_offered, 1);

        solver.solve(None).unwrap();
        assert!(!solver.handle.read_advance().unwrap());
    }

    #[test]
    fn presolve_is_restored_after_a_solve() {
        // Infeasible: x0 + x1 >= 2 with both columns fixed at 0. Whether CPLEX's presolve says
        // INForUNBD (and the backend retries) is CPLEX's choice; either way the answer is
        // Infeasible and presolve is back on afterwards.
        let mut template = small_lp();
        template.col_upper = vec![0.0; 2];
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&template);
        assert!(matches!(solver.solve(None), Err(SolverError::Infeasible)));
        assert!(solver.statistics().retry_count <= 1);
        assert!(solver.handle.read_profile().unwrap().presolve);
    }

    #[test]
    fn rejected_row_bounds_make_every_later_solve_fail_until_reload() {
        let mut solver = CplexSolver::new().unwrap();
        solver.load_model(&small_lp());
        solver.set_row_bounds(&[0], &[5.0], &[1.0]);
        assert!(matches!(
            solver.solve(None),
            Err(SolverError::InternalError { .. })
        ));
        assert!(solver.solve(None).is_err());
        solver.load_model(&small_lp());
        assert!(solver.solve(None).is_ok());
    }
}
