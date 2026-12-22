//! Network result types.

use std::collections::HashMap;

use labdessem_core::ids::{BranchId, BusId};
use labdessem_core::system::System;

use crate::topology::model::DcNetworkModel;

/// Maps flow cut keys to their constraint row indices in the LP model.
///
/// Each entry maps `(branch_idx, period)` to `(upper_row_idx, lower_row_idx)`
/// representing the indices of the upper and lower flow limit constraints.
#[derive(Debug, Clone, Default)]
pub struct FlowCutMapping {
    pub indices: HashMap<(usize, usize), (usize, usize)>,
}

/// Caller-owned buffers for the flow computation, built once per run and reused on every call.
///
/// Both vectors are period-major: `injections[p * B + bus_pos]` holds the net injection at the
/// non-slack bus `bus_pos` in period `p`, and `flows[p * L + branch_idx]` the flow of the branch at
/// `system.branches[branch_idx]`, with `T` periods, `B` non-slack buses and `L` branches. The
/// capacity reserved by [`FlowBuffers::new`] is `8 * T * (B + L)` bytes.
#[derive(Debug, Clone)]
pub struct FlowBuffers {
    pub(crate) injections: Vec<f64>,
    pub(crate) flows: Vec<f64>,
}

impl FlowBuffers {
    /// Reserve room for the injections (`T * B`) and the flows (`T * L`) of `system`.
    pub fn new(system: &System, dc_network: &DcNetworkModel) -> Self {
        let periods = system.horizon.periods;
        Self {
            injections: Vec::with_capacity(periods * dc_network.bus_count()),
            flows: Vec::with_capacity(periods * system.branches.len()),
        }
    }
}

/// First column of each injection family in the solution the flows are computed from.
///
/// Each field is the first column of its family in the model that produced the solution. A family
/// is contiguous, by entity and then by period: entity `e` in period `p` of a horizon of `T`
/// periods is at `start + e * T + p`. All four are required; there is no default, so a start left
/// at zero cannot read another family without notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjectionColumns {
    pub thermal_generation: usize,
    pub hydro_generation: usize,
    pub renewable_generation: usize,
    pub pumping: usize,
}

/// Represents a flow constraint violation on a branch.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowViolation {
    /// Position of the branch in `system.branches`.
    pub branch_idx: usize,
    pub branch_id: BranchId,
    pub branch_name: String,
    pub period: usize,
    pub flow_mw: f64,
    pub limit_mw: f64,
}

/// Line flow result for network output.
#[derive(Debug, Clone, PartialEq)]
pub struct LineFlowResult {
    pub branch_id: BranchId,
    pub branch_name: String,
    pub from_bus_name: String,
    pub to_bus_name: String,
    pub period: usize,
    pub flow_mw: f64,
    pub limit_mw: f64,
}

/// Record of a flow cut line added during iterations.
#[derive(Debug, Clone, PartialEq)]
pub struct AddedFlowCutLineResult {
    pub branch_id: BranchId,
    pub branch_name: String,
    pub from_bus_id: BusId,
    pub to_bus_id: BusId,
    pub flow_mw: f64,
    pub limit_mw: f64,
}

/// Constraint sense for network constraints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintSense {
    LessOrEqual,
    GreaterOrEqual,
    Equal,
}

/// A term in a network flow constraint. `key` identifies the LP column to the caller.
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkTerm<K> {
    pub key: K,
    pub coefficient: f64,
}

impl<K> NetworkTerm<K> {
    #[must_use]
    pub fn new(key: K, coefficient: f64) -> Self {
        Self { key, coefficient }
    }
}

/// A network constraint ready for LP/MILP integration.
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkConstraint<K> {
    pub name: String,
    pub terms: Vec<NetworkTerm<K>>,
    pub sense: ConstraintSense,
    pub rhs: f64,
}

impl<K> NetworkConstraint<K> {
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        terms: Vec<NetworkTerm<K>>,
        sense: ConstraintSense,
        rhs: f64,
    ) -> Self {
        Self {
            name: name.into(),
            terms,
            sense,
            rhs,
        }
    }

    #[must_use]
    pub fn leq(name: impl Into<String>, terms: Vec<NetworkTerm<K>>, rhs: f64) -> Self {
        Self::new(name, terms, ConstraintSense::LessOrEqual, rhs)
    }

    #[must_use]
    pub fn geq(name: impl Into<String>, terms: Vec<NetworkTerm<K>>, rhs: f64) -> Self {
        Self::new(name, terms, ConstraintSense::GreaterOrEqual, rhs)
    }

    #[must_use]
    pub fn eq(name: impl Into<String>, terms: Vec<NetworkTerm<K>>, rhs: f64) -> Self {
        Self::new(name, terms, ConstraintSense::Equal, rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_network_term_construction() {
        let term = NetworkTerm::new("x", 2.5);
        assert_eq!(term.key, "x");
        assert!((term.coefficient - 2.5).abs() < 1e-9);
    }

    #[test]
    fn test_network_constraint_leq() {
        let terms = vec![NetworkTerm::new("x", 1.0), NetworkTerm::new("y", -1.0)];
        let constraint = NetworkConstraint::leq("flow_upper", terms, 100.0);
        assert_eq!(constraint.sense, ConstraintSense::LessOrEqual);
        assert!((constraint.rhs - 100.0).abs() < 1e-9);
    }

    #[test]
    fn test_network_constraint_geq() {
        let terms = vec![NetworkTerm::new("p", 3.0)];
        let constraint = NetworkConstraint::geq("flow_lower", terms, -50.0);
        assert_eq!(constraint.sense, ConstraintSense::GreaterOrEqual);
        assert!((constraint.rhs - (-50.0)).abs() < 1e-9);
    }

    #[test]
    fn test_network_constraint_eq() {
        let terms = vec![NetworkTerm::new("balance", 1.0)];
        let constraint = NetworkConstraint::eq("balance", terms, 0.0);
        assert_eq!(constraint.sense, ConstraintSense::Equal);
    }

    #[test]
    fn test_constraint_sense_equality() {
        assert_eq!(ConstraintSense::LessOrEqual, ConstraintSense::LessOrEqual);
        assert_ne!(
            ConstraintSense::LessOrEqual,
            ConstraintSense::GreaterOrEqual
        );
    }
}
