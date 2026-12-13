//! Constraint set builder and accessors.

use labdessem_core::entities::MaxSwallowingBounds;
use labdessem_core::system::System;

use crate::{ModelError, RowFamily, RowRef, SolveMode, indexing::Indexing, variables::Variables};

use super::{
    ConstraintSense, LinearConstraint, build_demand_balance_constraints,
    build_future_cost_constraints, build_hydro_balance_constraints,
    build_hydro_commitment_channeling_constraints, build_hydro_fpha_constraints,
    build_hydro_generation_turbining_coupling_constraints, build_hydro_productivity_constraints,
    build_hydro_spillage_nonnegativity_constraints, build_hydro_turbining_limit_constraints,
    build_interchange_limit_constraints, build_max_swallowing_constraints,
    build_operational_limit_constraints, build_thermal_min_up_down_constraints,
    build_thermal_ramp_constraints,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ConstraintSet {
    pub linear_constraints: Vec<LinearConstraint>,
}

impl ConstraintSet {
    pub fn for_system(
        system: &System,
        indexing: &Indexing,
        variables: &Variables,
        solve_mode: SolveMode,
    ) -> Self {
        let mut linear_constraints = build_demand_balance_constraints(system, indexing);
        linear_constraints.extend(build_hydro_balance_constraints(system, indexing));
        linear_constraints.extend(build_interchange_limit_constraints(system, indexing));
        linear_constraints.extend(build_hydro_turbining_limit_constraints(system, indexing));
        linear_constraints.extend(build_hydro_spillage_nonnegativity_constraints(
            indexing, system,
        ));
        if system.fpha_enabled {
            linear_constraints.extend(build_hydro_fpha_constraints(system, indexing));
            linear_constraints.extend(build_hydro_generation_turbining_coupling_constraints(
                system, indexing,
            ));
        } else {
            linear_constraints.extend(build_hydro_productivity_constraints(system, indexing));
        }
        if system.future_cost_enabled {
            linear_constraints.extend(build_future_cost_constraints(system, indexing, variables));
        }
        linear_constraints.extend(build_operational_limit_constraints(system, indexing));

        if matches!(
            solve_mode,
            SolveMode::MixedIntegerLinearProgramming
                | SolveMode::LinearProgrammingWithFixedCommitment
        ) {
            if system.thermal_unit_commitment_enabled {
                linear_constraints.extend(build_thermal_min_up_down_constraints(
                    system, indexing, variables,
                ));
                linear_constraints
                    .extend(build_thermal_ramp_constraints(system, indexing, variables));
            }
            if system.hydro_unit_commitment_enabled {
                linear_constraints.extend(build_hydro_commitment_channeling_constraints(
                    system, indexing, variables,
                ));
            }
        }

        // Marker for network flow cut insertion point
        linear_constraints.push(LinearConstraint {
            row: RowRef::NetworkFlowCutsMarker,
            name: "__network_flow_cuts_marker__".into(),
            terms: Vec::new(),
            sense: ConstraintSense::Equal,
            rhs: 0.0,
        });

        if matches!(
            solve_mode,
            SolveMode::MixedIntegerLinearProgramming
                | SolveMode::LinearProgrammingWithFixedCommitment
        ) && (system.thermal_unit_commitment_enabled || system.hydro_unit_commitment_enabled)
        {
            linear_constraints.push(LinearConstraint {
                row: RowRef::UnitCommitmentMarker,
                name: "unit_commitment".into(),
                terms: Vec::new(),
                sense: ConstraintSense::Equal,
                rhs: 0.0,
            });
        }

        Self { linear_constraints }
    }

    pub fn names(&self) -> Vec<&str> {
        self.linear_constraints
            .iter()
            .map(|constraint| constraint.name.as_str())
            .collect()
    }

    fn rows_of(&self, families: &[RowFamily]) -> Vec<&LinearConstraint> {
        self.linear_constraints
            .iter()
            .filter(|constraint| families.contains(&constraint.row.family()))
            .collect()
    }

    pub fn demand_balance(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::DemandBalance])
    }

    pub fn channeling(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::HydroChanneling])
    }

    pub fn thermal_min_up_down(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[
            RowFamily::ThermalMinUp,
            RowFamily::ThermalMinDown,
            RowFamily::ThermalInitialStateFix,
        ])
    }

    pub fn thermal_ramps(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[
            RowFamily::ThermalTransition,
            RowFamily::ThermalStartupShutdownExclusive,
            RowFamily::ThermalRamp,
        ])
    }

    pub fn hydro_balance(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::HydroBalance])
    }

    pub fn interchange_limits(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::InterchangeLimit])
    }

    pub fn hydro_turbining_limits(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::HydroTurbiningLimit])
    }

    pub fn hydro_spillage_nonnegativity(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::HydroSpillageNonnegative])
    }

    pub fn hydro_fpha(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::HydroFpha])
    }

    pub fn hydro_generation_turbining_coupling(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::HydroGenerationTurbiningCoupling])
    }

    pub fn hydro_productivity(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::HydroProductivity])
    }

    pub fn future_cost(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::FutureCostCut])
    }

    pub fn operational_limits(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::OperationalLimit])
    }

    /// Adds one max swallowing row per (plant with units, period). Fails without modifying the
    /// set when a bound is missing.
    pub fn extend_with_max_swallowing(
        &mut self,
        system: &System,
        indexing: &Indexing,
        max_swallowing_bounds: &MaxSwallowingBounds,
    ) -> Result<(), ModelError> {
        let max_swallowing_constraints =
            build_max_swallowing_constraints(system, indexing, max_swallowing_bounds)?;
        self.linear_constraints.extend(max_swallowing_constraints);
        Ok(())
    }

    pub fn max_swallowing(&self) -> Vec<&LinearConstraint> {
        self.rows_of(&[RowFamily::MaxSwallowing])
    }
}
