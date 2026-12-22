use crate::{
    SolveMode,
    indexing::Indexing,
    layout::{VarFamily, VarRef},
};
use labdessem_core::system::System;
use labdessem_uc::types::{CommitmentDomain, UcVariable};
use labdessem_uc::{
    hydro::build_hydro_commitment_variables,
    thermal::{
        build_thermal_commitment_variables, build_thermal_shutdown_variables,
        build_thermal_startup_variables,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariableDomain {
    Continuous,
    Binary,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub lower_bound: f64,
    pub upper_bound: Option<f64>,
    pub domain: VariableDomain,
    pub fixed_value: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variables {
    pub thermal_generation: Vec<Variable>,
    pub hydro_generation: Vec<Variable>,
    pub hydro_turbining: Vec<Variable>,
    pub hydro_spillage: Vec<Variable>,
    pub hydro_diversion: Vec<Variable>,
    pub pumping: Vec<Variable>,
    pub hydro_volume: Vec<Variable>,
    pub future_cost: Vec<Variable>,
    pub renewable_generation: Vec<Variable>,
    pub interchange: Vec<Variable>,
    pub thermal_commitment: Vec<Variable>,
    pub thermal_startup: Vec<Variable>,
    pub thermal_shutdown: Vec<Variable>,
    pub hydro_commitment: Vec<Variable>,
    pub network_flow_slack: Vec<Variable>,
    pub operational_limit_slack: Vec<Variable>,
}

impl Variables {
    pub fn family(&self, family: VarFamily) -> &[Variable] {
        match family {
            VarFamily::ThermalGeneration => &self.thermal_generation,
            VarFamily::HydroGeneration => &self.hydro_generation,
            VarFamily::HydroTurbining => &self.hydro_turbining,
            VarFamily::HydroSpillage => &self.hydro_spillage,
            VarFamily::HydroDiversion => &self.hydro_diversion,
            VarFamily::Pumping => &self.pumping,
            VarFamily::HydroVolume => &self.hydro_volume,
            VarFamily::FutureCost => &self.future_cost,
            VarFamily::RenewableGeneration => &self.renewable_generation,
            VarFamily::Interchange => &self.interchange,
            VarFamily::ThermalCommitment => &self.thermal_commitment,
            VarFamily::ThermalStartup => &self.thermal_startup,
            VarFamily::ThermalShutdown => &self.thermal_shutdown,
            VarFamily::HydroCommitment => &self.hydro_commitment,
            VarFamily::NetworkFlowSlack => &self.network_flow_slack,
            VarFamily::OperationalLimitSlack => &self.operational_limit_slack,
        }
    }

    pub fn get(&self, var: VarRef) -> Option<&Variable> {
        self.family(var.family).get(var.idx())
    }

    pub fn for_system(system: &System, indexing: &Indexing, solve_mode: SolveMode) -> Self {
        let horizon = system.horizon.periods;

        let thermal_generation = indexing
            .thermal_unit_entries
            .iter()
            .flat_map(|entry| {
                let unit = &system.thermal_plants[entry.plant_idx].units[entry.unit_idx];
                (0..horizon).map(move |_| Variable {
                    lower_bound: 0.0,
                    upper_bound: Some(unit.max_generation_mw),
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                })
            })
            .collect();

        let hydro_generation = indexing
            .hydro_unit_entries
            .iter()
            .flat_map(|entry| {
                let unit = &system.hydro_plants[entry.plant_idx].groups[entry.group_idx].units
                    [entry.unit_idx];
                (0..horizon).map(move |_| Variable {
                    lower_bound: 0.0,
                    upper_bound: Some(unit.max_generation_mw),
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                })
            })
            .collect();

        let hydro_turbining = indexing
            .hydro_unit_entries
            .iter()
            .flat_map(|entry| {
                let unit = &system.hydro_plants[entry.plant_idx].groups[entry.group_idx].units
                    [entry.unit_idx];
                (0..horizon).map(move |_| Variable {
                    lower_bound: 0.0,
                    upper_bound: Some(unit.max_turbining_hm3),
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                })
            })
            .collect();

        let hydro_spillage = indexing
            .hydro_plant_entries
            .iter()
            .flat_map(|_| {
                (0..horizon).map(|_| Variable {
                    lower_bound: 0.0,
                    upper_bound: None,
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                })
            })
            .collect();

        let hydro_diversion = indexing
            .hydro_plant_entries
            .iter()
            .flat_map(|entry| {
                let plant = &system.hydro_plants[entry.plant_idx];
                (0..horizon).map(move |_| Variable {
                    lower_bound: 0.0,
                    upper_bound: if plant.diversion_plant_id.is_some() {
                        None
                    } else {
                        Some(0.0)
                    },
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                })
            })
            .collect();

        let hydro_volume = indexing
            .hydro_plant_entries
            .iter()
            .flat_map(|entry| {
                let plant = &system.hydro_plants[entry.plant_idx];
                (0..=horizon).map(move |period| Variable {
                    lower_bound: plant.reservoir.min_volume_hm3,
                    upper_bound: Some(plant.reservoir.max_volume_hm3),
                    domain: VariableDomain::Continuous,
                    fixed_value: if period == 0 {
                        Some(plant.reservoir.initial_volume_hm3)
                    } else {
                        None
                    },
                })
            })
            .collect();

        let pumping = indexing
            .pumping_plant_entries
            .iter()
            .flat_map(|entry| {
                let plant = &system.pumping_plants[entry.plant_idx];
                (0..horizon).map(move |_| Variable {
                    lower_bound: plant.min_pumping_hm3,
                    upper_bound: Some(plant.max_pumping_hm3),
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                })
            })
            .collect();

        let future_cost = if system.future_cost_enabled {
            vec![Variable {
                lower_bound: 0.0,
                upper_bound: None,
                domain: VariableDomain::Continuous,
                fixed_value: None,
            }]
        } else {
            Vec::new()
        };

        let renewable_generation = indexing
            .renewable_plant_entries
            .iter()
            .flat_map(|entry| {
                let plant = &system.renewable_plants[entry.plant_idx];
                (0..horizon).map(move |period| Variable {
                    lower_bound: 0.0,
                    upper_bound: Some(plant.available_generation_mw[period]),
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                })
            })
            .collect();

        let interchange = indexing
            .interchange_entries
            .iter()
            .map(|entry| {
                let from = &system.submarkets[entry.from_submarket_idx];
                let to = &system.submarkets[entry.to_submarket_idx];

                Variable {
                    lower_bound: 0.0,
                    upper_bound: system
                        .interchange_limits
                        .iter()
                        .find(|limit| {
                            limit.from_submarket_id == from.id && limit.to_submarket_id == to.id
                        })
                        .map(|limit| limit.max_flow_mw),
                    domain: VariableDomain::Continuous,
                    fixed_value: None,
                }
            })
            .collect();

        let thermal_units = indexing.thermal_unit_entries.len();
        let thermal_enabled = system.thermal_unit_commitment_enabled;
        let thermal_commitment = commitment_variables(
            thermal_enabled,
            solve_mode,
            thermal_units,
            horizon,
            build_thermal_commitment_variables,
        );
        let thermal_startup = commitment_variables(
            thermal_enabled,
            solve_mode,
            thermal_units,
            horizon,
            build_thermal_startup_variables,
        );
        let thermal_shutdown = commitment_variables(
            thermal_enabled,
            solve_mode,
            thermal_units,
            horizon,
            build_thermal_shutdown_variables,
        );
        let hydro_commitment = commitment_variables(
            system.hydro_unit_commitment_enabled,
            solve_mode,
            indexing.hydro_unit_entries.len(),
            horizon,
            build_hydro_commitment_variables,
        );

        Self {
            thermal_generation,
            hydro_generation,
            hydro_turbining,
            hydro_spillage,
            hydro_diversion,
            pumping,
            hydro_volume,
            future_cost,
            renewable_generation,
            interchange,
            thermal_commitment,
            thermal_startup,
            thermal_shutdown,
            hydro_commitment,
            network_flow_slack: Vec::new(),
            operational_limit_slack: Vec::new(),
        }
    }
}

fn uc_domain_from_solve_mode(solve_mode: SolveMode) -> CommitmentDomain {
    match solve_mode {
        SolveMode::LinearProgramming => CommitmentDomain::Inactive,
        SolveMode::MixedIntegerLinearProgramming => CommitmentDomain::Binary,
        SolveMode::LinearProgrammingWithFixedCommitment => CommitmentDomain::Fixed(0),
    }
}

fn uc_variable_to_variable(uc_var: &UcVariable) -> Variable {
    let (domain, fixed_value) = match uc_var.domain {
        CommitmentDomain::Binary => (VariableDomain::Binary, None),
        CommitmentDomain::Fixed(v) => (VariableDomain::Continuous, Some(f64::from(v))),
        CommitmentDomain::Inactive => (VariableDomain::Continuous, None),
    };
    Variable {
        lower_bound: uc_var.lower_bound,
        upper_bound: Some(uc_var.upper_bound),
        domain,
        fixed_value,
    }
}

/// Commitment-family variables of the model; empty when the family is disabled. A uc builder
/// returns nothing for an inactive domain, so the solve mode needs no separate check.
fn commitment_variables(
    enabled: bool,
    solve_mode: SolveMode,
    unit_count: usize,
    horizon: usize,
    build: fn(usize, usize, CommitmentDomain) -> Vec<UcVariable>,
) -> Vec<Variable> {
    if !enabled {
        return Vec::new();
    }
    build(unit_count, horizon, uc_domain_from_solve_mode(solve_mode))
        .iter()
        .map(uc_variable_to_variable)
        .collect()
}
