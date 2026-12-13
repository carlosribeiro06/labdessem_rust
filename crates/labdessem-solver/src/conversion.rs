//! Model to `LpTemplate` conversion.

use std::collections::HashMap;

use labdessem_model::{
    ColumnLayout, Model, VarFamily, constraints::ConstraintSense,
    variables::VariableDomain as ModelVariableDomain,
};

use crate::{LpTemplate, SolverError, VariableDomain};

/// Convert a `Model` to a pre-assembled `LpTemplate` in CSC format.
///
/// The template is ready to be loaded into a `SolverInterface` implementation.
///
/// # Errors
///
/// Returns the first of these, checked in this order: [`SolverError::DuplicateVariable`] for two
/// columns with one name, [`SolverError::UnknownObjectiveVariable`] for an objective term whose
/// name is no column, and [`SolverError::UnknownVariable`] for a constraint term whose name is no
/// column.
pub fn model_to_lp_template(model: &Model) -> Result<LpTemplate, SolverError> {
    let layout = ColumnLayout::from_variables(&model.variables);
    let num_cols = layout.num_cols();
    let num_rows = model.constraints.linear_constraints.len();

    // Build name → column index mapping, column bounds and domains
    let mut var_name_to_col: HashMap<&str, usize> = HashMap::with_capacity(num_cols);
    let mut col_lower = Vec::with_capacity(num_cols);
    let mut col_upper = Vec::with_capacity(num_cols);
    let mut col_domains = Vec::with_capacity(num_cols);
    let mut objective = vec![0.0; num_cols];

    for family in VarFamily::ALL {
        for var in model.variables.family(family) {
            if var_name_to_col
                .insert(var.name.as_str(), col_lower.len())
                .is_some()
            {
                return Err(SolverError::DuplicateVariable {
                    name: var.name.clone(),
                });
            }

            let lb = var.fixed_value.unwrap_or(var.lower_bound);
            let ub = var
                .fixed_value
                .unwrap_or_else(|| var.upper_bound.unwrap_or(f64::INFINITY));
            col_lower.push(lb);
            col_upper.push(ub);

            let domain = match var.domain {
                ModelVariableDomain::Continuous => VariableDomain::Continuous,
                ModelVariableDomain::Binary => VariableDomain::Binary,
            };
            col_domains.push(domain);
        }
    }
    debug_assert_eq!(col_lower.len(), num_cols);

    // Fill objective coefficients
    for term in &model.objective.terms {
        let Some(&col) = var_name_to_col.get(term.variable.as_str()) else {
            return Err(SolverError::UnknownObjectiveVariable {
                name: term.variable.clone(),
            });
        };
        objective[col] = term.coefficient;
    }

    // Build row bounds from constraints
    let mut row_lower = Vec::with_capacity(num_rows);
    let mut row_upper = Vec::with_capacity(num_rows);

    for constraint in &model.constraints.linear_constraints {
        let (lb, ub) = match constraint.sense {
            ConstraintSense::Equal => (constraint.rhs, constraint.rhs),
            ConstraintSense::LessOrEqual => (f64::NEG_INFINITY, constraint.rhs),
            ConstraintSense::GreaterOrEqual => (constraint.rhs, f64::INFINITY),
        };
        row_lower.push(lb);
        row_upper.push(ub);
    }

    // Build constraint matrix in COO format then convert to CSC
    let mut coo_entries: Vec<(usize, usize, f64)> = Vec::new();

    for (row_idx, constraint) in model.constraints.linear_constraints.iter().enumerate() {
        for term in &constraint.terms {
            let Some(&col_idx) = var_name_to_col.get(term.variable.as_str()) else {
                return Err(SolverError::UnknownVariable {
                    constraint: constraint.name.clone(),
                    name: term.variable.clone(),
                });
            };
            coo_entries.push((row_idx, col_idx, term.coefficient));
        }
    }

    // Convert COO to CSC by sorting column-major
    coo_entries.sort_by_key(|&(row, col, _)| (col, row));

    let num_nz = coo_entries.len();
    let mut col_starts = vec![0i32; num_cols + 1];
    let mut row_indices = Vec::with_capacity(num_nz);
    let mut values = Vec::with_capacity(num_nz);

    let mut current_col = 0;
    for &(row, col, val) in &coo_entries {
        while current_col < col {
            current_col += 1;
            // DEBT(DEBT-002): usize->i32 cast of HiGHS CSC column start — payoff: checked conversion (E6, tickets 069-071)
            #[allow(
                clippy::cast_possible_wrap,
                reason = "DEBT-002: HiGHS CSC indices are i32 and the model is far below 2^31 non-zeros"
            )]
            {
                col_starts[current_col] = row_indices.len() as i32;
            }
        }
        // DEBT(DEBT-002): usize->i32 cast of HiGHS CSC row index — payoff: checked conversion (E6, tickets 069-071)
        #[allow(
            clippy::cast_possible_wrap,
            reason = "DEBT-002: HiGHS CSC indices are i32 and the model is far below 2^31 rows"
        )]
        row_indices.push(row as i32);
        values.push(val);
    }
    while current_col < num_cols {
        current_col += 1;
        // DEBT(DEBT-002): usize->i32 cast of HiGHS CSC column start — payoff: checked conversion (E6, tickets 069-071)
        #[allow(
            clippy::cast_possible_wrap,
            reason = "DEBT-002: HiGHS CSC indices are i32 and the model is far below 2^31 non-zeros"
        )]
        {
            col_starts[current_col] = row_indices.len() as i32;
        }
    }

    Ok(LpTemplate {
        num_cols,
        num_rows,
        num_nz,
        col_starts,
        row_indices,
        values,
        col_lower,
        col_upper,
        objective,
        row_lower,
        row_upper,
        col_domains,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use labdessem_io::read_study_from_path;
    use labdessem_model::SolveMode;
    use labdessem_model::VarRef;
    use labdessem_model::constraints::LinearTerm;
    use labdessem_model::objective::ObjectiveTerm;
    use labdessem_model::variables::{Variable, Variables};
    use std::path::PathBuf;

    fn examples_24barras_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras")
    }

    #[test]
    fn model_to_template_validates() {
        let model = lp_model_24barras();

        let template = model_to_lp_template(&model).expect("should convert");

        assert!(
            template.validate().is_ok(),
            "template should validate: {:?}",
            template.validate()
        );
    }

    #[test]
    fn model_to_template_dimensions() {
        let model = lp_model_24barras();

        let template = model_to_lp_template(&model).expect("should convert");

        assert!(template.num_cols > 0, "should have columns");
        assert!(template.num_rows > 0, "should have rows");
        assert!(template.num_nz > 0, "should have non-zeros");
    }

    fn lp_model_24barras() -> Model {
        let system = read_study_from_path(examples_24barras_path()).expect("should read case");
        Model::from_system(&system, SolveMode::LinearProgramming)
    }

    fn unknown_constraint_term() -> LinearTerm {
        LinearTerm {
            variable: "nao_existe".to_owned(),
            coefficient: 1.0,
        }
    }

    fn unknown_objective_term() -> ObjectiveTerm {
        ObjectiveTerm {
            variable: "nao_existe".to_owned(),
            coefficient: 1.0,
        }
    }

    fn push_duplicate_column(model: &mut Model, thermal_idx: usize) -> String {
        let copy = model.variables.thermal_generation[thermal_idx].clone();
        let name = copy.name.clone();
        model.variables.network_flow_slack.push(copy);
        name
    }

    #[test]
    fn unknown_constraint_term_is_typed_error() {
        let mut model = lp_model_24barras();
        model.constraints.linear_constraints[0]
            .terms
            .push(unknown_constraint_term());
        let first_row = model.constraints.linear_constraints[0].name.clone();

        let error = model_to_lp_template(&model).expect_err("unknown term must fail");

        assert!(
            matches!(
                &error,
                SolverError::UnknownVariable { constraint, name }
                    if *constraint == first_row && name == "nao_existe"
            ),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("unknown variable 'nao_existe' in constraint '{first_row}'")
        );
    }

    #[test]
    fn duplicate_column_name_is_typed_error() {
        let mut model = lp_model_24barras();
        let copied = push_duplicate_column(&mut model, 0);

        let error = model_to_lp_template(&model).expect_err("repeated name must fail");

        assert!(
            matches!(&error, SolverError::DuplicateVariable { name } if *name == copied),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("two columns share the name '{copied}'")
        );
    }

    #[test]
    fn unknown_objective_term_is_typed_error() {
        let mut model = lp_model_24barras();
        model.objective.terms.push(unknown_objective_term());

        let error = model_to_lp_template(&model).expect_err("unknown term must fail");

        assert!(
            matches!(
                &error,
                SolverError::UnknownObjectiveVariable { name } if name == "nao_existe"
            ),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "unknown variable 'nao_existe' in the objective"
        );
    }

    #[test]
    fn conversion_checks_duplicates_then_objective_then_constraints() {
        let mut model = lp_model_24barras();
        model.constraints.linear_constraints[0]
            .terms
            .push(unknown_constraint_term());
        model.objective.terms.push(unknown_objective_term());

        let error = model_to_lp_template(&model).expect_err("objective term must fail");
        assert!(
            matches!(&error, SolverError::UnknownObjectiveVariable { .. }),
            "{error:?}"
        );

        let copied = push_duplicate_column(&mut model, 1);
        let error = model_to_lp_template(&model).expect_err("repeated name must fail");
        assert!(
            matches!(&error, SolverError::DuplicateVariable { name } if *name == copied),
            "{error:?}"
        );
    }

    fn slack(name: &str, upper_bound: f64) -> Variable {
        Variable {
            name: name.to_owned(),
            lower_bound: 0.0,
            upper_bound: Some(upper_bound),
            domain: ModelVariableDomain::Continuous,
            fixed_value: None,
        }
    }

    fn milp_model_24barras_with_slacks() -> Model {
        let system = read_study_from_path(examples_24barras_path()).expect("should read case");
        let mut model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
        model
            .variables
            .network_flow_slack
            .push(slack("flow_slack_probe", 11.0));
        model
            .variables
            .operational_limit_slack
            .push(slack("limit_slack_probe", 13.0));
        model
    }

    fn legacy_order(vars: &Variables) -> Vec<&Variable> {
        [
            &vars.thermal_generation,
            &vars.hydro_generation,
            &vars.hydro_turbining,
            &vars.hydro_spillage,
            &vars.hydro_diversion,
            &vars.pumping,
            &vars.hydro_volume,
            &vars.future_cost,
            &vars.renewable_generation,
            &vars.interchange,
            &vars.thermal_commitment,
            &vars.thermal_startup,
            &vars.thermal_shutdown,
            &vars.hydro_commitment,
            &vars.network_flow_slack,
            &vars.operational_limit_slack,
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    #[test]
    fn layout_column_order_matches_legacy_collect_order() {
        let model = milp_model_24barras_with_slacks();
        let legacy = legacy_order(&model.variables);
        let legacy_names: Vec<Option<&str>> =
            legacy.iter().map(|v| Some(v.name.as_str())).collect();

        let layout = ColumnLayout::from_variables(&model.variables);
        let mut layout_names: Vec<Option<&str>> = vec![None; layout.num_cols()];
        for family in VarFamily::ALL {
            for (idx, var) in model.variables.family(family).iter().enumerate() {
                let column = layout
                    .column(VarRef::new(family, idx))
                    .expect("index inside its family");
                layout_names[column] = Some(var.name.as_str());
            }
        }
        assert_eq!(layout_names, legacy_names);

        let template = model_to_lp_template(&model).expect("should convert");
        assert_eq!(template.num_cols, legacy.len());
        let bits = |values: &[f64]| values.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let lower: Vec<f64> = legacy
            .iter()
            .map(|v| v.fixed_value.unwrap_or(v.lower_bound))
            .collect();
        let upper: Vec<f64> = legacy
            .iter()
            .map(|v| {
                v.fixed_value
                    .unwrap_or(v.upper_bound.unwrap_or(f64::INFINITY))
            })
            .collect();
        assert_eq!(bits(&template.col_lower), bits(&lower));
        assert_eq!(bits(&template.col_upper), bits(&upper));
        let domains: Vec<VariableDomain> = legacy
            .iter()
            .map(|v| match v.domain {
                ModelVariableDomain::Continuous => VariableDomain::Continuous,
                ModelVariableDomain::Binary => VariableDomain::Binary,
            })
            .collect();
        assert_eq!(template.col_domains, domains);

        let position: HashMap<&str, usize> = legacy
            .iter()
            .enumerate()
            .map(|(col, v)| (v.name.as_str(), col))
            .collect();
        let mut expected: Vec<(usize, usize, u64)> = Vec::new();
        for (row, constraint) in model.constraints.linear_constraints.iter().enumerate() {
            for term in &constraint.terms {
                expected.push((
                    position[term.variable.as_str()],
                    row,
                    term.coefficient.to_bits(),
                ));
            }
        }
        expected.sort_by_key(|&(col, row, _)| (col, row));
        let mut actual: Vec<(usize, usize, u64)> = Vec::new();
        for col in 0..template.num_cols {
            let nz = usize::try_from(template.col_starts[col]).unwrap()
                ..usize::try_from(template.col_starts[col + 1]).unwrap();
            for k in nz {
                actual.push((
                    col,
                    usize::try_from(template.row_indices[k]).unwrap(),
                    template.values[k].to_bits(),
                ));
            }
        }
        assert_eq!(actual, expected);
    }
}
