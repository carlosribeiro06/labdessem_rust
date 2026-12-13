//! Thermal unit constraints.
//!
//! Includes generation limits, commitment transitions, ramps, and min up/down times.

// Rationale: expect() calls are for validated trajectory configurations
#![allow(clippy::expect_used)]

use labdessem_core::system::System;
use labdessem_uc::thermal::{
    ThermalUnitExclusiveInfo, ThermalUnitMinUpDownInfo, ThermalUnitTrajectoryInfo,
    ThermalUnitTransitionInfo, build_initial_state_fixing_constraints,
    build_min_down_time_constraints, build_min_up_time_constraints,
    build_startup_shutdown_exclusive_constraints, build_thermal_transition_constraints,
    build_trajectory_bounds_constraints,
};

use crate::indexing::Indexing;
use crate::variables::Variables;

use super::{LinearConstraint, uc_constraint_to_linear};

/// Build thermal ramp and trajectory constraints.
pub fn build_thermal_ramp_constraints(
    system: &System,
    indexing: &Indexing,
    variables: &Variables,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;
    let mut constraints = Vec::new();

    if variables.thermal_commitment.is_empty() {
        return constraints;
    }

    // Build transition constraints
    let transition_infos = build_transition_infos(system, indexing);
    let uc_transition = build_thermal_transition_constraints(&transition_infos, horizon);
    constraints.extend(uc_transition.into_iter().map(uc_constraint_to_linear));

    // Build exclusive constraints
    if !variables.thermal_startup.is_empty() && !variables.thermal_shutdown.is_empty() {
        let exclusive_infos = build_exclusive_infos(system, indexing);
        let uc_exclusive = build_startup_shutdown_exclusive_constraints(&exclusive_infos, horizon);
        constraints.extend(uc_exclusive.into_iter().map(uc_constraint_to_linear));
    }

    // Build trajectory bounds constraints
    if !variables.thermal_generation.is_empty() {
        let trajectory_data = build_trajectory_data(system, indexing);
        let trajectory_infos = build_trajectory_infos(system, indexing, &trajectory_data);
        let uc_trajectory = build_trajectory_bounds_constraints(&trajectory_infos, horizon);
        constraints.extend(uc_trajectory.into_iter().map(uc_constraint_to_linear));
    }

    constraints
}

/// Build thermal minimum up/down time constraints.
pub fn build_thermal_min_up_down_constraints(
    system: &System,
    indexing: &Indexing,
    variables: &Variables,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;
    let mut constraints = Vec::new();

    if variables.thermal_commitment.is_empty() {
        return constraints;
    }

    // Build initial state fixing constraints
    let min_up_down_infos = build_min_up_down_infos(system, indexing);
    let uc_initial = build_initial_state_fixing_constraints(&min_up_down_infos, horizon);
    constraints.extend(uc_initial.into_iter().map(uc_constraint_to_linear));

    // Build min up time constraints
    let uc_min_up = build_min_up_time_constraints(&min_up_down_infos, horizon);
    constraints.extend(uc_min_up.into_iter().map(uc_constraint_to_linear));

    // Build min down time constraints
    let uc_min_down = build_min_down_time_constraints(&min_up_down_infos, horizon);
    constraints.extend(uc_min_down.into_iter().map(uc_constraint_to_linear));

    constraints
}

fn build_transition_infos<'a>(
    system: &'a System,
    indexing: &Indexing,
) -> Vec<ThermalUnitTransitionInfo<'a>> {
    indexing
        .thermal_unit_entries
        .iter()
        .map(|entry| {
            let plant = &system.thermal_plants[entry.plant_idx];
            let unit = &plant.units[entry.unit_idx];
            ThermalUnitTransitionInfo {
                plant_name: &plant.name,
                unit_name: &unit.name,
                initial_is_on: unit.initial_condition.is_on,
            }
        })
        .collect()
}

fn build_exclusive_infos<'a>(
    system: &'a System,
    indexing: &Indexing,
) -> Vec<ThermalUnitExclusiveInfo<'a>> {
    indexing
        .thermal_unit_entries
        .iter()
        .map(|entry| {
            let plant = &system.thermal_plants[entry.plant_idx];
            let unit = &plant.units[entry.unit_idx];
            ThermalUnitExclusiveInfo {
                plant_name: &plant.name,
                unit_name: &unit.name,
            }
        })
        .collect()
}

