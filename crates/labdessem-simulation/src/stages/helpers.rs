//! Helper functions for simulation stages.
//!
//! Contains utility functions for:
//! - Flow cut management and slack variables
//! - CMO/CMB computation
//! - Infeasibility collection
//! - Model adaptation

use std::collections::{BTreeMap, BTreeSet, HashMap};

use labdessem_core::ids::SubmarketId;
use labdessem_core::system::{OperationalLimitTarget, OperationalLimitVariable, System};
use labdessem_model::{
    BoundSide, ColumnLayout, Model, RowFamily, RowLayout, RowRef, VarFamily, VarRef,
    constraints::{ConstraintSense, ConstraintSet, LinearConstraint, LinearTerm},
    objective::ObjectiveTerm,
    variables::{Variable, VariableDomain, Variables},
};
use labdessem_network::{
    CmbRecord, DcNetworkModel, FlowCutKey, InjectionColumns, compute_cmb_per_bus,
    compute_cmo_from_cmb, constant_load_shift,
    constraints::{FlowCutInput, GeneratorEntry, PumpingEntry, build_flow_cut_terms},
    extract_flow_duals,
};
use labdessem_solver::LpSolution;

use crate::error::SimulationError;
use crate::flow_units::volume_hm3_to_flow_m3s;
use crate::results::{
    AddedFlowCutLineResult, FlowCutMapping, FlowViolation, LineFlowResult,
    NetworkInfeasibilityRecord, OperationalLimitInfeasibilityRecord,
};
use crate::workflow::IterationStage;

use super::common::NETWORK_FLOW_SLACK_PENALTY_PER_MW;

/// The injection columns of the solution of the model that `columns` describes.
pub(super) fn injection_columns(columns: &ColumnLayout) -> InjectionColumns {
    InjectionColumns {
        thermal_generation: columns.range(VarFamily::ThermalGeneration).start,
        hydro_generation: columns.range(VarFamily::HydroGeneration).start,
        renewable_generation: columns.range(VarFamily::RenewableGeneration).start,
        pumping: columns.range(VarFamily::Pumping).start,
    }
}

/// Adapt Model/System to the FlowCutInput of `period`, shared by every cut of that period.
fn flow_cut_input(model: &Model, system: &System, period: usize) -> FlowCutInput<VarRef> {
    let horizon = system.horizon.periods;
    let flow_conversion = system.horizon.period_duration_hours * 0.0036;

    let mut input = FlowCutInput::with_capacity(
        flow_conversion,
        model.indexing.thermal_unit_entries.len(),
        model.indexing.hydro_unit_entries.len(),
        model.indexing.renewable_plant_entries.len(),
        model.indexing.pumping_plant_entries.len(),
    );

    for (entry_idx, entry) in model.indexing.thermal_unit_entries.iter().enumerate() {
        let plant = &system.thermal_plants[entry.plant_idx];
        let var = VarRef::new(VarFamily::ThermalGeneration, entry_idx * horizon + period);
        input.add_thermal(GeneratorEntry::new(plant.bus_id, var));
    }

    for (entry_idx, entry) in model.indexing.hydro_unit_entries.iter().enumerate() {
        let plant = &system.hydro_plants[entry.plant_idx];
        let var = VarRef::new(VarFamily::HydroGeneration, entry_idx * horizon + period);
        input.add_hydro(GeneratorEntry::new(plant.bus_id, var));
    }

    for (entry_idx, entry) in model.indexing.renewable_plant_entries.iter().enumerate() {
        let plant = &system.renewable_plants[entry.plant_idx];
        let var = VarRef::new(VarFamily::RenewableGeneration, entry_idx * horizon + period);
        input.add_renewable(GeneratorEntry::new(plant.bus_id, var));
    }

    for (entry_idx, entry) in model.indexing.pumping_plant_entries.iter().enumerate() {
        let plant = &system.pumping_plants[entry.plant_idx];
        let var = VarRef::new(VarFamily::Pumping, entry_idx * horizon + period);
        input.add_pumping(PumpingEntry::new(
            plant.bus_id,
            var,
            plant.specific_consumption_mw_per_m3s,
        ));
    }

    input
}

pub(crate) fn add_network_flow_slack_variable(model: &mut Model) -> VarRef {
    let var = VarRef::new(
        VarFamily::NetworkFlowSlack,
        model.variables.network_flow_slack.len(),
    );
    model.variables.network_flow_slack.push(Variable {
        lower_bound: 0.0,
        upper_bound: None,
        domain: VariableDomain::Continuous,
        fixed_value: None,
    });
    model.objective.terms.push(ObjectiveTerm {
        var,
        coefficient: NETWORK_FLOW_SLACK_PENALTY_PER_MW,
    });
    var
}

/// Extend the cut set with new cuts from violations. `new_keys` is cleared and receives the keys
/// that were not in the set, in the order they were inserted. Returns how many there are.
pub(crate) fn extend_cut_set(
    accumulated_cuts: &mut BTreeSet<FlowCutKey>,
    violations: &[FlowViolation],
    new_keys: &mut Vec<FlowCutKey>,
) -> usize {
    new_keys.clear();
    for violation in violations {
        let cut_key = FlowCutKey {
            branch_idx: violation.branch_idx,
            period: violation.period - 1,
        };
        if accumulated_cuts.insert(cut_key) {
            new_keys.push(cut_key);
        }
    }
    new_keys.len()
}

/// Add flow cuts to the model: an upper and then a lower row per key, in the order of `cut_keys`.
pub(crate) fn add_flow_cuts<'a>(
    model: &mut Model,
    system: &System,
    cut_keys: impl IntoIterator<Item = &'a FlowCutKey>,
    dc_network: &DcNetworkModel,
    use_slack_variables: bool,
) {
    let mut period_inputs: Vec<Option<FlowCutInput<VarRef>>> = vec![None; system.horizon.periods];
    let mut scratch = Vec::new();

    for cut_key in cut_keys {
        let branch = &system.branches[cut_key.branch_idx];
        let rhs_shift = constant_load_shift(system, dc_network, cut_key.branch_idx, cut_key.period);
        let input = period_inputs[cut_key.period]
            .get_or_insert_with(|| flow_cut_input(model, system, cut_key.period));
        if scratch.capacity() == 0 {
            scratch.reserve_exact(input.entry_count());
        }
        debug_assert!(
            input.entry_count() <= scratch.capacity(),
            "every period has the same number of flow cut entries"
        );
        build_flow_cut_terms(dc_network, cut_key.branch_idx, input, &mut scratch);

        let row_len = scratch.len() + usize::from(use_slack_variables);
        let mut upper_terms = Vec::with_capacity(row_len);
        let mut lower_terms = Vec::with_capacity(row_len);
        for term in &scratch {
            let injection = LinearTerm {
                var: term.key,
                coefficient: term.coefficient,
            };
            upper_terms.push(injection);
            lower_terms.push(injection);
        }

        if use_slack_variables {
            let upper_slack = add_network_flow_slack_variable(model);
            let lower_slack = add_network_flow_slack_variable(model);

            upper_terms.push(LinearTerm {
                var: upper_slack,
                coefficient: -1.0,
            });
            lower_terms.push(LinearTerm {
                var: lower_slack,
                coefficient: 1.0,
            });
        }

        model.constraints.linear_constraints.push(LinearConstraint {
            row: RowRef::FlowCut {
                branch: cut_key.branch_idx as u32,
                period: cut_key.period as u32,
                side: BoundSide::Upper,
            },
            terms: upper_terms,
            sense: ConstraintSense::LessOrEqual,
            rhs: branch.thermal_limit_mw + rhs_shift,
        });

        model.constraints.linear_constraints.push(LinearConstraint {
            row: RowRef::FlowCut {
                branch: cut_key.branch_idx as u32,
                period: cut_key.period as u32,
                side: BoundSide::Lower,
            },
            terms: lower_terms,
            sense: ConstraintSense::GreaterOrEqual,
            rhs: -branch.thermal_limit_mw + rhs_shift,
        });
    }
}

/// Append one slack to every operational-limit row, in row order: `+1.0` on a lower row and
/// `-1.0` on an upper one.
pub(crate) fn add_operational_limit_slacks(model: &mut Model, system: &System) {
    let mut slack_specs = Vec::<(usize, f64)>::new();

    for (constraint_idx, constraint) in model.constraints.linear_constraints.iter().enumerate() {
        let RowRef::OperationalLimit { limit, side, .. } = constraint.row else {
            continue;
        };
        let known_limit = (limit as usize) < system.operational_limits.len();
        debug_assert!(known_limit, "an operational limit row names a limit");
        if !known_limit {
            continue;
        }
        let coefficient = match side {
            BoundSide::Lower => 1.0,
            BoundSide::Upper => -1.0,
        };
        slack_specs.push((constraint_idx, coefficient));
    }

    for (constraint_idx, coefficient) in slack_specs {
        let var = VarRef::new(
            VarFamily::OperationalLimitSlack,
            model.variables.operational_limit_slack.len(),
        );
        model.variables.operational_limit_slack.push(Variable {
            lower_bound: 0.0,
            upper_bound: None,
            domain: VariableDomain::Continuous,
            fixed_value: None,
        });
        model.objective.terms.push(ObjectiveTerm {
            var,
            coefficient: NETWORK_FLOW_SLACK_PENALTY_PER_MW,
        });
        model.constraints.linear_constraints[constraint_idx]
            .terms
            .push(LinearTerm { var, coefficient });
    }
}

