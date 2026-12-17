//! Output preparation functions for converting solution data to writer format.

use std::collections::HashMap;

use labdessem_core::system::System;
use labdessem_model::{ColumnLayout, RowFamily, RowLayout, names};
use labdessem_simulation::SimulationError;
use labdessem_solver::{LpSolution, SolutionAccessor};

/// Build variable_values HashMap from solution for output writers. `columns` is the column layout
/// of the model that produced `solution`.
pub fn build_variable_values(
    system: &System,
    solution: &LpSolution,
    columns: &ColumnLayout,
) -> HashMap<String, f64> {
    let horizon = system.horizon.periods;
    let accessor = SolutionAccessor::new(solution, columns, horizon);

    let mut variable_values = HashMap::new();

    // Thermal generation
    let mut unit_idx = 0;
    for plant in &system.thermal_plants {
        for unit in &plant.units {
            for period in 0..horizon {
                let name = names::thermal_generation_name(&plant.name, &unit.name, period);
                variable_values.insert(name, accessor.thermal_generation(unit_idx, period));
            }
            unit_idx += 1;
        }
    }

    // Hydro generation, turbining, commitment
    let mut hydro_unit_idx = 0;
    for plant in &system.hydro_plants {
        for group in &plant.groups {
            for unit in &group.units {
                for period in 0..horizon {
                    variable_values.insert(
                        names::hydro_generation_name(&plant.name, &group.name, &unit.name, period),
                        accessor.hydro_generation(hydro_unit_idx, period),
                    );
                    variable_values.insert(
                        names::hydro_turbining_name(&plant.name, &group.name, &unit.name, period),
                        accessor.hydro_turbining(hydro_unit_idx, period),
                    );
                    variable_values.insert(
                        names::hydro_commitment_name(&plant.name, &group.name, &unit.name, period),
                        accessor.hydro_commitment(hydro_unit_idx, period),
                    );
                }
                hydro_unit_idx += 1;
            }
        }
    }

    // Hydro spillage, diversion, volume
    for (plant_idx, plant) in system.hydro_plants.iter().enumerate() {
        for period in 0..horizon {
            variable_values.insert(
                names::hydro_spillage_name(&plant.name, period),
                accessor.hydro_spillage(plant_idx, period),
            );
            variable_values.insert(
                names::hydro_diversion_name(&plant.name, period),
                accessor.hydro_diversion(plant_idx, period),
            );
        }
        for period in 0..=horizon {
            variable_values.insert(
                names::hydro_volume_name(&plant.name, period),
                accessor.hydro_volume(plant_idx, period),
            );
        }
    }

    // Pumping
    for (plant_idx, plant) in system.pumping_plants.iter().enumerate() {
        for period in 0..horizon {
            variable_values.insert(
                names::pumping_name(&plant.name, period),
                accessor.pumping(plant_idx, period),
            );
        }
    }

    // Renewable
    for (plant_idx, plant) in system.renewable_plants.iter().enumerate() {
        for period in 0..horizon {
            variable_values.insert(
                names::renewable_generation_name(&plant.name, period),
                accessor.renewable_generation(plant_idx, period),
            );
        }
    }

    variable_values
}

