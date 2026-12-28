//! Solution accessor for typed, index-based access to LP solution data.

use labdessem_model::{ColumnLayout, RowLayout, VarFamily};

use crate::types::LpSolution;

/// Ergonomic wrapper for index-based solution access.
///
/// Combines `LpSolution` arrays with the layouts of the model that produced the solution: the
/// primal accessors read their positions from the `ColumnLayout` given to [`SolutionAccessor::new`]
/// and the dual accessors from the `RowLayout` they take.
pub struct SolutionAccessor<'a> {
    solution: &'a LpSolution,
    columns: &'a ColumnLayout,
    horizon: usize,
}

impl<'a> SolutionAccessor<'a> {
    /// Create a new accessor. `columns` is the column layout of the model that produced
    /// `solution`, and `horizon` the number of periods of that model.
    #[must_use]
    pub fn new(solution: &'a LpSolution, columns: &'a ColumnLayout, horizon: usize) -> Self {
        Self {
            solution,
            columns,
            horizon,
        }
    }

    /// Returns the optimal objective value.
    #[must_use]
    pub fn objective(&self) -> f64 {
        self.solution.objective
    }

    /// Returns the raw primal values slice.
    #[must_use]
    pub fn primal_slice(&self) -> &[f64] {
        &self.solution.primal
    }

    /// Returns the raw dual values slice.
    #[must_use]
    pub fn dual_slice(&self) -> &[f64] {
        &self.solution.dual
    }

    fn at(&self, family: VarFamily, local: usize) -> f64 {
        let range = self.columns.range(family);
        debug_assert!(
            local < range.len(),
            "{family:?} has {} columns, not {local}",
            range.len()
        );
        self.solution.primal[range.start + local]
    }

    /// Thermal generation for unit at given period.
    #[must_use]
    pub fn thermal_generation(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(
            VarFamily::ThermalGeneration,
            unit_idx * self.horizon + period,
        )
    }

    /// Hydro generation for unit at given period.
    #[must_use]
    pub fn hydro_generation(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(VarFamily::HydroGeneration, unit_idx * self.horizon + period)
    }

    /// Hydro turbining for unit at given period.
    #[must_use]
    pub fn hydro_turbining(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(VarFamily::HydroTurbining, unit_idx * self.horizon + period)
    }

    /// Hydro spillage for plant at given period.
    #[must_use]
    pub fn hydro_spillage(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(VarFamily::HydroSpillage, plant_idx * self.horizon + period)
    }

    /// Hydro diversion for plant at given period.
    #[must_use]
    pub fn hydro_diversion(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(VarFamily::HydroDiversion, plant_idx * self.horizon + period)
    }

    /// Pumping for plant at given period.
    #[must_use]
    pub fn pumping(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(VarFamily::Pumping, plant_idx * self.horizon + period)
    }

    /// Hydro volume (hm3) of `plant_idx` at volume slot `slot`.
    /// Each plant owns `horizon + 1` slots: slot 0 is the initial volume (fixed to the
    /// reservoir's initial volume) and slot `t + 1` is the volume at the end of period `t`.
    /// The volume at the start of period `t` is therefore slot `t`.
    #[must_use]
    pub fn hydro_volume(&self, plant_idx: usize, slot: usize) -> f64 {
        debug_assert!(slot <= self.horizon);
        self.at(
            VarFamily::HydroVolume,
            plant_idx * (self.horizon + 1) + slot,
        )
    }

    /// Future cost function value.
    #[must_use]
    pub fn future_cost(&self) -> f64 {
        self.at(VarFamily::FutureCost, 0)
    }

    /// Renewable generation for plant at given period.
    #[must_use]
    pub fn renewable_generation(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(
            VarFamily::RenewableGeneration,
            plant_idx * self.horizon + period,
        )
    }

    /// Interchange flow for given entry index.
    #[must_use]
    pub fn interchange(&self, entry_idx: usize) -> f64 {
        self.at(VarFamily::Interchange, entry_idx)
    }

