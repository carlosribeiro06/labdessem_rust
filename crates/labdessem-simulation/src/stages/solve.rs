//! Solver interaction and stage execution functions.

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::time::Instant;

use labdessem_core::entities::MaxSwallowingBounds;
use labdessem_core::system::System;
use labdessem_model::constraints::ConstraintSet;
use labdessem_model::indexing::Indexing;
use labdessem_model::{
    ColumnLayout, Model, ModelError, RowFamily, RowLayout, RowRef, SolveMode, VarFamily, names,
};
use labdessem_network::{DcNetworkModel, FlowBuffers, FlowCutKey, detect_flow_violations};
use labdessem_solver::conversion::rows_to_row_batch;
use labdessem_solver::{
    HighsSolver, LpSolution, RowBatch, SolverError, SolverInterface, model_to_lp_template,
};

use crate::error::SimulationError;
use crate::max_swallowing::MaxSwallowingState;
use crate::results::{
    FlowViolation, IterationReport, NetworkInfeasibilityRecord,
    OperationalLimitInfeasibilityRecord, PhaseTimes,
};
use crate::workflow::IterationStage;

use super::common::model_dimensions;
use super::helpers::{
    add_flow_cuts, add_operational_limit_slacks, collect_network_infeasibilities,
    collect_operational_limit_infeasibilities, extend_cut_set, injection_columns,
};
use super::sizing::Sizing;

/// What `solve_stage` and `solve_stage_without_network` return: the solution of the model they
/// solved, the flow violations found on it (none without the network), whether the relaxed (slack)
/// model was needed, and the row and column layouts and the constraints of the model that produced
/// `solution` (the relaxed one when `used_slacks`, whose layout counts the slack columns).
pub(crate) struct StageSolution {
    pub(crate) solution: LpSolution,
    pub(crate) violations: Vec<FlowViolation>,
    pub(crate) used_slacks: bool,
    pub(crate) rows: RowLayout,
    pub(crate) columns: ColumnLayout,
    pub(crate) constraints: ConstraintSet,
}

/// A `StageSolution` that keeps the whole model that produced the solution, which the LP cut loop
/// appends the rows of the next cuts to.
struct SolvedStage {
    solution: LpSolution,
    violations: Vec<FlowViolation>,
    used_slacks: bool,
    rows: RowLayout,
    columns: ColumnLayout,
    model: Model,
}

impl From<SolvedStage> for StageSolution {
    fn from(stage: SolvedStage) -> Self {
        Self {
            solution: stage.solution,
            violations: stage.violations,
            used_slacks: stage.used_slacks,
            rows: stage.rows,
            columns: stage.columns,
            constraints: stage.model.constraints,
        }
    }
}

/// What the LP cut loop passes to a solve that appends the rows of new cuts instead of loading
/// the model again: the non-relaxed model the solver holds with its row layout, which has none of
/// the rows of `new_keys`, the batch buffer the rows are converted into and the buffers of the
/// max swallowing patch.
struct Warm<'a> {
    model: Model,
    rows: RowLayout,
    new_keys: &'a [FlowCutKey],
    batch: &'a mut RowBatch,
    patch: &'a mut RowPatchBuffers,
}

/// Commitment of a MILP solution, to be fixed in the LP-FIXED models solved after it: the columns
/// of the four commitment families (thermal commitment, startup, shutdown and hydro commitment),
/// in column order, and the 0/1 value each takes. The layout is the same in the MILP, LP-FIXED and
/// relaxed models, so the columns of the MILP solution are the columns to patch.
#[derive(Debug)]
pub(crate) struct CommitmentFixes {
    columns: Vec<usize>,
    values: Vec<f64>,
}

impl CommitmentFixes {
    /// Rounds the commitment columns of `source` at one half: `>= 0.5` fixes 1, anything else 0.
    /// `columns` is the layout of the model that produced `source`.
    ///
    /// # Errors
    ///
    /// `SimulationError::IterativeProcess` naming the family and the column when `source.primal`
    /// ends before a commitment column.
    pub(crate) fn from_solution(
        columns: &ColumnLayout,
        source: &LpSolution,
    ) -> Result<Self, SimulationError> {
        let families = [
            VarFamily::ThermalCommitment,
            VarFamily::ThermalStartup,
            VarFamily::ThermalShutdown,
            VarFamily::HydroCommitment,
        ];
        let count = columns.range(VarFamily::HydroCommitment).end
            - columns.range(VarFamily::ThermalCommitment).start;
        let mut fixed_columns = Vec::with_capacity(count);
        let mut values = Vec::with_capacity(count);
        for family in families {
            for column in columns.range(family) {
                let Some(value) = source.primal.get(column) else {
                    return Err(SimulationError::IterativeProcess(format!(
                        "the MILP solution has {} columns and none for {family:?} column {column}",
                        source.primal.len()
                    )));
                };
                fixed_columns.push(column);
                values.push(if *value >= 0.5 { 1.0 } else { 0.0 });
            }
        }
        Ok(Self {
            columns: fixed_columns,
            values,
        })
    }

    /// Fixes the commitment columns of the model `solver` has loaded. The one writer of the
    /// commitment bounds (R40): call it after `load_model` and before the first `solve`, which
    /// stays cold.
    ///
    /// # Errors
    ///
    /// The `SolverError` of `set_col_bounds`.
    pub(crate) fn apply(&self, solver: &mut HighsSolver) -> Result<(), SolverError> {
        solver.set_col_bounds(&self.columns, &self.values, &self.values)
    }
}

/// Solve a model using the HiGHS solver, copying the solution into `out`. `fixes` is applied to the
/// loaded model before the solve. Adds the wall time of the template build, the solver call and
/// the solution extraction to `times`. `out` holds the solution only when the result is `Ok`.
pub(crate) fn solve_model_direct(
    solver: &mut HighsSolver,
    model: &Model,
    fixes: Option<&CommitmentFixes>,
    times: &mut PhaseTimes,
    out: &mut LpSolution,
) -> Result<(), SolverError> {
    let started_at = Instant::now();
    let template = model_to_lp_template(model)?;
    times.template += started_at.elapsed();

    let started_at = Instant::now();
    solver.load_model(template)?;
    if let Some(fixes) = fixes {
        fixes.apply(solver)?;
    }
    let solved = solver.solve(None);
    times.solver += started_at.elapsed();

    let started_at = Instant::now();
    let copied = solved.map(|view| view.copy_into(out));
    times.extraction += started_at.elapsed();
    copied
}

/// Indices and bounds of one row patch. The vectors are reserved by `with_capacity` and reused by
/// `clear()`.
pub(super) struct RowPatchBuffers {
    indices: Vec<usize>,
    lower: Vec<f64>,
    upper: Vec<f64>,
}

impl RowPatchBuffers {
    pub(super) fn with_capacity(rows: usize) -> Self {
        Self {
            indices: Vec::with_capacity(rows),
            lower: Vec::with_capacity(rows),
            upper: Vec::with_capacity(rows),
        }
    }

    /// Sets the bounds of the rows of the patch on the model `solver` holds.
    ///
    /// # Errors
    ///
    /// The `SolverError` of `set_row_bounds`.
    pub(super) fn apply(&self, solver: &mut HighsSolver) -> Result<(), SolverError> {
        solver.set_row_bounds(&self.indices, &self.lower, &self.upper)
    }
}

/// Sets the right-hand side of every max swallowing row of `model` to the bound in `bounds`, and
/// fills `buffers` with the patch that sets the same bounds on the model the solver holds, for
/// `RowPatchBuffers::apply`. The one writer of those right-hand sides once the model is built
/// (R40): the rows are `<=` rows, so the solver gets `(-inf, rhs)`. `rows` is the layout of
/// `model`.
///
/// # Errors
///
/// `ModelError::MissingMaxSwallowingBound` when `bounds` has no value for a row.
pub(super) fn patch_max_swallowing_rows(
    system: &System,
    model: &mut Model,
    rows: &RowLayout,
    bounds: &MaxSwallowingBounds,
    buffers: &mut RowPatchBuffers,
) -> Result<(), SimulationError> {
    buffers.indices.clear();
    buffers.lower.clear();
    buffers.upper.clear();
    let range = rows.range(RowFamily::MaxSwallowing);
    let first_row = range.start;
    for (offset, constraint) in model.constraints.linear_constraints[range]
        .iter_mut()
        .enumerate()
    {
        let RowRef::MaxSwallowing { plant, period } = constraint.row else {
            return Err(SimulationError::IterativeProcess(format!(
                "row {} is in the max swallowing range of the row layout and is not a max swallowing row",
                first_row + offset
            )));
        };
        let Some(rhs) = bounds.get(plant as usize, period as usize) else {
            return Err(ModelError::MissingMaxSwallowingBound {
                plant: system.hydro_plants[plant as usize].name.clone(),
                period: period as usize,
            }
            .into());
        };
        constraint.rhs = rhs;
        buffers.indices.push(first_row + offset);
        buffers.lower.push(f64::NEG_INFINITY);
        buffers.upper.push(rhs);
    }
    Ok(())
}