/// Build constraint_duals HashMap from solution for output writers. `columns` and `rows` are the
/// column and row layouts of the model that produced `solution`; a balance row without a dual is a
/// `MissingDualRow` error.
pub fn build_constraint_duals(
    system: &System,
    solution: &LpSolution,
    columns: &ColumnLayout,
    rows: &RowLayout,
) -> Result<HashMap<String, f64>, SimulationError> {
    let horizon = system.horizon.periods;
    let accessor = SolutionAccessor::new(solution, columns, horizon);

    let mut constraint_duals = HashMap::new();

    for (submarket_idx, submarket) in system.submarkets.iter().enumerate() {
        for period in 0..horizon {
            let name = names::demand_balance_constraint_name(&submarket.name, period);
            let dual = accessor
                .demand_balance_dual(rows, submarket_idx, period)
                .ok_or(SimulationError::MissingDualRow {
                    family: RowFamily::DemandBalance,
                    index: submarket_idx,
                    period,
                })?;
            constraint_duals.insert(name, dual);
        }
    }

    for (plant_idx, plant) in system.hydro_plants.iter().enumerate() {
        for period in 0..horizon {
            let name = names::hydro_balance_constraint_name(&plant.name, period);
            let dual = accessor.hydro_balance_dual(rows, plant_idx, period).ok_or(
                SimulationError::MissingDualRow {
                    family: RowFamily::HydroBalance,
                    index: plant_idx,
                    period,
                },
            )?;
            constraint_duals.insert(name, dual);
        }
    }

    Ok(constraint_duals)
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::path::PathBuf;

    use super::build_constraint_duals;
    use labdessem_core::system::System;
    use labdessem_io::read_study_from_path;
    use labdessem_model::{ColumnLayout, Model, RowFamily, RowLayout, SolveMode, names};
    use labdessem_simulation::SimulationError;
    use labdessem_solver::LpSolution;

    fn case_layouts_and_system() -> (System, ColumnLayout, RowLayout) {
        let case = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
        let system = read_study_from_path(case).expect("24Barras should be readable");
        let model = Model::from_system(&system, SolveMode::LinearProgrammingWithFixedCommitment);
        let columns = ColumnLayout::from_variables(&model.variables);
        let rows = RowLayout::from_constraints(&model.constraints, system.horizon.periods)
            .expect("the model rows are in layout order");
        (system, columns, rows)
    }

    fn solution_with(dual: Vec<f64>) -> LpSolution {
        LpSolution {
            objective: 0.0,
            primal: Vec::new(),
            dual,
            reduced_costs: Vec::new(),
            iterations: 0,
            solve_time_seconds: 0.0,
        }
    }

    #[test]
    fn constraint_duals_are_keyed_by_the_balance_rows() {
        let (system, columns, rows) = case_layouts_and_system();
        let horizon = system.horizon.periods;
        let (submarkets, plants) = (system.submarkets.len(), system.hydro_plants.len());
        assert!(submarkets > 1 && plants > 1 && horizon > 1);
        let dual: Vec<f64> = (0..rows.num_rows())
            .map(|row| 1.0 + 0.125 * row as f64)
            .collect();

        let duals =
            build_constraint_duals(&system, &solution_with(dual.clone()), &columns, &rows).unwrap();

        assert_eq!(duals.len(), (submarkets + plants) * horizon);
        for (s, submarket) in system.submarkets.iter().enumerate() {
            for p in 0..horizon {
                let name = names::demand_balance_constraint_name(&submarket.name, p);
                assert_eq!(duals[&name].to_bits(), dual[s * horizon + p].to_bits());
            }
        }
        for (h, plant) in system.hydro_plants.iter().enumerate() {
            for p in 0..horizon {
                let name = names::hydro_balance_constraint_name(&plant.name, p);
                let row = submarkets * horizon + h * horizon + p;
                assert_eq!(duals[&name].to_bits(), dual[row].to_bits());
            }
        }
    }

    #[test]
    fn constraint_duals_without_a_balance_row_are_missing_dual_row() {
        let (system, columns, rows) = case_layouts_and_system();
        let horizon = system.horizon.periods;
        let demand_rows = system.submarkets.len() * horizon;

        let no_hydro = solution_with(vec![1.0; demand_rows]);
        assert!(matches!(
            build_constraint_duals(&system, &no_hydro, &columns, &rows),
            Err(SimulationError::MissingDualRow {
                family: RowFamily::HydroBalance,
                index: 0,
                period: 0,
            })
        ));

        let short_demand = solution_with(vec![1.0; demand_rows - 1]);
        assert!(matches!(
            build_constraint_duals(&system, &short_demand, &columns, &rows),
            Err(SimulationError::MissingDualRow {
                family: RowFamily::DemandBalance,
                index,
                period,
            }) if index == system.submarkets.len() - 1 && period == horizon - 1
        ));
    }
}
