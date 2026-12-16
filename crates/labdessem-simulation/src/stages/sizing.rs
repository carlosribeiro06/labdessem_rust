//! Dimensions of every per-run buffer, derived once from the `System` (`memory.md` §1 and §2).

use labdessem_core::system::System;
use labdessem_model::{ColumnLayout, Model, RowFamily, RowLayout, SolveMode};

use crate::error::SimulationError;

/// Dimensions of the models one simulation run builds, and the upper bounds of what the cut loop
/// appends to them.
///
/// The base shape is measured on a `LinearProgrammingWithFixedCommitment` model: it has every row,
/// column and term of the LP and of the MILP (the commitment families enter both), so it bounds the
/// three solve modes. Fields marked "closed form" are read from the `System`; fields marked
/// "measured" are read from that model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizing {
    /// Closed form: `system.horizon.periods`.
    pub periods: usize,
    /// Closed form: `system.buses.len()`; 0 with the network off.
    pub buses: usize,
    /// Closed form: buses without `angle_reference`, the rule of `DcNetworkModel::from_system`; 0
    /// with the network off.
    pub non_slack_buses: usize,
    /// Closed form: `system.branches.len()`; 0 with the network off.
    pub branches: usize,
    /// Measured: thermal, hydro, renewable and pumping entries of the model's `Indexing`, the
    /// injections of one period in `flow_cut_input`.
    pub injections_per_period: usize,
    /// Measured: rows of the base model, markers included.
    pub base_rows: usize,
    /// Measured: columns of the base model, before any slack.
    pub base_cols: usize,
    /// Measured: terms of the base model rows.
    pub base_nnz: usize,
    /// Measured: terms of the base model objective.
    pub base_objective_terms: usize,
    /// Measured: rows of the `OperationalLimit` family of the base model.
    pub operational_limit_rows: usize,
    /// Closed form: hydro plants with at least one unit entry times `periods`; 0 with max
    /// swallowing off.
    pub max_swallowing_rows: usize,
    /// Closed form: hydro unit entries times `periods`; 0 with max swallowing off.
    pub max_swallowing_nnz: usize,
}

impl Sizing {
    /// Derives the sizing of a run of `system`. Builds one base model and drops it before returning.
    ///
    /// # Errors
    ///
    /// Returns [`SimulationError::Model`] when the base model has no valid row layout, the error
    /// the first stage build would give.
    pub fn from_system(
        system: &System,
        network_enabled: bool,
        max_swallowing_enabled: bool,
    ) -> Result<Self, SimulationError> {
        let periods = system.horizon.periods;
        let (buses, non_slack_buses, branches) = if network_enabled {
            let non_slack = system.buses.iter().filter(|bus| !bus.angle_reference);
            (system.buses.len(), non_slack.count(), system.branches.len())
        } else {
            (0, 0, 0)
        };

        let model = Model::from_system(system, SolveMode::LinearProgrammingWithFixedCommitment);
        let indexing = &model.indexing;
        let operational_limit_rows = RowLayout::from_constraints(&model.constraints, periods)?
            .range(RowFamily::OperationalLimit)
            .len();

        let (max_swallowing_rows, max_swallowing_nnz) = if max_swallowing_enabled {
            let mut has_units = vec![false; system.hydro_plants.len()];
            for entry in &indexing.hydro_unit_entries {
                has_units[entry.plant_idx] = true;
            }
            let plants = has_units.into_iter().filter(|&has| has).count();
            (
                plants.saturating_mul(periods),
                indexing.hydro_unit_entries.len().saturating_mul(periods),
            )
        } else {
            (0, 0)
        };

        Ok(Self {
            periods,
            buses,
            non_slack_buses,
            branches,
            injections_per_period: indexing.thermal_unit_entries.len()
                + indexing.hydro_unit_entries.len()
                + indexing.renewable_plant_entries.len()
                + indexing.pumping_plant_entries.len(),
            base_rows: model.constraints.linear_constraints.len(),
            base_cols: ColumnLayout::from_variables(&model.variables).num_cols(),
            base_nnz: model
                .constraints
                .linear_constraints
                .iter()
                .map(|row| row.terms.len())
                .sum(),
            base_objective_terms: model.objective.terms.len(),
            operational_limit_rows,
            max_swallowing_rows,
            max_swallowing_nnz,
        })
    }

    /// Distinct (branch, period) keys `add_flow_cuts` can receive: every branch in every period.
    pub fn flow_cut_keys_max(&self) -> usize {
        self.branches.saturating_mul(self.periods)
    }

    /// Rows `add_flow_cuts` appends with every key: an upper and a lower row per key. It is also
    /// the number of network flow slack columns and objective terms of a relaxed solve.
    pub fn flow_cut_rows_max(&self) -> usize {
        self.flow_cut_keys_max().saturating_mul(2)
    }