struct TrajectoryData {
    initial_startup_remaining: Option<Vec<f64>>,
    initial_shutdown_remaining: Option<Vec<f64>>,
}

fn build_trajectory_data(system: &System, indexing: &Indexing) -> Vec<TrajectoryData> {
    indexing
        .thermal_unit_entries
        .iter()
        .map(|entry| {
            let plant = &system.thermal_plants[entry.plant_idx];
            let unit = &plant.units[entry.unit_idx];

            let initial_startup_remaining = if unit.initial_condition.is_ramping_up {
                Some(
                    unit.initial_startup_remaining_trajectory()
                        .expect("validated thermal startup trajectory"),
                )
            } else {
                None
            };
            let initial_shutdown_remaining = if unit.initial_condition.is_ramping_down {
                Some(
                    unit.initial_shutdown_remaining_trajectory()
                        .expect("validated thermal shutdown trajectory"),
                )
            } else {
                None
            };

            TrajectoryData {
                initial_startup_remaining,
                initial_shutdown_remaining,
            }
        })
        .collect()
}

fn build_trajectory_infos<'a>(
    system: &'a System,
    indexing: &Indexing,
    trajectory_data: &'a [TrajectoryData],
) -> Vec<ThermalUnitTrajectoryInfo<'a>> {
    indexing
        .thermal_unit_entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let plant = &system.thermal_plants[entry.plant_idx];
            let unit = &plant.units[entry.unit_idx];
            let data = &trajectory_data[i];

            ThermalUnitTrajectoryInfo {
                plant_name: &plant.name,
                unit_name: &unit.name,
                min_generation_mw: unit.min_generation_mw,
                max_generation_mw: unit.max_generation_mw,
                startup_trajectory_mw: &unit.startup_trajectory_mw,
                shutdown_trajectory_mw: &unit.shutdown_trajectory_mw,
                initial_startup_remaining: data.initial_startup_remaining.as_deref(),
                initial_shutdown_remaining: data.initial_shutdown_remaining.as_deref(),
            }
        })
        .collect()
}

