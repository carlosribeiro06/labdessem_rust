//! Names of columns and rows generated on demand from their typed ids (ADR-010).
//!
//! [`column_name`] and [`row_name`] return the name of a column or a row, decoding the id as the
//! builder of its family encodes it. The model stores no name.

use labdessem_core::entities::HydroPlant;
use labdessem_core::system::System;
use labdessem_uc::{UcRowKind, UcRowRef};

use crate::{BoundSide, Model, RowRef, VarFamily, VarRef, names};

/// Name of column `var`, or `None` when `var` is past the end of its family in `model` or names an
/// entity that is not in `system`. `system` must be the one `model` was built from.
///
/// Per-entry families are decoded as `entry * stride + period` over the `Indexing` list their
/// builder walks, with `stride` the horizon (`horizon + 1` for `HydroVolume`); `Interchange` is
/// indexed per entry, which carries its own period. The k-th `NetworkFlowSlack` belongs to the
/// `RowRef::FlowCut` pair `k / 2` of the model (upper side for an even `k`, lower for an odd one)
/// and the k-th `OperationalLimitSlack` to the k-th `RowRef::OperationalLimit` row; both are read
/// from the rows of `model`.
pub fn column_name(model: &Model, system: &System, var: VarRef) -> Option<String> {
    model.variables.get(var)?;
    let idx = var.idx();
    let horizon = system.horizon.periods;
    match var.family {
        VarFamily::ThermalGeneration => {
            thermal_column(model, system, idx, names::thermal_generation_name)
        }
        VarFamily::HydroGeneration => {
            hydro_unit_column(model, system, idx, names::hydro_generation_name)
        }
        VarFamily::HydroTurbining => {
            hydro_unit_column(model, system, idx, names::hydro_turbining_name)
        }
        VarFamily::HydroSpillage => {
            hydro_plant_column(model, system, idx, horizon, names::hydro_spillage_name)
        }
        VarFamily::HydroDiversion => {
            hydro_plant_column(model, system, idx, horizon, names::hydro_diversion_name)
        }
        VarFamily::Pumping => {
            let (entry, period) = split(idx, horizon)?;
            let entry = model.indexing.pumping_plant_entries.get(entry)?;
            let plant = system.pumping_plants.get(entry.plant_idx)?;
            Some(names::pumping_name(&plant.name, period))
        }
        VarFamily::HydroVolume => {
            hydro_plant_column(model, system, idx, horizon + 1, names::hydro_volume_name)
        }
        VarFamily::FutureCost => Some(names::future_cost_name()),
        VarFamily::RenewableGeneration => {
            let (entry, period) = split(idx, horizon)?;
            let entry = model.indexing.renewable_plant_entries.get(entry)?;
            let plant = system.renewable_plants.get(entry.plant_idx)?;
            Some(names::renewable_generation_name(&plant.name, period))
        }
        VarFamily::Interchange => {
            let (from, to, period) = interchange(model, system, idx)?;
            Some(names::interchange_name(from, to, period))
        }
        VarFamily::ThermalCommitment => {
            thermal_column(model, system, idx, names::thermal_commitment_name)
        }
        VarFamily::ThermalStartup => {
            thermal_column(model, system, idx, names::thermal_startup_name)
        }
        VarFamily::ThermalShutdown => {
            thermal_column(model, system, idx, names::thermal_shutdown_name)
        }
        VarFamily::HydroCommitment => {
            hydro_unit_column(model, system, idx, names::hydro_commitment_name)
        }
        VarFamily::NetworkFlowSlack => {
            let (branch, period) = model
                .constraints
                .linear_constraints
                .iter()
                .filter_map(|constraint| {
                    if let RowRef::FlowCut { branch, period, .. } = constraint.row {
                        Some((branch, period))
                    } else {
                        None
                    }
                })
                .step_by(2)
                .nth(idx / 2)?;
            let side = if idx.is_multiple_of(2) {
                BoundSide::Upper
            } else {
                BoundSide::Lower
            };
            let branch = system.branches.get(branch as usize)?;
            Some(names::network_flow_slack_name(
                &branch.name,
                period as usize,
                side,
            ))
        }
        VarFamily::OperationalLimitSlack => {
            let (limit, period, side) = model
                .constraints
                .linear_constraints
                .iter()
                .filter_map(|constraint| {
                    if let RowRef::OperationalLimit {
                        limit,
                        period,
                        side,
                    } = constraint.row
                    {
                        Some((limit, period, side))
                    } else {
                        None
                    }
                })
                .nth(idx)?;
            let limit = system.operational_limits.get(limit as usize)?;
            Some(names::operational_limit_slack_name(
                &limit.plant_name,
                limit.variable,
                period as usize,
                side,
            ))
        }
    }
}