/// Collect the network-flow slacks of a relaxed solve as infeasibility records.
///
/// `variables` are the variables of the model `solution` solves, built by
/// `add_flow_cuts(.., true)` over `cut_keys`: an upper then a lower slack per cut key, in
/// `cut_keys` order.
pub(crate) fn collect_network_infeasibilities(
    system: &System,
    cut_keys: &BTreeSet<FlowCutKey>,
    variables: &Variables,
    solution: &LpSolution,
    stage: IterationStage,
    iteration: usize,
) -> Vec<NetworkInfeasibilityRecord> {
    let layout = ColumnLayout::from_variables(variables);
    let slacks = &solution.primal[layout.range(VarFamily::NetworkFlowSlack)];
    debug_assert_eq!(slacks.len(), 2 * cut_keys.len());

    let mut records = Vec::new();
    for (cut_key, pair) in cut_keys.iter().zip(slacks.as_chunks::<2>().0) {
        let violation_mw: f64 = pair.iter().sum();

        if violation_mw > 1e-8 {
            records.push(NetworkInfeasibilityRecord {
                stage,
                iteration,
                period: cut_key.period + 1,
                branch_name: system.branches[cut_key.branch_idx].name.clone(),
                violation_mw,
            });
        }
    }

    records
}

/// Collect the operational-limit slacks of a relaxed solve as infeasibility records.
///
/// `model` is the model `solution` solves. Its k-th slack belongs to its k-th
/// `RowRef::OperationalLimit` row, the order `add_operational_limit_slacks` appends them in. The
/// rows of one limit and period are a lower row, if the limit has a lower bound, then an upper
/// row, if it has an upper bound; a side without a row has no slack and reports 0.0.
pub(crate) fn collect_operational_limit_infeasibilities(
    system: &System,
    model: &Model,
    solution: &LpSolution,
    stage: IterationStage,
    iteration: usize,
) -> Vec<OperationalLimitInfeasibilityRecord> {
    let layout = ColumnLayout::from_variables(&model.variables);
    let slacks = &solution.primal[layout.range(VarFamily::OperationalLimitSlack)];
    let limit_rows = model
        .constraints
        .linear_constraints
        .iter()
        .filter_map(|constraint| match constraint.row {
            RowRef::OperationalLimit {
                limit,
                period,
                side,
            } => Some((limit, period, side)),
            _ => None,
        });
    debug_assert_eq!(limit_rows.clone().count(), slacks.len());
    let mut aggregated =
        BTreeMap::<(usize, usize, String, OperationalLimitVariable), (f64, f64)>::new();

    let mut cells = limit_rows.zip(slacks).peekable();
    while let Some(((limit_idx, period, side), &slack)) = cells.next() {
        let (lower_violation, mut upper_violation) = match side {
            BoundSide::Lower => (slack, 0.0),
            BoundSide::Upper => (0.0, slack),
        };
        if side == BoundSide::Lower
            && let Some(&((next_limit, next_period, BoundSide::Upper), &upper_slack)) = cells.peek()
            && (next_limit, next_period) == (limit_idx, period)
        {
            upper_violation = upper_slack;
            cells.next();
        }

        if lower_violation <= 1e-8 && upper_violation <= 1e-8 {
            continue;
        }

        let limit = system.operational_limits.get(limit_idx as usize);
        debug_assert!(limit.is_some(), "an operational limit row names a limit");
        let Some(limit) = limit else {
            continue;
        };
        let plant_code = match limit.target {
            OperationalLimitTarget::ThermalPlant(id) => id.0,
            OperationalLimitTarget::HydroPlant(id) => id.0,
            OperationalLimitTarget::PumpingPlant(id) => id.0,
        };
        let lower_violation =
            operational_limit_violation_for_output(system, limit.variable, lower_violation);
        let upper_violation =
            operational_limit_violation_for_output(system, limit.variable, upper_violation);
        let entry = aggregated
            .entry((
                period as usize + 1,
                plant_code,
                limit.plant_name.clone(),
                limit.variable,
            ))
            .or_insert((0.0, 0.0));
        entry.0 += lower_violation;
        entry.1 += upper_violation;
    }

    aggregated
        .into_iter()
        .map(
            |((period, plant_code, plant_name, variable), (lower_violation, upper_violation))| {
                OperationalLimitInfeasibilityRecord {
                    stage,
                    iteration,
                    period,
                    plant_code,
                    plant_name,
                    variable,
                    unit: operational_limit_output_unit(variable),
                    lower_violation,
                    upper_violation,
                }
            },
        )
        .collect()
}

fn operational_limit_violation_for_output(
    system: &System,
    variable: OperationalLimitVariable,
    violation: f64,
) -> f64 {
    match variable {
        OperationalLimitVariable::Spillage
        | OperationalLimitVariable::Defluence
        | OperationalLimitVariable::Turbining
        | OperationalLimitVariable::Diversion
        | OperationalLimitVariable::Pumping => {
            volume_hm3_to_flow_m3s(violation, system.horizon.period_duration_hours)
        }
        OperationalLimitVariable::Generation | OperationalLimitVariable::Volume => violation,
    }
}

fn operational_limit_output_unit(variable: OperationalLimitVariable) -> &'static str {
    match variable {
        OperationalLimitVariable::Generation => "MW",
        OperationalLimitVariable::Volume => "hm3",
        OperationalLimitVariable::Spillage
        | OperationalLimitVariable::Defluence
        | OperationalLimitVariable::Turbining
        | OperationalLimitVariable::Diversion
        | OperationalLimitVariable::Pumping => "m3/s",
    }
}

/// Per branch with flow cuts, the final flow of largest magnitude over its cut periods.
///
/// `final_line_flows` must come from `compute_line_flows` on the same `system` (or be empty):
/// ordered period then branch, so branch `b` in 1-based period `p` sits at `(p - 1) * L + b`.
pub(crate) fn summarize_added_flow_cut_lines(
    system: &System,
    cut_keys: &BTreeSet<FlowCutKey>,
    final_line_flows: &[LineFlowResult],
) -> Vec<AddedFlowCutLineResult> {
    let mut periods_by_branch = BTreeMap::<usize, Vec<usize>>::new();
    for cut_key in cut_keys {
        periods_by_branch
            .entry(cut_key.branch_idx)
            .or_default()
            .push(cut_key.period + 1);
    }

    let branch_count = system.branches.len();
    let mut output = Vec::with_capacity(periods_by_branch.len());
    for (branch_idx, active_periods) in periods_by_branch {
        let branch = &system.branches[branch_idx];
        let selected_flow = active_periods
            .iter()
            .filter_map(|&period| {
                let line_flow = final_line_flows.get((period - 1) * branch_count + branch_idx)?;
                debug_assert_eq!(line_flow.branch_id, branch.id);
                debug_assert_eq!(line_flow.period, period);
                Some(line_flow)
            })
            .max_by(|left, right| left.flow_mw.abs().total_cmp(&right.flow_mw.abs()));

        let flow_mw = selected_flow.map_or(0.0, |line_flow| line_flow.flow_mw);

        output.push(AddedFlowCutLineResult {
            branch_id: branch.id,
            branch_name: branch.name.clone(),
            from_bus_id: branch.from_bus_id,
            to_bus_id: branch.to_bus_id,
            flow_mw,
            limit_mw: branch.thermal_limit_mw,
        });
    }

    output
}

/// Maps each (branch, period) of `all_cuts` to the (upper, lower) rows of its pair in the
/// `FlowCut` range of `rows`, relative to the start of the range. The key is read from the
/// `RowRef` of the upper row, so the pairs may come in any order.
///
/// `constraints` and `rows` are those of one model. Fails with `FlowCutCountMismatch` when the
/// range does not hold one pair per cut, and with `MissingDualRow` when a cut has no pair, which
/// is also what a repeated key leaves behind.
fn flow_cut_mapping(
    constraints: &ConstraintSet,
    rows: &RowLayout,
    all_cuts: &BTreeSet<FlowCutKey>,
) -> Result<FlowCutMapping, SimulationError> {
    let flow_cut_rows = rows.range(RowFamily::FlowCut);
    let row_pairs = flow_cut_rows.len() / 2;
    if row_pairs != all_cuts.len() {
        return Err(SimulationError::FlowCutCountMismatch {
            expected: all_cuts.len(),
            got: row_pairs,
        });
    }

    let start = flow_cut_rows.start;
    let mut mapping = FlowCutMapping::default();
    for upper_row in flow_cut_rows.step_by(2) {
        if let RowRef::FlowCut { branch, period, .. } =
            constraints.linear_constraints[upper_row].row
        {
            let upper = upper_row - start;
            mapping
                .indices
                .insert((branch as usize, period as usize), (upper, upper + 1));
        }
    }

    for cut_key in all_cuts {
        if !mapping
            .indices
            .contains_key(&(cut_key.branch_idx, cut_key.period))
        {
            return Err(SimulationError::MissingDualRow {
                family: RowFamily::FlowCut,
                index: cut_key.branch_idx,
                period: cut_key.period,
            });
        }
    }
    Ok(mapping)
}