fn row_batch_with_capacity(rows: usize, nnz: usize) -> RowBatch {
    RowBatch {
        num_rows: 0,
        row_starts: Vec::with_capacity(rows + 1),
        col_indices: Vec::with_capacity(nnz),
        values: Vec::with_capacity(nnz),
        row_lower: Vec::with_capacity(rows),
        row_upper: Vec::with_capacity(rows),
    }
}

/// Capacity of each vector of `batch` and `patch`, by name, for the checks of the cut loop.
fn reused_capacities(batch: &RowBatch, patch: &RowPatchBuffers) -> [(&'static str, usize); 8] {
    [
        ("batch.row_starts", batch.row_starts.capacity()),
        ("batch.col_indices", batch.col_indices.capacity()),
        ("batch.values", batch.values.capacity()),
        ("batch.row_lower", batch.row_lower.capacity()),
        ("batch.row_upper", batch.row_upper.capacity()),
        ("patch.indices", patch.indices.capacity()),
        ("patch.lower", patch.lower.capacity()),
        ("patch.upper", patch.upper.capacity()),
    ]
}

/// Capacity of the primal, dual and reduced cost vectors of `solution`, for the check of the cut
/// loop.
fn solution_capacities(solution: &LpSolution) -> [usize; 3] {
    [
        solution.primal.capacity(),
        solution.dual.capacity(),
        solution.reduced_costs.capacity(),
    ]
}

/// Appends the rows `first_row..` of `model` to the model `solver` holds, which has the rows
/// before them, and solves from the basis the solver kept, copying the solution into `out`. Adds
/// the wall time of the row conversion, the solver calls and the solution extraction to `times`.
/// `out` holds the solution only when the result is `Ok`.
fn solve_appended(
    solver: &mut HighsSolver,
    model: &Model,
    first_row: usize,
    batch: &mut RowBatch,
    times: &mut PhaseTimes,
    out: &mut LpSolution,
) -> Result<(), SolverError> {
    let started_at = Instant::now();
    rows_to_row_batch(
        model,
        first_row..model.constraints.linear_constraints.len(),
        batch,
    )?;
    times.template += started_at.elapsed();

    let started_at = Instant::now();
    solver.add_rows(batch)?;
    let solved = solver.solve(None);
    times.solver += started_at.elapsed();

    let started_at = Instant::now();
    let copied = solved.map(|view| view.copy_into(out));
    times.extraction += started_at.elapsed();
    copied
}

fn stage_model(
    system: &System,
    solve_mode: SolveMode,
    indexing: &Indexing,
    max_swallowing_bounds: Option<&MaxSwallowingBounds>,
) -> Result<Model, SimulationError> {
    let mut model = Model::from_system(system, solve_mode);
    if let Some(bounds) = max_swallowing_bounds {
        model
            .constraints
            .extend_with_max_swallowing(system, indexing, bounds)?;
    }
    Ok(model)
}

/// Largest excess (hm3) of a plant's turbining sum over its max swallowing bound treated as zero.
const MAX_SWALLOWING_EXCEED_TOL_HM3: f64 = 1e-6;

/// Diagnose an infeasible solve of `failing_model`, which carries max swallowing rows (ADR-017):
/// solve `max_swallowing_free_model` (the same model without max swallowing rows, with the same
/// relaxations) once and name the max swallowing rows of `failing_model` its solution exceeds.
///
/// Returns `SimulationError::MaxSwallowingInfeasible` when the max-swallowing-free model is feasible and
/// some row is exceeded, and `SimulationError::Solver { stage, iteration, source }` (the original
/// error, unchanged) otherwise. `fixes` is the commitment the failing solve fixed, applied to the
/// max-swallowing-free model too.
fn diagnose_max_swallowing_infeasibility(
    solver: &mut HighsSolver,
    system: &System,
    failing_model: &Model,
    max_swallowing_free_model: &Model,
    fixes: Option<&CommitmentFixes>,
    stage: IterationStage,
    iteration: usize,
    source: SolverError,
) -> SimulationError {
    // The error path produces no report, so its phase times are discarded.
    let mut solution = LpSolution::default();
    if solve_model_direct(
        solver,
        max_swallowing_free_model,
        fixes,
        &mut PhaseTimes::default(),
        &mut solution,
    )
    .is_err()
    {
        return SimulationError::Solver {
            stage,
            iteration,
            source,
        };
    }
    let layout = ColumnLayout::from_variables(&max_swallowing_free_model.variables);
    let mut rows = Vec::new();
    for row in failing_model.constraints.max_swallowing() {
        let RowRef::MaxSwallowing { plant, period } = row.row else {
            return SimulationError::Solver {
                stage,
                iteration,
                source,
            };
        };
        let mut lhs = 0.0;
        for term in &row.terms {
            if term.var.family != VarFamily::HydroTurbining {
                return SimulationError::Solver {
                    stage,
                    iteration,
                    source,
                };
            }
            let Some(value) = layout
                .column(term.var)
                .and_then(|column| solution.primal.get(column))
            else {
                return SimulationError::Solver {
                    stage,
                    iteration,
                    source,
                };
            };
            lhs += term.coefficient * value;
        }
        if lhs - row.rhs > MAX_SWALLOWING_EXCEED_TOL_HM3 {
            let Some(plant) = system.hydro_plants.get(plant as usize) else {
                return SimulationError::Solver {
                    stage,
                    iteration,
                    source,
                };
            };
            rows.push(names::max_swallowing_constraint_name(
                &plant.name,
                period as usize,
            ));
        }
    }
    if rows.is_empty() {
        SimulationError::Solver {
            stage,
            iteration,
            source,
        }
    } else {
        SimulationError::MaxSwallowingInfeasible {
            stage,
            iteration,
            rows,
        }
    }
}

/// Run LP cut loop until no violations or stalled.
///
/// Each iteration after the first appends the rows of the cuts the previous one found to the model
/// the solver holds and solves from the basis it kept; with max swallowing on, it first patches
/// the max swallowing rows to the bounds the previous solve left in the state. The first iteration
/// and every iteration after a solve that used slacks load the model again and solve cold.
///
/// The key, row batch, patch and solution buffers are reserved from `sizing` and never grow: a
/// debug build panics when one does, which is a `Sizing` bug. Every LP solve of the loop copies its
/// solution into the one solution buffer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_lp_cut_loop(
    system: &System,
    dc_network: &DcNetworkModel,
    accumulated_cuts: &mut BTreeSet<FlowCutKey>,
    mut max_swallowing: Option<&mut MaxSwallowingState>,
    steps: &mut Vec<IterationReport>,
    network_infeasibilities: &mut Vec<NetworkInfeasibilityRecord>,
    operational_limit_infeasibilities: &mut Vec<OperationalLimitInfeasibilityRecord>,
    flow_buffers: &mut FlowBuffers,
    solver: &mut HighsSolver,
    sizing: &Sizing,
) -> Result<(), SimulationError> {
    let mut iteration = 1usize;
    let mut resident: Option<(Model, RowLayout)> = None;
    let mut new_keys = Vec::with_capacity(sizing.flow_cut_keys_max());
    let mut batch = row_batch_with_capacity(sizing.flow_cut_rows_max(), sizing.flow_cut_nnz_max());
    let mut patch = RowPatchBuffers::with_capacity(sizing.max_swallowing_rows);
    let mut solution = LpSolution {
        primal: Vec::with_capacity(sizing.cols_max()),
        dual: Vec::with_capacity(sizing.rows_max()),
        reduced_costs: Vec::with_capacity(sizing.cols_max()),
        ..LpSolution::default()
    };
    let new_keys_capacity = new_keys.capacity();
    let reserved = reused_capacities(&batch, &patch);
    let reserved_solution = solution_capacities(&solution);
    loop {
        let warm = resident.take().map(|(model, rows)| Warm {
            model,
            rows,
            new_keys: &new_keys,
            batch: &mut batch,
            patch: &mut patch,
        });
        let SolvedStage {
            solution: returned,
            violations,
            used_slacks,
            rows,
            model,
            ..
        } = solve_stage_in(
            system,
            dc_network,
            SolveMode::LinearProgramming,
            accumulated_cuts,
            None,
            max_swallowing.as_deref_mut(),
            IterationStage::LinearProgramming,
            iteration,
            steps,
            network_infeasibilities,
            operational_limit_infeasibilities,
            flow_buffers,
            solver,
            warm,
            solution,
        )?;
        solution = returned;
        for ((name, capacity), (_, reserved_capacity)) in
            reused_capacities(&batch, &patch).into_iter().zip(reserved)
        {
            debug_assert_eq!(
                capacity, reserved_capacity,
                "{name} grew in the cut loop: Sizing bug"
            );
        }
        debug_assert_eq!(
            solution_capacities(&solution),
            reserved_solution,
            "solution buffer grew in the cut loop: Sizing bug"
        );
        resident = (!used_slacks).then_some((model, rows));

        if violations.is_empty() {
            return Ok(());
        }

        let new_cuts = extend_cut_set(accumulated_cuts, &violations, &mut new_keys);
        debug_assert_eq!(
            new_keys.capacity(),
            new_keys_capacity,
            "new_keys grew in the cut loop: Sizing bug"
        );
        if new_cuts == 0 {
            if used_slacks {
                return Ok(());
            }

            return Err(SimulationError::IterativeProcess(
                "LP flow-cut loop stalled because the same network violations persisted without generating new cuts".into(),
            ));
        }

        iteration += 1;
    }
}