    /// Terms `add_flow_cuts` appends with every key: at most one per injection entry of the period
    /// (the builder drops coefficients of magnitude 1e-12 or less), plus one for the slack.
    pub fn flow_cut_nnz_max(&self) -> usize {
        self.flow_cut_rows_max()
            .saturating_mul(self.injections_per_period.saturating_add(1))
    }

    /// Rows of the largest model: the base rows, the `build_max_swallowing_constraints` rows and
    /// every `add_flow_cuts` row.
    pub fn rows_max(&self) -> usize {
        self.base_rows
            .saturating_add(self.max_swallowing_rows)
            .saturating_add(self.flow_cut_rows_max())
    }

    /// Columns of the largest model: the base columns, the two slacks per key of `add_flow_cuts`
    /// and the one slack per limit row of `add_operational_limit_slacks`.
    pub fn cols_max(&self) -> usize {
        self.base_cols
            .saturating_add(self.flow_cut_rows_max())
            .saturating_add(self.operational_limit_rows)
    }

    /// Terms of the largest model: the base terms, the `build_max_swallowing_constraints` terms,
    /// the `add_flow_cuts` terms and one slack term per limit row of `add_operational_limit_slacks`.
    pub fn nnz_max(&self) -> usize {
        self.base_nnz
            .saturating_add(self.max_swallowing_nnz)
            .saturating_add(self.flow_cut_nnz_max())
            .saturating_add(self.operational_limit_rows)
    }

