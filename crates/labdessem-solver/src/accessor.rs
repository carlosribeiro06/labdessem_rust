//! Solution accessor for typed, index-based access to LP solution data.

use labdessem_model::RowLayout;
use labdessem_model::indexing::{ColumnOffsets, Indexing};

use crate::types::LpSolution;

/// Ergonomic wrapper for index-based solution access.
///
/// Combines `LpSolution` arrays with `ColumnOffsets` to provide typed accessor methods for each
/// variable. The dual accessors take the `RowLayout` of the model that produced the solution.
pub struct SolutionAccessor<'a> {
    solution: &'a LpSolution,
    col_offsets: ColumnOffsets,
    horizon: usize,
    num_hydro_plants: usize,
    num_hydro_units: usize,
    num_thermal_units: usize,
    num_renewable_plants: usize,
    num_pumping_plants: usize,
}

impl<'a> SolutionAccessor<'a> {
    /// Create a new accessor from solution and indexing data.
    #[must_use]
    pub fn new(solution: &'a LpSolution, indexing: &Indexing, horizon: usize) -> Self {
        let col_offsets = indexing.compute_column_offsets(horizon);

        Self {
            solution,
            col_offsets,
            horizon,
            num_hydro_plants: indexing.hydro_plant_entries.len(),
            num_hydro_units: indexing.hydro_units,
            num_thermal_units: indexing.thermal_units,
            num_renewable_plants: indexing.renewable_plants,
            num_pumping_plants: indexing.pumping_plants,
        }
    }

    // -------------------------------------------------------------------------
    // Convenience accessors
    // -------------------------------------------------------------------------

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

    /// Returns the column offsets.
    #[must_use]
    pub fn col_offsets(&self) -> &ColumnOffsets {
        &self.col_offsets
    }

    // -------------------------------------------------------------------------
    // Primal variable accessors
    // -------------------------------------------------------------------------

