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
    use labdessem_core::entities::{HydroUnit, ThermalInitialCondition, ThermalPlant, ThermalUnit};
    use labdessem_core::ids::{HydroUnitId, ThermalUnitId};
    use labdessem_core::system::{StudyHorizon, System};
    use labdessem_core::test_support::{
        minimal_bus, minimal_hydro, minimal_submarket, minimal_system, minimal_thermal,
    };

    use super::{build_thermal_min_up_down_constraints, build_thermal_ramp_constraints};
    use crate::constraints::{
        ConstraintSense, LinearConstraint, build_hydro_commitment_channeling_constraints,
    };
    use crate::variables::{Variable, Variables};
    use crate::{Model, SolveMode};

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

    struct NamedRow {
        name: String,
        terms: Vec<(String, f64)>,
        sense: ConstraintSense,
        rhs: f64,
    }

    fn named(
        name: String,
        terms: Vec<(String, f64)>,
        sense: ConstraintSense,
        rhs: f64,
    ) -> NamedRow {
        NamedRow {
            name,
            terms,
            sense,
            rhs,
        }
    }

    fn name_of(vars: &[Variable], idx: usize) -> String {
        vars[idx].name.clone()
    }

    fn thermal_entries<'a>(
        system: &'a System,
        model: &Model,
    ) -> Vec<(&'a ThermalPlant, &'a ThermalUnit)> {
        model
            .indexing
            .thermal_unit_entries
            .iter()
            .map(|entry| {
                let plant = &system.thermal_plants[entry.plant_idx];
                (plant, &plant.units[entry.unit_idx])
            })
            .collect()
    }

    fn startup_terms_by_name(
        model: &Model,
        unit: &ThermalUnit,
        unit_idx: usize,
        period: usize,
    ) -> (Vec<(String, f64)>, Vec<(String, f64)>) {
        let horizon = PERIODS;
        let mut sum_terms = Vec::new();
        let mut weighted_terms = Vec::new();
        for (k, startup_level) in unit.startup_trajectory_mw.iter().enumerate() {
            if period >= k {
                let name = name_of(
                    &model.variables.thermal_startup,
                    unit_idx * horizon + (period - k),
                );
                sum_terms.push((name.clone(), 1.0));
                weighted_terms.push((name, *startup_level));
            }
        }
        (sum_terms, weighted_terms)
    }

    fn shutdown_terms_by_name(
        model: &Model,
        unit: &ThermalUnit,
        unit_idx: usize,
        period: usize,
    ) -> (Vec<(String, f64)>, Vec<(String, f64)>) {
        let horizon = PERIODS;
        let mut sum_terms = Vec::new();
        let mut weighted_terms = Vec::new();
        let shutdown_len = unit.shutdown_trajectory_mw.len();
        for k in 1..=shutdown_len {
            if period + k < horizon {
                let name = name_of(
                    &model.variables.thermal_shutdown,
                    unit_idx * horizon + (period + k),
                );
                sum_terms.push((name.clone(), 1.0));
                weighted_terms.push((name, unit.shutdown_trajectory_mw[shutdown_len - k]));
            }
        }
        (sum_terms, weighted_terms)
    }

    fn initial_effect(remaining: Option<&Vec<f64>>, period: usize) -> (f64, f64) {
        match remaining {
            Some(remaining) if period < remaining.len() => (1.0, remaining[period]),
            _ => (0.0, 0.0),
        }
    }

    fn ramps_by_name(system: &System, model: &Model) -> Vec<NamedRow> {
        let horizon = system.horizon.periods;
        let vars = &model.variables;
        let entries = thermal_entries(system, model);
        let mut rows = Vec::new();

        for (unit_idx, (plant, unit)) in entries.iter().enumerate() {
            let initial_status = if unit.initial_condition.is_on {
                1.0
            } else {
                0.0
            };
            for period in 0..horizon {
                let var_idx = unit_idx * horizon + period;
                let mut terms = vec![
                    (name_of(&vars.thermal_commitment, var_idx), 1.0),
                    (name_of(&vars.thermal_startup, var_idx), -1.0),
                    (name_of(&vars.thermal_shutdown, var_idx), 1.0),
                ];
                let rhs = if period == 0 {
                    initial_status
                } else {
                    terms.push((
                        name_of(&vars.thermal_commitment, unit_idx * horizon + period - 1),
                        -1.0,
                    ));
                    0.0
                };
                rows.push(named(
                    format!(
                        "thermal_transition[p={},u={},t={}]",
                        plant.name,
                        unit.name,
                        period + 1
                    ),
                    terms,
                    ConstraintSense::Equal,
                    rhs,
                ));
            }
        }

        for (unit_idx, (plant, unit)) in entries.iter().enumerate() {
            for period in 0..horizon {
                let var_idx = unit_idx * horizon + period;
                rows.push(named(
                    format!(
                        "thermal_startup_shutdown_exclusive[p={},u={},t={}]",
                        plant.name,
                        unit.name,
                        period + 1
                    ),
                    vec![
                        (name_of(&vars.thermal_startup, var_idx), 1.0),
                        (name_of(&vars.thermal_shutdown, var_idx), 1.0),
                    ],
                    ConstraintSense::LessOrEqual,
                    1.0,
                ));
            }
        }

        for (unit_idx, (plant, unit)) in entries.iter().enumerate() {
            let initial_startup_remaining = unit.initial_condition.is_ramping_up.then(|| {
                unit.initial_startup_remaining_trajectory()
                    .expect("startup")
            });
            let initial_shutdown_remaining = unit.initial_condition.is_ramping_down.then(|| {
                unit.initial_shutdown_remaining_trajectory()
                    .expect("shutdown")
            });
            for period in 0..horizon {
                let var_idx = unit_idx * horizon + period;
                let gen_name = name_of(&vars.thermal_generation, var_idx);
                let on_name = name_of(&vars.thermal_commitment, var_idx);
                let (startup_sum, startup_weighted) =
                    startup_terms_by_name(model, unit, unit_idx, period);
                let (shutdown_sum, shutdown_weighted) =
                    shutdown_terms_by_name(model, unit, unit_idx, period);
                let (startup_active, startup_generation) =
                    initial_effect(initial_startup_remaining.as_ref(), period);
                let (shutdown_active, shutdown_generation) =
                    initial_effect(initial_shutdown_remaining.as_ref(), period);

                for (bound, label, sense) in [
                    (
                        unit.min_generation_mw,
                        "thermal_ramp_lower",
                        ConstraintSense::GreaterOrEqual,
                    ),
                    (
                        unit.max_generation_mw,
                        "thermal_ramp_upper",
                        ConstraintSense::LessOrEqual,
                    ),
                ] {
                    let mut terms = vec![(gen_name.clone(), 1.0), (on_name.clone(), -bound)];
                    for (name, _) in &startup_sum {
                        terms.push((name.clone(), bound));
                    }
                    for (name, _) in &shutdown_sum {
                        terms.push((name.clone(), bound));
                    }
                    for (name, coefficient) in &startup_weighted {
                        terms.push((name.clone(), -coefficient));
                    }
                    for (name, coefficient) in &shutdown_weighted {
                        terms.push((name.clone(), -coefficient));
                    }
                    let rhs = -bound * (startup_active + shutdown_active)
                        + startup_generation
                        + shutdown_generation;
                    rows.push(named(
                        format!("{label}[p={},u={},t={}]", plant.name, unit.name, period + 1),
                        terms,
                        sense,
                        rhs,
                    ));
                }
            }
        }

        rows
    }

    fn min_up_down_by_name(system: &System, model: &Model) -> Vec<NamedRow> {
        let horizon = system.horizon.periods;
        let on = &model.variables.thermal_commitment;
        let entries = thermal_entries(system, model);
        let mut rows = Vec::new();

        for (unit_idx, (plant, unit)) in entries.iter().enumerate() {
            let remaining_on = if unit.initial_condition.is_on {
                unit.min_up_time
                    .saturating_sub(unit.initial_condition.time_in_state)
            } else {
                0
            };
            let remaining_off = if unit.initial_condition.is_on {
                0
            } else {
                unit.min_down_time
                    .saturating_sub(unit.initial_condition.time_in_state)
            };
            for period in 0..remaining_on.min(horizon) {
                rows.push(named(
                    format!(
                        "thermal_initial_on_fix[p={},u={},t={}]",
                        plant.name,
                        unit.name,
                        period + 1
                    ),
                    vec![(name_of(on, unit_idx * horizon + period), 1.0)],
                    ConstraintSense::Equal,
                    1.0,
                ));
            }
            for period in 0..remaining_off.min(horizon) {
                rows.push(named(
                    format!(
                        "thermal_initial_off_fix[p={},u={},t={}]",
                        plant.name,
                        unit.name,
                        period + 1
                    ),
                    vec![(name_of(on, unit_idx * horizon + period), 1.0)],
                    ConstraintSense::Equal,
                    0.0,
                ));
            }
        }

        for (unit_idx, (plant, unit)) in entries.iter().enumerate() {
            let initial_status = if unit.initial_condition.is_on {
                1.0
            } else {
                0.0
            };
            for period in 0..horizon {
                let window = unit.min_up_time.min(horizon - period);
                let mut terms: Vec<(String, f64)> = (period..(period + window))
                    .map(|ts| (name_of(on, unit_idx * horizon + ts), 1.0))
                    .collect();
                terms.push((name_of(on, unit_idx * horizon + period), -(window as f64)));
                let rhs = if period == 0 {
                    -(window as f64) * initial_status
                } else {
                    terms.push((name_of(on, unit_idx * horizon + period - 1), window as f64));
                    0.0
                };
                rows.push(named(
                    format!(
                        "thermal_min_up[p={},u={},t={}]",
                        plant.name,
                        unit.name,
                        period + 1
                    ),
                    terms,
                    ConstraintSense::GreaterOrEqual,
                    rhs,
                ));
            }
        }

        for (unit_idx, (plant, unit)) in entries.iter().enumerate() {
            let initial_status = if unit.initial_condition.is_on {
                1.0
            } else {
                0.0
            };
            for period in 0..horizon {
                let window = unit.min_down_time.min(horizon - period);
                let mut terms: Vec<(String, f64)> = (period..(period + window))
                    .map(|ts| (name_of(on, unit_idx * horizon + ts), 1.0))
                    .collect();
                terms.push((name_of(on, unit_idx * horizon + period), -(window as f64)));
                let rhs = if period == 0 {
                    (window as f64) * (1.0 - initial_status)
                } else {
                    terms.push((name_of(on, unit_idx * horizon + period - 1), window as f64));
                    window as f64
                };
                rows.push(named(
                    format!(
                        "thermal_min_down[p={},u={},t={}]",
                        plant.name,
                        unit.name,
                        period + 1
                    ),
                    terms,
                    ConstraintSense::LessOrEqual,
                    rhs,
                ));
            }
        }

        rows
    }

    fn channeling_by_name(system: &System, model: &Model) -> Vec<NamedRow> {
        let horizon = system.horizon.periods;
        let vars = &model.variables;
        let mut rows = Vec::new();

        for (unit_idx, entry) in model.indexing.hydro_unit_entries.iter().enumerate() {
            let plant = &system.hydro_plants[entry.plant_idx];
            let group = &plant.groups[entry.group_idx];
            let unit = &group.units[entry.unit_idx];
            for period in 0..horizon {
                let var_idx = unit_idx * horizon + period;
                let gen_name = name_of(&vars.hydro_generation, var_idx);
                let on_name = name_of(&vars.hydro_commitment, var_idx);
                rows.push(named(
                    format!(
                        "channeling_hydro_upper[p={},g={},u={},t={}]",
                        plant.name,
                        group.name,
                        unit.name,
                        period + 1
                    ),
                    vec![
                        (gen_name.clone(), 1.0),
                        (on_name.clone(), -unit.max_generation_mw),
                    ],
                    ConstraintSense::LessOrEqual,
                    0.0,
                ));
                rows.push(named(
                    format!(
                        "channeling_hydro_lower[p={},g={},u={},t={}]",
                        plant.name,
                        group.name,
                        unit.name,
                        period + 1
                    ),
                    vec![(gen_name, 1.0), (on_name, -unit.min_generation_mw)],
                    ConstraintSense::GreaterOrEqual,
                    0.0,
                ));
            }
        }

        rows
    }

    fn assert_same_rows(
        label: &str,
        variables: &Variables,
        expected: &[NamedRow],
        actual: &[&LinearConstraint],
    ) {
        assert_eq!(actual.len(), expected.len(), "{label}: row count");
        for (want, got) in expected.iter().zip(actual) {
            assert_eq!(got.name, want.name, "{label}: row name");
            assert_eq!(got.sense, want.sense, "{}: sense", want.name);
            assert_eq!(got.rhs.to_bits(), want.rhs.to_bits(), "{}: rhs", want.name);
            assert_eq!(got.terms.len(), want.terms.len(), "{}: terms", want.name);
            for (k, ((want_name, want_coefficient), got_term)) in
                want.terms.iter().zip(&got.terms).enumerate()
            {
                let got_name = variables
                    .get(got_term.var)
                    .map(|variable| variable.name.as_str());
                assert_eq!(
                    got_name,
                    Some(want_name.as_str()),
                    "{}: term {k} variable",
                    want.name
                );
                assert_eq!(
                    got_term.coefficient.to_bits(),
                    want_coefficient.to_bits(),
                    "{}: term {k} coefficient",
                    want.name
                );
            }
        }
    }

    #[test]
    fn uc_bridge_matches_named_terms() {
        let system = uc_system();
        let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);

        let ramps = ramps_by_name(&system, &model);
        let min_up_down = min_up_down_by_name(&system, &model);
        let channeling = channeling_by_name(&system, &model);

        assert_eq!(ramps.len(), 3 * PERIODS * 4);
        assert_eq!(min_up_down.len(), 3 * PERIODS * 2 + 4);
        assert_eq!(channeling.len(), 3 * PERIODS * 2);

        let variables = &model.variables;
        assert_same_rows(
            "ramps",
            variables,
            &ramps,
            &model.constraints.thermal_ramps(),
        );
        assert_same_rows(
            "min up/down",
            variables,
            &min_up_down,
            &model.constraints.thermal_min_up_down(),
        );
        assert_same_rows(
            "channeling",
            variables,
            &channeling,
            &model.constraints.channeling(),
        );
    }

    #[test]
    fn ramps_skip_trajectory_rows_without_generation_variables() {
        let system = uc_system();
        let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
        let mut variables = model.variables.clone();
        variables.thermal_generation.clear();

        let rows = build_thermal_ramp_constraints(&system, &model.indexing, &variables);

        assert_eq!(rows.len(), 3 * PERIODS * 2);
        assert!(
            rows.iter()
                .all(|row| !row.name.starts_with("thermal_ramp_"))
        );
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