/// Solve one stage over the full horizon. `max_swallowing` is read to build the model (normal and
/// relaxed) and then advanced, once, on the solution this function returns.
#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_stage(
    system: &System,
    dc_network: &DcNetworkModel,
    solve_mode: SolveMode,
    accumulated_cuts: &BTreeSet<FlowCutKey>,
    fixes: Option<&CommitmentFixes>,
    max_swallowing: Option<&mut MaxSwallowingState>,
    stage: IterationStage,
    iteration: usize,
    steps: &mut Vec<IterationReport>,
    network_infeasibilities: &mut Vec<NetworkInfeasibilityRecord>,
    operational_limit_infeasibilities: &mut Vec<OperationalLimitInfeasibilityRecord>,
    flow_buffers: &mut FlowBuffers,
    solver: &mut HighsSolver,
) -> Result<StageSolution, SimulationError> {
    solve_stage_in(
        system,
        dc_network,
        solve_mode,
        accumulated_cuts,
        fixes,
        max_swallowing,
        stage,
        iteration,
        steps,
        network_infeasibilities,
        operational_limit_infeasibilities,
        flow_buffers,
        solver,
        None,
        LpSolution::default(),
    )
    .map(StageSolution::from)
}

/// `solve_stage`, which loads the model it builds and solves it cold, or, given `warm`, appends the
/// rows of `warm.new_keys` to `warm.model` and solves from the basis the solver kept. `warm` is
/// for a stage without `fixes`, whose `accumulated_cuts` are the cuts of `warm.model` and
/// `warm.new_keys`. With max swallowing, the max swallowing rows of `warm.model` are patched to
/// its current bounds first. A warm solve that is infeasible or unbounded goes on to the relaxed
/// model, loaded and solved cold, as a cold one does. `summary` is the buffer the solve that
/// stands (the first or the relaxed one) copies its solution into, and it comes back in
/// `SolvedStage::solution`.
#[allow(clippy::too_many_arguments)]
fn solve_stage_in(
    system: &System,
    dc_network: &DcNetworkModel,
    solve_mode: SolveMode,
    accumulated_cuts: &BTreeSet<FlowCutKey>,
    fixes: Option<&CommitmentFixes>,
    max_swallowing: Option<&mut MaxSwallowingState>,
    stage: IterationStage,
    iteration: usize,
    steps: &mut Vec<IterationReport>,
    network_infeasibilities: &mut Vec<NetworkInfeasibilityRecord>,
    operational_limit_infeasibilities: &mut Vec<OperationalLimitInfeasibilityRecord>,
    flow_buffers: &mut FlowBuffers,
    solver: &mut HighsSolver,
    warm: Option<Warm<'_>>,
    mut summary: LpSolution,
) -> Result<SolvedStage, SimulationError> {
    debug_assert!(
        warm.is_none() || fixes.is_none(),
        "a warm solve has no commitment fixes"
    );
    let stage_started_at = Instant::now();
    let mut times = PhaseTimes::default();
    println!("Resolvendo {} #{:02}...", stage.label(), iteration);
    io::stdout().flush().ok();

    let indexing = Indexing::from_system(system);

    let build_model =
        |bounds: Option<&MaxSwallowingBounds>, relaxed: bool| -> Result<Model, SimulationError> {
            let mut model = stage_model(system, solve_mode, &indexing, bounds)?;
            add_flow_cuts(&mut model, system, accumulated_cuts, dc_network, relaxed);
            if relaxed {
                add_operational_limit_slacks(&mut model, system);
            }
            Ok(model)
        };
    let build_started_at = Instant::now();
    let (model, appended) = match warm {
        Some(Warm {
            mut model,
            rows,
            new_keys,
            batch,
            patch,
        }) => {
            if let Some(state) = max_swallowing.as_deref() {
                patch_max_swallowing_rows(system, &mut model, &rows, state.bounds(), patch)?;
                patch
                    .apply(solver)
                    .map_err(|source| SimulationError::Solver {
                        stage,
                        iteration,
                        source,
                    })?;
            }
            let first_row = model.constraints.linear_constraints.len();
            add_flow_cuts(&mut model, system, new_keys, dc_network, false);
            (model, Some((first_row, batch)))
        }
        None => (
            build_model(
                max_swallowing.as_deref().map(MaxSwallowingState::bounds),
                false,
            )?,
            None,
        ),
    };
    times.model_build += build_started_at.elapsed();
    let (variable_count, constraint_count) = model_dimensions(&model);

    let horizon = system.horizon.periods;
    let started_at = Instant::now();
    let mut used_slacks = false;
    let first_solve = match appended {
        Some((first_row, batch)) => {
            solve_appended(solver, &model, first_row, batch, &mut times, &mut summary)
        }
        None => solve_model_direct(solver, &model, fixes, &mut times, &mut summary),
    };
    let (rows, columns, model) = match first_solve {
        Ok(()) => (
            RowLayout::from_constraints(&model.constraints, horizon)?,
            ColumnLayout::from_variables(&model.variables),
            model,
        ),
        Err(SolverError::Infeasible | SolverError::Unbounded)
            if !accumulated_cuts.is_empty() || !system.operational_limits.is_empty() =>
        {
            used_slacks = true;
            println!(
                "{} #{:02} inviavel com restricoes de rede/limite. Adicionando folgas...",
                stage.label(),
                iteration
            );
            io::stdout().flush().ok();

            times.relaxed_resolves += 1;
            let build_started_at = Instant::now();
            let relaxed_model = build_model(
                max_swallowing.as_deref().map(MaxSwallowingState::bounds),
                true,
            )?;
            times.model_build += build_started_at.elapsed();

            match solve_model_direct(solver, &relaxed_model, fixes, &mut times, &mut summary) {
                Ok(()) => {}
                Err(SolverError::Infeasible) if max_swallowing.is_some() => {
                    return Err(diagnose_max_swallowing_infeasibility(
                        solver,
                        system,
                        &relaxed_model,
                        &build_model(None, true)?,
                        fixes,
                        stage,
                        iteration,
                        SolverError::Infeasible,
                    ));
                }
                Err(source) => {
                    return Err(SimulationError::Solver {
                        stage,
                        iteration,
                        source,
                    });
                }
            }
            network_infeasibilities.extend(collect_network_infeasibilities(
                system,
                accumulated_cuts,
                &relaxed_model.variables,
                &summary,
                stage,
                iteration,
            ));
            operational_limit_infeasibilities.extend(collect_operational_limit_infeasibilities(
                system,
                &relaxed_model,
                &summary,
                stage,
                iteration,
            ));
            (
                RowLayout::from_constraints(&relaxed_model.constraints, horizon)?,
                ColumnLayout::from_variables(&relaxed_model.variables),
                relaxed_model,
            )
        }
        Err(SolverError::Infeasible) if max_swallowing.is_some() => {
            return Err(diagnose_max_swallowing_infeasibility(
                solver,
                system,
                &model,
                &build_model(None, false)?,
                fixes,
                stage,
                iteration,
                SolverError::Infeasible,
            ));
        }
        Err(source) => {
            return Err(SimulationError::Solver {
                stage,
                iteration,
                source,
            });
        }
    };
    let solve_time = started_at.elapsed();
    if let Some(state) = max_swallowing {
        state.after_solve(
            system, &indexing, stage, iteration, solve_mode, &summary, &columns,
        );
    }
    let mut violations = Vec::new();
    detect_flow_violations(
        system,
        dc_network,
        &summary.primal,
        injection_columns(&columns),
        flow_buffers,
        &mut violations,
    );

    println!(
        "{} #{:02} concluido | objective = {:.4} | flow violations = {} | solve time = {:.3} s",
        stage.label(),
        iteration,
        summary.objective,
        violations.len(),
        solve_time.as_secs_f64()
    );
    io::stdout().flush().ok();

    times.stage_total = stage_started_at.elapsed();
    steps.push(IterationReport {
        stage,
        iteration,
        variable_count,
        constraint_count,
        objective_value: summary.objective,
        solution_status: if used_slacks {
            "OPTIMAL_WITH_SLACK".into()
        } else {
            "OPTIMAL".into()
        },
        solve_time,
        violation_count: violations.len(),
        phase_times: times,
    });

    Ok(SolvedStage {
        solution: summary,
        violations,
        used_slacks,
        rows,
        columns,
        model,
    })
}