/// Name of row `row`, or `None` when it names an entity or a period that is not in `system` (for
/// an `entry` or `plant` index, in the lists of `model`).
///
/// `system` must be the one `model` was built from. The unit of a `RowRef::Uc` is an index in the
/// unit slice the UC builder received; the model builds that slice with one info per entry of
/// `Indexing::thermal_unit_entries` or `hydro_unit_entries`, in order, so it is the entry index.
///
/// `RowRef::FutureCostCut` holds the position of the cut in `System::future_cost_cuts`; the name
/// carries the full `u64` id of the cut there. A position past the end of the list, or at a cut
/// that is not active, has no name: the model has no row for an inactive cut.
pub fn row_name(model: &Model, system: &System, row: RowRef) -> Option<String> {
    match row {
        RowRef::DemandBalance { submarket, period } => {
            let submarket = system.submarkets.get(submarket as usize)?;
            Some(names::demand_balance_constraint_name(
                &submarket.name,
                in_horizon(system, period as usize)?,
            ))
        }
        RowRef::HydroBalance { plant, period } => {
            let plant = hydro_plant(model, system, plant as usize)?;
            Some(names::hydro_balance_constraint_name(
                &plant.name,
                in_horizon(system, period as usize)?,
            ))
        }
        RowRef::InterchangeLimit { entry } => {
            let (from, to, period) = interchange(model, system, entry as usize)?;
            Some(names::interchange_limit_constraint_name(from, to, period))
        }
        RowRef::HydroTurbiningLimit { unit, period, side } => {
            let (plant, group, unit) = hydro_unit(model, system, unit as usize)?;
            Some(names::hydro_turbining_limit_constraint_name(
                plant,
                group,
                unit,
                in_horizon(system, period as usize)?,
                side,
            ))
        }
        RowRef::HydroSpillageNonnegative { plant, period } => {
            let plant = hydro_plant(model, system, plant as usize)?;
            Some(names::hydro_spillage_nonnegative_constraint_name(
                &plant.name,
                in_horizon(system, period as usize)?,
            ))
        }
        RowRef::HydroFpha {
            plant,
            segment,
            period,
        } => {
            let plant = hydro_plant(model, system, plant as usize)?;
            let segment = plant
                .fpha_segments
                .iter()
                .find(|candidate| candidate.segment == segment as usize)?
                .segment;
            Some(names::hydro_fpha_constraint_name(
                &plant.name,
                segment,
                in_horizon(system, period as usize)?,
            ))
        }
        RowRef::HydroGenerationTurbiningCoupling { unit, period } => {
            let (plant, group, unit) = hydro_unit(model, system, unit as usize)?;
            Some(names::hydro_generation_turbining_coupling_constraint_name(
                plant,
                group,
                unit,
                in_horizon(system, period as usize)?,
            ))
        }
        RowRef::HydroProductivity { plant, period } => {
            let plant = hydro_plant(model, system, plant as usize)?;
            Some(names::hydro_productivity_constraint_name(
                &plant.name,
                in_horizon(system, period as usize)?,
            ))
        }
        RowRef::FutureCostCut { cut } => {
            let cut = system
                .future_cost_cuts
                .get(cut as usize)
                .filter(|cut| cut.is_active)?;
            Some(names::future_cost_cut_constraint_name(
                cut.stage_id,
                cut.cut_id,
            ))
        }
        RowRef::OperationalLimit {
            limit,
            period,
            side,
        } => {
            let limit = system.operational_limits.get(limit as usize)?;
            Some(names::operational_limit_constraint_name(
                &limit.plant_name,
                limit.variable,
                in_horizon(system, period as usize)?,
                side,
            ))
        }
        RowRef::Uc(row) => uc_row_name(model, system, row),
        RowRef::NetworkFlowCutsMarker => Some(names::network_flow_cuts_marker_name()),
        RowRef::UnitCommitmentMarker => Some(names::unit_commitment_marker_name()),
        RowRef::MaxSwallowing { plant, period } => {
            let plant = system.hydro_plants.get(plant as usize)?;
            Some(names::max_swallowing_constraint_name(
                &plant.name,
                in_horizon(system, period as usize)?,
            ))
        }
        RowRef::FlowCut {
            branch,
            period,
            side,
        } => {
            let branch = system.branches.get(branch as usize)?;
            Some(names::flow_cut_name(
                &branch.name,
                in_horizon(system, period as usize)?,
                side,
            ))
        }
    }
}