    /// Thermal commitment for unit at given period.
    #[must_use]
    pub fn thermal_commitment(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(
            VarFamily::ThermalCommitment,
            unit_idx * self.horizon + period,
        )
    }

    /// Thermal startup for unit at given period.
    #[must_use]
    pub fn thermal_startup(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(VarFamily::ThermalStartup, unit_idx * self.horizon + period)
    }

    /// Thermal shutdown for unit at given period.
    #[must_use]
    pub fn thermal_shutdown(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(period < self.horizon);
        self.at(VarFamily::ThermalShutdown, unit_idx * self.horizon + period)
    }

    /// Hydro commitment for unit at given period, or `None` when the model has no hydro commitment
    /// column (hydro unit commitment off, or a plain LP).
    #[must_use]
    pub fn hydro_commitment(&self, unit_idx: usize, period: usize) -> Option<f64> {
        debug_assert!(period < self.horizon);
        if self.columns.range(VarFamily::HydroCommitment).is_empty() {
            return None;
        }
        Some(self.at(VarFamily::HydroCommitment, unit_idx * self.horizon + period))
    }

    /// Demand balance dual (CMO) for submarket at given period, or `None` when `rows` has no such
    /// row or the dual vector does not reach it.
    #[must_use]
    pub fn demand_balance_dual(
        &self,
        rows: &RowLayout,
        submarket_idx: usize,
        period: usize,
    ) -> Option<f64> {
        let row = rows.demand_balance(submarket_idx, period)?;
        self.solution.dual.get(row).copied()
    }

