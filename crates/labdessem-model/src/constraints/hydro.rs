//! Hydro plant constraints.
//!
//! Includes hydraulic balance, turbining limits, spillage, FPHA cuts,
//! productivity coupling, and commitment channeling.

use labdessem_core::entities::MaxSwallowingBounds;
use labdessem_core::system::System;

use crate::ModelError;
use crate::indexing::Indexing;
use crate::layout::{VarFamily, VarRef};
use crate::names;
use crate::row_layout::{BoundSide, RowRef};
use crate::variables::Variables;

use super::{ConstraintSense, LinearConstraint, display_period, term, uc_constraint_to_linear};

/// Build hydraulic balance constraints for all hydro plants.
pub fn build_hydro_balance_constraints(
    system: &System,
    indexing: &Indexing,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;

    indexing
        .hydro_plant_entries
        .iter()
        .enumerate()
        .flat_map(|(plant_entry_idx, plant_entry)| {
            let plant = &system.hydro_plants[plant_entry.plant_idx];

            (0..horizon).map(move |period| {
                let mut terms = Vec::new();

                let volume_offset = plant_entry_idx * (horizon + 1);
                let previous_volume = VarRef::new(VarFamily::HydroVolume, volume_offset + period);
                let current_volume =
                    VarRef::new(VarFamily::HydroVolume, volume_offset + period + 1);
                terms.push(term(current_volume, 1.0));
                terms.push(term(previous_volume, -1.0));

                for (unit_entry_idx, unit_entry) in indexing.hydro_unit_entries.iter().enumerate() {
                    if unit_entry.plant_idx == plant_entry.plant_idx {
                        let turbining = VarRef::new(
                            VarFamily::HydroTurbining,
                            unit_entry_idx * horizon + period,
                        );
                        terms.push(term(turbining, 1.0));
                    }
                }

                let spillage =
                    VarRef::new(VarFamily::HydroSpillage, plant_entry_idx * horizon + period);
                terms.push(term(spillage, 1.0));

                let diversion = VarRef::new(
                    VarFamily::HydroDiversion,
                    plant_entry_idx * horizon + period,
                );
                terms.push(term(diversion, 1.0));

                for upstream_id in &plant.upstream_plant_ids {
                    if let Some(upstream_entry_idx) = indexing
                        .hydro_plant_entries
                        .iter()
                        .position(|entry| system.hydro_plants[entry.plant_idx].id == *upstream_id)
                    {
                        for (unit_entry_idx, unit_entry) in
                            indexing.hydro_unit_entries.iter().enumerate()
                        {
                            if unit_entry.plant_idx
                                == indexing.hydro_plant_entries[upstream_entry_idx].plant_idx
                            {
                                let upstream_turbining = VarRef::new(
                                    VarFamily::HydroTurbining,
                                    unit_entry_idx * horizon + period,
                                );
                                terms.push(term(upstream_turbining, -1.0));
                            }
                        }

                        let upstream_spillage = VarRef::new(
                            VarFamily::HydroSpillage,
                            upstream_entry_idx * horizon + period,
                        );
                        terms.push(term(upstream_spillage, -1.0));
                    }
                }

                for upstream_id in &plant.diversion_upstream_plant_ids {
                    if let Some(upstream_entry_idx) = indexing
                        .hydro_plant_entries
                        .iter()
                        .position(|entry| system.hydro_plants[entry.plant_idx].id == *upstream_id)
                    {
                        let upstream_diversion = VarRef::new(
                            VarFamily::HydroDiversion,
                            upstream_entry_idx * horizon + period,
                        );
                        terms.push(term(upstream_diversion, -1.0));
                    }
                }

                for (pumping_entry_idx, pumping_entry) in
                    indexing.pumping_plant_entries.iter().enumerate()
                {
                    let pumping_plant = &system.pumping_plants[pumping_entry.plant_idx];
                    let pumping_variable =
                        VarRef::new(VarFamily::Pumping, pumping_entry_idx * horizon + period);

                    if pumping_plant.downstream_hydro_id == plant.id {
                        terms.push(term(pumping_variable, 1.0));
                    }
                    if pumping_plant.upstream_hydro_id == plant.id {
                        terms.push(term(pumping_variable, -1.0));
                    }
                }

                LinearConstraint {
                    row: RowRef::HydroBalance {
                        plant: plant_entry_idx as u32,
                        period: period as u32,
                    },
                    name: format!(
                        "hydro_balance[p={},t={}]",
                        plant.name,
                        display_period(period)
                    ),
                    terms,
                    sense: ConstraintSense::Equal,
                    rhs: plant.natural_inflow_hm3[period] - plant.water_withdrawal_hm3[period],
                }
            })
        })
        .collect()
}