fn split(idx: usize, stride: usize) -> Option<(usize, usize)> {
    Some((idx.checked_div(stride)?, idx.checked_rem(stride)?))
}

fn in_horizon(system: &System, period: usize) -> Option<usize> {
    (period < system.horizon.periods).then_some(period)
}

fn thermal_unit<'a>(model: &Model, system: &'a System, entry: usize) -> Option<(&'a str, &'a str)> {
    let entry = model.indexing.thermal_unit_entries.get(entry)?;
    let plant = system.thermal_plants.get(entry.plant_idx)?;
    let unit = plant.units.get(entry.unit_idx)?;
    Some((&plant.name, &unit.name))
}

fn hydro_unit<'a>(
    model: &Model,
    system: &'a System,
    entry: usize,
) -> Option<(&'a str, &'a str, &'a str)> {
    let entry = model.indexing.hydro_unit_entries.get(entry)?;
    let plant = system.hydro_plants.get(entry.plant_idx)?;
    let group = plant.groups.get(entry.group_idx)?;
    let unit = group.units.get(entry.unit_idx)?;
    Some((&plant.name, &group.name, &unit.name))
}

fn hydro_plant<'a>(model: &Model, system: &'a System, entry: usize) -> Option<&'a HydroPlant> {
    let entry = model.indexing.hydro_plant_entries.get(entry)?;
    system.hydro_plants.get(entry.plant_idx)
}

fn interchange<'a>(
    model: &Model,
    system: &'a System,
    entry: usize,
) -> Option<(&'a str, &'a str, usize)> {
    let entry = model.indexing.interchange_entries.get(entry)?;
    let from = system.submarkets.get(entry.from_submarket_idx)?;
    let to = system.submarkets.get(entry.to_submarket_idx)?;
    Some((&from.name, &to.name, entry.period))
}

fn thermal_column(
    model: &Model,
    system: &System,
    idx: usize,
    name: fn(&str, &str, usize) -> String,
) -> Option<String> {
    let (entry, period) = split(idx, system.horizon.periods)?;
    let (plant, unit) = thermal_unit(model, system, entry)?;
    Some(name(plant, unit, period))
}

fn hydro_unit_column(
    model: &Model,
    system: &System,
    idx: usize,
    name: fn(&str, &str, &str, usize) -> String,
) -> Option<String> {
    let (entry, period) = split(idx, system.horizon.periods)?;
    let (plant, group, unit) = hydro_unit(model, system, entry)?;
    Some(name(plant, group, unit, period))
}

fn hydro_plant_column(
    model: &Model,
    system: &System,
    idx: usize,
    stride: usize,
    name: fn(&str, usize) -> String,
) -> Option<String> {
    let (entry, period) = split(idx, stride)?;
    let plant = hydro_plant(model, system, entry)?;
    Some(name(&plant.name, period))
}