/// Solve one stage over the full horizon without the network. `max_swallowing` is read to build the
/// model (normal and relaxed) and then advanced, once, on the solution this function returns.
#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_stage_without_network(
    system: &System,
    solve_mode: SolveMode,
    fixes: Option<&CommitmentFixes>,
    max_swallowing: Option<&mut MaxSwallowingState>,
    stage: IterationStage,
    iteration: usize,
    steps: &mut Vec<IterationReport>,
    operational_limit_infeasibilities: &mut Vec<OperationalLimitInfeasibilityRecord>,
    solver: &mut HighsSolver,
) -> Result<StageSolution, SimulationError> {
    let stage_started_at = Instant::now();
    let mut times = PhaseTimes::default();
    println!("Resolvendo {} #{:02}...", stage.label(), iteration);
    io::stdout().flush().ok();

    let indexing = Indexing::from_system(system);

    let build_model =
        |bounds: Option<&MaxSwallowingBounds>, relaxed: bool| -> Result<Model, SimulationError> {
            let mut model = stage_model(system, solve_mode, &indexing, bounds)?;
            if relaxed {
                add_operational_limit_slacks(&mut model, system);
            }
            Ok(model)
        };
    let build_started_at = Instant::now();
    let model = build_model(
        max_swallowing.as_deref().map(MaxSwallowingState::bounds),
        false,
    )?;
    times.model_build += build_started_at.elapsed();
    let (variable_count, constraint_count) = model_dimensions(&model);

    let horizon = system.horizon.periods;
    let started_at = Instant::now();
    let mut used_slacks = false;
    let mut summary = LpSolution::default();
    let first_solve = solve_model_direct(solver, &model, fixes, &mut times, &mut summary);
    let (rows, columns, constraints) = match first_solve {
        Ok(()) => (
            RowLayout::from_constraints(&model.constraints, horizon)?,
            ColumnLayout::from_variables(&model.variables),
            model.constraints,
        ),
        Err(SolverError::Infeasible | SolverError::Unbounded)
            if !system.operational_limits.is_empty() =>
        {
            used_slacks = true;
            println!(
                "{} #{:02} inviavel com restricoes de limite. Adicionando folgas...",
                stage.label(),
                iteration
            );
            io::stdout().flush().ok();

            times.relaxed_resolves += 1;
            let build_started_at = Instant::now();
            let relaxed_model = build_model(
                max_swallowing.as_deref().map(MaxSwallowingState::bounds),
                true,
            )?;
            times.model_build += build_started_at.elapsed();

            match solve_model_direct(solver, &relaxed_model, fixes, &mut times, &mut summary) {
                Ok(()) => {}
                Err(SolverError::Infeasible) if max_swallowing.is_some() => {
                    return Err(diagnose_max_swallowing_infeasibility(
                        solver,
                        system,
                        &relaxed_model,
                        &build_model(None, true)?,
                        fixes,
                        stage,
                        iteration,
                        SolverError::Infeasible,
                    ));
                }
                Err(source) => {
                    return Err(SimulationError::Solver {
                        stage,
                        iteration,
                        source,
                    });
                }
            }
            operational_limit_infeasibilities.extend(collect_operational_limit_infeasibilities(
                system,
                &relaxed_model,
                &summary,
                stage,
                iteration,
            ));
            (
                RowLayout::from_constraints(&relaxed_model.constraints, horizon)?,
                ColumnLayout::from_variables(&relaxed_model.variables),
                relaxed_model.constraints,
            )
        }
        Err(SolverError::Infeasible) if max_swallowing.is_some() => {
            return Err(diagnose_max_swallowing_infeasibility(
                solver,
                system,
                &model,
                &build_model(None, false)?,
                fixes,
                stage,
                iteration,
                SolverError::Infeasible,
            ));
        }
        Err(source) => {
            return Err(SimulationError::Solver {
                stage,
                iteration,
                source,
            });
        }
    };
    let solve_time = started_at.elapsed();
    if let Some(state) = max_swallowing {
        state.after_solve(
            system, &indexing, stage, iteration, solve_mode, &summary, &columns,
        );
    }

    println!(
        "{} #{:02} finalizado | objective = {:.4} | flow violations = 0 | solve time = {:.3} s",
        stage.label(),
        iteration,
        summary.objective,
        solve_time.as_secs_f64()
    );
    io::stdout().flush().ok();

    times.stage_total = stage_started_at.elapsed();
    steps.push(IterationReport {
        stage,
        iteration,
        variable_count,
        constraint_count,
        objective_value: summary.objective,
        solution_status: if operational_limit_infeasibilities
            .iter()
            .any(|record| record.stage == stage && record.iteration == iteration)
        {
            "OPTIMAL_WITH_SLACK".into()
        } else {
            "OPTIMAL".into()
        },
        solve_time,
        violation_count: 0,
        phase_times: times,
    });

    Ok(StageSolution {
        solution: summary,
        violations: Vec::new(),
        used_slacks,
        rows,
        columns,
        constraints,
    })
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{
        CommitmentFixes, RowPatchBuffers, Sizing, StageSolution, Warm, add_flow_cuts,
        add_operational_limit_slacks, diagnose_max_swallowing_infeasibility, extend_cut_set,
        row_batch_with_capacity, run_lp_cut_loop, solve_model_direct, solve_stage, solve_stage_in,
        solve_stage_without_network, stage_model,
    };
    use crate::error::SimulationError;
    use crate::results::{IterationReport, OperationalLimitInfeasibilityRecord, PhaseTimes};
    use crate::stages::synthetic_smoke_tests::{SMOKE_DIMS, SMOKE_SEED};
    use crate::workflow::IterationStage;
    use labdessem_core::entities::{MaxSwallowingBounds, Reservoir};
    use labdessem_core::ids::{BranchId, BusId, ThermalPlantId};
    use labdessem_core::system::{
        Branch, FutureCostCut, OperationalLimit, OperationalLimitTarget, OperationalLimitVariable,
        System,
    };
    use labdessem_core::test_support::synthetic::synthetic_system;
    use labdessem_core::test_support::{minimal_bus, minimal_hydro, minimal_system_with_hydro};
    use labdessem_model::constraints::{ConstraintSense, LinearConstraint, LinearTerm};
    use labdessem_model::indexing::Indexing;
    use labdessem_model::{
        ColumnLayout, Model, ModelError, RowFamily, RowRef, SolveMode, VarFamily, VarRef,
    };
    use labdessem_network::{DcNetworkModel, FlowBuffers, FlowCutKey};
    use labdessem_solver::{HighsProfile, HighsSolver, LpSolution, SolverError, SolverInterface};
    use std::collections::BTreeSet;
    use std::error::Error;

    /// Max swallowing row `terms <= rhs` of `plant` in `period` (0-based).
    fn engmax_row(plant: u32, period: u32, terms: Vec<LinearTerm>, rhs: f64) -> LinearConstraint {
        LinearConstraint {
            row: RowRef::MaxSwallowing { plant, period },
            terms,
            sense: ConstraintSense::LessOrEqual,
            rhs,
        }
    }

    fn unit_term(var: VarRef) -> LinearTerm {
        LinearTerm {
            var,
            coefficient: 1.0,
        }
    }

    /// Diagnoses a copy of the model of `system` whose max swallowing rows are `rows`; the model
    /// without them is solved first, so it is feasible. Returns the diagnosis and the solution of
    /// the model without the rows.
    fn diagnose_rows(
        system: &System,
        rows: Vec<LinearConstraint>,
    ) -> (SimulationError, LpSolution) {
        let free = Model::from_system(system, SolveMode::LinearProgramming);
        let mut failing = Model::from_system(system, SolveMode::LinearProgramming);
        failing.constraints.linear_constraints.extend(rows);
        let mut solver = HighsSolver::new().expect("HiGHS instance");
        let mut solution = LpSolution::default();
        solve_model_direct(
            &mut solver,
            &free,
            None,
            &mut PhaseTimes::default(),
            &mut solution,
        )
        .expect("the model without the rows is feasible");

        let error = diagnose_max_swallowing_infeasibility(
            &mut solver,
            system,
            &failing,
            &free,
            None,
            IterationStage::LinearProgrammingWithFixedCommitment,
            2,
            SolverError::Infeasible,
        );
        (error, solution)
    }

    /// `diagnose_rows` with the single row `engmax: var <= rhs` of plant 0, period 0.
    fn diagnose_row_over(system: &System, var: VarRef, rhs: f64) -> (SimulationError, LpSolution) {
        diagnose_rows(system, vec![engmax_row(0, 0, vec![unit_term(var)], rhs)])
    }

    #[test]
    fn diagnosis_names_a_row_over_a_turbining_term() {
        let system = minimal_system_with_hydro();

        let (error, _) =
            diagnose_row_over(&system, VarRef::new(VarFamily::HydroTurbining, 0), -1.0);

        assert!(
            matches!(
                &error,
                SimulationError::MaxSwallowingInfeasible { rows, .. }
                    if rows == &["engmax[p=HYDRO-1,t=1]"]
            ),
            "unexpected error {error:?}"
        );
    }

    #[test]
    fn diagnosis_reads_the_turbining_column_of_its_term() {
        let mut system = minimal_system_with_hydro();
        system.submarkets[0].demand_mw = vec![100.0, 10.0];
        let (_, solution) =
            diagnose_row_over(&system, VarRef::new(VarFamily::HydroTurbining, 0), 0.0);
        let turbining = ColumnLayout::from_variables(
            &Model::from_system(&system, SolveMode::LinearProgramming).variables,
        )
        .range(VarFamily::HydroTurbining)
        .start;
        let first = solution.primal[turbining];
        let second = solution.primal[turbining + 1];
        assert!(
            (first - second).abs() > 1e-3,
            "the periods must turbine different volumes: {first} and {second}"
        );
        let rhs = first.midpoint(second);

        let (error, _) = diagnose_row_over(&system, VarRef::new(VarFamily::HydroTurbining, 0), rhs);

        assert_eq!(
            matches!(error, SimulationError::MaxSwallowingInfeasible { .. }),
            first > second,
            "row over the first period's turbining: {error:?}"
        );
    }

    #[test]
    fn diagnosis_keeps_the_solver_error_for_a_term_it_cannot_read() {
        let system = minimal_system_with_hydro();
        for var in [
            VarRef::new(VarFamily::HydroSpillage, 0),
            VarRef::new(VarFamily::HydroTurbining, 1_000_000),
        ] {
            let (error, _) = diagnose_row_over(&system, var, -1.0);

            assert!(
                matches!(
                    error,
                    SimulationError::Solver {
                        stage: IterationStage::LinearProgrammingWithFixedCommitment,
                        iteration: 2,
                        source: SolverError::Infeasible,
                    }
                ),
                "{var:?}: unexpected error {error:?}"
            );
        }
    }

    #[test]
    fn diagnosis_with_non_turbining_term_returns_original_error() {
        let system = minimal_system_with_hydro();

        let (error, _) =
            diagnose_row_over(&system, VarRef::new(VarFamily::ThermalGeneration, 0), -1.0);

        assert!(
            matches!(
                error,
                SimulationError::Solver {
                    stage: IterationStage::LinearProgrammingWithFixedCommitment,
                    iteration: 2,
                    source: SolverError::Infeasible,
                }
            ),
            "unexpected error {error:?}"
        );
    }

    #[test]
    fn diagnosis_names_exceeded_rows_by_plant_and_period_in_row_order() {
        let mut system = minimal_system_with_hydro();
        let periods = system.horizon.periods;
        system
            .hydro_plants
            .push(minimal_hydro(2, 1, 1, 1.0, 0.1, 10.0, periods));
        // One unit per plant: a turbining column is plant * periods + period. A bound of -1 is
        // always exceeded and one of 1e6 never is.
        let row = |plant: u32, period: u32, rhs: f64| {
            let column = plant as usize * periods + period as usize;
            let var = VarRef::new(VarFamily::HydroTurbining, column);
            engmax_row(plant, period, vec![unit_term(var)], rhs)
        };

        let (error, _) = diagnose_rows(
            &system,
            vec![
                row(0, 0, 1e6),
                row(0, 1, -1.0),
                row(1, 0, -1.0),
                row(1, 1, 1e6),
            ],
        );

        assert!(
            matches!(
                &error,
                SimulationError::MaxSwallowingInfeasible { rows, .. }
                    if rows == &["engmax[p=HYDRO-1,t=2]", "engmax[p=HYDRO-2,t=1]"]
            ),
            "unexpected error {error:?}"
        );
    }

    #[test]
    fn diagnosis_keeps_the_solver_error_for_a_plant_it_cannot_name() {
        let system = minimal_system_with_hydro();
        let var = VarRef::new(VarFamily::HydroTurbining, 0);

        let (error, _) = diagnose_rows(&system, vec![engmax_row(7, 0, vec![unit_term(var)], -1.0)]);

        assert!(
            matches!(
                error,
                SimulationError::Solver {
                    stage: IterationStage::LinearProgrammingWithFixedCommitment,
                    iteration: 2,
                    source: SolverError::Infeasible,
                }
            ),
            "unexpected error {error:?}"
        );
    }

    #[test]
    fn diagnosis_reads_the_layout_of_the_model_it_solved() {
        let mut system = minimal_system_with_hydro();
        system.submarkets[0].demand_mw = vec![100.0, 10.0];
        let free = Model::from_system(&system, SolveMode::LinearProgramming);
        let mut solver = HighsSolver::new().expect("HiGHS instance");
        let mut solution = LpSolution::default();
        solve_model_direct(
            &mut solver,
            &free,
            None,
            &mut PhaseTimes::default(),
            &mut solution,
        )
        .expect("the model without the row is feasible");
        let layout = ColumnLayout::from_variables(&free.variables);
        let column = |period| {
            layout
                .column(VarRef::new(VarFamily::HydroTurbining, period))
                .expect("the plant turbines in every period")
        };
        let first = solution.primal[column(0)];
        let second = solution.primal[column(1)];
        assert!(
            (first - second).abs() > 1e-3,
            "the periods must turbine different volumes: {first} and {second}"
        );
        // One extra column before the turbining family shifts every turbining column of the
        // failing model's own layout by one, from the first period's to the second's.
        let mut failing = Model::from_system(&system, SolveMode::LinearProgramming);
        let extra = failing.variables.thermal_generation[0].clone();
        failing.variables.thermal_generation.push(extra);
        failing.constraints.linear_constraints.push(engmax_row(
            0,
            0,
            vec![unit_term(VarRef::new(VarFamily::HydroTurbining, 0))],
            first.midpoint(second),
        ));

        let error = diagnose_max_swallowing_infeasibility(
            &mut solver,
            &system,
            &failing,
            &free,
            None,
            IterationStage::LinearProgramming,
            1,
            SolverError::Infeasible,
        );

        assert_eq!(
            matches!(error, SimulationError::MaxSwallowingInfeasible { .. }),
            first > second,
            "row over the first period's turbining: {error:?}"
        );
    }

    /// Value of `var` in the solution of the model of `system`.
    fn solved_value(system: &System, var: VarRef) -> f64 {
        let (_, solution) = diagnose_row_over(system, var, 0.0);
        let layout = ColumnLayout::from_variables(
            &Model::from_system(system, SolveMode::LinearProgramming).variables,
        );
        solution.primal[layout.column(var).expect("the variable is in the model")]
    }

    #[test]
    fn diagnosis_ignores_an_excess_within_the_tolerance() {
        let mut system = minimal_system_with_hydro();
        system.submarkets[0].demand_mw = vec![100.0, 10.0];
        let var = VarRef::new(VarFamily::HydroTurbining, 0);
        let value = solved_value(&system, var);

        for (excess, exceeded) in [(5e-7, false), (2e-6, true)] {
            let (error, _) = diagnose_row_over(&system, var, value - excess);

            assert_eq!(
                matches!(error, SimulationError::MaxSwallowingInfeasible { .. }),
                exceeded,
                "excess {excess}: {error:?}"
            );
        }
    }

    #[test]
    fn diagnosis_sums_the_row_terms_in_term_order() {
        let mut system = minimal_system_with_hydro();
        system.submarkets[0].demand_mw = vec![100.0, 10.0];
        let var = VarRef::new(VarFamily::HydroTurbining, 0);
        let value = solved_value(&system, var);
        // The two huge coefficients cancel only when they are added next to each other, so the
        // sum of the three products depends on the order of the terms.
        let coefficients = [1e16, -1e16, 1.0];
        let forward = coefficients.iter().fold(0.0, |sum, c| sum + c * value);
        let reverse = coefficients
            .iter()
            .rev()
            .fold(0.0, |sum, c| sum + c * value);
        assert!(
            reverse - forward > 1e-3,
            "the order must change the sum: {forward} in order, {reverse} reversed"
        );
        let terms = coefficients
            .map(|coefficient| LinearTerm { var, coefficient })
            .to_vec();

        let (error, _) = diagnose_rows(&system, vec![engmax_row(0, 0, terms, forward)]);

        assert!(
            matches!(
                error,
                SimulationError::Solver {
                    stage: IterationStage::LinearProgrammingWithFixedCommitment,
                    iteration: 2,
                    source: SolverError::Infeasible,
                }
            ),
            "the row is met exactly in term order: {error:?}"
        );
    }

    #[test]
    fn stage_model_without_max_swallowing_adds_no_max_swallowing_rows() {
        let system = minimal_system_with_hydro();
        let indexing = Indexing::from_system(&system);

        let model = stage_model(&system, SolveMode::LinearProgramming, &indexing, None)
            .expect("no max swallowing bounds to build");

        assert_eq!(model.constraints.max_swallowing().len(), 0);
    }

    #[test]
    fn stage_model_with_max_swallowing_builds_rows_from_the_given_bounds() {
        let system = minimal_system_with_hydro();
        let indexing = Indexing::from_system(&system);
        // Copied into the rows, not computed: they differ from the plant's computed bound.
        let mut bounds = MaxSwallowingBounds::new(2);
        bounds.set(0, 0, 11.0);
        bounds.set(0, 1, 13.0);

        let model = stage_model(
            &system,
            SolveMode::LinearProgramming,
            &indexing,
            Some(&bounds),
        )
        .expect("all bounds are present");

        let rows = model.constraints.max_swallowing();
        assert_eq!(rows.len(), 2);
        for (period, expected) in [(0, 11.0), (1, 13.0)] {
            let row = rows
                .iter()
                .find(|row| row.row == RowRef::MaxSwallowing { plant: 0, period })
                .expect("max swallowing row for every period");
            assert_eq!(row.rhs, expected);
        }
    }

    #[test]
    fn stage_model_with_incomplete_bounds_is_model_error() {
        let system = minimal_system_with_hydro();
        let indexing = Indexing::from_system(&system);
        // horizon 2: period 1 has no bound
        let mut bounds = MaxSwallowingBounds::new(2);
        bounds.set(0, 0, 11.0);

        let result = stage_model(
            &system,
            SolveMode::LinearProgramming,
            &indexing,
            Some(&bounds),
        );

        assert!(matches!(
            result,
            Err(SimulationError::Model(
                ModelError::MissingMaxSwallowingBound { period: 1, .. }
            ))
        ));
    }

    /// `minimal_system_with_hydro()` with both unit-commitment flags on, so a
    /// `LinearProgramming` model drops the commitment columns that `Indexing` still counts.
    fn uc_system() -> System {
        let mut system = minimal_system_with_hydro();
        system.thermal_unit_commitment_enabled = true;
        system.hydro_unit_commitment_enabled = true;
        system
    }

    /// Generation limit on `TERM-1` over periods 1-2. A 10 000 MW floor is out of reach
    /// (demand is 100 MW), so the relaxed re-solve sets each lower slack to 9 900 MW.
    fn term_1_generation_limit(lower: Option<f64>, upper: Option<f64>) -> OperationalLimit {
        OperationalLimit {
            target: OperationalLimitTarget::ThermalPlant(ThermalPlantId(1)),
            plant_name: "TERM-1".into(),
            variable: OperationalLimitVariable::Generation,
            start_period: 1,
            end_period: 2,
            lower_bound: lower,
            upper_bound: upper,
        }
    }

    /// Moves the 100 MW demand to a new reference bus `BUS-2` and joins it to `BUS-1` (both
    /// generators) by line `L1` limited to 10 MW: every dispatch sends 100 MW over `L1`, so a
    /// flow cut on it needs a 90 MW slack in every period.
    fn with_forced_line_overload(mut system: System) -> System {
        system.buses[0].demand_mw = vec![0.0; 2];
        system.buses[0].angle_reference = false;
        let mut demand_bus = minimal_bus(2, 1, 100.0, 2);
        demand_bus.angle_reference = true;
        system.buses.push(demand_bus);
        system.branches.push(Branch {
            id: BranchId(1),
            name: "L1".into(),
            from_bus_id: BusId(1),
            to_bus_id: BusId(2),
            reactance_pu: 0.1,
            thermal_limit_mw: 10.0,
        });
        system
    }

    /// Flow cuts on `L1` in both periods.
    fn line_cuts() -> BTreeSet<FlowCutKey> {
        (0..2)
            .map(|period| FlowCutKey {
                branch_idx: 0,
                period,
            })
            .collect()
    }

    fn assert_term_1_floor_records(records: &[OperationalLimitInfeasibilityRecord]) {
        let periods: Vec<usize> = records.iter().map(|record| record.period).collect();
        assert_eq!(periods, [1, 2], "records: {records:?}");
        for record in records {
            assert_eq!(record.plant_name, "TERM-1", "records: {records:?}");
            assert_eq!(
                record.variable,
                OperationalLimitVariable::Generation,
                "records: {records:?}"
            );
            assert!(
                (record.lower_violation - 9900.0).abs() <= 1e-6,
                "records: {records:?}"
            );
            assert!(record.upper_violation.abs() <= 1e-6, "records: {records:?}");
        }
    }

    #[test]
    fn slack_columns_lp_mode_reports_limit_slack_without_network() {
        let mut system = uc_system();
        system
            .operational_limits
            .push(term_1_generation_limit(Some(10_000.0), Some(20_000.0)));
        let mut steps = Vec::new();
        let mut limit_records = Vec::new();
        let mut solver = HighsSolver::new().expect("HiGHS instance");

        let stage = solve_stage_without_network(
            &system,
            SolveMode::LinearProgramming,
            None,
            None,
            IterationStage::LinearProgramming,
            1,
            &mut steps,
            &mut limit_records,
            &mut solver,
        )
        .expect("the slack re-solve makes the stage feasible");

        assert_term_1_floor_records(&limit_records);
        assert_eq!(steps[0].solution_status, "OPTIMAL_WITH_SLACK");
        assert!(stage.used_slacks);
        assert!(
            stage
                .constraints
                .linear_constraints
                .iter()
                .flat_map(|row| &row.terms)
                .any(|term| term.var.family == VarFamily::OperationalLimitSlack),
            "the constraints are those of the relaxed model that produced the solution"
        );
        assert_eq!(
            stage.columns.num_cols(),
            stage.solution.primal.len(),
            "the column layout is that of the relaxed model, which counts the slack columns"
        );
    }

    #[test]
    fn phase_times_are_measured_and_fit_in_the_stage_total() {
        let system = uc_system();
        let mut steps = Vec::new();
        let mut limit_records = Vec::new();
        let mut solver = HighsSolver::new().expect("HiGHS instance");

        solve_stage_without_network(
            &system,
            SolveMode::LinearProgramming,
            None,
            None,
            IterationStage::LinearProgramming,
            1,
            &mut steps,
            &mut limit_records,
            &mut solver,
        )
        .expect("the stage is feasible");

        let step = &steps[0];
        let times = step.phase_times;
        assert_eq!(step.solution_status, "OPTIMAL");
        for (phase, time) in [
            ("model_build", times.model_build),
            ("template", times.template),
            ("solver", times.solver),
            ("extraction", times.extraction),
        ] {
            assert!(!time.is_zero(), "{phase} was not measured: {times:?}");
        }
        let phases = times.model_build + times.template + times.solver + times.extraction;
        assert!(phases <= times.stage_total, "{times:?}");
        assert_eq!(times.relaxed_resolves, 0);
    }

    #[test]
    fn phase_times_count_the_relaxed_resolve() {
        let mut system = uc_system();
        system
            .operational_limits
            .push(term_1_generation_limit(Some(10_000.0), Some(20_000.0)));
        let mut steps = Vec::new();
        let mut limit_records = Vec::new();
        let mut solver = HighsSolver::new().expect("HiGHS instance");

        solve_stage_without_network(
            &system,
            SolveMode::LinearProgramming,
            None,
            None,
            IterationStage::LinearProgramming,
            1,
            &mut steps,
            &mut limit_records,
            &mut solver,
        )
        .expect("the slack re-solve makes the stage feasible");

        assert_eq!(steps[0].phase_times.relaxed_resolves, 1);
    }

    #[test]
    fn solver_error_names_stage_and_iteration() {
        let mut system = with_forced_line_overload(minimal_system_with_hydro());
        system.submarkets[0].demand_mw = vec![1.0e9; 2];
        system.buses[1].demand_mw = vec![1.0e9; 2];
        let dc_network = DcNetworkModel::from_system(&system).expect("BUS-2 is the reference");
        let mut flow_buffers = FlowBuffers::new(&system, &dc_network);
        let stage = IterationStage::LinearProgrammingCalculateCmo;

        let with_network = solve_stage(
            &system,
            &dc_network,
            SolveMode::LinearProgramming,
            &BTreeSet::new(),
            None,
            None,
            stage,
            1,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut flow_buffers,
            &mut HighsSolver::new().expect("HiGHS instance"),
        )
        .map(|_| ())
        .expect_err("the demand is out of reach");
        let without_network = solve_stage_without_network(
            &system,
            SolveMode::LinearProgramming,
            None,
            None,
            stage,
            1,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut HighsSolver::new().expect("HiGHS instance"),
        )
        .map(|_| ())
        .expect_err("the demand is out of reach");

        for error in [with_network, without_network] {
            assert_eq!(error.to_string(), "LP-CALC-CMO #01: LP is infeasible");
            assert!(
                matches!(
                    error
                        .source()
                        .and_then(|source| source.downcast_ref::<SolverError>()),
                    Some(SolverError::Infeasible)
                ),
                "unexpected source of {error:?}"
            );
        }
    }

    #[test]
    fn slack_columns_lower_only_limit_is_attributed_to_lower_side() {
        let mut system = uc_system();
        system
            .operational_limits
            .push(term_1_generation_limit(Some(10_000.0), None));
        let mut steps = Vec::new();
        let mut limit_records = Vec::new();
        let mut solver = HighsSolver::new().expect("HiGHS instance");

        solve_stage_without_network(
            &system,
            SolveMode::MixedIntegerLinearProgramming,
            None,
            None,
            IterationStage::MixedIntegerLinearProgramming,
            1,
            &mut steps,
            &mut limit_records,
            &mut solver,
        )
        .expect("the slack re-solve makes the stage feasible");

        assert_term_1_floor_records(&limit_records);
    }

    #[test]
    fn slack_columns_lp_mode_reports_flow_slack() {
        let system = with_forced_line_overload(uc_system());
        let dc_network = DcNetworkModel::from_system(&system).expect("BUS-2 is the reference");
        let mut flow_buffers = FlowBuffers::new(&system, &dc_network);
        let mut steps = Vec::new();
        let mut network_records = Vec::new();
        let mut limit_records = Vec::new();
        let mut solver = HighsSolver::new().expect("HiGHS instance");

        solve_stage(
            &system,
            &dc_network,
            SolveMode::LinearProgramming,
            &line_cuts(),
            None,
            None,
            IterationStage::LinearProgramming,
            1,
            &mut steps,
            &mut network_records,
            &mut limit_records,
            &mut flow_buffers,
            &mut solver,
        )
        .expect("the slack re-solve makes the stage feasible");

        let periods: Vec<usize> = network_records.iter().map(|record| record.period).collect();
        assert_eq!(periods, [1, 2], "records: {network_records:?}");
        for record in &network_records {
            assert_eq!(record.branch_name, "L1", "records: {network_records:?}");
            assert!(
                (record.violation_mw - 90.0).abs() <= 1e-6,
                "records: {network_records:?}"
            );
        }
        assert!(limit_records.is_empty(), "records: {limit_records:?}");
    }

    #[test]
    fn slack_columns_limit_slack_follows_flow_slack() {
        let mut system = with_forced_line_overload(uc_system());
        system
            .operational_limits
            .push(term_1_generation_limit(Some(10_000.0), Some(20_000.0)));
        let dc_network = DcNetworkModel::from_system(&system).expect("BUS-2 is the reference");
        let mut flow_buffers = FlowBuffers::new(&system, &dc_network);
        let mut steps = Vec::new();
        let mut network_records = Vec::new();
        let mut limit_records = Vec::new();
        let mut solver = HighsSolver::new().expect("HiGHS instance");

        solve_stage(
            &system,
            &dc_network,
            SolveMode::MixedIntegerLinearProgramming,
            &line_cuts(),
            None,
            None,
            IterationStage::MixedIntegerLinearProgramming,
            1,
            &mut steps,
            &mut network_records,
            &mut limit_records,
            &mut flow_buffers,
            &mut solver,
        )
        .expect("the slack re-solve makes the stage feasible");

        assert_eq!(network_records.len(), 2, "records: {network_records:?}");
        assert_term_1_floor_records(&limit_records);
    }

    /// Two cuts of different slopes on a run-of-river plant (`Vmin = Vmax = V0 = 150` hm³), so
    /// the final volume is 150 hm³ whatever the dispatch. On the total volume, cut B
    /// (230 − 0.5·150 = 155) is above cut A (300 − 1·150 = 150) and sets α. On the useful
    /// volume (150 − Vmin = 0) cut A (300) would be active instead.
    #[test]
    fn future_cost_is_the_cut_envelope_at_the_total_final_volume() {
        let mut system = minimal_system_with_hydro();
        system.hydro_plants[0].reservoir = Reservoir {
            min_volume_hm3: 150.0,
            max_volume_hm3: 150.0,
            initial_volume_hm3: 150.0,
        };
        system.future_cost_enabled = true;
        system.future_cost_cuts = [(1, 300.0, -1.0), (2, 230.0, -0.5)]
            .into_iter()
            .map(|(cut_id, intercept, coefficient)| FutureCostCut {
                stage_id: 1,
                cut_id,
                slot_index: 0,
                iteration: 1,
                forward_pass_index: 0,
                intercept,
                coefficients: vec![coefficient],
                is_active: true,
            })
            .collect();
        system.validate().expect("run-of-river fixture is valid");
        let mut solver = HighsSolver::new().expect("HiGHS instance");

        let StageSolution {
            solution, columns, ..
        } = solve_stage_without_network(
            &system,
            SolveMode::LinearProgramming,
            None,
            None,
            IterationStage::LinearProgramming,
            1,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut solver,
        )
        .expect("the run-of-river stage is feasible");

        let future_cost = solution.primal[columns.range(VarFamily::FutureCost).start];
        assert!(
            (future_cost - 155.0).abs() <= 1e-6,
            "future cost {future_cost}, expected 155 from cut B at V_T = 150 hm³"
        );
    }

    const COMMITMENT_FAMILIES: [VarFamily; 4] = [
        VarFamily::ThermalCommitment,
        VarFamily::ThermalStartup,
        VarFamily::ThermalShutdown,
        VarFamily::HydroCommitment,
    ];

    fn solution_with_primal(primal: Vec<f64>) -> LpSolution {
        LpSolution {
            objective: 0.0,
            primal,
            dual: Vec::new(),
            reduced_costs: Vec::new(),
            iterations: 0,
            solve_time_seconds: 0.0,
        }
    }

    fn milp_layout(system: &System) -> ColumnLayout {
        ColumnLayout::from_variables(
            &Model::from_system(system, SolveMode::MixedIntegerLinearProgramming).variables,
        )
    }

    /// Columns of the four commitment families of `model` in the order `from_solution` lists
    /// them, read from the `ColumnLayout` of the model.
    fn commitment_columns(model: &Model) -> Vec<usize> {
        let layout = ColumnLayout::from_variables(&model.variables);
        let mut columns = Vec::new();
        for family in COMMITMENT_FAMILIES {
            for index in 0..model.variables.family(family).len() {
                columns.push(
                    layout
                        .column(VarRef::new(family, index))
                        .expect("a commitment variable has a column"),
                );
            }
        }
        columns
    }

    #[test]
    fn commitment_fixes_cover_every_commitment_column() {
        let mut system = with_forced_line_overload(uc_system());
        system
            .operational_limits
            .push(term_1_generation_limit(Some(10_000.0), Some(20_000.0)));
        let dc_network = DcNetworkModel::from_system(&system).expect("BUS-2 is the reference");
        let fixed = Model::from_system(&system, SolveMode::LinearProgrammingWithFixedCommitment);
        for family in COMMITMENT_FAMILIES {
            assert!(
                !fixed.variables.family(family).is_empty(),
                "the system has no {family:?} variable to cover"
            );
        }
        // The relaxed model appends its slack columns after the commitment ones.
        let mut relaxed =
            Model::from_system(&system, SolveMode::LinearProgrammingWithFixedCommitment);
        add_flow_cuts(&mut relaxed, &system, &line_cuts(), &dc_network, true);
        add_operational_limit_slacks(&mut relaxed, &system);
        assert!(
            !relaxed.variables.network_flow_slack.is_empty(),
            "the relaxed model has no flow slack"
        );
        assert!(
            !relaxed.variables.operational_limit_slack.is_empty(),
            "the relaxed model has no limit slack"
        );
        let layout = ColumnLayout::from_variables(&fixed.variables);
        let source = solution_with_primal(vec![0.0; layout.num_cols()]);

        let fixes = CommitmentFixes::from_solution(&layout, &source)
            .expect("the primal has every column of the layout");

        assert_eq!(fixes.columns, commitment_columns(&fixed));
        assert_eq!(fixes.columns, commitment_columns(&relaxed));
    }

    #[test]
    fn commitment_fixes_round_at_one_half() {
        let layout = milp_layout(&uc_system());
        let columns = CommitmentFixes::from_solution(
            &layout,
            &solution_with_primal(vec![0.0; layout.num_cols()]),
        )
        .expect("the primal has every column of the layout")
        .columns;
        let mut primal = vec![0.0; layout.num_cols()];
        for (position, &column) in columns.iter().enumerate() {
            primal[column] = if position % 2 == 0 { 0.5 } else { 0.4999 };
        }

        let fixes = CommitmentFixes::from_solution(&layout, &solution_with_primal(primal))
            .expect("the primal has every column of the layout");

        let expected: Vec<f64> = (0..columns.len())
            .map(|position| f64::from(position % 2 == 0))
            .collect();
        assert_eq!(fixes.values, expected);
    }

    #[test]
    fn a_primal_that_ends_before_a_commitment_column_is_an_error_naming_the_family() {
        let layout = milp_layout(&uc_system());
        let first_column = layout.range(VarFamily::ThermalCommitment).start;

        let error =
            CommitmentFixes::from_solution(&layout, &solution_with_primal(vec![0.0; first_column]))
                .expect_err("the primal ends before the first commitment column");

        assert!(
            matches!(
                &error,
                SimulationError::IterativeProcess(message)
                    if message.contains(&format!("ThermalCommitment column {first_column}"))
            ),
            "unexpected error {error:?}"
        );
    }

    #[test]
    fn fixes_reach_the_loaded_model_before_the_first_solve() {
        let system = uc_system();
        let mut solver = HighsSolver::new().expect("HiGHS instance");
        let mut milp = LpSolution::default();
        solve_model_direct(
            &mut solver,
            &Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming),
            None,
            &mut PhaseTimes::default(),
            &mut milp,
        )
        .expect("the MILP is feasible");
        let fixes = CommitmentFixes::from_solution(&milp_layout(&system), &milp)
            .expect("the MILP solution has every column of the layout");
        assert!(
            fixes.values.contains(&1.0),
            "the MILP commits no unit, so the fixes would not tell from the template's zeros"
        );
        let fixed = Model::from_system(&system, SolveMode::LinearProgrammingWithFixedCommitment);

        let mut solution = LpSolution::default();
        solve_model_direct(
            &mut solver,
            &fixed,
            Some(&fixes),
            &mut PhaseTimes::default(),
            &mut solution,
        )
        .expect("the commitment of a feasible MILP is feasible");

        for (&column, &value) in fixes.columns.iter().zip(&fixes.values) {
            assert!(
                (solution.primal[column] - value).abs() <= 1e-9,
                "column {column} is {}, fixed at {value}",
                solution.primal[column]
            );
        }
    }

    fn threads_1_solver() -> HighsSolver {
        let mut solver = HighsSolver::new().expect("HiGHS instance");
        solver.apply_profile(&HighsProfile { threads: 1 });
        solver
    }

    /// The LP cut loop of `system` on a fresh solver: the report of each iteration and the cuts.
    fn run_cut_loop(system: &System) -> (Vec<IterationReport>, BTreeSet<FlowCutKey>) {
        let dc_network = DcNetworkModel::from_system(system).expect("fixture network builds");
        let mut flow_buffers = FlowBuffers::new(system, &dc_network);
        let mut cuts = BTreeSet::new();
        let mut steps = Vec::new();
        run_lp_cut_loop(
            system,
            &dc_network,
            &mut cuts,
            None,
            &mut steps,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut flow_buffers,
            &mut threads_1_solver(),
            &Sizing::from_system(system, true, false).expect("fixture sizes"),
        )
        .expect("the LP cut loop solves");
        (steps, cuts)
    }

    /// Objective of the LP stage over `cuts`, loaded and solved cold on a fresh solver.
    fn cold_objective(system: &System, cuts: &BTreeSet<FlowCutKey>) -> f64 {
        let dc_network = DcNetworkModel::from_system(system).expect("fixture network builds");
        let mut flow_buffers = FlowBuffers::new(system, &dc_network);
        solve_stage(
            system,
            &dc_network,
            SolveMode::LinearProgramming,
            cuts,
            None,
            None,
            IterationStage::LinearProgramming,
            1,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut flow_buffers,
            &mut threads_1_solver(),
        )
        .expect("the cold solve is feasible")
        .solution
        .objective
    }

    #[test]
    fn incremental_cut_loop_matches_cold_objective() {
        let system = synthetic_system(SMOKE_SEED, &SMOKE_DIMS);

        let (steps, cuts) = run_cut_loop(&system);

        assert!(
            steps.len() > 1,
            "the loop must append rows at least once, it ran {} iteration",
            steps.len()
        );
        let incremental = steps.last().expect("the loop ran").objective_value;
        let cold = cold_objective(&system, &cuts);
        assert!(
            (incremental - cold).abs() <= 1e-9 * cold.abs(),
            "incremental objective {incremental} vs cold {cold}"
        );
    }

    #[test]
    fn incremental_cut_loop_is_reproducible() {
        let system = synthetic_system(SMOKE_SEED, &SMOKE_DIMS);

        let (first_steps, first_cuts) = run_cut_loop(&system);
        let (second_steps, second_cuts) = run_cut_loop(&system);

        let objective_bits = |steps: &[IterationReport]| -> Vec<u64> {
            steps
                .iter()
                .map(|step| step.objective_value.to_bits())
                .collect()
        };
        assert_eq!(objective_bits(&first_steps), objective_bits(&second_steps));
        assert_eq!(first_cuts, second_cuts);
    }

    #[test]
    fn warm_stage_appends_only_the_rows_of_the_new_cuts() {
        let system = synthetic_system(SMOKE_SEED, &SMOKE_DIMS);
        let dc_network = DcNetworkModel::from_system(&system).expect("fixture network builds");
        let mut flow_buffers = FlowBuffers::new(&system, &dc_network);
        let mut solver = threads_1_solver();
        let mut cuts = BTreeSet::new();
        let mut new_keys = Vec::new();
        let mut batch = row_batch_with_capacity(0, 0);
        let mut steps = Vec::new();
        let mut stage = |cuts: &BTreeSet<FlowCutKey>, iteration, warm| {
            solve_stage_in(
                &system,
                &dc_network,
                SolveMode::LinearProgramming,
                cuts,
                None,
                None,
                IterationStage::LinearProgramming,
                iteration,
                &mut steps,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut flow_buffers,
                &mut solver,
                warm,
                LpSolution::default(),
            )
            .expect("the stage solves")
        };
        let first = stage(&cuts, 1, None);
        let new_cuts = extend_cut_set(&mut cuts, &first.violations, &mut new_keys);
        assert!(new_cuts > 0, "the first solve must violate a flow limit");
        let rows_before = first.model.constraints.linear_constraints.len();

        let second = stage(
            &cuts,
            2,
            Some(Warm {
                model: first.model,
                rows: first.rows,
                new_keys: &new_keys,
                batch: &mut batch,
                patch: &mut RowPatchBuffers::with_capacity(0),
            }),
        );

        assert!(!second.used_slacks);
        assert_eq!(batch.num_rows, 2 * new_cuts);
        assert_eq!(
            second.model.constraints.linear_constraints.len(),
            rows_before + 2 * new_cuts
        );
        assert_eq!(second.rows.range(RowFamily::FlowCut).len(), 2 * cuts.len());
        let cold = cold_objective(&system, &cuts);
        assert!(
            (second.solution.objective - cold).abs() <= 1e-9 * cold.abs(),
            "appended objective {} vs cold {cold}",
            second.solution.objective
        );
        assert_eq!(
            steps[1].constraint_count,
            steps[0].constraint_count + 2 * new_cuts
        );
    }

    #[test]
    fn warm_stage_goes_on_to_the_relaxed_solve_when_the_appended_rows_are_infeasible() {
        let system = with_forced_line_overload(uc_system());
        let dc_network = DcNetworkModel::from_system(&system).expect("BUS-2 is the reference");
        let mut flow_buffers = FlowBuffers::new(&system, &dc_network);
        let mut solver = threads_1_solver();
        let mut steps = Vec::new();
        let mut network_records = Vec::new();
        let first = solve_stage_in(
            &system,
            &dc_network,
            SolveMode::LinearProgramming,
            &BTreeSet::new(),
            None,
            None,
            IterationStage::LinearProgramming,
            1,
            &mut steps,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut flow_buffers,
            &mut solver,
            None,
            LpSolution::default(),
        )
        .expect("without cuts the line limit is not enforced");
        let cuts = line_cuts();
        let new_keys: Vec<FlowCutKey> = cuts.iter().copied().collect();

        let second = solve_stage_in(
            &system,
            &dc_network,
            SolveMode::LinearProgramming,
            &cuts,
            None,
            None,
            IterationStage::LinearProgramming,
            2,
            &mut steps,
            &mut network_records,
            &mut Vec::new(),
            &mut flow_buffers,
            &mut solver,
            Some(Warm {
                model: first.model,
                rows: first.rows,
                new_keys: &new_keys,
                batch: &mut row_batch_with_capacity(0, 0),
                patch: &mut RowPatchBuffers::with_capacity(0),
            }),
            LpSolution::default(),
        )
        .expect("the slack re-solve makes the stage feasible");

        assert!(second.used_slacks);
        assert_eq!(steps[1].solution_status, "OPTIMAL_WITH_SLACK");
        assert!(
            !second.model.variables.network_flow_slack.is_empty(),
            "the relaxed model carries the flow slacks"
        );
        let periods: Vec<usize> = network_records.iter().map(|record| record.period).collect();
        assert_eq!(periods, [1, 2], "records: {network_records:?}");
        for record in &network_records {
            assert!(
                (record.violation_mw - 90.0).abs() <= 1e-6,
                "records: {network_records:?}"
            );
        }
    }
}