/// Compute CMB and CMO data from LP-CALC-CMO solution. `cmo_constraints` and `cmo_rows` are the
/// constraints and the row layout of the model that produced `cmo_solution`, and its flow-cut rows
/// are one pair per cut of `all_cuts`, in any order: each pair is addressed by its own key.
pub(crate) fn compute_cmb_cmo_data(
    system: &System,
    dc_network: Option<&DcNetworkModel>,
    cmo_solution: &LpSolution,
    cmo_constraints: &ConstraintSet,
    cmo_rows: &RowLayout,
    all_cuts: &BTreeSet<FlowCutKey>,
) -> Result<
    (
        Vec<CmbRecord>,
        HashMap<(SubmarketId, usize), f64>,
        Option<FlowCutMapping>,
    ),
    SimulationError,
> {
    let horizon = system.horizon.periods;
    let periods: Vec<usize> = (0..horizon).collect();

    let mut demand_duals = HashMap::new();
    for (submarket_idx, submarket) in system.submarkets.iter().enumerate() {
        for period in 0..horizon {
            let dual = cmo_rows
                .demand_balance(submarket_idx, period)
                .and_then(|row| cmo_solution.dual.get(row))
                .copied()
                .ok_or(SimulationError::MissingDualRow {
                    family: RowFamily::DemandBalance,
                    index: submarket_idx,
                    period,
                })?;
            demand_duals.insert((submarket.id, period), dual);
        }
    }

    let dc_network = match dc_network {
        Some(dc) if !all_cuts.is_empty() => dc,
        _ => {
            let cmo_values = demand_duals
                .into_iter()
                .map(|(key, dual)| (key, dual / system.horizon.period_duration_hours))
                .collect();
            return Ok((Vec::new(), cmo_values, None));
        }
    };

    let mapping = flow_cut_mapping(cmo_constraints, cmo_rows, all_cuts)?;
    let base_constraint_count = cmo_rows.range(RowFamily::FlowCut).start;
    for cut_key in all_cuts {
        let past_duals = mapping
            .indices
            .get(&(cut_key.branch_idx, cut_key.period))
            .is_some_and(|&(_, lower_row_idx)| {
                base_constraint_count + lower_row_idx >= cmo_solution.dual.len()
            });
        if past_duals {
            return Err(SimulationError::MissingDualRow {
                family: RowFamily::FlowCut,
                index: cut_key.branch_idx,
                period: cut_key.period,
            });
        }
    }

    let flow_duals = extract_flow_duals(&cmo_solution.dual, &mapping, base_constraint_count);
    let cmb_records = compute_cmb_per_bus(system, dc_network, &demand_duals, &flow_duals, &periods);
    let cmo_values: HashMap<(SubmarketId, usize), f64> = compute_cmo_from_cmb(&cmb_records, system)
        .into_iter()
        .map(|(key, val)| (key, val / system.horizon.period_duration_hours))
        .collect();

    Ok((cmb_records, cmo_values, Some(mapping)))
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashMap};

    use super::{
        NETWORK_FLOW_SLACK_PENALTY_PER_MW, add_flow_cuts, add_network_flow_slack_variable,
        add_operational_limit_slacks, collect_operational_limit_infeasibilities,
        compute_cmb_cmo_data, extend_cut_set, flow_cut_input, flow_cut_mapping, injection_columns,
        summarize_added_flow_cut_lines,
    };
    use crate::error::SimulationError;
    use crate::results::{
        AddedFlowCutLineResult, FlowViolation, LineFlowResult, OperationalLimitInfeasibilityRecord,
    };
    use crate::stages::common::model_dimensions;
    use crate::workflow::IterationStage;
    use labdessem_core::entities::{MaxSwallowingBounds, PumpingPlant, RenewablePlant};
    use labdessem_core::ids::{
        BranchId, HydroPlantId, PumpingPlantId, RenewablePlantId, ThermalPlantId,
    };
    use labdessem_core::system::{
        OperationalLimit, OperationalLimitTarget, OperationalLimitVariable, System,
    };
    use labdessem_core::test_support::minimal_system_with_hydro;
    use labdessem_core::test_support::scale::{assert_linear_growth, min_elapsed};
    use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};
    use labdessem_io::read_study_from_path;
    use labdessem_model::constraints::{ConstraintSet, LinearTerm};
    use labdessem_model::lazy_names::{column_name, row_name};
    use labdessem_model::{
        BoundSide, ColumnLayout, Model, RowFamily, RowLayout, RowRef, SolveMode, VarFamily, VarRef,
        names,
    };
    use labdessem_network::constraints::{
        FlowCutInput, GeneratorEntry, PumpingEntry, build_flow_cut_terms,
    };
    use labdessem_network::{
        CmbRecord, DcNetworkModel, FlowCutKey, FlowCutMapping, NetworkTerm, all_flow_constraints,
        compute_cmb_per_bus, compute_cmo_from_cmb, extract_flow_duals,
    };
    use labdessem_solver::LpSolution;

    /// The terms of the cut on `branch_idx` over `input`, as the rows of the model hold them.
    fn flow_terms(
        dc_network: &DcNetworkModel,
        branch_idx: usize,
        input: &FlowCutInput<VarRef>,
    ) -> Vec<LinearTerm> {
        let mut terms = Vec::new();
        build_flow_cut_terms(dc_network, branch_idx, input, &mut terms);
        terms
            .iter()
            .map(|term| LinearTerm {
                var: term.key,
                coefficient: term.coefficient,
            })
            .collect()
    }

    fn case_24_barras() -> System {
        let case = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
        read_study_from_path(case).expect("24Barras should be readable")
    }

    fn limit(
        target: OperationalLimitTarget,
        plant_name: &str,
        variable: OperationalLimitVariable,
        periods: (usize, usize),
        bounds: (Option<f64>, Option<f64>),
    ) -> OperationalLimit {
        OperationalLimit {
            target,
            plant_name: plant_name.into(),
            variable,
            start_period: periods.0,
            end_period: periods.1,
            lower_bound: bounds.0,
            upper_bound: bounds.1,
        }
    }

    fn record(
        period: usize,
        plant_name: &str,
        variable: OperationalLimitVariable,
        unit: &'static str,
        violations: (f64, f64),
    ) -> OperationalLimitInfeasibilityRecord {
        OperationalLimitInfeasibilityRecord {
            stage: IterationStage::LinearProgramming,
            iteration: 1,
            period,
            plant_code: 1,
            plant_name: plant_name.into(),
            variable,
            unit,
            lower_violation: violations.0,
            upper_violation: violations.1,
        }
    }

    fn system_with_limits() -> System {
        let mut system = minimal_system_with_hydro();
        system.thermal_unit_commitment_enabled = true;
        system.hydro_unit_commitment_enabled = true;
        let term_1 = OperationalLimitTarget::ThermalPlant(ThermalPlantId(1));
        let hydro_1 = OperationalLimitTarget::HydroPlant(HydroPlantId(1));
        system.operational_limits = vec![
            limit(
                term_1,
                "TERM-1",
                OperationalLimitVariable::Generation,
                (1, 2),
                (Some(10.0), None),
            ),
            limit(
                hydro_1,
                "HYDRO-1",
                OperationalLimitVariable::Volume,
                (1, 2),
                (None, Some(100.0)),
            ),
            limit(
                hydro_1,
                "HYDRO-1",
                OperationalLimitVariable::Generation,
                (2, 2),
                (Some(1.0), Some(2.0)),
            ),
        ];
        system
    }

    fn lp_solution(primal: Vec<f64>) -> LpSolution {
        LpSolution {
            objective: 0.0,
            primal,
            dual: vec![],
            reduced_costs: vec![],
            iterations: 0,
            solve_time_seconds: 0.0,
        }
    }

    #[test]
    fn slack_columns_follow_the_limit_rows_that_exist() {
        let system = system_with_limits();
        let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
        add_network_flow_slack_variable(&mut model);
        add_network_flow_slack_variable(&mut model);
        add_operational_limit_slacks(&mut model, &system);

        // No commitment column exists in LP mode.
        let layout = ColumnLayout::from_variables(&model.variables);
        assert_eq!(layout.range(VarFamily::NetworkFlowSlack).start, 13);

        assert_eq!(
            model_dimensions(&model),
            (13 + 2 + 6, model.constraints.linear_constraints.len())
        );

        let mut primal = vec![0.0; 13 + 2 + 6];
        primal[13..15].copy_from_slice(&[100.0, 200.0]);
        primal[15..21].copy_from_slice(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let solution = lp_solution(primal);

        let records = collect_operational_limit_infeasibilities(
            &system,
            &model,
            &solution,
            IterationStage::LinearProgramming,
            1,
        );

        let volume = OperationalLimitVariable::Volume;
        let generation = OperationalLimitVariable::Generation;
        assert_eq!(
            records,
            vec![
                record(1, "HYDRO-1", volume, "hm3", (0.0, 3.0)),
                record(1, "TERM-1", generation, "MW", (1.0, 0.0)),
                record(2, "HYDRO-1", generation, "MW", (5.0, 6.0)),
                record(2, "HYDRO-1", volume, "hm3", (0.0, 4.0)),
                record(2, "TERM-1", generation, "MW", (2.0, 0.0)),
            ]
        );
    }

    #[test]
    fn limit_slack_below_tolerance_is_kept_only_beside_a_violated_side() {
        let system = system_with_limits();
        let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
        add_operational_limit_slacks(&mut model, &system);
        // Slacks in row order: TERM-1 lower (periods 1, 2), HYDRO-1 volume upper (periods 1, 2),
        // HYDRO-1 generation lower and upper (period 2). A slack at or below 1e-8 is no violation
        // alone, whatever row precedes it, but it is reported beside a violated side of its own
        // limit and period.
        let mut primal = vec![0.0; 13 + 6];
        primal[13..19].copy_from_slice(&[0.0, 3.0, 1e-9, 0.0, 5.0, 2e-9]);

        let records = collect_operational_limit_infeasibilities(
            &system,
            &model,
            &lp_solution(primal),
            IterationStage::LinearProgramming,
            1,
        );

        let generation = OperationalLimitVariable::Generation;
        assert_eq!(
            records,
            vec![
                record(2, "HYDRO-1", generation, "MW", (5.0, 2e-9)),
                record(2, "TERM-1", generation, "MW", (3.0, 0.0)),
            ]
        );
    }

    fn violation(branch_idx: usize, period: usize) -> FlowViolation {
        FlowViolation {
            branch_idx,
            branch_id: BranchId(999),
            branch_name: "NO-SUCH-BRANCH".into(),
            period,
            flow_mw: 0.0,
            limit_mw: 0.0,
        }
    }

    #[test]
    fn extend_cut_set_keys_cuts_by_branch_idx() {
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let mut cuts = BTreeSet::from([key(1, 0)]);
        let violations = [
            violation(1, 1),
            violation(1, 3),
            violation(2, 1),
            violation(2, 3),
            violation(2, 3),
        ];

        let mut new_keys = vec![key(9, 9)];

        let new_cuts = extend_cut_set(&mut cuts, &violations, &mut new_keys);

        assert_eq!(new_cuts, 3);
        assert_eq!(new_keys, vec![key(1, 2), key(2, 0), key(2, 2)]);
        assert_eq!(
            cuts.into_iter().collect::<Vec<_>>(),
            vec![key(1, 0), key(1, 2), key(2, 0), key(2, 2)]
        );
    }

    fn summarize_added_flow_cut_lines_linear_scan(
        system: &System,
        cut_keys: &BTreeSet<FlowCutKey>,
        final_line_flows: &[LineFlowResult],
    ) -> Vec<AddedFlowCutLineResult> {
        let mut periods_by_branch = BTreeMap::<usize, Vec<usize>>::new();
        for cut_key in cut_keys {
            periods_by_branch
                .entry(cut_key.branch_idx)
                .or_default()
                .push(cut_key.period + 1);
        }

        let mut output = Vec::with_capacity(periods_by_branch.len());
        for (branch_idx, active_periods) in periods_by_branch {
            let branch = &system.branches[branch_idx];
            let selected_flow = final_line_flows
                .iter()
                .filter(|line_flow| {
                    line_flow.branch_id == branch.id && active_periods.contains(&line_flow.period)
                })
                .max_by(|left, right| left.flow_mw.abs().total_cmp(&right.flow_mw.abs()));

            let flow_mw = selected_flow.map_or(0.0, |line_flow| line_flow.flow_mw);

            output.push(AddedFlowCutLineResult {
                branch_id: branch.id,
                branch_name: branch.name.clone(),
                from_bus_id: branch.from_bus_id,
                to_bus_id: branch.to_bus_id,
                flow_mw,
                limit_mw: branch.thermal_limit_mw,
            });
        }

        output
    }

    const FLOW_PERIODS: usize = 5;
    const FLOW_BRANCHES: usize = 8;

    /// Distinct per (period, branch); `period` is 1-based. Cut cells hold the ties and
    /// the decoys sit on neighbouring non-cut cells, so a wrong index changes the result.
    fn final_flow_mw(period: usize, branch_idx: usize) -> f64 {
        let sign = if (period + branch_idx).is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        let fraction = 0.01 * period as f64 + 0.001 * branch_idx as f64;
        match (period, branch_idx) {
            (1, 0) => 50.0,
            (2, 0) => 99.0,
            (5, 0) => -50.0,
            (4, 2) => -88.0,
            (2, 5) => 30.45,
            (4, 5) => -30.35,
            (1, 7) => -45.0,
            (3, 7) => 45.0,
            (_, 1 | 3 | 4 | 6) => sign * (90.0 + fraction),
            _ => sign * (((period * 7 + branch_idx * 13) % 37) as f64 + 0.5 + fraction),
        }
    }

    /// The final flows of `system` over its whole horizon, in the order `compute_line_flows`
    /// returns them: period, then branch.
    fn final_line_flows_of(system: &System) -> Vec<LineFlowResult> {
        (1..=system.horizon.periods)
            .flat_map(|period| {
                system
                    .branches
                    .iter()
                    .enumerate()
                    .map(move |(branch_idx, branch)| LineFlowResult {
                        branch_id: branch.id,
                        branch_name: branch.name.clone(),
                        from_bus_name: String::new(),
                        to_bus_name: String::new(),
                        period,
                        flow_mw: final_flow_mw(period, branch_idx),
                        limit_mw: branch.thermal_limit_mw,
                    })
            })
            .collect()
    }

    fn assert_same_summary(actual: &[AddedFlowCutLineResult], expected: &[AddedFlowCutLineResult]) {
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(expected) {
            assert_eq!(actual.branch_id, expected.branch_id);
            assert_eq!(actual.branch_name, expected.branch_name);
            assert_eq!(actual.from_bus_id, expected.from_bus_id);
            assert_eq!(actual.to_bus_id, expected.to_bus_id);
            assert_eq!(actual.flow_mw.to_bits(), expected.flow_mw.to_bits());
            assert_eq!(actual.limit_mw.to_bits(), expected.limit_mw.to_bits());
        }
    }

    #[test]
    fn summarize_added_flow_cut_lines_matches_linear_scan() {
        let system = synthetic_system(
            1,
            &SyntheticDims {
                buses: 6,
                branches: FLOW_BRANCHES,
                thermals: 2,
                hydros: 1,
                submarkets: 2,
                periods: FLOW_PERIODS,
                line_capacity_factor: 2.0,
            },
        );
        let final_line_flows = final_line_flows_of(&system);
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let cut_keys = BTreeSet::from([
            key(0, 0),
            key(0, 4),
            key(2, 1),
            key(2, 2),
            key(2, 4),
            key(5, 1),
            key(5, 3),
            key(7, 0),
            key(7, 2),
            key(7, 3),
        ]);

        let actual = summarize_added_flow_cut_lines(&system, &cut_keys, &final_line_flows);
        let expected =
            summarize_added_flow_cut_lines_linear_scan(&system, &cut_keys, &final_line_flows);

        assert_same_summary(&actual, &expected);
        assert_eq!(actual.len(), 4);
        // Ties on |flow|: the last candidate in ascending period order wins.
        assert_eq!(actual[0].flow_mw.to_bits(), (-50.0_f64).to_bits());
        assert_eq!(actual[3].flow_mw.to_bits(), 45.0_f64.to_bits());

        let actual = summarize_added_flow_cut_lines(&system, &cut_keys, &[]);
        let expected = summarize_added_flow_cut_lines_linear_scan(&system, &cut_keys, &[]);

        assert_same_summary(&actual, &expected);
        assert_eq!(actual.len(), 4);
        assert!(
            actual
                .iter()
                .all(|line| line.flow_mw.to_bits() == 0.0_f64.to_bits())
        );
    }

    const SCALE_BRANCHES: usize = 200;
    /// Fixed while the branches scale: growing them with the branches would raise the linear
    /// ratio to 16.
    const SCALE_CUT_PERIODS: [usize; 4] = [0, 6, 12, 18];

    /// Every branch cut in each of `SCALE_CUT_PERIODS`.
    fn summary_input(branches: usize) -> (System, BTreeSet<FlowCutKey>, Vec<LineFlowResult>) {
        let system = synthetic_system(
            3,
            &SyntheticDims {
                buses: 20,
                branches,
                thermals: 2,
                hydros: 1,
                submarkets: 2,
                periods: 24,
                line_capacity_factor: 2.0,
            },
        );
        let final_line_flows = final_line_flows_of(&system);
        let cut_keys = (0..branches)
            .flat_map(|branch_idx| {
                SCALE_CUT_PERIODS.map(|period| FlowCutKey { branch_idx, period })
            })
            .collect();
        (system, cut_keys, final_line_flows)
    }

    #[test]
    #[cfg_attr(
        not(feature = "slow-tests"),
        ignore = "slow: run with --features slow-tests"
    )]
    fn summarize_added_flow_cut_lines_time_grows_linearly_with_branches() {
        let (small, small_cuts, small_flows) = summary_input(SCALE_BRANCHES);
        let (large, large_cuts, large_flows) = summary_input(4 * SCALE_BRANCHES);

        let at_n = min_elapsed(7, || {
            std::hint::black_box(summarize_added_flow_cut_lines(
                &small,
                &small_cuts,
                &small_flows,
            ));
        });
        let at_4n = min_elapsed(7, || {
            std::hint::black_box(summarize_added_flow_cut_lines(
                &large,
                &large_cuts,
                &large_flows,
            ));
        });

        assert_linear_growth("summarize_added_flow_cut_lines", at_n, at_4n);
    }

    #[test]
    fn slack_terms_reference_the_slack_just_added() {
        let system = system_with_limits();
        let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
        let objective_before = model.objective.terms.len();
        let upper = add_network_flow_slack_variable(&mut model);
        let lower = add_network_flow_slack_variable(&mut model);
        add_operational_limit_slacks(&mut model, &system);

        let network = |idx| VarRef::new(VarFamily::NetworkFlowSlack, idx);
        let limit = |idx| VarRef::new(VarFamily::OperationalLimitSlack, idx);
        assert_eq!((upper, lower), (network(0), network(1)));
        let objective_vars: Vec<VarRef> = model.objective.terms[objective_before..]
            .iter()
            .map(|term| term.var)
            .collect();
        assert_eq!(
            objective_vars,
            vec![
                network(0),
                network(1),
                limit(0),
                limit(1),
                limit(2),
                limit(3),
                limit(4),
                limit(5)
            ]
        );
        assert!(
            model.objective.terms[objective_before..]
                .iter()
                .all(|term| term.coefficient.to_bits()
                    == NETWORK_FLOW_SLACK_PENALTY_PER_MW.to_bits())
        );

        // One slack per limit row, in row order: (limit, period, side, coefficient, stored name).
        let lower = BoundSide::Lower;
        let upper = BoundSide::Upper;
        let expected = [
            (
                0,
                0,
                lower,
                1.0_f64,
                "operational_limit_slack_lower[p=TERM-1,var=GER,t=1]",
            ),
            (
                0,
                1,
                lower,
                1.0,
                "operational_limit_slack_lower[p=TERM-1,var=GER,t=2]",
            ),
            (
                1,
                0,
                upper,
                -1.0,
                "operational_limit_slack_upper[p=HYDRO-1,var=VOL,t=1]",
            ),
            (
                1,
                1,
                upper,
                -1.0,
                "operational_limit_slack_upper[p=HYDRO-1,var=VOL,t=2]",
            ),
            (
                2,
                1,
                lower,
                1.0,
                "operational_limit_slack_lower[p=HYDRO-1,var=GER,t=2]",
            ),
            (
                2,
                1,
                upper,
                -1.0,
                "operational_limit_slack_upper[p=HYDRO-1,var=GER,t=2]",
            ),
        ];
        let mut next_slack = 0;
        for constraint in &model.constraints.linear_constraints {
            let RowRef::OperationalLimit {
                limit: limit_idx,
                period,
                side,
            } = constraint.row
            else {
                continue;
            };
            let (want_limit, want_period, want_side, coefficient, name) = expected[next_slack];
            assert_eq!(
                (limit_idx, period, side),
                (want_limit, want_period, want_side)
            );
            let slack_term = constraint.terms.last().expect("a limit row has terms");
            assert_eq!(slack_term.var, limit(next_slack));
            assert_eq!(slack_term.coefficient.to_bits(), coefficient.to_bits());
            assert_eq!(
                column_name(&model, &system, slack_term.var).as_deref(),
                Some(name)
            );
            next_slack += 1;
        }
        assert_eq!(next_slack, 6);
    }

    #[test]
    fn flow_cut_slack_terms_reference_the_slacks_of_their_cut() {
        let system = case_24_barras();
        let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let cut_keys = BTreeSet::from([key(1, 2), key(0, 0), key(0, 3)]);
        let start_row = model.constraints.linear_constraints.len();
        let objective_before = model.objective.terms.len();

        add_flow_cuts(&mut model, &system, &cut_keys, &dc_network, true);

        let slack = |idx| VarRef::new(VarFamily::NetworkFlowSlack, idx);
        assert_eq!(model.variables.network_flow_slack.len(), 6);
        let objective_vars: Vec<VarRef> = model.objective.terms[objective_before..]
            .iter()
            .map(|term| term.var)
            .collect();
        assert_eq!(objective_vars, (0..6).map(slack).collect::<Vec<_>>());
        for (cut_idx, cut_key) in cut_keys.iter().enumerate() {
            let branch = &system.branches[cut_key.branch_idx].name;
            let t = cut_key.period + 1;
            let input = flow_cut_input(&model, &system, cut_key.period);
            let flow_terms = flow_terms(&dc_network, cut_key.branch_idx, &input);
            for (row, kind, idx, coefficient) in [
                (2 * cut_idx, "upper", 2 * cut_idx, -1.0_f64),
                (2 * cut_idx + 1, "lower", 2 * cut_idx + 1, 1.0_f64),
            ] {
                let row = &model.constraints.linear_constraints[start_row + row];
                let (slack_term, generation) = row.terms.split_last().expect("a cut row has terms");
                assert_eq!(slack_term.var, slack(idx));
                assert_eq!(slack_term.coefficient.to_bits(), coefficient.to_bits());
                assert_eq!(
                    column_name(&model, &system, slack_term.var),
                    Some(format!("flow_slack_{kind}[branch={branch},t={t}]"))
                );
                assert_eq!(generation, flow_terms.as_slice());
            }
        }
    }

    /// Constraints and row layout of the LP-CALC-CMO model of `system` with the flow cuts of
    /// `cuts`, and a vector of distinct duals, one per row, so that a shifted or swapped row
    /// changes the value read.
    fn cmo_rows_and_solution(
        system: &System,
        cuts: &BTreeSet<FlowCutKey>,
    ) -> (ConstraintSet, RowLayout, LpSolution) {
        let mut model = Model::from_system(system, SolveMode::LinearProgrammingWithFixedCommitment);
        let dc_network = DcNetworkModel::from_system(system).expect("24Barras network is valid");
        add_flow_cuts(&mut model, system, cuts, &dc_network, false);
        let rows = RowLayout::from_constraints(&model.constraints, system.horizon.periods)
            .expect("the flow cuts follow the ordered set");
        let solution = LpSolution {
            objective: 0.0,
            primal: Vec::new(),
            dual: (0..rows.num_rows())
                .map(|row| 1.0 + 0.125 * row as f64)
                .collect(),
            reduced_costs: Vec::new(),
            iterations: 0,
            solve_time_seconds: 0.0,
        };
        (model.constraints, rows, solution)
    }

    type CmbCmoData = (
        Vec<CmbRecord>,
        HashMap<(labdessem_core::ids::SubmarketId, usize), f64>,
        Option<FlowCutMapping>,
    );

    /// The positional arithmetic that the typed row layout replaced: the demand rows start at row
    /// 0, submarket-major over the horizon, the flow-cut pairs are the last `2 * cuts` rows, and a
    /// position past the vector reads 0.0.
    fn cmb_cmo_data_by_offsets(
        system: &System,
        dc_network: Option<&DcNetworkModel>,
        dual: &[f64],
        all_cuts: &BTreeSet<FlowCutKey>,
    ) -> CmbCmoData {
        let horizon = system.horizon.periods;
        let periods: Vec<usize> = (0..horizon).collect();
        let mut demand_duals = HashMap::new();
        for (submarket_idx, submarket) in system.submarkets.iter().enumerate() {
            for period in 0..horizon {
                let row = submarket_idx * horizon + period;
                demand_duals.insert(
                    (submarket.id, period),
                    dual.get(row).copied().unwrap_or_default(),
                );
            }
        }
        let dc_network = match dc_network {
            Some(dc) if !all_cuts.is_empty() => dc,
            _ => {
                let cmo_values = demand_duals
                    .into_iter()
                    .map(|(key, dual)| (key, dual / system.horizon.period_duration_hours))
                    .collect();
                return (Vec::new(), cmo_values, None);
            }
        };
        let base = dual.len() - all_cuts.len() * 2;
        let mut mapping = FlowCutMapping::default();
        for (idx, cut_key) in all_cuts.iter().enumerate() {
            mapping
                .indices
                .insert((cut_key.branch_idx, cut_key.period), (2 * idx, 2 * idx + 1));
        }
        let flow_duals = extract_flow_duals(dual, &mapping, base);
        let cmb_records =
            compute_cmb_per_bus(system, dc_network, &demand_duals, &flow_duals, &periods);
        let cmo_values = compute_cmo_from_cmb(&cmb_records, system)
            .into_iter()
            .map(|(key, val)| (key, val / system.horizon.period_duration_hours))
            .collect();
        (cmb_records, cmo_values, Some(mapping))
    }

    fn assert_same_bits(actual: &CmbCmoData, expected: &CmbCmoData) {
        assert_eq!(actual.0.len(), expected.0.len());
        for (left, right) in actual.0.iter().zip(&expected.0) {
            assert_eq!(
                (
                    left.bus_id,
                    left.period,
                    left.submarket_id,
                    left.cmb.to_bits()
                ),
                (
                    right.bus_id,
                    right.period,
                    right.submarket_id,
                    right.cmb.to_bits()
                )
            );
        }
        let bits = |values: &HashMap<_, f64>| {
            values
                .iter()
                .map(|(key, value)| (*key, value.to_bits()))
                .collect::<HashMap<_, _>>()
        };
        assert_eq!(bits(&actual.1), bits(&expected.1));
        assert_eq!(
            actual.2.as_ref().map(|mapping| &mapping.indices),
            expected.2.as_ref().map(|mapping| &mapping.indices)
        );
    }

    #[test]
    fn cmb_cmo_data_matches_the_offset_arithmetic() {
        let system = case_24_barras();
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let all_cuts = all_flow_constraints(&system);
        let (constraints, rows, solution) = cmo_rows_and_solution(&system, &all_cuts);
        assert!(system.submarkets.len() > 1 && system.horizon.periods > 1);

        let with_network = compute_cmb_cmo_data(
            &system,
            Some(&dc_network),
            &solution,
            &constraints,
            &rows,
            &all_cuts,
        )
        .expect("the duals cover every row");
        let without_network = compute_cmb_cmo_data(
            &system,
            None,
            &solution,
            &constraints,
            &rows,
            &BTreeSet::new(),
        )
        .expect("the duals cover every demand row");

        assert_ne!(with_network.0.len(), 0);
        assert_eq!(
            with_network.2.as_ref().map(|m| m.indices.len()),
            Some(all_cuts.len())
        );
        assert_same_bits(
            &with_network,
            &cmb_cmo_data_by_offsets(&system, Some(&dc_network), &solution.dual, &all_cuts),
        );
        assert_same_bits(
            &without_network,
            &cmb_cmo_data_by_offsets(&system, None, &solution.dual, &BTreeSet::new()),
        );
    }

    #[test]
    fn truncated_duals_are_missing_dual_row() {
        let system = case_24_barras();
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let all_cuts = all_flow_constraints(&system);
        let (constraints, rows, solution) = cmo_rows_and_solution(&system, &all_cuts);
        let last_cut = all_cuts.iter().next_back().expect("24Barras has branches");
        let (last_submarket, last_period) =
            (system.submarkets.len() - 1, system.horizon.periods - 1);
        let truncated = |len: usize| LpSolution {
            dual: solution.dual[..len].to_vec(),
            ..solution.clone()
        };
        let run = |solution: &LpSolution, constraints: &ConstraintSet, rows: &RowLayout| {
            compute_cmb_cmo_data(
                &system,
                Some(&dc_network),
                solution,
                constraints,
                rows,
                &all_cuts,
            )
        };

        let one_short = run(&truncated(solution.dual.len() - 1), &constraints, &rows);
        let into_demand_rows = run(
            &truncated(rows.demand_balance(last_submarket, last_period).unwrap()),
            &constraints,
            &rows,
        );
        let no_constraints = ConstraintSet {
            linear_constraints: Vec::new(),
        };
        let no_rows = RowLayout::from_constraints(&no_constraints, system.horizon.periods).unwrap();
        let no_demand_rows = run(&solution, &no_constraints, &no_rows);

        assert!(
            matches!(
                one_short,
                Err(SimulationError::MissingDualRow { family: RowFamily::FlowCut, index, period })
                    if (index, period) == (last_cut.branch_idx, last_cut.period)
            ),
            "{one_short:?}"
        );
        assert!(
            matches!(
                into_demand_rows,
                Err(SimulationError::MissingDualRow { family: RowFamily::DemandBalance, index, period })
                    if (index, period) == (last_submarket, last_period)
            ),
            "{into_demand_rows:?}"
        );
        assert!(
            matches!(
                no_demand_rows,
                Err(SimulationError::MissingDualRow {
                    family: RowFamily::DemandBalance,
                    index: 0,
                    period: 0
                })
            ),
            "{no_demand_rows:?}"
        );
    }

    #[test]
    fn flow_cut_count_mismatch_is_typed_error() {
        let system = case_24_barras();
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let model_cuts = BTreeSet::from([key(1, 2), key(0, 0), key(0, 3)]);
        let (constraints, rows, solution) = cmo_rows_and_solution(&system, &model_cuts);
        let run = |cuts: &BTreeSet<FlowCutKey>| {
            compute_cmb_cmo_data(
                &system,
                Some(&dc_network),
                &solution,
                &constraints,
                &rows,
                cuts,
            )
        };

        let mut one_more = model_cuts.clone();
        one_more.insert(key(2, 1));
        let mut one_less = model_cuts.clone();
        one_less.remove(&key(0, 0));

        assert!(run(&model_cuts).is_ok());
        let too_many = run(&one_more);
        let too_few = run(&one_less);
        assert!(
            matches!(
                too_many,
                Err(SimulationError::FlowCutCountMismatch { expected, got })
                    if (expected, got) == (4, 3)
            ),
            "{too_many:?}"
        );
        assert!(
            matches!(
                too_few,
                Err(SimulationError::FlowCutCountMismatch { expected, got })
                    if (expected, got) == (2, 3)
            ),
            "{too_few:?}"
        );
    }

    #[test]
    fn flow_cut_mapping_reads_keys_in_any_row_order() {
        let system = case_24_barras();
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let cuts = BTreeSet::from([key(1, 2), key(0, 0), key(0, 3)]);
        let (mut constraints, rows, _) = cmo_rows_and_solution(&system, &cuts);
        let flow_cut_rows = rows.range(RowFamily::FlowCut);
        constraints.linear_constraints[flow_cut_rows.clone()]
            .as_chunks_mut::<2>()
            .0
            .reverse();
        let rows = RowLayout::from_constraints(&constraints, system.horizon.periods)
            .expect("the pairs are kept whole in any order");
        assert_eq!(rows.range(RowFamily::FlowCut), flow_cut_rows);

        let mapping = flow_cut_mapping(&constraints, &rows, &cuts).expect("every cut has a pair");

        assert_eq!(
            mapping.indices,
            HashMap::from([((1, 2), (0, 1)), ((0, 3), (2, 3)), ((0, 0), (4, 5))])
        );
    }

    #[test]
    fn flow_cut_mapping_reports_missing_key() {
        let system = case_24_barras();
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let cuts = BTreeSet::from([key(1, 2), key(0, 0), key(0, 3)]);
        let (mut constraints, rows, _) = cmo_rows_and_solution(&system, &cuts);
        let start = rows.range(RowFamily::FlowCut).start;
        let missing = |constraints: &ConstraintSet, cuts: &BTreeSet<FlowCutKey>| {
            flow_cut_mapping(constraints, &rows, cuts).expect_err("a cut has no pair")
        };

        let other_cuts = BTreeSet::from([key(1, 2), key(0, 0), key(1, 3)]);
        let no_pair = missing(&constraints, &other_cuts);
        assert!(
            matches!(
                no_pair,
                SimulationError::MissingDualRow {
                    family: RowFamily::FlowCut,
                    index: 1,
                    period: 3
                }
            ),
            "{no_pair:?}"
        );

        for offset in 2..4 {
            constraints.linear_constraints[start + offset].row =
                constraints.linear_constraints[start + offset - 2].row;
        }
        let repeated = missing(&constraints, &cuts);
        assert!(
            matches!(
                repeated,
                SimulationError::MissingDualRow {
                    family: RowFamily::FlowCut,
                    index: 0,
                    period: 3
                }
            ),
            "{repeated:?}"
        );
    }

    #[test]
    fn flow_cut_rows_form_ordered_pairs() {
        let system = case_24_barras();
        let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let cut_keys = BTreeSet::from([key(1, 2), key(0, 0), key(0, 3)]);
        let mut bounds =
            MaxSwallowingBounds::new(system.hydro_plants.len() * system.horizon.periods);
        for plant_idx in 0..system.hydro_plants.len() {
            for period in 0..system.horizon.periods {
                bounds.set(plant_idx, period, 100.0);
            }
        }
        model
            .constraints
            .extend_with_max_swallowing(&system, &model.indexing, &bounds)
            .expect("every plant and period has a bound");
        let rows_before = model.constraints.linear_constraints.len();

        add_flow_cuts(&mut model, &system, &cut_keys, &dc_network, true);

        let layout = RowLayout::from_constraints(&model.constraints, system.horizon.periods)
            .expect("the flow cuts follow the ordered set");
        let swallowing = layout.range(RowFamily::MaxSwallowing);
        assert!(!swallowing.is_empty());
        assert_eq!(swallowing.end, rows_before);
        let mut previous_end = 0;
        for family in RowFamily::ALL {
            let range = layout.range(family);
            if !range.is_empty() {
                assert!(range.start >= previous_end, "{family:?} is out of order");
                previous_end = range.end;
            }
        }
        assert_eq!(
            layout.range(RowFamily::FlowCut),
            rows_before..rows_before + 6
        );
        assert_eq!(layout.num_rows(), rows_before + 6);
        let expected = [(0, 0), (0, 0), (0, 3), (0, 3), (1, 2), (1, 2)]
            .into_iter()
            .zip([BoundSide::Upper, BoundSide::Lower].into_iter().cycle())
            .map(|((branch, period), side)| RowRef::FlowCut {
                branch,
                period,
                side,
            });
        let actual = model.constraints.linear_constraints[rows_before..]
            .iter()
            .map(|row| row.row);
        assert_eq!(actual.collect::<Vec<_>>(), expected.collect::<Vec<_>>());
    }

    #[test]
    fn simulation_rows_and_slacks_have_pinned_names() {
        let mut system = case_24_barras();
        let thermal = (
            system.thermal_plants[0].id,
            system.thermal_plants[0].name.clone(),
        );
        let hydro = (
            system.hydro_plants[0].id,
            system.hydro_plants[0].name.clone(),
        );
        let generation = OperationalLimitVariable::Generation;
        system.operational_limits = vec![
            limit(
                OperationalLimitTarget::ThermalPlant(thermal.0),
                &thermal.1,
                generation,
                (1, 2),
                (Some(1.0), Some(500.0)),
            ),
            limit(
                OperationalLimitTarget::HydroPlant(hydro.0),
                &hydro.1,
                OperationalLimitVariable::Volume,
                (2, 3),
                (None, Some(1.0e6)),
            ),
            limit(
                OperationalLimitTarget::HydroPlant(hydro.0),
                &hydro.1,
                generation,
                (3, 3),
                (Some(1.0), None),
            ),
        ];
        let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let cut_keys = BTreeSet::from([key(1, 2), key(0, 0), key(0, 3)]);
        let mut bounds =
            MaxSwallowingBounds::new(system.hydro_plants.len() * system.horizon.periods);
        for plant_idx in 0..system.hydro_plants.len() {
            for period in 0..system.horizon.periods {
                bounds.set(plant_idx, period, 100.0);
            }
        }
        model
            .constraints
            .extend_with_max_swallowing(&system, &model.indexing, &bounds)
            .expect("every plant and period has a bound");

        add_flow_cuts(&mut model, &system, &cut_keys, &dc_network, true);
        add_operational_limit_slacks(&mut model, &system);

        assert_eq!(model.variables.family(VarFamily::NetworkFlowSlack).len(), 6);
        assert_eq!(
            model
                .variables
                .family(VarFamily::OperationalLimitSlack)
                .len(),
            7
        );
        let layout = RowLayout::from_constraints(&model.constraints, system.horizon.periods)
            .expect("the rows follow the layout");
        assert_eq!(layout.range(RowFamily::FlowCut).len(), 6);
        assert!(!layout.range(RowFamily::MaxSwallowing).is_empty());

        let flow_slacks = [
            "flow_slack_upper[branch=LINHA-1,t=1]",
            "flow_slack_lower[branch=LINHA-1,t=1]",
            "flow_slack_upper[branch=LINHA-1,t=4]",
            "flow_slack_lower[branch=LINHA-1,t=4]",
            "flow_slack_upper[branch=LINHA-2,t=3]",
            "flow_slack_lower[branch=LINHA-2,t=3]",
        ];
        let limit_slacks = [
            "operational_limit_slack_lower[p=Termica-1,var=GER,t=1]",
            "operational_limit_slack_upper[p=Termica-1,var=GER,t=1]",
            "operational_limit_slack_lower[p=Termica-1,var=GER,t=2]",
            "operational_limit_slack_upper[p=Termica-1,var=GER,t=2]",
            "operational_limit_slack_upper[p=CAMARGOS,var=VOL,t=2]",
            "operational_limit_slack_upper[p=CAMARGOS,var=VOL,t=3]",
            "operational_limit_slack_lower[p=CAMARGOS,var=GER,t=3]",
        ];
        for (family, names) in [
            (VarFamily::NetworkFlowSlack, flow_slacks.as_slice()),
            (VarFamily::OperationalLimitSlack, limit_slacks.as_slice()),
        ] {
            for (idx, &name) in names.iter().enumerate() {
                let var = VarRef::new(family, idx);
                assert_eq!(
                    column_name(&model, &system, var).as_deref(),
                    Some(name),
                    "{var:?}"
                );
            }
        }

        let cut = |branch, period, side| RowRef::FlowCut {
            branch,
            period,
            side,
        };
        let limit_row = |limit, period, side| RowRef::OperationalLimit {
            limit,
            period,
            side,
        };
        let (lower, upper) = (BoundSide::Lower, BoundSide::Upper);
        let rows = [
            (cut(0, 0, upper), "flow_cut_upper[branch=LINHA-1,t=1]"),
            (cut(0, 0, lower), "flow_cut_lower[branch=LINHA-1,t=1]"),
            (cut(0, 3, upper), "flow_cut_upper[branch=LINHA-1,t=4]"),
            (cut(0, 3, lower), "flow_cut_lower[branch=LINHA-1,t=4]"),
            (cut(1, 2, upper), "flow_cut_upper[branch=LINHA-2,t=3]"),
            (cut(1, 2, lower), "flow_cut_lower[branch=LINHA-2,t=3]"),
            (
                limit_row(0, 0, lower),
                "operational_limit_lower[p=Termica-1,var=GER,t=1]",
            ),
            (
                limit_row(0, 0, upper),
                "operational_limit_upper[p=Termica-1,var=GER,t=1]",
            ),
            (
                limit_row(0, 1, lower),
                "operational_limit_lower[p=Termica-1,var=GER,t=2]",
            ),
            (
                limit_row(0, 1, upper),
                "operational_limit_upper[p=Termica-1,var=GER,t=2]",
            ),
            (
                limit_row(1, 1, upper),
                "operational_limit_upper[p=CAMARGOS,var=VOL,t=2]",
            ),
            (
                limit_row(1, 2, upper),
                "operational_limit_upper[p=CAMARGOS,var=VOL,t=3]",
            ),
            (
                limit_row(2, 2, lower),
                "operational_limit_lower[p=CAMARGOS,var=GER,t=3]",
            ),
            (
                RowRef::MaxSwallowing {
                    plant: 3,
                    period: 19,
                },
                "engmax[p=FURNAS,t=20]",
            ),
        ];
        for (row, name) in rows {
            assert!(
                model
                    .constraints
                    .linear_constraints
                    .iter()
                    .any(|built| built.row == row),
                "{row:?} is not in the model"
            );
            assert_eq!(
                row_name(&model, &system, row).as_deref(),
                Some(name),
                "{row:?}"
            );
        }
    }

    /// The name-keyed path that the typed column layout replaced: terms keyed by the variable name,
    /// with the name built from the plant, unit and period instead of read from `Model::variables`
    /// by position.
    fn flow_terms_by_name(
        model: &Model,
        system: &System,
        dc_network: &DcNetworkModel,
        period: usize,
    ) -> Vec<NetworkTerm<String>> {
        let flow_conversion = system.horizon.period_duration_hours * 0.0036;
        let mut input = FlowCutInput::<String>::new(flow_conversion);
        for entry in &model.indexing.thermal_unit_entries {
            let plant = &system.thermal_plants[entry.plant_idx];
            let unit = &plant.units[entry.unit_idx];
            let name = names::thermal_generation_name(&plant.name, &unit.name, period);
            input.add_thermal(GeneratorEntry::new(plant.bus_id, name));
        }
        for entry in &model.indexing.hydro_unit_entries {
            let plant = &system.hydro_plants[entry.plant_idx];
            let group = &plant.groups[entry.group_idx];
            let unit = &group.units[entry.unit_idx];
            let name = names::hydro_generation_name(&plant.name, &group.name, &unit.name, period);
            input.add_hydro(GeneratorEntry::new(plant.bus_id, name));
        }
        for entry in &model.indexing.renewable_plant_entries {
            let plant = &system.renewable_plants[entry.plant_idx];
            let name = names::renewable_generation_name(&plant.name, period);
            input.add_renewable(GeneratorEntry::new(plant.bus_id, name));
        }
        for entry in &model.indexing.pumping_plant_entries {
            let plant = &system.pumping_plants[entry.plant_idx];
            let name = names::pumping_name(&plant.name, period);
            input.add_pumping(PumpingEntry::new(
                plant.bus_id,
                name,
                plant.specific_consumption_mw_per_m3s,
            ));
        }
        let mut terms = Vec::new();
        build_flow_cut_terms(dc_network, 0, &input, &mut terms);
        terms
    }

    /// Checks the terms of the cut on branch 0 at each of `periods` against the by-name path and
    /// returns the families seen.
    fn assert_flow_terms_match_names(system: &System, periods: &[usize]) -> BTreeSet<VarFamily> {
        let model = Model::from_system(system, SolveMode::LinearProgramming);
        let dc_network = DcNetworkModel::from_system(system).expect("fixture network is valid");
        let mut families = BTreeSet::new();
        for &period in periods {
            let expected = flow_terms_by_name(&model, system, &dc_network, period);
            let input = flow_cut_input(&model, system, period);
            let actual = flow_terms(&dc_network, 0, &input);

            assert_ne!(expected.len(), 0, "the cut must have generation terms");
            assert_eq!(actual.len(), expected.len());
            for (got, want) in actual.iter().zip(&expected) {
                assert!(matches!(
                    got.var.family,
                    VarFamily::ThermalGeneration
                        | VarFamily::HydroGeneration
                        | VarFamily::RenewableGeneration
                        | VarFamily::Pumping
                ));
                assert_eq!(
                    column_name(&model, system, got.var).as_deref(),
                    Some(want.key.as_str())
                );
                assert_eq!(got.coefficient.to_bits(), want.coefficient.to_bits());
                families.insert(got.var.family);
            }
        }
        families
    }

    #[test]
    fn flow_cut_terms_carry_generation_refs() {
        let families = assert_flow_terms_match_names(&case_24_barras(), &[0, 5]);

        assert!(families.contains(&VarFamily::ThermalGeneration));
        assert!(families.contains(&VarFamily::HydroGeneration));
    }

    /// 24Barras with a renewable and a pumping plant on each of its first three buses.
    fn case_24_barras_with_renewable_and_pumping() -> System {
        let mut system = case_24_barras();
        let periods = system.horizon.periods;
        let hydro_ids: Vec<HydroPlantId> = system.hydro_plants.iter().map(|p| p.id).collect();
        for (k, bus) in system.buses.iter().take(3).enumerate() {
            system.renewable_plants.push(RenewablePlant {
                id: RenewablePlantId(k + 1),
                name: format!("REN-{k}"),
                submarket_id: bus.submarket_id,
                bus_id: bus.id,
                available_generation_mw: vec![10.0 + k as f64; periods],
            });
            system.pumping_plants.push(PumpingPlant {
                id: PumpingPlantId(k + 1),
                name: format!("USIE-{k}"),
                submarket_id: bus.submarket_id,
                bus_id: bus.id,
                downstream_hydro_id: hydro_ids[k],
                upstream_hydro_id: hydro_ids[k + 1],
                min_pumping_hm3: 0.0,
                max_pumping_hm3: 3.6,
                specific_consumption_mw_per_m3s: 0.5 + 0.25 * k as f64,
            });
        }
        system
    }

    #[test]
    fn flow_cut_terms_carry_renewable_and_pumping_refs() {
        let system = case_24_barras_with_renewable_and_pumping();

        let families = assert_flow_terms_match_names(&system, &[0, 5]);

        assert_eq!(
            families,
            BTreeSet::from([
                VarFamily::ThermalGeneration,
                VarFamily::HydroGeneration,
                VarFamily::RenewableGeneration,
                VarFamily::Pumping,
            ])
        );
    }

    #[test]
    fn injection_columns_are_the_family_starts_of_the_layout() {
        let system = case_24_barras_with_renewable_and_pumping();
        let model = Model::from_system(&system, SolveMode::LinearProgramming);
        let layout = ColumnLayout::from_variables(&model.variables);

        let columns = injection_columns(&layout);

        assert_eq!(
            columns.thermal_generation,
            layout.range(VarFamily::ThermalGeneration).start
        );
        assert_eq!(
            columns.hydro_generation,
            layout.range(VarFamily::HydroGeneration).start
        );
        assert_eq!(
            columns.renewable_generation,
            layout.range(VarFamily::RenewableGeneration).start
        );
        assert_eq!(columns.pumping, layout.range(VarFamily::Pumping).start);
        let starts = BTreeSet::from([
            columns.thermal_generation,
            columns.hydro_generation,
            columns.renewable_generation,
            columns.pumping,
        ]);
        assert_eq!(starts.len(), 4, "the four families start at four columns");
    }

    #[test]
    fn shared_period_input_matches_per_cut_input() {
        let system = case_24_barras_with_renewable_and_pumping();
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        // Three cuts share period 2; in set order (branch first) the cuts of periods 5 and 0 sit
        // between them.
        let cut_keys = BTreeSet::from([
            key(0, 2),
            key(0, 5),
            key(1, 0),
            key(1, 2),
            key(2, 2),
            key(2, 5),
        ]);
        let start_row = model.constraints.linear_constraints.len();

        add_flow_cuts(&mut model, &system, &cut_keys, &dc_network, false);

        for (cut_idx, cut_key) in cut_keys.iter().enumerate() {
            let fresh = flow_cut_input(&model, &system, cut_key.period);
            let expected = flow_terms(&dc_network, cut_key.branch_idx, &fresh);
            assert_ne!(expected.len(), 0, "the cut must have generation terms");
            for row in [2 * cut_idx, 2 * cut_idx + 1] {
                let actual = &model.constraints.linear_constraints[start_row + row].terms;
                assert_eq!(actual.len(), expected.len());
                for (got, want) in actual.iter().zip(&expected) {
                    assert_eq!(got.var, want.var);
                    assert_eq!(got.coefficient.to_bits(), want.coefficient.to_bits());
                }
            }
        }
    }

    #[test]
    fn flow_cut_rows_have_exact_capacity() {
        let system = case_24_barras_with_renewable_and_pumping();
        let dc_network = DcNetworkModel::from_system(&system).expect("24Barras network is valid");
        let key = |branch_idx, period| FlowCutKey { branch_idx, period };
        let cut_keys = BTreeSet::from([key(0, 2), key(0, 5), key(1, 0), key(1, 2), key(2, 5)]);

        for use_slack_variables in [false, true] {
            let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
            let start_row = model.constraints.linear_constraints.len();

            add_flow_cuts(
                &mut model,
                &system,
                &cut_keys,
                &dc_network,
                use_slack_variables,
            );

            let cut_rows = &model.constraints.linear_constraints[start_row..];
            assert_eq!(cut_rows.len(), 2 * cut_keys.len());
            for (cut_idx, cut_key) in cut_keys.iter().enumerate() {
                let input = flow_cut_input(&model, &system, cut_key.period);
                let injection = flow_terms(&dc_network, cut_key.branch_idx, &input);
                assert_ne!(injection.len(), 0, "the cut must have generation terms");
                let sides = [(BoundSide::Upper, -1.0), (BoundSide::Lower, 1.0)];
                for (side_idx, (side, slack_coefficient)) in sides.into_iter().enumerate() {
                    let row = &cut_rows[2 * cut_idx + side_idx];
                    assert_eq!(
                        row.row,
                        RowRef::FlowCut {
                            branch: cut_key.branch_idx as u32,
                            period: cut_key.period as u32,
                            side,
                        }
                    );
                    let mut expected = injection.clone();
                    if use_slack_variables {
                        expected.push(LinearTerm {
                            var: VarRef::new(VarFamily::NetworkFlowSlack, 2 * cut_idx + side_idx),
                            coefficient: slack_coefficient,
                        });
                    }
                    assert_eq!(row.terms.capacity(), row.terms.len());
                    assert_eq!(row.terms.len(), expected.len());
                    for (got, want) in row.terms.iter().zip(&expected) {
                        assert_eq!(got.var, want.var);
                        assert_eq!(got.coefficient.to_bits(), want.coefficient.to_bits());
                    }
                }
            }
        }
    }
}