/// Build turbining limit constraints for hydro units.
pub fn build_hydro_turbining_limit_constraints(
    system: &System,
    indexing: &Indexing,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;
    let mut constraints = Vec::new();

    for (entry_idx, entry) in indexing.hydro_unit_entries.iter().enumerate() {
        let plant = &system.hydro_plants[entry.plant_idx];
        let group = &plant.groups[entry.group_idx];
        let unit = &group.units[entry.unit_idx];

        for period in 0..horizon {
            let turbining = VarRef::new(VarFamily::HydroTurbining, entry_idx * horizon + period);

            constraints.push(LinearConstraint {
                row: RowRef::HydroTurbiningLimit {
                    unit: entry_idx as u32,
                    period: period as u32,
                    side: BoundSide::Upper,
                },
                name: format!(
                    "hydro_turbining_upper[p={},g={},u={},t={}]",
                    plant.name,
                    group.name,
                    unit.name,
                    display_period(period)
                ),
                terms: vec![term(turbining, 1.0)],
                sense: ConstraintSense::LessOrEqual,
                rhs: unit.max_turbining_hm3,
            });

            constraints.push(LinearConstraint {
                row: RowRef::HydroTurbiningLimit {
                    unit: entry_idx as u32,
                    period: period as u32,
                    side: BoundSide::Lower,
                },
                name: format!(
                    "hydro_turbining_lower[p={},g={},u={},t={}]",
                    plant.name,
                    group.name,
                    unit.name,
                    display_period(period)
                ),
                terms: vec![term(turbining, 1.0)],
                sense: ConstraintSense::GreaterOrEqual,
                rhs: 0.0,
            });
        }
    }

    constraints
}

/// Build spillage non-negativity constraints.
pub fn build_hydro_spillage_nonnegativity_constraints(
    indexing: &Indexing,
    system: &System,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;

    indexing
        .hydro_plant_entries
        .iter()
        .enumerate()
        .flat_map(|(entry_idx, entry)| {
            let plant = &system.hydro_plants[entry.plant_idx];
            (0..horizon).map(move |period| LinearConstraint {
                row: RowRef::HydroSpillageNonnegative {
                    plant: entry_idx as u32,
                    period: period as u32,
                },
                name: format!(
                    "hydro_spillage_nonnegative[p={},t={}]",
                    plant.name,
                    display_period(period)
                ),
                terms: vec![term(
                    VarRef::new(VarFamily::HydroSpillage, entry_idx * horizon + period),
                    1.0,
                )],
                sense: ConstraintSense::GreaterOrEqual,
                rhs: 0.0,
            })
        })
        .collect()
}

