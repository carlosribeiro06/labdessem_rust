//! Model to `LpTemplate` and `RowBatch` conversion.

use std::ops::Range;

use labdessem_model::{
    ColumnLayout, Model, VarFamily,
    constraints::{ConstraintSense, LinearConstraint},
    variables::VariableDomain as ModelVariableDomain,
};

use crate::{LpTemplate, RowBatch, SolverError, VariableDomain};

fn row_bounds(constraint: &LinearConstraint) -> (f64, f64) {
    match constraint.sense {
        ConstraintSense::Equal => (constraint.rhs, constraint.rhs),
        ConstraintSense::LessOrEqual => (f64::NEG_INFINITY, constraint.rhs),
        ConstraintSense::GreaterOrEqual => (constraint.rhs, f64::INFINITY),
    }
}

fn to_i32(value: usize) -> Result<i32, SolverError> {
    i32::try_from(value).map_err(|_| SolverError::InternalError {
        message: format!("{value} does not fit the i32 of a row batch"),
        error_code: None,
    })
}

/// Convert a `Model` to a pre-assembled `LpTemplate` in CSC format.
///
/// The template is ready to be loaded into a `SolverInterface` implementation.
///
/// # Errors
///
/// Returns the first of these, checked in this order: [`SolverError::UnknownObjectiveVariable`]
/// for an objective term whose index is past the end of its family, then
/// [`SolverError::UnknownVariable`] for a constraint term, in row and term order.
pub fn model_to_lp_template(model: &Model) -> Result<LpTemplate, SolverError> {
    let layout = ColumnLayout::from_variables(&model.variables);
    let num_cols = layout.num_cols();
    let num_rows = model.constraints.linear_constraints.len();

    // Build column bounds and domains
    let mut col_lower = Vec::with_capacity(num_cols);
    let mut col_upper = Vec::with_capacity(num_cols);
    let mut col_domains = Vec::with_capacity(num_cols);
    let mut objective = vec![0.0; num_cols];

    for family in VarFamily::ALL {
        for var in model.variables.family(family) {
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
        let Some(col) = layout.column(term.var) else {
            return Err(SolverError::UnknownObjectiveVariable { var: term.var });
        };
        objective[col] = term.coefficient;
    }

    // Build row bounds from constraints
    let mut row_lower = Vec::with_capacity(num_rows);
    let mut row_upper = Vec::with_capacity(num_rows);

    for constraint in &model.constraints.linear_constraints {
        let (lb, ub) = row_bounds(constraint);
        row_lower.push(lb);
        row_upper.push(ub);
    }

    // Build constraint matrix in COO format then convert to CSC
    let mut coo_entries: Vec<(usize, usize, f64)> = Vec::new();

    for (row_idx, constraint) in model.constraints.linear_constraints.iter().enumerate() {
        for term in &constraint.terms {
            let Some(col_idx) = layout.column(term.var) else {
                return Err(SolverError::UnknownVariable {
                    row: row_idx,
                    var: term.var,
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

/// Convert the rows `rows` of `model` to a `RowBatch`, encoded as `model_to_lp_template` encodes
/// them: the same bounds and coefficients, with the terms of each row ordered by column ascending
/// and, inside a column, in term order.
///
/// The buffers of `out` are cleared and refilled, so their capacity only grows. `out` is
/// unspecified after an error.
///
/// # Errors
///
/// [`SolverError::InvalidRowBatch`] when `rows` is not inside the rows of `model`, and
/// [`SolverError::UnknownVariable`] for a term whose index is past the end of its family, in row
/// and term order. [`SolverError::InternalError`] when an index does not fit an `i32`.
pub fn rows_to_row_batch(
    model: &Model,
    rows: Range<usize>,
    out: &mut RowBatch,
) -> Result<(), SolverError> {
    let constraints = &model.constraints.linear_constraints;
    let Some(selected) = constraints.get(rows.clone()) else {
        return Err(SolverError::InvalidRowBatch(format!(
            "rows {}..{} are not inside the {} rows of the model",
            rows.start,
            rows.end,
            constraints.len()
        )));
    };
    let layout = ColumnLayout::from_variables(&model.variables);

    out.num_rows = selected.len();
    out.row_starts.clear();
    out.col_indices.clear();
    out.values.clear();
    out.row_lower.clear();
    out.row_upper.clear();
    out.row_starts.push(0);
    for (offset, constraint) in selected.iter().enumerate() {
        let first_term = out.col_indices.len();
        for term in &constraint.terms {
            let Some(col) = layout.column(term.var) else {
                return Err(SolverError::UnknownVariable {
                    row: rows.start + offset,
                    var: term.var,
                });
            };
            out.col_indices.push(to_i32(col)?);
            out.values.push(term.coefficient);
        }
        sort_terms_by_column(
            &mut out.col_indices[first_term..],
            &mut out.values[first_term..],
        );
        out.row_starts.push(to_i32(out.col_indices.len())?);
        let (lower, upper) = row_bounds(constraint);
        out.row_lower.push(lower);
        out.row_upper.push(upper);
    }
    Ok(())
}

/// Stable sort of the terms of one row by column. A row already in column order, which the flow
/// cuts are unless they mix pumping and renewable terms, is left as it is without allocating.
fn sort_terms_by_column(cols: &mut [i32], values: &mut [f64]) {
    if cols.is_sorted() {
        return;
    }
    let mut terms: Vec<(i32, f64)> = cols.iter().copied().zip(values.iter().copied()).collect();
    terms.sort_by_key(|&(col, _)| col);
    for (position, (col, value)) in terms.into_iter().enumerate() {
        cols[position] = col;
        values[position] = value;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use labdessem_io::read_study_from_path;
    use labdessem_model::VarRef;
    use labdessem_model::constraints::LinearTerm;
    use labdessem_model::objective::ObjectiveTerm;
    use labdessem_model::variables::{Variable, Variables};
    use labdessem_model::{BoundSide, RowRef, SolveMode};
    use std::collections::BTreeMap;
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

    /// A reference one past the end of `ThermalGeneration`, which is not the last family: its
    /// global column would be the first column of the next family.
    fn out_of_range_var(model: &Model) -> VarRef {
        VarRef::new(
            VarFamily::ThermalGeneration,
            model.variables.thermal_generation.len(),
        )
    }

    #[test]
    fn out_of_range_term_is_typed_error() {
        let mut model = lp_model_24barras();
        let var = out_of_range_var(&model);
        model.constraints.linear_constraints[0]
            .terms
            .push(LinearTerm {
                var,
                coefficient: 1.0,
            });

        let error = model_to_lp_template(&model).expect_err("out of range term must fail");

        assert!(
            matches!(&error, SolverError::UnknownVariable { row: 0, var: v } if *v == var),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("unknown variable {var:?} in row 0")
        );
    }

    #[test]
    fn out_of_range_term_reports_its_row() {
        let mut model = lp_model_24barras();
        let var = out_of_range_var(&model);
        let row = model.constraints.linear_constraints.len() - 1;
        model.constraints.linear_constraints[row]
            .terms
            .push(LinearTerm {
                var,
                coefficient: 1.0,
            });

        let error = model_to_lp_template(&model).expect_err("out of range term must fail");

        assert!(
            matches!(&error, SolverError::UnknownVariable { row: r, var: v } if *r == row && *v == var),
            "{error:?}"
        );
    }

    #[test]
    fn out_of_range_objective_term_is_typed_error() {
        let mut model = lp_model_24barras();
        let var = out_of_range_var(&model);
        model.objective.terms.push(ObjectiveTerm {
            var,
            coefficient: 1.0,
        });

        let error = model_to_lp_template(&model).expect_err("out of range term must fail");

        assert!(
            matches!(&error, SolverError::UnknownObjectiveVariable { var: v } if *v == var),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("unknown variable {var:?} in the objective")
        );
    }

    #[test]
    fn conversion_checks_objective_then_constraints() {
        let mut model = lp_model_24barras();
        let constraint_var = out_of_range_var(&model);
        let objective_var = VarRef::new(
            VarFamily::HydroSpillage,
            model.variables.hydro_spillage.len(),
        );
        model.constraints.linear_constraints[0]
            .terms
            .push(LinearTerm {
                var: constraint_var,
                coefficient: 1.0,
            });
        model.objective.terms.push(ObjectiveTerm {
            var: objective_var,
            coefficient: 1.0,
        });

        let error = model_to_lp_template(&model).expect_err("objective term must fail");
        assert!(
            matches!(&error, SolverError::UnknownObjectiveVariable { var } if *var == objective_var),
            "{error:?}"
        );

        model.objective.terms.pop();
        let error = model_to_lp_template(&model).expect_err("constraint term must fail");
        assert!(
            matches!(&error, SolverError::UnknownVariable { row: 0, var } if *var == constraint_var),
            "{error:?}"
        );
    }

    fn slack(upper_bound: f64) -> Variable {
        Variable {
            lower_bound: 0.0,
            upper_bound: Some(upper_bound),
            domain: ModelVariableDomain::Continuous,
            fixed_value: None,
        }
    }

    fn milp_model_24barras_with_slacks() -> Model {
        let system = read_study_from_path(examples_24barras_path()).expect("should read case");
        let mut model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
        model.variables.network_flow_slack.push(slack(11.0));
        model.variables.operational_limit_slack.push(slack(13.0));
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
        let legacy_ids: Vec<Option<*const Variable>> = legacy
            .iter()
            .map(|&v| Some(std::ptr::from_ref(v)))
            .collect();

        let layout = ColumnLayout::from_variables(&model.variables);
        let mut layout_ids: Vec<Option<*const Variable>> = vec![None; layout.num_cols()];
        for family in VarFamily::ALL {
            for (idx, var) in model.variables.family(family).iter().enumerate() {
                let column = layout
                    .column(VarRef::new(family, idx))
                    .expect("index inside its family");
                layout_ids[column] = Some(std::ptr::from_ref(var));
            }
        }
        assert_eq!(layout_ids, legacy_ids);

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

        let position: BTreeMap<*const Variable, usize> = legacy
            .iter()
            .enumerate()
            .map(|(col, &v)| (std::ptr::from_ref(v), col))
            .collect();
        let mut expected: Vec<(usize, usize, u64)> = Vec::new();
        for (row, constraint) in model.constraints.linear_constraints.iter().enumerate() {
            for term in &constraint.terms {
                let variable = model
                    .variables
                    .get(term.var)
                    .expect("term inside its family");
                expected.push((
                    position[&std::ptr::from_ref(variable)],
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

    fn empty_batch() -> RowBatch {
        RowBatch {
            num_rows: 0,
            row_starts: Vec::new(),
            col_indices: Vec::new(),
            values: Vec::new(),
            row_lower: Vec::new(),
            row_upper: Vec::new(),
        }
    }

    fn push_row(model: &mut Model, sense: ConstraintSense, rhs: f64, terms: &[(VarRef, f64)]) {
        model.constraints.linear_constraints.push(LinearConstraint {
            row: RowRef::FlowCut {
                branch: 0,
                period: 0,
                side: BoundSide::Upper,
            },
            terms: terms
                .iter()
                .map(|&(var, coefficient)| LinearTerm { var, coefficient })
                .collect(),
            sense,
            rhs,
        });
    }

    /// The terms of `row` in the CSC of `template`: column ascending and, inside a column, in
    /// storage order.
    fn template_row_terms(template: &LpTemplate, row: usize) -> Vec<(usize, u64)> {
        let mut terms = Vec::new();
        for col in 0..template.num_cols {
            let nz = usize::try_from(template.col_starts[col]).unwrap()
                ..usize::try_from(template.col_starts[col + 1]).unwrap();
            for k in nz {
                if usize::try_from(template.row_indices[k]).unwrap() == row {
                    terms.push((col, template.values[k].to_bits()));
                }
            }
        }
        terms
    }

    #[test]
    fn rows_to_row_batch_matches_template_rows() {
        let mut model = lp_model_24barras();
        let first = model.constraints.linear_constraints.len() - 3;
        assert!(model.variables.thermal_generation.len() > 2);
        assert!(
            !model.variables.hydro_spillage.is_empty(),
            "the case has no spillage variable"
        );
        let thermal = |idx| VarRef::new(VarFamily::ThermalGeneration, idx);
        let spillage = VarRef::new(VarFamily::HydroSpillage, 0);
        // Terms out of column order and a repeated column, one row per sense, and a row without terms.
        push_row(
            &mut model,
            ConstraintSense::LessOrEqual,
            7.5,
            &[
                (spillage, 1.5),
                (thermal(1), -2.0),
                (thermal(0), 3.0),
                (thermal(1), 0.25),
            ],
        );
        push_row(
            &mut model,
            ConstraintSense::GreaterOrEqual,
            -4.0,
            &[(thermal(2), 1.0), (thermal(0), 1.0)],
        );
        push_row(
            &mut model,
            ConstraintSense::Equal,
            0.0,
            &[(spillage, -1.0), (thermal(0), 2.0)],
        );
        push_row(&mut model, ConstraintSense::LessOrEqual, 1.0, &[]);
        let end = model.constraints.linear_constraints.len();
        let template = model_to_lp_template(&model).expect("should convert");
        let mut batch = empty_batch();

        rows_to_row_batch(&model, first..end, &mut batch).expect("the rows are in the model");

        assert_eq!(batch.num_rows, end - first);
        assert_eq!(batch.validate(template.num_cols), Ok(()));
        for (i, row) in (first..end).enumerate() {
            assert_eq!(
                batch.row_lower[i].to_bits(),
                template.row_lower[row].to_bits(),
                "row {row} lower"
            );
            assert_eq!(
                batch.row_upper[i].to_bits(),
                template.row_upper[row].to_bits(),
                "row {row} upper"
            );
            let terms: Vec<(usize, u64)> = (batch.row_starts[i] as usize
                ..batch.row_starts[i + 1] as usize)
                .map(|k| (batch.col_indices[k] as usize, batch.values[k].to_bits()))
                .collect();
            assert_eq!(terms, template_row_terms(&template, row), "row {row} terms");
        }
    }

    #[test]
    fn rows_to_row_batch_rejects_out_of_range() {
        let mut model = lp_model_24barras();
        let rows = model.constraints.linear_constraints.len();
        let mut batch = empty_batch();
        for (start, end) in [(rows - 1, rows + 1), (rows + 1, rows + 2), (2, 1)] {
            let error = rows_to_row_batch(&model, start..end, &mut batch)
                .expect_err("the range is not inside the model");
            assert!(
                matches!(error, SolverError::InvalidRowBatch(_)),
                "{start}..{end}: {error:?}"
            );
        }

        let var = out_of_range_var(&model);
        push_row(&mut model, ConstraintSense::LessOrEqual, 1.0, &[(var, 1.0)]);
        let error = rows_to_row_batch(&model, rows - 1..rows + 1, &mut batch)
            .expect_err("the term is past its family");
        assert!(
            matches!(&error, SolverError::UnknownVariable { row, var: v } if *row == rows && *v == var),
            "{error:?}"
        );
    }
}