    /// Hydro balance dual for plant at given period, or `None` when `rows` has no such row or the
    /// dual vector does not reach it.
    #[must_use]
    pub fn hydro_balance_dual(
        &self,
        rows: &RowLayout,
        plant_idx: usize,
        period: usize,
    ) -> Option<f64> {
        let row = rows.hydro_balance(plant_idx, period)?;
        self.solution.dual.get(row).copied()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::path::PathBuf;

    use super::SolutionAccessor;
    use crate::types::LpSolution;
    use crate::{HighsSolver, SolverInterface, model_to_lp_template};
    use labdessem_io::read_study_from_path;
    use labdessem_model::constraints::{ConstraintSense, ConstraintSet, LinearConstraint};
    use labdessem_model::variables::{Variable, VariableDomain, Variables};
    use labdessem_model::{ColumnLayout, Model, RowLayout, RowRef, SolveMode, VarFamily, VarRef};

    /// The 24Barras model of `solve_mode` with hydro unit commitment on or off, and its horizon.
    fn case_model(solve_mode: SolveMode, hydro_commitment: bool) -> (Model, usize) {
        let case = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
        let mut system = read_study_from_path(case).expect("24Barras should be readable");
        system.hydro_unit_commitment_enabled = hydro_commitment;
        (
            Model::from_system(&system, solve_mode),
            system.horizon.periods,
        )
    }

    fn variable() -> Variable {
        Variable {
            lower_bound: 0.0,
            upper_bound: None,
            domain: VariableDomain::Continuous,
            fixed_value: None,
        }
    }

    /// Column `c` of the primal vector holds `c as f64`, and row `r` of the dual vector `10 * r`.
    fn test_solution(num_cols: usize, num_rows: usize) -> LpSolution {
        LpSolution {
            objective: 42.0,
            primal: (0..num_cols).map(|i| i as f64).collect(),
            dual: (0..num_rows).map(|i| i as f64 * 10.0).collect(),
            reduced_costs: vec![0.0; num_cols],
            iterations: 0,
            solve_time_seconds: 0.0,
        }
    }

    const HORIZON: usize = 3;
    const THERMAL_UNITS: usize = 2;
    const HYDRO_UNITS: usize = 5;
    const HYDRO_PLANTS: usize = 6;
    const PUMPING_PLANTS: usize = 7;
    const RENEWABLE_PLANTS: usize = 8;
    const INTERCHANGES: usize = 11;

    /// Variables with every family non-empty and sized apart, the hydro commitment and the slack
    /// families included, so that an accessor reading another family or the wrong stride is caught.
    fn variables_of_every_family() -> Variables {
        let filled = |len: usize| vec![variable(); len];
        let per_period = |entities: usize| filled(entities * HORIZON);
        Variables {
            thermal_generation: per_period(THERMAL_UNITS),
            hydro_generation: per_period(HYDRO_UNITS),
            hydro_turbining: per_period(HYDRO_UNITS),
            hydro_spillage: per_period(HYDRO_PLANTS),
            hydro_diversion: per_period(HYDRO_PLANTS),
            pumping: per_period(PUMPING_PLANTS),
            hydro_volume: filled(HYDRO_PLANTS * (HORIZON + 1)),
            future_cost: filled(1),
            renewable_generation: per_period(RENEWABLE_PLANTS),
            interchange: filled(INTERCHANGES),
            thermal_commitment: per_period(THERMAL_UNITS),
            thermal_startup: per_period(THERMAL_UNITS),
            thermal_shutdown: per_period(THERMAL_UNITS),
            hydro_commitment: per_period(HYDRO_UNITS),
            network_flow_slack: filled(2),
            operational_limit_slack: filled(3),
        }
    }

    /// Every primal accessor, on every entity and period, reads the column that
    /// `ColumnLayout::column` gives its variable.
    #[test]
    fn primal_accessors_follow_column_layout() {
        let columns = ColumnLayout::from_variables(&variables_of_every_family());
        let solution = test_solution(columns.num_cols(), 0);
        let accessor = SolutionAccessor::new(&solution, &columns, HORIZON);

        let mut checked = [0_usize; VarFamily::COUNT];
        let mut check = |family: VarFamily, local: usize, actual: f64| {
            let column = columns
                .column(VarRef::new(family, local))
                .expect("the entity is inside its family");
            assert_eq!(
                actual.to_bits(),
                (column as f64).to_bits(),
                "{family:?} {local}"
            );
            checked[family as usize] += 1;
        };

        for unit in 0..THERMAL_UNITS {
            for period in 0..HORIZON {
                let local = unit * HORIZON + period;
                check(
                    VarFamily::ThermalGeneration,
                    local,
                    accessor.thermal_generation(unit, period),
                );
                check(
                    VarFamily::ThermalCommitment,
                    local,
                    accessor.thermal_commitment(unit, period),
                );
                check(
                    VarFamily::ThermalStartup,
                    local,
                    accessor.thermal_startup(unit, period),
                );
                check(
                    VarFamily::ThermalShutdown,
                    local,
                    accessor.thermal_shutdown(unit, period),
                );
            }
        }
        for unit in 0..HYDRO_UNITS {
            for period in 0..HORIZON {
                let local = unit * HORIZON + period;
                check(
                    VarFamily::HydroGeneration,
                    local,
                    accessor.hydro_generation(unit, period),
                );
                check(
                    VarFamily::HydroTurbining,
                    local,
                    accessor.hydro_turbining(unit, period),
                );
                check(
                    VarFamily::HydroCommitment,
                    local,
                    accessor
                        .hydro_commitment(unit, period)
                        .expect("the model has hydro commitment columns"),
                );
            }
        }
        for plant in 0..HYDRO_PLANTS {
            for period in 0..HORIZON {
                let local = plant * HORIZON + period;
                check(
                    VarFamily::HydroSpillage,
                    local,
                    accessor.hydro_spillage(plant, period),
                );
                check(
                    VarFamily::HydroDiversion,
                    local,
                    accessor.hydro_diversion(plant, period),
                );
            }
            // each plant owns `HORIZON + 1` volume slots, so its stride is not `HORIZON`
            for slot in 0..=HORIZON {
                let local = plant * (HORIZON + 1) + slot;
                check(
                    VarFamily::HydroVolume,
                    local,
                    accessor.hydro_volume(plant, slot),
                );
            }
        }
        for plant in 0..PUMPING_PLANTS {
            for period in 0..HORIZON {
                check(
                    VarFamily::Pumping,
                    plant * HORIZON + period,
                    accessor.pumping(plant, period),
                );
            }
        }
        for plant in 0..RENEWABLE_PLANTS {
            for period in 0..HORIZON {
                let local = plant * HORIZON + period;
                check(
                    VarFamily::RenewableGeneration,
                    local,
                    accessor.renewable_generation(plant, period),
                );
            }
        }
        for entry in 0..INTERCHANGES {
            check(VarFamily::Interchange, entry, accessor.interchange(entry));
        }
        check(VarFamily::FutureCost, 0, accessor.future_cost());

        // every column of every family an accessor reads was compared
        for family in VarFamily::ALL {
            let len = columns.range(family).len();
            assert!(len > 0, "{family:?} is empty");
            let accessed = match family {
                VarFamily::NetworkFlowSlack | VarFamily::OperationalLimitSlack => 0,
                _ => len,
            };
            assert_eq!(checked[family as usize], accessed, "{family:?}");
        }
        assert_eq!(accessor.objective(), 42.0);
        assert_eq!(accessor.primal_slice().len(), columns.num_cols());
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "ThermalGeneration has 6 columns, not 6")]
    fn primal_accessor_past_its_family_panics_in_a_debug_build() {
        let columns = ColumnLayout::from_variables(&variables_of_every_family());
        let solution = test_solution(columns.num_cols(), 0);

        let _ = SolutionAccessor::new(&solution, &columns, HORIZON)
            .thermal_generation(THERMAL_UNITS, 0);
    }

