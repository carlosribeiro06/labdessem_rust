//! Common types, constants, and utilities for simulation stages.

use labdessem_model::{ColumnLayout, Model};

pub(crate) const NETWORK_FLOW_SLACK_PENALTY_PER_MW: f64 = 1_000_000.0;

/// Get model dimensions (variable count, constraint count).
pub(crate) fn model_dimensions(model: &Model) -> (usize, usize) {
    let variable_count = ColumnLayout::from_variables(&model.variables).num_cols();
    let constraint_count = model.constraints.linear_constraints.len();

    (variable_count, constraint_count)
}