/// Build FPHA (piecewise linear) generation constraints.
///
/// One `<=` row per plant, period `t` and segment, shared by precomputed and computed segments
/// (ADR-030). Each row bounds generation by the plane at the period-mean volume
/// `(V[t] + V[t+1]) / 2`, so the volume coefficient `alpha * gamma_v` is split in half across the
/// volume slots `t` and `t + 1`. In period 0 slot 0 is the fixed initial volume: that half moves to
/// the right-hand side as `alpha * gamma_v / 2 * initial_volume_hm3` and the row has no slot-0 term.
pub fn build_hydro_fpha_constraints(system: &System, indexing: &Indexing) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;
    let flow_conversion = system.horizon.period_duration_hours * 0.0036;

    indexing
        .hydro_plant_entries
        .iter()
        .enumerate()
        .flat_map(|(plant_entry_idx, entry)| {
            let plant = &system.hydro_plants[entry.plant_idx];

            (0..horizon).flat_map(move |period| {
                plant.fpha_segments.iter().map(move |segment| {
                    let mut terms = Vec::new();

                    for (unit_entry_idx, unit_entry) in
                        indexing.hydro_unit_entries.iter().enumerate()
                    {
                        if unit_entry.plant_idx == entry.plant_idx {
                            terms.push(term(
                                VarRef::new(
                                    VarFamily::HydroGeneration,
                                    unit_entry_idx * horizon + period,
                                ),
                                1.0,
                            ));
                            terms.push(term(
                                VarRef::new(
                                    VarFamily::HydroTurbining,
                                    unit_entry_idx * horizon + period,
                                ),
                                -(segment.correction_factor * segment.turbining_coefficient
                                    / flow_conversion),
                            ));
                        }
                    }

                    let half_volume = 0.5 * segment.correction_factor * segment.volume_coefficient;
                    let volume_base = plant_entry_idx * (horizon + 1);
                    let mut rhs = segment.correction_factor * segment.rhs;
                    if period == 0 {
                        rhs += half_volume * plant.reservoir.initial_volume_hm3;
                    } else {
                        terms.push(term(
                            VarRef::new(VarFamily::HydroVolume, volume_base + period),
                            -half_volume,
                        ));
                    }
                    terms.push(term(
                        VarRef::new(VarFamily::HydroVolume, volume_base + period + 1),
                        -half_volume,
                    ));
                    terms.push(term(
                        VarRef::new(VarFamily::HydroSpillage, plant_entry_idx * horizon + period),
                        -(segment.correction_factor * segment.lateral_flow_coefficient
                            / flow_conversion),
                    ));

                    LinearConstraint {
                        row: RowRef::HydroFpha {
                            plant: plant_entry_idx as u32,
                            segment: segment.segment as u32,
                            period: period as u32,
                        },
                        name: format!(
                            "hydro_fpha[p={},seg={},t={}]",
                            plant.name,
                            segment.segment,
                            display_period(period)
                        ),
                        terms,
                        sense: ConstraintSense::LessOrEqual,
                        rhs,
                    }
                })
            })
        })
        .collect()
}

/// Build generation-turbining coupling constraints for FPHA mode.
pub fn build_hydro_generation_turbining_coupling_constraints(
    system: &System,
    indexing: &Indexing,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;
    let flow_conversion = system.horizon.period_duration_hours * 0.0036;
    let mut constraints = Vec::new();

    for (entry_idx, entry) in indexing.hydro_unit_entries.iter().enumerate() {
        let plant = &system.hydro_plants[entry.plant_idx];
        let group = &plant.groups[entry.group_idx];
        let unit = &group.units[entry.unit_idx];
        let max_productivity = plant
            .fpha_segments
            .iter()
            .map(|segment| {
                segment.correction_factor * segment.turbining_coefficient / flow_conversion
            })
            .filter(|value| value.is_finite() && *value > 0.0)
            .fold(0.0, f64::max);

        if max_productivity <= 0.0 {
            continue;
        }

        for period in 0..horizon {
            let generation = VarRef::new(VarFamily::HydroGeneration, entry_idx * horizon + period);
            let turbining = VarRef::new(VarFamily::HydroTurbining, entry_idx * horizon + period);
            constraints.push(LinearConstraint {
                row: RowRef::HydroGenerationTurbiningCoupling {
                    unit: entry_idx as u32,
                    period: period as u32,
                },
                name: format!(
                    "hydro_generation_turbining_coupling[p={},g={},u={},t={}]",
                    plant.name,
                    group.name,
                    unit.name,
                    display_period(period)
                ),
                terms: vec![term(generation, 1.0), term(turbining, -max_productivity)],
                sense: ConstraintSense::LessOrEqual,
                rhs: 0.0,
            });
        }
    }

    constraints
}