    /// Without hydro commitment columns the position the family would start at belongs to the
    /// slack columns, and past them to no column: the accessor reads neither.
    #[test]
    fn hydro_commitment_without_commitment_columns_is_none() {
        let variables = Variables {
            hydro_commitment: Vec::new(),
            ..variables_of_every_family()
        };
        let columns = ColumnLayout::from_variables(&variables);
        assert!(!columns.range(VarFamily::NetworkFlowSlack).is_empty());
        let solution = test_solution(columns.num_cols(), 0);
        let accessor = SolutionAccessor::new(&solution, &columns, HORIZON);

        for unit in 0..HYDRO_UNITS {
            for period in 0..HORIZON {
                assert_eq!(accessor.hydro_commitment(unit, period), None);
            }
        }
    }

    /// A MILP of 24Barras with hydro unit commitment off, and its plain LP even with hydro unit
    /// commitment on, have no hydro commitment column.
    #[test]
    fn hydro_commitment_is_none_in_the_24barras_models_without_it() {
        for (solve_mode, hydro_commitment) in [
            (SolveMode::MixedIntegerLinearProgramming, false),
            (SolveMode::LinearProgramming, true),
        ] {
            let (model, horizon) = case_model(solve_mode, hydro_commitment);
            let columns = ColumnLayout::from_variables(&model.variables);
            let solution = test_solution(columns.num_cols(), 0);
            let accessor = SolutionAccessor::new(&solution, &columns, horizon);

            assert!(model.indexing.hydro_units > 0);
            for unit in 0..model.indexing.hydro_units {
                for period in 0..horizon {
                    assert_eq!(
                        accessor.hydro_commitment(unit, period),
                        None,
                        "{solve_mode:?} UCH={hydro_commitment}"
                    );
                }
            }
        }
    }

    fn rows_of(rows: &[RowRef]) -> RowLayout {
        let constraints = ConstraintSet {
            linear_constraints: rows
                .iter()
                .map(|&row| LinearConstraint {
                    row,
                    terms: Vec::new(),
                    sense: ConstraintSense::Equal,
                    rhs: 0.0,
                })
                .collect(),
        };
        RowLayout::from_constraints(&constraints, 3).expect("rows are in layout order")
    }