    /// Objective terms of the largest model: the base terms and one per slack column that
    /// `add_flow_cuts` and `add_operational_limit_slacks` append.
    pub fn objective_terms_max(&self) -> usize {
        self.base_objective_terms
            .saturating_add(self.flow_cut_rows_max())
            .saturating_add(self.operational_limit_rows)
    }
}

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use labdessem_core::system::{
        OperationalLimit, OperationalLimitTarget, OperationalLimitVariable, System,
    };
    use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};
    use labdessem_io::read_study_from_path;
    use labdessem_model::{Model, SolveMode};
    use labdessem_network::{DcNetworkModel, all_flow_constraints};

    use super::Sizing;
    use crate::max_swallowing::MaxSwallowingState;
    use crate::stages::common::model_dimensions;
    use crate::stages::helpers::{add_flow_cuts, add_operational_limit_slacks};

    const DIMS: SyntheticDims = SyntheticDims {
        buses: 30,
        branches: 45,
        thermals: 10,
        hydros: 4,
        submarkets: 2,
        periods: 24,
        line_capacity_factor: 2.0,
    };

    fn synthetic() -> System {
        let mut system = synthetic_system(19, &DIMS);
        system.thermal_unit_commitment_enabled = true;
        system
    }

    /// Adds a two-sided generation limit on a thermal plant and an upper volume limit on a hydro
    /// plant, over every period: the fixtures of the case files have no limit row.
    fn with_limits(mut system: System) -> System {
        let periods = system.horizon.periods;
        let thermal = &system.thermal_plants[0];
        let hydro = &system.hydro_plants[0];
        let limits = [
            (
                OperationalLimitTarget::ThermalPlant(thermal.id),
                thermal.name.clone(),
                OperationalLimitVariable::Generation,
                (Some(0.0), Some(1.0e6)),
            ),
            (
                OperationalLimitTarget::HydroPlant(hydro.id),
                hydro.name.clone(),
                OperationalLimitVariable::Volume,
                (None, Some(1.0e6)),
            ),
        ];
        system.operational_limits = limits
            .into_iter()
            .map(
                |(target, plant_name, variable, (lower_bound, upper_bound))| OperationalLimit {
                    target,
                    plant_name,
                    variable,
                    start_period: 1,
                    end_period: periods,
                    lower_bound,
                    upper_bound,
                },
            )
            .collect();
        system
    }

    /// Two buses and one line with every plant on the bus that is not the angle reference, so
    /// every injection has a nonzero coefficient on the line.
    fn single_line_system() -> System {
        let dims = SyntheticDims {
            buses: 2,
            branches: 1,
            thermals: 3,
            hydros: 2,
            submarkets: 2,
            periods: 4,
            line_capacity_factor: 2.0,
        };
        let mut system = synthetic_system(7, &dims);
        system.thermal_unit_commitment_enabled = true;
        let bus = system
            .buses
            .iter()
            .find(|bus| !bus.angle_reference)
            .expect("two buses have one non-reference bus")
            .id;
        for plant in &mut system.thermal_plants {
            plant.bus_id = bus;
        }
        for plant in &mut system.hydro_plants {
            plant.bus_id = bus;
        }
        with_limits(system)
    }

    fn case_24_barras() -> System {
        let case = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
        let mut system = read_study_from_path(case).expect("24Barras should be readable");
        system.thermal_unit_commitment_enabled = true;
        system
    }

    /// (rows, columns, terms, objective terms) of `model`.
    fn shape(model: &Model) -> (usize, usize, usize, usize) {
        let (cols, rows) = model_dimensions(model);
        let nnz = model
            .constraints
            .linear_constraints
            .iter()
            .map(|row| row.terms.len())
            .sum();
        (rows, cols, nnz, model.objective.terms.len())
    }

    /// The stage model of `mode` with every flow cut, as `stage_model` and the cut loop build it,
    /// with the slacks of a relaxed solve when `relaxed`.
    fn stage_model(system: &System, mode: SolveMode, max_swallowing: bool, relaxed: bool) -> Model {
        let mut model = Model::from_system(system, mode);
        if max_swallowing {
            let state = MaxSwallowingState::new(system).expect("the plants have a valid head");
            model
                .constraints
                .extend_with_max_swallowing(system, &model.indexing, state.bounds())
                .expect("the bounds cover every plant and period");
        }
        let dc_network = DcNetworkModel::from_system(system).expect("the network is valid");
        add_flow_cuts(
            &mut model,
            system,
            &all_flow_constraints(system),
            &dc_network,
            relaxed,
        );
        if relaxed {
            add_operational_limit_slacks(&mut model, system);
        }
        model
    }

    #[test]
    fn sizing_bounds_every_stage_model() {
        let fixtures = [
            ("synthetic", synthetic()),
            ("synthetic with limits", with_limits(synthetic())),
            ("24Barras", case_24_barras()),
        ];
        for (name, system) in fixtures {
            for max_swallowing in [false, true] {
                let sizing = Sizing::from_system(&system, true, max_swallowing)
                    .expect("the base model has a row layout");
                for mode in [
                    SolveMode::LinearProgramming,
                    SolveMode::MixedIntegerLinearProgramming,
                    SolveMode::LinearProgrammingWithFixedCommitment,
                ] {
                    for relaxed in [false, true] {
                        let case = format!(
                            "{name}, max swallowing {max_swallowing}, {mode:?}, relaxed {relaxed}"
                        );
                        let model = stage_model(&system, mode, max_swallowing, relaxed);

                        let (rows, cols, nnz, objective_terms) = shape(&model);
                        assert!(rows <= sizing.rows_max(), "{case}: rows {rows}");
                        assert!(cols <= sizing.cols_max(), "{case}: columns {cols}");
                        assert!(nnz <= sizing.nnz_max(), "{case}: terms {nnz}");
                        assert!(
                            objective_terms <= sizing.objective_terms_max(),
                            "{case}: objective terms {objective_terms}"
                        );
                        if relaxed && mode == SolveMode::LinearProgrammingWithFixedCommitment {
                            assert_eq!(rows, sizing.rows_max(), "{case}: rows");
                            assert_eq!(cols, sizing.cols_max(), "{case}: columns");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn sizing_maxima_are_reached_when_every_injection_couples_to_a_line() {
        let system = single_line_system();
        let sizing =
            Sizing::from_system(&system, true, true).expect("the base model has a row layout");
        let model = stage_model(
            &system,
            SolveMode::LinearProgrammingWithFixedCommitment,
            true,
            true,
        );

        assert!(sizing.operational_limit_rows > 0 && sizing.max_swallowing_rows > 0);
        assert_eq!(
            shape(&model),
            (
                sizing.rows_max(),
                sizing.cols_max(),
                sizing.nnz_max(),
                sizing.objective_terms_max()
            )
        );
    }

    #[test]
    fn sizing_without_network_has_no_flow_cut_room() {
        let system = synthetic();
        for max_swallowing in [false, true] {
            let sizing = Sizing::from_system(&system, false, max_swallowing)
                .expect("the base model has a row layout");

            assert_eq!(
                (sizing.buses, sizing.non_slack_buses, sizing.branches),
                (0, 0, 0)
            );
            assert_eq!(sizing.flow_cut_rows_max(), 0);
            assert_eq!(
                sizing.rows_max(),
                sizing.base_rows + sizing.max_swallowing_rows
            );
        }
    }

    #[test]
    fn sizing_with_network_counts_the_system_dimensions() {
        let system = synthetic();
        let sizing =
            Sizing::from_system(&system, true, false).expect("the base model has a row layout");

        assert_eq!(sizing.periods, DIMS.periods);
        assert_eq!(sizing.buses, DIMS.buses);
        assert_eq!(sizing.non_slack_buses, DIMS.buses - 1);
        assert_eq!(sizing.branches, DIMS.branches);
        assert_eq!(sizing.flow_cut_keys_max(), DIMS.branches * DIMS.periods);
    }
}