fn uc_row_name(model: &Model, system: &System, row: UcRowRef) -> Option<String> {
    let label = names::uc_row_label(row.kind);
    let period = in_horizon(system, row.period())?;
    match row.kind {
        UcRowKind::ThermalInitialOnFix
        | UcRowKind::ThermalInitialOffFix
        | UcRowKind::ThermalMinUp
        | UcRowKind::ThermalMinDown
        | UcRowKind::ThermalTransition
        | UcRowKind::ThermalStartupShutdownExclusive
        | UcRowKind::ThermalRampLower
        | UcRowKind::ThermalRampUpper => {
            let (plant, unit) = thermal_unit(model, system, row.unit())?;
            Some(names::thermal_unit_constraint_name(
                label, plant, unit, period,
            ))
        }
        UcRowKind::HydroChannelingUpper | UcRowKind::HydroChannelingLower => {
            let (plant, group, unit) = hydro_unit(model, system, row.unit())?;
            Some(names::hydro_unit_constraint_name(
                label, plant, group, unit, period,
            ))
        }
    }
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::BTreeSet;

    use labdessem_core::entities::{
        HydroGroup, HydroPlant, MaxSwallowingBounds, PumpingPlant, RenewablePlant, ThermalPlant,
    };
    use labdessem_core::ids::{
        BusId, HydroGroupId, HydroPlantId, HydroUnitId, PumpingPlantId, RenewablePlantId,
        SubmarketId, ThermalPlantId, ThermalUnitId,
    };
    use labdessem_core::system::{
        FutureCostCut, InterchangeLimit, OperationalLimit, OperationalLimitTarget,
        OperationalLimitVariable, StudyHorizon, System,
    };
    use labdessem_core::test_support::{
        fpha_segments, minimal_branch, minimal_bus, minimal_hydro, minimal_submarket,
        minimal_system, minimal_thermal,
    };
    use labdessem_uc::{UcRowKind, UcRowRef};

    use super::{column_name, row_name};
    use crate::constraints::{ConstraintSense, LinearConstraint};
    use crate::variables::{Variable, VariableDomain};
    use crate::{BoundSide, Model, RowFamily, RowRef, SolveMode, VarFamily, VarRef};

    const PERIODS: usize = 3;
    const STAGE: usize = 4;

    fn thermal_plants() -> Vec<ThermalPlant> {
        let mut first = minimal_thermal(1, 1, 1, 50.0, 100.0);
        let mut second_unit = first.units[0].clone();
        second_unit.id = ThermalUnitId(102);
        second_unit.name = "UNIT-1-2".into();
        first.units.push(second_unit);
        first.units[0].min_up_time = 3;
        first.units[0].initial_condition.is_on = true;
        first.units[0].initial_condition.time_in_state = 1;
        first.units[1].min_down_time = 2;
        first.units[1].initial_condition.is_on = false;
        first.units[1].initial_condition.time_in_state = 0;
        vec![first, minimal_thermal(2, 2, 2, 80.0, 100.0)]
    }

    fn hydro_plants() -> Vec<HydroPlant> {
        let mut first = minimal_hydro(1, 1, 1, 1.0, 0.1, 10.0, PERIODS);
        let mut third_unit = first.groups[0].units[0].clone();
        third_unit.id = HydroUnitId(103);
        third_unit.name = "UNIT-1-3".into();
        let mut second_unit = first.groups[0].units[0].clone();
        second_unit.id = HydroUnitId(102);
        second_unit.name = "UNIT-1-2".into();
        first.groups[0].units.push(second_unit);
        first.groups.push(HydroGroup {
            id: HydroGroupId(102),
            name: "GROUP-1-2".into(),
            units: vec![third_unit],
        });
        first.fpha_segments = fpha_segments(1.0);

        let mut second = minimal_hydro(2, 2, 2, 1.5, 0.1, 5.0, PERIODS);
        second.fpha_segments = fpha_segments(1.5);
        let mut next_segment = second.fpha_segments[0].clone();
        next_segment.segment = 2;
        second.fpha_segments.push(next_segment);
        vec![first, second]
    }

    fn pumping_plants() -> Vec<PumpingPlant> {
        [(1, 2, 1), (2, 1, 2)]
            .into_iter()
            .map(|(id, downstream, upstream)| PumpingPlant {
                id: PumpingPlantId(id),
                name: format!("USIE-{id}"),
                submarket_id: SubmarketId(id),
                bus_id: BusId(id),
                downstream_hydro_id: HydroPlantId(downstream),
                upstream_hydro_id: HydroPlantId(upstream),
                min_pumping_hm3: 0.0,
                max_pumping_hm3: 5.0,
                specific_consumption_mw_per_m3s: 0.5,
            })
            .collect()
    }

    fn renewable_plants() -> Vec<RenewablePlant> {
        (1..=2)
            .map(|id| RenewablePlant {
                id: RenewablePlantId(id),
                name: format!("REN-{id}"),
                submarket_id: SubmarketId(id),
                bus_id: BusId(id),
                available_generation_mw: vec![5.0; PERIODS],
            })
            .collect()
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

    fn operational_limits() -> Vec<OperationalLimit> {
        let thermal_2 = OperationalLimitTarget::ThermalPlant(ThermalPlantId(2));
        let hydro_1 = OperationalLimitTarget::HydroPlant(HydroPlantId(1));
        let hydro_2 = OperationalLimitTarget::HydroPlant(HydroPlantId(2));
        let pumping_2 = OperationalLimitTarget::PumpingPlant(PumpingPlantId(2));
        let both = (Some(1.0), Some(9.0));
        vec![
            limit(
                thermal_2,
                "TERM-2",
                OperationalLimitVariable::Generation,
                (1, 2),
                both,
            ),
            limit(
                hydro_1,
                "HYDRO-1",
                OperationalLimitVariable::Volume,
                (2, 3),
                (None, Some(90.0)),
            ),
            limit(
                hydro_2,
                "HYDRO-2",
                OperationalLimitVariable::Spillage,
                (1, 1),
                (Some(0.5), None),
            ),
            limit(
                hydro_2,
                "HYDRO-2",
                OperationalLimitVariable::Defluence,
                (2, 3),
                both,
            ),
            limit(
                hydro_1,
                "HYDRO-1",
                OperationalLimitVariable::Diversion,
                (1, 1),
                (None, Some(2.0)),
            ),
            limit(
                pumping_2,
                "USIE-2",
                OperationalLimitVariable::Pumping,
                (1, 3),
                both,
            ),
        ]
    }

    fn cut(stage_id: usize, cut_id: u64, is_active: bool) -> FutureCostCut {
        FutureCostCut {
            stage_id,
            cut_id,
            slot_index: 0,
            iteration: 1,
            forward_pass_index: 0,
            intercept: 10.0,
            coefficients: vec![0.5, 0.25],
            is_active,
        }
    }

    fn system(fpha: bool) -> System {
        let horizon = StudyHorizon {
            periods: PERIODS,
            period_duration_hours: 1.0,
            original_periods: PERIODS,
            original_period_durations_hours: vec![1.0; PERIODS],
            internal_to_original_period: (1..=PERIODS).collect(),
            internal_subperiod_index: vec![1; PERIODS],
        };
        System {
            horizon,
            thermal_unit_commitment_enabled: true,
            hydro_unit_commitment_enabled: true,
            fpha_enabled: fpha,
            future_cost_enabled: true,
            future_cost_cuts: vec![
                cut(STAGE, 7, true),
                cut(STAGE, 3, true),
                cut(STAGE, 9, false),
            ],
            submarkets: vec![
                minimal_submarket(1, 100.0, PERIODS),
                minimal_submarket(2, 60.0, PERIODS),
            ],
            interchange_limits: vec![InterchangeLimit {
                from_submarket_id: SubmarketId(1),
                to_submarket_id: SubmarketId(2),
                max_flow_mw: 50.0,
                penalty_cost_per_mwh: 1.0,
            }],
            operational_limits: operational_limits(),
            buses: vec![
                minimal_bus(1, 1, 50.0, PERIODS),
                minimal_bus(2, 2, 30.0, PERIODS),
            ],
            branches: vec![
                minimal_branch(1, 1, 2, 0.01, 100.0),
                minimal_branch(2, 2, 1, 0.02, 80.0),
            ],
            thermal_plants: thermal_plants(),
            hydro_plants: hydro_plants(),
            pumping_plants: pumping_plants(),
            renewable_plants: renewable_plants(),
            ..minimal_system()
        }
    }

    fn slack() -> Variable {
        Variable {
            lower_bound: 0.0,
            upper_bound: None,
            domain: VariableDomain::Continuous,
            fixed_value: None,
        }
    }

    fn flow_cut(row: RowRef) -> LinearConstraint {
        LinearConstraint {
            row,
            terms: Vec::new(),
            sense: ConstraintSense::Equal,
            rhs: 0.0,
        }
    }

    /// What `labdessem-simulation` appends: an upper then a lower slack and row per (branch,
    /// period), and one slack per operational limit row in row order.
    fn append_flow_cuts_and_limit_slacks(model: &mut Model) {
        for (branch, period) in [(0_u32, 2_u32), (1, 0)] {
            for side in [BoundSide::Upper, BoundSide::Lower] {
                model.variables.network_flow_slack.push(slack());
                model
                    .constraints
                    .linear_constraints
                    .push(flow_cut(RowRef::FlowCut {
                        branch,
                        period,
                        side,
                    }));
            }
        }
        let limit_rows = model
            .constraints
            .linear_constraints
            .iter()
            .filter(|row| matches!(row.row, RowRef::OperationalLimit { .. }))
            .count();
        model
            .variables
            .operational_limit_slack
            .extend((0..limit_rows).map(|_| slack()));
    }

    fn with_every_row(system: &System, mode: SolveMode, swallowing: bool) -> Model {
        let mut model = Model::from_system(system, mode);
        if swallowing {
            let mut bounds = MaxSwallowingBounds::new(system.hydro_plants.len() * PERIODS);
            for plant in 0..system.hydro_plants.len() {
                for period in 0..PERIODS {
                    bounds.set(plant, period, 100.0);
                }
            }
            model
                .constraints
                .extend_with_max_swallowing(system, &model.indexing, &bounds)
                .expect("every plant and period has a bound");
        }
        append_flow_cuts_and_limit_slacks(&mut model);
        model
    }

    fn uc(kind: UcRowKind, unit: usize, period: usize) -> RowRef {
        RowRef::Uc(UcRowRef::new(kind, unit, period))
    }

    /// Literals copied from the names the builders stored before names were produced on demand, one
    /// per family (per side where a family has two), with entry and period past zero so a wrong
    /// decode shows.
    /// `HydroVolume` prints the 0-based period; every other family prints period + 1.
    #[test]
    fn every_family_has_a_pinned_name() {
        let with_fpha = system(true);
        let without_fpha = system(false);
        let mode = SolveMode::MixedIntegerLinearProgramming;
        let fpha_model = with_every_row(&with_fpha, mode, true);
        let plain_model = with_every_row(&without_fpha, mode, true);

        let columns = [
            (
                VarFamily::ThermalGeneration,
                4,
                "thermal_generation[p=TERM-1,u=UNIT-1-2,t=2]",
            ),
            (
                VarFamily::HydroGeneration,
                7,
                "hydro_generation[p=HYDRO-1,g=GROUP-1-2,u=UNIT-1-3,t=2]",
            ),
            (
                VarFamily::HydroTurbining,
                4,
                "hydro_turbining[p=HYDRO-1,g=GROUP-1-1,u=UNIT-1-2,t=2]",
            ),
            (
                VarFamily::HydroTurbining,
                10,
                "hydro_turbining[p=HYDRO-2,g=GROUP-2-1,u=UNIT-2-1,t=2]",
            ),
            (VarFamily::HydroSpillage, 4, "hydro_spillage[p=HYDRO-2,t=2]"),
            (
                VarFamily::HydroDiversion,
                5,
                "hydro_diversion[p=HYDRO-2,t=3]",
            ),
            (VarFamily::Pumping, 5, "pumping[p=USIE-2,t=3]"),
            (VarFamily::HydroVolume, 7, "hydro_volume[p=HYDRO-2,t=3]"),
            (VarFamily::FutureCost, 0, "future_cost"),
            (
                VarFamily::RenewableGeneration,
                5,
                "renewable_generation[p=REN-2,t=3]",
            ),
            (
                VarFamily::Interchange,
                3,
                "interchange[from=SBM-2,to=SBM-1,t=2]",
            ),
            (
                VarFamily::ThermalCommitment,
                7,
                "thermal_on[p=TERM-2,u=UNIT-2-1,t=2]",
            ),
            (
                VarFamily::ThermalStartup,
                4,
                "thermal_startup[p=TERM-1,u=UNIT-1-2,t=2]",
            ),
            (
                VarFamily::ThermalShutdown,
                8,
                "thermal_shutdown[p=TERM-2,u=UNIT-2-1,t=3]",
            ),
            (
                VarFamily::HydroCommitment,
                10,
                "hydro_on[p=HYDRO-2,g=GROUP-2-1,u=UNIT-2-1,t=2]",
            ),
            (
                VarFamily::NetworkFlowSlack,
                3,
                "flow_slack_lower[branch=BRANCH-2,t=1]",
            ),
            (
                VarFamily::OperationalLimitSlack,
                7,
                "operational_limit_slack_lower[p=HYDRO-2,var=DEFLU,t=2]",
            ),
            (
                VarFamily::OperationalLimitSlack,
                8,
                "operational_limit_slack_upper[p=HYDRO-2,var=DEFLU,t=2]",
            ),
        ];
        let rows = [
            (
                RowRef::DemandBalance {
                    submarket: 1,
                    period: 2,
                },
                "demand_balance[submarket=SBM-2,t=3]",
            ),
            (
                RowRef::HydroBalance {
                    plant: 1,
                    period: 1,
                },
                "hydro_balance[p=HYDRO-2,t=2]",
            ),
            (
                RowRef::InterchangeLimit { entry: 2 },
                "interchange_limit[from=SBM-1,to=SBM-2,t=2]",
            ),
            (
                RowRef::HydroTurbiningLimit {
                    unit: 2,
                    period: 1,
                    side: BoundSide::Lower,
                },
                "hydro_turbining_lower[p=HYDRO-1,g=GROUP-1-2,u=UNIT-1-3,t=2]",
            ),
            (
                RowRef::HydroTurbiningLimit {
                    unit: 3,
                    period: 2,
                    side: BoundSide::Upper,
                },
                "hydro_turbining_upper[p=HYDRO-2,g=GROUP-2-1,u=UNIT-2-1,t=3]",
            ),
            (
                RowRef::HydroSpillageNonnegative {
                    plant: 1,
                    period: 2,
                },
                "hydro_spillage_nonnegative[p=HYDRO-2,t=3]",
            ),
            (
                RowRef::HydroFpha {
                    plant: 1,
                    segment: 2,
                    period: 1,
                },
                "hydro_fpha[p=HYDRO-2,seg=2,t=2]",
            ),
            (
                RowRef::HydroGenerationTurbiningCoupling { unit: 3, period: 1 },
                "hydro_generation_turbining_coupling[p=HYDRO-2,g=GROUP-2-1,u=UNIT-2-1,t=2]",
            ),
            (
                RowRef::FutureCostCut { cut: 1 },
                "future_cost_cut[stage=4,cut=3]",
            ),
            (
                RowRef::OperationalLimit {
                    limit: 5,
                    period: 1,
                    side: BoundSide::Lower,
                },
                "operational_limit_lower[p=USIE-2,var=QBOM,t=2]",
            ),
            (
                RowRef::OperationalLimit {
                    limit: 3,
                    period: 2,
                    side: BoundSide::Upper,
                },
                "operational_limit_upper[p=HYDRO-2,var=DEFLU,t=3]",
            ),
            (
                RowRef::NetworkFlowCutsMarker,
                "__network_flow_cuts_marker__",
            ),
            (RowRef::UnitCommitmentMarker, "unit_commitment"),
            (
                RowRef::MaxSwallowing {
                    plant: 1,
                    period: 2,
                },
                "engmax[p=HYDRO-2,t=3]",
            ),
            (
                RowRef::FlowCut {
                    branch: 0,
                    period: 2,
                    side: BoundSide::Upper,
                },
                "flow_cut_upper[branch=BRANCH-1,t=3]",
            ),
            (
                RowRef::FlowCut {
                    branch: 1,
                    period: 0,
                    side: BoundSide::Lower,
                },
                "flow_cut_lower[branch=BRANCH-2,t=1]",
            ),
            (
                uc(UcRowKind::ThermalInitialOnFix, 0, 1),
                "thermal_initial_on_fix[p=TERM-1,u=UNIT-1-1,t=2]",
            ),
            (
                uc(UcRowKind::ThermalInitialOffFix, 1, 1),
                "thermal_initial_off_fix[p=TERM-1,u=UNIT-1-2,t=2]",
            ),
            (
                uc(UcRowKind::ThermalMinUp, 2, 1),
                "thermal_min_up[p=TERM-2,u=UNIT-2-1,t=2]",
            ),
            (
                uc(UcRowKind::ThermalMinDown, 1, 2),
                "thermal_min_down[p=TERM-1,u=UNIT-1-2,t=3]",
            ),
            (
                uc(UcRowKind::ThermalTransition, 2, 1),
                "thermal_transition[p=TERM-2,u=UNIT-2-1,t=2]",
            ),
            (
                uc(UcRowKind::ThermalStartupShutdownExclusive, 1, 2),
                "thermal_startup_shutdown_exclusive[p=TERM-1,u=UNIT-1-2,t=3]",
            ),
            (
                uc(UcRowKind::ThermalRampLower, 2, 1),
                "thermal_ramp_lower[p=TERM-2,u=UNIT-2-1,t=2]",
            ),
            (
                uc(UcRowKind::ThermalRampUpper, 1, 2),
                "thermal_ramp_upper[p=TERM-1,u=UNIT-1-2,t=3]",
            ),
            (
                uc(UcRowKind::HydroChannelingUpper, 3, 1),
                "channeling_hydro_upper[p=HYDRO-2,g=GROUP-2-1,u=UNIT-2-1,t=2]",
            ),
            (
                uc(UcRowKind::HydroChannelingLower, 2, 2),
                "channeling_hydro_lower[p=HYDRO-1,g=GROUP-1-2,u=UNIT-1-3,t=3]",
            ),
        ];
        let productivity = (
            RowRef::HydroProductivity {
                plant: 1,
                period: 1,
            },
            "hydro_productivity[p=HYDRO-2,t=2]",
        );

        let mut pinned = BTreeSet::new();
        for (family, idx, name) in columns {
            let var = VarRef::new(family, idx);
            assert_eq!(
                column_name(&fpha_model, &with_fpha, var).as_deref(),
                Some(name),
                "{var:?}"
            );
            assert!(pinned.insert(name), "{name} is pinned twice");
        }
        let check_row = |model: &Model, system: &System, row: RowRef, name: &str| {
            assert!(
                model
                    .constraints
                    .linear_constraints
                    .iter()
                    .any(|c| c.row == row),
                "{row:?} is not built"
            );
            assert_eq!(
                row_name(model, system, row).as_deref(),
                Some(name),
                "{row:?}"
            );
        };
        for (row, name) in rows {
            check_row(&fpha_model, &with_fpha, row, name);
            assert!(pinned.insert(name), "{name} is pinned twice");
        }
        let (row, name) = productivity;
        check_row(&plain_model, &without_fpha, row, name);
        assert!(pinned.insert(name), "{name} is pinned twice");

        let pinned_columns: BTreeSet<_> = columns.iter().map(|&(family, ..)| family).collect();
        assert_eq!(pinned_columns, BTreeSet::from(VarFamily::ALL));
        let pinned_rows: BTreeSet<_> = rows
            .iter()
            .map(|&(row, _)| row.family())
            .chain([productivity.0.family()])
            .collect();
        assert_eq!(pinned_rows, BTreeSet::from(RowFamily::ALL));
        let pinned_uc: BTreeSet<String> = rows
            .iter()
            .filter_map(|&(row, _)| match row {
                RowRef::Uc(uc) => Some(format!("{:?}", uc.kind)),
                _ => None,
            })
            .collect();
        assert_eq!(pinned_uc.len(), 10, "{pinned_uc:?}");
        let pinned_variants: BTreeSet<String> = rows
            .iter()
            .map(|&(row, _)| format!("{row:?}"))
            .chain([format!("{:?}", productivity.0)])
            .map(|debug| debug.split([' ', '(']).next().unwrap().to_string())
            .collect();
        assert_eq!(pinned_variants.len(), 15, "{pinned_variants:?}");
    }

    #[test]
    fn lazy_names_out_of_range_is_none() {
        let system = system(true);
        for mode in [
            SolveMode::LinearProgramming,
            SolveMode::MixedIntegerLinearProgramming,
        ] {
            let model = Model::from_system(&system, mode);
            for family in VarFamily::ALL {
                let len = model.variables.family(family).len();
                assert_eq!(
                    column_name(&model, &system, VarRef::new(family, len)),
                    None,
                    "{mode:?} {family:?}"
                );
            }
        }
        let mut model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
        let missing_submarket = RowRef::DemandBalance {
            submarket: system.submarkets.len() as u32,
            period: 0,
        };
        assert_eq!(row_name(&model, &system, missing_submarket), None);
        let past_horizon = RowRef::DemandBalance {
            submarket: 0,
            period: PERIODS as u32,
        };
        assert_eq!(row_name(&model, &system, past_horizon), None);
        let missing_segment = RowRef::HydroFpha {
            plant: 0,
            segment: 99,
            period: 0,
        };
        assert_eq!(row_name(&model, &system, missing_segment), None);

        model.variables.network_flow_slack.push(slack());
        let no_row = VarRef::new(VarFamily::NetworkFlowSlack, 0);
        assert_eq!(column_name(&model, &system, no_row), None);
    }

    #[test]
    fn lazy_names_future_cost_cut_rows_point_at_the_cut_by_position() {
        let mut system = system(true);
        system.future_cost_cuts = vec![
            cut(STAGE, 7, true),
            cut(STAGE, 3, true),
            cut(STAGE, 9, false),
            cut(STAGE, u64::from(u32::MAX) + 6, true),
            cut(STAGE + 1, 7, true),
        ];
        let model = Model::from_system(&system, SolveMode::LinearProgramming);
        let built: Vec<RowRef> = model
            .constraints
            .linear_constraints
            .iter()
            .map(|constraint| constraint.row)
            .filter(|row| matches!(row, RowRef::FutureCostCut { .. }))
            .collect();
        let at = |cut| RowRef::FutureCostCut { cut };
        assert_eq!(built, [at(0), at(1), at(3), at(4)]);

        let named = |cut| row_name(&model, &system, at(cut));
        assert_eq!(
            named(0).as_deref(),
            Some("future_cost_cut[stage=4,cut=7]"),
            "a position is not an id"
        );
        assert_eq!(named(1).as_deref(), Some("future_cost_cut[stage=4,cut=3]"));
        assert_eq!(
            named(3).as_deref(),
            Some("future_cost_cut[stage=4,cut=4294967301]"),
            "an id above u32::MAX keeps its high bits"
        );
        assert_eq!(
            named(4).as_deref(),
            Some("future_cost_cut[stage=5,cut=7]"),
            "the same id in another stage is another row"
        );
        assert_eq!(named(2), None, "an inactive cut has no row");
        assert_eq!(named(5), None, "no cut at this position");
    }
}