    /// Thermal generation for unit at given period.
    #[must_use]
    pub fn thermal_generation(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(unit_idx < self.num_thermal_units);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.thermal_generation + unit_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Hydro generation for unit at given period.
    #[must_use]
    pub fn hydro_generation(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(unit_idx < self.num_hydro_units);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.hydro_generation + unit_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Hydro turbining for unit at given period.
    #[must_use]
    pub fn hydro_turbining(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(unit_idx < self.num_hydro_units);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.hydro_turbining + unit_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Hydro spillage for plant at given period.
    #[must_use]
    pub fn hydro_spillage(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(plant_idx < self.num_hydro_plants);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.hydro_spillage + plant_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Hydro diversion for plant at given period.
    #[must_use]
    pub fn hydro_diversion(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(plant_idx < self.num_hydro_plants);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.hydro_diversion + plant_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Pumping for plant at given period.
    #[must_use]
    pub fn pumping(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(plant_idx < self.num_pumping_plants);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.pumping + plant_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Hydro volume (hm3) of `plant_idx` at volume slot `slot`.
    /// Each plant owns `horizon + 1` slots: slot 0 is the initial volume (fixed to the
    /// reservoir's initial volume) and slot `t + 1` is the volume at the end of period `t`.
    /// The volume at the start of period `t` is therefore slot `t`.
    #[must_use]
    pub fn hydro_volume(&self, plant_idx: usize, slot: usize) -> f64 {
        debug_assert!(plant_idx < self.num_hydro_plants);
        debug_assert!(slot <= self.horizon);
        let idx = self.col_offsets.hydro_volume + plant_idx * (self.horizon + 1) + slot;
        self.solution.primal[idx]
    }

    /// Future cost function value.
    #[must_use]
    pub fn future_cost(&self) -> f64 {
        self.solution.primal[self.col_offsets.future_cost]
    }

    /// Renewable generation for plant at given period.
    #[must_use]
    pub fn renewable_generation(&self, plant_idx: usize, period: usize) -> f64 {
        debug_assert!(plant_idx < self.num_renewable_plants);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.renewable_generation + plant_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Interchange flow for given entry index.
    #[must_use]
    pub fn interchange(&self, entry_idx: usize) -> f64 {
        let idx = self.col_offsets.interchange + entry_idx;
        self.solution.primal[idx]
    }

    /// Thermal commitment for unit at given period.
    #[must_use]
    pub fn thermal_commitment(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(unit_idx < self.num_thermal_units);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.thermal_commitment + unit_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Thermal startup for unit at given period.
    #[must_use]
    pub fn thermal_startup(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(unit_idx < self.num_thermal_units);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.thermal_startup + unit_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Thermal shutdown for unit at given period.
    #[must_use]
    pub fn thermal_shutdown(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(unit_idx < self.num_thermal_units);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.thermal_shutdown + unit_idx * self.horizon + period;
        self.solution.primal[idx]
    }

    /// Hydro commitment for unit at given period.
    #[must_use]
    pub fn hydro_commitment(&self, unit_idx: usize, period: usize) -> f64 {
        debug_assert!(unit_idx < self.num_hydro_units);
        debug_assert!(period < self.horizon);
        let idx = self.col_offsets.hydro_commitment + unit_idx * self.horizon + period;
        self.solution.primal.get(idx).copied().unwrap_or(0.0)
    }

    /// Network flow slack at given index.
    #[must_use]
    pub fn network_flow_slack(&self, idx: usize) -> f64 {
        let offset = self.col_offsets.network_flow_slack + idx;
        self.solution.primal.get(offset).copied().unwrap_or(0.0)
    }

    /// Operational limit slack at given index.
    #[must_use]
    pub fn operational_limit_slack(&self, idx: usize) -> f64 {
        let offset = self.col_offsets.operational_limit_slack + idx;
        self.solution.primal.get(offset).copied().unwrap_or(0.0)
    }

    // -------------------------------------------------------------------------
    // Dual variable accessors
    // -------------------------------------------------------------------------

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
    use labdessem_model::indexing::{
        HydroPlantIndex, HydroUnitIndex, Indexing, RenewablePlantIndex, ThermalUnitIndex,
    };
    use labdessem_model::{Model, RowLayout, RowRef, SolveMode};

    fn test_indexing() -> Indexing {
        // SubmarketId is re-exported from labdessem_core via labdessem_model
        // We access it through a full path since solver doesn't depend on core
        Indexing {
            hydro_plant_entries: vec![HydroPlantIndex {
                plant_idx: 0,
                submarket_idx: 0,
            }],
            thermal_unit_entries: vec![
                ThermalUnitIndex {
                    plant_idx: 0,
                    unit_idx: 0,
                    submarket_idx: 0,
                },
                ThermalUnitIndex {
                    plant_idx: 0,
                    unit_idx: 1,
                    submarket_idx: 0,
                },
            ],
            hydro_unit_entries: vec![HydroUnitIndex {
                plant_idx: 0,
                group_idx: 0,
                unit_idx: 0,
                submarket_idx: 0,
            }],
            renewable_plant_entries: vec![RenewablePlantIndex {
                plant_idx: 0,
                submarket_idx: 0,
            }],
            pumping_plant_entries: vec![],
            interchange_entries: vec![],
            submarket_ids: vec![], // Empty - not used in accessor tests
            thermal_units: 2,
            hydro_units: 1,
            renewable_plants: 1,
            pumping_plants: 0,
            buses: 1,
            submarkets: 1,
            future_cost_enabled: true,
            thermal_unit_commitment_enabled: true,
            hydro_unit_commitment_enabled: true,
        }
    }

    fn two_plant_indexing() -> Indexing {
        let mut indexing = test_indexing();
        indexing.hydro_plant_entries.push(HydroPlantIndex {
            plant_idx: 1,
            submarket_idx: 0,
        });
        indexing
    }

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

    #[test]
    fn accessor_thermal_generation() {
        let indexing = test_indexing();
        let col_offsets = indexing.compute_column_offsets(3);
        let solution = test_solution(col_offsets.total, 0);
        let accessor = SolutionAccessor::new(&solution, &indexing, 3);

        // thermal_generation starts at offset 0
        // unit 0, period 0 -> index 0
        assert!((accessor.thermal_generation(0, 0) - 0.0).abs() < 1e-9);
        // unit 0, period 1 -> index 1
        assert!((accessor.thermal_generation(0, 1) - 1.0).abs() < 1e-9);
        // unit 1, period 0 -> index 3
        assert!((accessor.thermal_generation(1, 0) - 3.0).abs() < 1e-9);
    }

    #[test]
    fn accessor_hydro_generation() {
        let indexing = test_indexing();
        let col_offsets = indexing.compute_column_offsets(3);
        let solution = test_solution(col_offsets.total, 0);
        let accessor = SolutionAccessor::new(&solution, &indexing, 3);

        // hydro_generation starts after thermal_generation (2 units × 3 periods = 6)
        // unit 0, period 0 -> index 6
        assert!((accessor.hydro_generation(0, 0) - 6.0).abs() < 1e-9);
    }

    fn rows_of(rows: &[RowRef]) -> RowLayout {
        let constraints = ConstraintSet {
            linear_constraints: rows
                .iter()
                .map(|&row| LinearConstraint {
                    row,
                    name: String::new(),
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
        let indexing = test_indexing();
        let col_offsets = indexing.compute_column_offsets(3);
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
        let solution = test_solution(col_offsets.total, 6);
        let accessor = SolutionAccessor::new(&solution, &indexing, 3);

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
        let short = test_solution(col_offsets.total, 3);
        let accessor = SolutionAccessor::new(&short, &indexing, 3);
        assert_eq!(accessor.demand_balance_dual(&rows, 0, 1), Some(20.0));
        assert_eq!(accessor.demand_balance_dual(&rows, 0, 2), None);
    }

    /// A solve of the 24Barras LP and a vector of distinct duals, so that a swapped submarket,
    /// plant or period changes the value read. The oracle is the pre-ticket arithmetic: the demand
    /// rows start at 0 and the hydro balance rows after `submarkets * horizon`, each family
    /// submarket-major (or plant-major) over the horizon, and a position past the vector read 0.0.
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

        let mut checked = 0;
        for solution in [&solved, &distinct] {
            let accessor = SolutionAccessor::new(solution, &model.indexing, horizon);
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

    #[test]
    fn accessor_objective() {
        let indexing = test_indexing();
        let col_offsets = indexing.compute_column_offsets(3);
        let solution = test_solution(col_offsets.total, 0);
        let accessor = SolutionAccessor::new(&solution, &indexing, 3);

        assert!((accessor.objective() - 42.0).abs() < 1e-9);
    }

    #[test]
    fn hydro_volume_reads_horizon_plus_one_layout() {
        const H: usize = 3;
        let indexing = two_plant_indexing();
        let col_offsets = indexing.compute_column_offsets(H);
        let solution = test_solution(col_offsets.total, 0);
        let accessor = SolutionAccessor::new(&solution, &indexing, H);

        // slot 0 is the initial volume, slot H is the end of the last period, and
        // plant 1 starts at stride H + 1 (not H).
        for p in 0..2 {
            for slot in 0..=H {
                assert_eq!(
                    accessor.hydro_volume(p, slot),
                    (col_offsets.hydro_volume + p * (H + 1) + slot) as f64
                );
            }
        }
    }
}
