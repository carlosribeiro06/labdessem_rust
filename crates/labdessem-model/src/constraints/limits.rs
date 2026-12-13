//! Operational limit and future cost constraints.

// Rationale: expect() calls in this module are for validated entities (checked during System construction)
#![allow(clippy::expect_used)]

use labdessem_core::system::{OperationalLimitTarget, OperationalLimitVariable, System};

use crate::indexing::Indexing;
use crate::layout::{VarFamily, VarRef};
use crate::row_layout::{BoundSide, RowRef};
use crate::variables::Variables;

use super::{ConstraintSense, LinearConstraint, LinearTerm, display_period, term};

/// Build future cost (Benders cut) constraints.
///
/// Each cut reads `future_cost >= intercept + Σ coefficient[i] · V_T[i]`, where
/// `V_T[i]` is the total stored volume (hm³, `min_volume_hm3` included) of plant
/// `i` at the end of the horizon: the convention of the model that writes
/// `OPER_FCF.bin`.
pub fn build_future_cost_constraints(
    system: &System,
    indexing: &Indexing,
    variables: &Variables,
) -> Vec<LinearConstraint> {
    if variables.future_cost.is_empty() {
        return Vec::new();
    }
    let horizon = system.horizon.periods;

    system
        .future_cost_cuts
        .iter()
        .filter(|cut| cut.is_active)
        .map(|cut| {
            let mut terms = vec![term(VarRef::new(VarFamily::FutureCost, 0), 1.0)];

            for (plant_entry_idx, &coefficient) in cut
                .coefficients
                .iter()
                .enumerate()
                .take(indexing.hydro_plant_entries.len())
            {
                if coefficient.abs() <= 1e-12 {
                    continue;
                }

                let final_volume = VarRef::new(
                    VarFamily::HydroVolume,
                    plant_entry_idx * (horizon + 1) + horizon,
                );
                terms.push(term(final_volume, -coefficient));
            }

            debug_assert!(
                u32::try_from(cut.cut_id).is_ok(),
                "cut_id {} exceeds u32",
                cut.cut_id
            );
            LinearConstraint {
                row: RowRef::FutureCostCut {
                    cut: cut.cut_id as u32,
                },
                name: format!("future_cost_cut[stage={},cut={}]", cut.stage_id, cut.cut_id),
                terms,
                sense: ConstraintSense::GreaterOrEqual,
                rhs: cut.intercept,
            }
        })
        .collect()
}

/// Build operational limit constraints.
pub fn build_operational_limit_constraints(
    system: &System,
    indexing: &Indexing,
) -> Vec<LinearConstraint> {
    let horizon = system.horizon.periods;
    let mut constraints = Vec::new();

    for (limit_idx, limit) in system.operational_limits.iter().enumerate() {
        for period in (limit.start_period - 1)..limit.end_period {
            let terms = operational_limit_terms(system, indexing, limit, period, horizon);

            if let Some(lower_bound) = limit.lower_bound {
                let rhs = operational_limit_rhs(system, limit, lower_bound);
                constraints.push(LinearConstraint {
                    row: RowRef::OperationalLimit {
                        limit: limit_idx as u32,
                        period: period as u32,
                        side: BoundSide::Lower,
                    },
                    name: format!(
                        "operational_limit_lower[p={},var={},t={}]",
                        limit.plant_name,
                        operational_limit_variable_label(limit.variable),
                        display_period(period)
                    ),
                    terms: terms.clone(),
                    sense: ConstraintSense::GreaterOrEqual,
                    rhs,
                });
            }

            if let Some(upper_bound) = limit.upper_bound {
                let rhs = operational_limit_rhs(system, limit, upper_bound);
                constraints.push(LinearConstraint {
                    row: RowRef::OperationalLimit {
                        limit: limit_idx as u32,
                        period: period as u32,
                        side: BoundSide::Upper,
                    },
                    name: format!(
                        "operational_limit_upper[p={},var={},t={}]",
                        limit.plant_name,
                        operational_limit_variable_label(limit.variable),
                        display_period(period)
                    ),
                    terms: terms.clone(),
                    sense: ConstraintSense::LessOrEqual,
                    rhs,
                });
            }
        }
    }

    constraints
}

fn operational_limit_rhs(
    system: &System,
    limit: &labdessem_core::system::OperationalLimit,
    informed_bound: f64,
) -> f64 {
    match limit.variable {
        OperationalLimitVariable::Volume => {
            let OperationalLimitTarget::HydroPlant(plant_id) = limit.target else {
                return informed_bound;
            };
            let plant = system
                .hydro_plants
                .iter()
                .find(|plant| plant.id == plant_id)
                .expect("validated hydro plant should exist");
            informed_bound + plant.reservoir.min_volume_hm3
        }
        OperationalLimitVariable::Spillage
        | OperationalLimitVariable::Defluence
        | OperationalLimitVariable::Turbining
        | OperationalLimitVariable::Diversion
        | OperationalLimitVariable::Pumping => {
            flow_m3s_to_hm3(informed_bound, system.horizon.period_duration_hours)
        }
        OperationalLimitVariable::Generation => informed_bound,
    }
}