fn build_min_up_down_infos<'a>(
    system: &'a System,
    indexing: &Indexing,
) -> Vec<ThermalUnitMinUpDownInfo<'a>> {
    indexing
        .thermal_unit_entries
        .iter()
        .map(|entry| {
            let plant = &system.thermal_plants[entry.plant_idx];
            let unit = &plant.units[entry.unit_idx];

            ThermalUnitMinUpDownInfo {
                plant_name: &plant.name,
                unit_name: &unit.name,
                min_up_time: unit.min_up_time,
                min_down_time: unit.min_down_time,
                initial_is_on: unit.initial_condition.is_on,
                initial_time_in_state: unit.initial_condition.time_in_state,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use labdessem_core::entities::{HydroUnit, ThermalInitialCondition, ThermalPlant};
    use labdessem_core::ids::{HydroUnitId, ThermalUnitId};
    use labdessem_core::system::{StudyHorizon, System};
    use labdessem_core::test_support::{
        minimal_bus, minimal_hydro, minimal_submarket, minimal_system, minimal_thermal,
    };

    use super::{build_thermal_min_up_down_constraints, build_thermal_ramp_constraints};
    use crate::constraints::{LinearConstraint, build_hydro_commitment_channeling_constraints};
    use crate::{Model, RowRef, SolveMode};
    use labdessem_uc::UcRowKind;

    const PERIODS: usize = 4;

    fn thermal_plants() -> Vec<ThermalPlant> {
        let mut plant_one = minimal_thermal(1, 1, 1, 50.0, 100.0);
        let mut second = plant_one.units[0].clone();
        second.id = ThermalUnitId(102);
        second.name = "UNIT-1-2".into();
        plant_one.units.push(second);

        let first = &mut plant_one.units[0];
        first.min_generation_mw = 20.0;
        first.startup_trajectory_mw = vec![20.0, 40.0];
        first.shutdown_trajectory_mw = vec![40.0, 20.0];
        first.min_up_time = 3;
        first.min_down_time = 2;
        first.initial_condition = ThermalInitialCondition {
            is_on: true,
            generation_mw: 20.0,
            time_in_state: 1,
            time_in_ramp: 1,
            is_ramping_up: true,
            is_ramping_down: false,
        };

        let second = &mut plant_one.units[1];
        second.min_generation_mw = 10.0;
        second.max_generation_mw = 60.0;
        second.startup_trajectory_mw = vec![10.0, 30.0, 50.0];
        second.min_up_time = 2;
        second.min_down_time = 3;
        second.initial_condition = ThermalInitialCondition {
            is_on: false,
            generation_mw: 0.0,
            time_in_state: 1,
            time_in_ramp: 0,
            is_ramping_up: false,
            is_ramping_down: false,
        };

        let mut plant_two = minimal_thermal(2, 1, 1, 70.0, 45.0);
        let only = &mut plant_two.units[0];
        only.min_generation_mw = 5.0;
        only.shutdown_trajectory_mw = vec![25.0, 10.0];
        only.min_up_time = 1;
        only.min_down_time = 1;
        only.initial_condition = ThermalInitialCondition {
            is_on: true,
            generation_mw: 25.0,
            time_in_state: 24,
            time_in_ramp: 1,
            is_ramping_up: false,
            is_ramping_down: true,
        };

        vec![plant_one, plant_two]
    }

    fn uc_system() -> System {
        let mut hydro_one = minimal_hydro(1, 1, 1, 1.0, 0.1, 10.0, PERIODS);
        let mut second: HydroUnit = hydro_one.groups[0].units[0].clone();
        second.id = HydroUnitId(102);
        second.name = "UNIT-1-2".into();
        second.min_generation_mw = 8.0;
        second.max_generation_mw = 70.0;
        hydro_one.groups[0].units.push(second);
        hydro_one.groups[0].units[0].min_generation_mw = 5.0;
        hydro_one.groups[0].units[0].max_generation_mw = 50.0;

        let mut hydro_two = minimal_hydro(2, 1, 1, 1.0, 0.1, 10.0, PERIODS);
        hydro_two.groups[0].units[0].min_generation_mw = 3.0;
        hydro_two.groups[0].units[0].max_generation_mw = 30.0;

        System {
            horizon: StudyHorizon {
                periods: PERIODS,
                period_duration_hours: 1.0,
                original_periods: PERIODS,
                original_period_durations_hours: vec![1.0; PERIODS],
                internal_to_original_period: (1..=PERIODS).collect(),
                internal_subperiod_index: vec![1; PERIODS],
            },
            thermal_unit_commitment_enabled: true,
            hydro_unit_commitment_enabled: true,
            submarkets: vec![minimal_submarket(1, 100.0, PERIODS)],
            buses: vec![minimal_bus(1, 1, 100.0, PERIODS)],
            thermal_plants: thermal_plants(),
            hydro_plants: vec![hydro_one, hydro_two],
            ..minimal_system()
        }
    }

    #[test]
    fn ramps_skip_trajectory_rows_without_generation_variables() {
        let system = uc_system();
        let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
        let mut variables = model.variables.clone();
        variables.thermal_generation.clear();

        let rows = build_thermal_ramp_constraints(&system, &model.indexing, &variables);

        assert_eq!(rows.len(), 3 * PERIODS * 2);
        assert!(rows.iter().all(|row| !matches!(
            row.row,
            RowRef::Uc(uc) if matches!(
                uc.kind,
                UcRowKind::ThermalRampLower | UcRowKind::ThermalRampUpper
            )
        )));
    }

    #[test]
    fn channeling_skips_rows_without_generation_variables() {
        let system = uc_system();
        let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
        let mut variables = model.variables.clone();
        variables.hydro_generation.clear();

        let rows =
            build_hydro_commitment_channeling_constraints(&system, &model.indexing, &variables);

        assert_eq!(rows, [] as [LinearConstraint; 0]);
    }

    #[test]
    fn builders_return_nothing_without_commitment_variables() {
        let system = uc_system();
        let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
        let mut variables = model.variables.clone();
        variables.thermal_commitment.clear();
        variables.hydro_commitment.clear();

        assert_eq!(
            build_thermal_ramp_constraints(&system, &model.indexing, &variables),
            [] as [LinearConstraint; 0]
        );
        assert_eq!(
            build_thermal_min_up_down_constraints(&system, &model.indexing, &variables),
            [] as [LinearConstraint; 0]
        );
        assert_eq!(
            build_hydro_commitment_channeling_constraints(&system, &model.indexing, &variables),
            [] as [LinearConstraint; 0]
        );
    }
}