    #[test]
    fn accessor_balance_duals_follow_the_layout_and_stop_at_the_vector() {
        let (model, _) = case_model(SolveMode::LinearProgramming, false);
        let columns = ColumnLayout::from_variables(&model.variables);
        let demand = |submarket, period| RowRef::DemandBalance { submarket, period };
        let hydro = |plant, period| RowRef::HydroBalance { plant, period };
        let rows = rows_of(&[
            RowRef::InterchangeLimit { entry: 0 },
            demand(0, 0),
            demand(0, 1),
            demand(0, 2),
            hydro(0, 0),
            hydro(0, 1),
            hydro(0, 2),
        ]);
        let solution = test_solution(columns.num_cols(), 6);
        let accessor = SolutionAccessor::new(&solution, &columns, 3);

        // dual of row i is 10 * i; the demand rows start after the interchange row
        assert_eq!(accessor.demand_balance_dual(&rows, 0, 0), Some(10.0));
        assert_eq!(accessor.demand_balance_dual(&rows, 0, 2), Some(30.0));
        assert_eq!(accessor.hydro_balance_dual(&rows, 0, 0), Some(40.0));
        // the last hydro row is row 6, past the six duals
        assert_eq!(accessor.hydro_balance_dual(&rows, 0, 2), None);
        // rows the layout does not have
        assert_eq!(accessor.demand_balance_dual(&rows, 1, 0), None);
        assert_eq!(accessor.demand_balance_dual(&rows, 0, 3), None);
        assert_eq!(accessor.hydro_balance_dual(&rows, 1, 0), None);

        // the last demand row is row 3, past the three duals
        let short = test_solution(columns.num_cols(), 3);
        let accessor = SolutionAccessor::new(&short, &columns, 3);
        assert_eq!(accessor.demand_balance_dual(&rows, 0, 1), Some(20.0));
        assert_eq!(accessor.demand_balance_dual(&rows, 0, 2), None);
    }

    /// A solve of the 24Barras LP and a vector of distinct duals, so that a swapped submarket,
    /// plant or period changes the value read. The oracle is the positional arithmetic that the row
    /// layout replaced: the demand rows start at 0 and the hydro balance rows after
    /// `submarkets * horizon`, each family submarket-major (or plant-major) over the horizon, and a
    /// position past the vector read 0.0.
    #[test]
    fn duals_follow_row_layout() {
        let case = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
        let system = read_study_from_path(case).expect("24Barras should be readable");
        let model = Model::from_system(&system, SolveMode::LinearProgramming);
        let horizon = system.horizon.periods;
        let rows = RowLayout::from_constraints(&model.constraints, horizon)
            .expect("the model rows follow the layout");
        let mut solver = HighsSolver::new().expect("HiGHS instance");
        solver
            .load_model(model_to_lp_template(&model).expect("the model converts"))
            .expect("the template loads");
        let solved = solver
            .solve(None)
            .expect("24Barras LP is feasible")
            .to_owned();
        let distinct = LpSolution {
            dual: (0..rows.num_rows())
                .map(|row| 1000.0 + row as f64)
                .collect(),
            ..solved.clone()
        };
        let submarkets = model.indexing.submarkets;
        let plants = model.indexing.hydro_plant_entries.len();
        assert!(submarkets > 1 && plants > 1 && horizon > 1);

        let columns = ColumnLayout::from_variables(&model.variables);
        let mut checked = 0;
        for solution in [&solved, &distinct] {
            let accessor = SolutionAccessor::new(solution, &columns, horizon);
            let old = |row: usize| solution.dual.get(row).copied().unwrap_or(0.0);
            for period in 0..horizon {
                for submarket in 0..submarkets {
                    let expected = old(submarket * horizon + period);
                    let actual = accessor.demand_balance_dual(&rows, submarket, period);
                    assert_eq!(actual.map(f64::to_bits), Some(expected.to_bits()));
                    checked += 1;
                }
                for plant in 0..plants {
                    let expected = old(submarkets * horizon + plant * horizon + period);
                    let actual = accessor.hydro_balance_dual(&rows, plant, period);
                    assert_eq!(actual.map(f64::to_bits), Some(expected.to_bits()));
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 2 * horizon * (submarkets + plants));
    }
}