fn operational_limit_variable_label(variable: OperationalLimitVariable) -> &'static str {
    match variable {
        OperationalLimitVariable::Generation => "GER",
        OperationalLimitVariable::Spillage => "VERT",
        OperationalLimitVariable::Volume => "VOL",
        OperationalLimitVariable::Defluence => "DEFLU",
        OperationalLimitVariable::Turbining => "TURB",
        OperationalLimitVariable::Diversion => "QDES",
        OperationalLimitVariable::Pumping => "QBOM",
    }
}

fn operational_limit_terms(
    system: &System,
    indexing: &Indexing,
    limit: &labdessem_core::system::OperationalLimit,
    period: usize,
    horizon: usize,
) -> Vec<LinearTerm> {
    match (limit.target, limit.variable) {
        (OperationalLimitTarget::ThermalPlant(plant_id), OperationalLimitVariable::Generation) => {
            indexing
                .thermal_unit_entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| system.thermal_plants[entry.plant_idx].id == plant_id)
                .map(|(entry_idx, _)| {
                    term(
                        VarRef::new(VarFamily::ThermalGeneration, entry_idx * horizon + period),
                        1.0,
                    )
                })
                .collect()
        }
        (OperationalLimitTarget::HydroPlant(plant_id), OperationalLimitVariable::Generation) => {
            indexing
                .hydro_unit_entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| system.hydro_plants[entry.plant_idx].id == plant_id)
                .map(|(entry_idx, _)| {
                    term(
                        VarRef::new(VarFamily::HydroGeneration, entry_idx * horizon + period),
                        1.0,
                    )
                })
                .collect()
        }
        (OperationalLimitTarget::HydroPlant(plant_id), OperationalLimitVariable::Spillage) => {
            let plant_entry_idx = indexing
                .hydro_plant_entries
                .iter()
                .position(|entry| system.hydro_plants[entry.plant_idx].id == plant_id)
                .expect("validated hydro plant should exist");
            vec![term(
                VarRef::new(VarFamily::HydroSpillage, plant_entry_idx * horizon + period),
                1.0,
            )]
        }
        (OperationalLimitTarget::HydroPlant(plant_id), OperationalLimitVariable::Volume) => {
            let plant_entry_idx = indexing
                .hydro_plant_entries
                .iter()
                .position(|entry| system.hydro_plants[entry.plant_idx].id == plant_id)
                .expect("validated hydro plant should exist");
            vec![term(
                VarRef::new(
                    VarFamily::HydroVolume,
                    plant_entry_idx * (horizon + 1) + period + 1,
                ),
                1.0,
            )]
        }
        (OperationalLimitTarget::HydroPlant(plant_id), OperationalLimitVariable::Turbining) => {
            indexing
                .hydro_unit_entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| system.hydro_plants[entry.plant_idx].id == plant_id)
                .map(|(entry_idx, _)| {
                    term(
                        VarRef::new(VarFamily::HydroTurbining, entry_idx * horizon + period),
                        1.0,
                    )
                })
                .collect()
        }
        (OperationalLimitTarget::HydroPlant(plant_id), OperationalLimitVariable::Defluence) => {
            let mut terms: Vec<LinearTerm> = indexing
                .hydro_unit_entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| system.hydro_plants[entry.plant_idx].id == plant_id)
                .map(|(entry_idx, _)| {
                    term(
                        VarRef::new(VarFamily::HydroTurbining, entry_idx * horizon + period),
                        1.0,
                    )
                })
                .collect();
            let plant_entry_idx = indexing
                .hydro_plant_entries
                .iter()
                .position(|entry| system.hydro_plants[entry.plant_idx].id == plant_id)
                .expect("validated hydro plant should exist");
            terms.push(term(
                VarRef::new(VarFamily::HydroSpillage, plant_entry_idx * horizon + period),
                1.0,
            ));
            terms
        }
        (OperationalLimitTarget::HydroPlant(plant_id), OperationalLimitVariable::Diversion) => {
            let plant_entry_idx = indexing
                .hydro_plant_entries
                .iter()
                .position(|entry| system.hydro_plants[entry.plant_idx].id == plant_id)
                .expect("validated hydro plant should exist");
            vec![term(
                VarRef::new(
                    VarFamily::HydroDiversion,
                    plant_entry_idx * horizon + period,
                ),
                1.0,
            )]
        }
        (OperationalLimitTarget::PumpingPlant(plant_id), OperationalLimitVariable::Pumping) => {
            let plant_entry_idx = indexing
                .pumping_plant_entries
                .iter()
                .position(|entry| system.pumping_plants[entry.plant_idx].id == plant_id)
                .expect("validated pumping plant should exist");
            vec![term(
                VarRef::new(VarFamily::Pumping, plant_entry_idx * horizon + period),
                1.0,
            )]
        }
        _ => unreachable!("validated operational limits should be compatible with target"),
    }
}

fn flow_m3s_to_hm3(flow_m3s: f64, period_duration_hours: f64) -> f64 {
    flow_m3s * period_duration_hours * 0.0036
}