/// Build productivity-based generation constraints (non-FPHA mode).
pub fn build_hydro_productivity_constraints(
    system: &System,
    indexing: &Indexing,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;
    let flow_conversion = system.horizon.period_duration_hours * 0.0036;

    indexing
        .hydro_plant_entries
        .iter()
        .enumerate()
        .flat_map(|(plant_entry_idx, entry)| {
            let plant = &system.hydro_plants[entry.plant_idx];
            let productivity_per_hm3 = plant.specific_productivity_mw_per_m3s / flow_conversion;

            (0..horizon).map(move |period| {
                let mut terms = Vec::new();

                for (unit_entry_idx, unit_entry) in indexing.hydro_unit_entries.iter().enumerate() {
                    if unit_entry.plant_idx == entry.plant_idx {
                        terms.push(term(
                            VarRef::new(
                                VarFamily::HydroGeneration,
                                unit_entry_idx * horizon + period,
                            ),
                            1.0,
                        ));
                        terms.push(term(
                            VarRef::new(
                                VarFamily::HydroTurbining,
                                unit_entry_idx * horizon + period,
                            ),
                            -productivity_per_hm3,
                        ));
                    }
                }

                LinearConstraint {
                    row: RowRef::HydroProductivity {
                        plant: plant_entry_idx as u32,
                        period: period as u32,
                    },
                    name: format!(
                        "hydro_productivity[p={},t={}]",
                        plant.name,
                        display_period(period)
                    ),
                    terms,
                    sense: ConstraintSense::Equal,
                    rhs: 0.0,
                }
            })
        })
        .collect()
}

/// Build commitment channeling constraints for hydro units.
pub fn build_hydro_commitment_channeling_constraints(
    system: &System,
    indexing: &Indexing,
    variables: &Variables,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;

    if variables.hydro_commitment.is_empty() || variables.hydro_generation.is_empty() {
        return Vec::new();
    }

    let channeling_infos: Vec<_> = indexing
        .hydro_unit_entries
        .iter()
        .map(|entry| {
            let plant = &system.hydro_plants[entry.plant_idx];
            let group = &plant.groups[entry.group_idx];
            let unit = &group.units[entry.unit_idx];
            labdessem_uc::hydro::HydroUnitChannelingInfo {
                plant_name: &plant.name,
                group_name: &group.name,
                unit_name: &unit.name,
                min_generation_mw: unit.min_generation_mw,
                max_generation_mw: unit.max_generation_mw,
            }
        })
        .collect();

    labdessem_uc::hydro::build_hydro_channeling_constraints(&channeling_infos, horizon)
        .into_iter()
        .map(uc_constraint_to_linear)
        .collect()
}

/// Build max swallowing (dynamic maximum swallowing) constraints: one row per (plant, period).
///
/// Each row bounds the sum of the plant's unit turbining by the plant max swallowing and
/// coexists with the static per-unit turbining limit constraints.
/// The caller decides enablement by calling this only when max swallowing is on (the CLI enables
/// it when the study_config `EngMax` key is non-zero); every (plant with units, period) must have
/// a bound, otherwise `ModelError::MissingMaxSwallowingBound` is returned.
pub fn build_max_swallowing_constraints(
    system: &System,
    indexing: &Indexing,
    max_swallowing_bounds: &MaxSwallowingBounds,
) -> Result<Vec<LinearConstraint>, ModelError> {
    let horizon = system.horizon.periods;
    let mut constraints = Vec::new();

    for (plant_idx, plant) in system.hydro_plants.iter().enumerate() {
        let entry_indices: Vec<usize> = indexing
            .hydro_unit_entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.plant_idx == plant_idx)
            .map(|(entry_idx, _)| entry_idx)
            .collect();
        if entry_indices.is_empty() {
            continue;
        }

        for period in 0..horizon {
            let max_swallowing_bound =
                max_swallowing_bounds
                    .get(plant_idx, period)
                    .ok_or_else(|| ModelError::MissingMaxSwallowingBound {
                        plant: plant.name.clone(),
                        period,
                    })?;
            constraints.push(LinearConstraint {
                row: RowRef::MaxSwallowing {
                    plant: plant_idx as u32,
                    period: period as u32,
                },
                name: names::max_swallowing_constraint_name(&plant.name, period),
                terms: entry_indices
                    .iter()
                    .map(|&entry_idx| {
                        term(
                            VarRef::new(VarFamily::HydroTurbining, entry_idx * horizon + period),
                            1.0,
                        )
                    })
                    .collect(),
                sense: ConstraintSense::LessOrEqual,
                rhs: max_swallowing_bound,
            });
        }
    }

    Ok(constraints)
}
