//! Shared types for unit commitment formulation.

/// Domain of a commitment variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitmentDomain {
    /// Binary variable in MILP.
    Binary,
    /// Continuous variable with fixed value (for LP-FIXED mode).
    Fixed(i8),
    /// Not created (for LP mode without commitment).
    Inactive,
}

impl CommitmentDomain {
    #[must_use]
    pub fn fixed_value(&self) -> Option<f64> {
        if let Self::Fixed(v) = self {
            Some(f64::from(*v))
        } else {
            None
        }
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Inactive)
    }
}

/// A unit commitment variable.
#[derive(Debug, Clone, PartialEq)]
pub struct UcVariable {
    pub lower_bound: f64,
    pub upper_bound: f64,
    pub domain: CommitmentDomain,
}

impl UcVariable {
    /// Create a new binary commitment variable.
    #[must_use]
    pub fn binary() -> Self {
        Self {
            lower_bound: 0.0,
            upper_bound: 1.0,
            domain: CommitmentDomain::Binary,
        }
    }

    /// Create a new fixed commitment variable.
    #[must_use]
    pub fn fixed(value: i8) -> Self {
        Self {
            lower_bound: 0.0,
            upper_bound: 1.0,
            domain: CommitmentDomain::Fixed(value),
        }
    }

    /// Create a new continuous variable in [0, 1] (for startup variables in MILP).
    #[must_use]
    pub fn unit_interval() -> Self {
        Self {
            lower_bound: 0.0,
            upper_bound: 1.0,
            domain: CommitmentDomain::Binary,
        }
    }
}

/// Constraint sense.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintSense {
    /// ≤
    LessOrEqual,
    /// ≥
    GreaterOrEqual,
    /// =
    Equal,
}

/// Family of a model variable that a UC constraint refers to.
///
/// A local mirror of the model's variable families, so that this crate does not depend on the
/// model crate; the model maps each variant to its own family by a total `match`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UcVarFamily {
    ThermalGeneration,
    ThermalCommitment,
    ThermalStartup,
    ThermalShutdown,
    HydroGeneration,
    HydroCommitment,
}

/// A variable named by its family and its index inside that family.
///
/// Every family the UC constraints touch is laid out unit by unit, `horizon` variables per unit,
/// in the order of the units the constructor builds (`0..unit_count`, or the unit slice it
/// receives), so the index is `unit_idx * horizon + period`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UcVarRef {
    pub family: UcVarFamily,
    idx: u32,
}

impl UcVarRef {
    #[must_use]
    pub fn new(family: UcVarFamily, idx: usize) -> Self {
        debug_assert!(
            u32::try_from(idx).is_ok(),
            "UcVarRef index {idx} exceeds u32"
        );
        Self {
            family,
            idx: idx as u32,
        }
    }

    #[must_use]
    pub fn idx(self) -> usize {
        self.idx as usize
    }
}

/// A term in a linear constraint.
#[derive(Debug, Clone, PartialEq)]
pub struct UcTerm {
    pub var: UcVarRef,
    pub coefficient: f64,
}

impl UcTerm {
    #[must_use]
    pub fn new(var: UcVarRef, coefficient: f64) -> Self {
        Self { var, coefficient }
    }
}

/// Kind of a UC constraint row, one variant per constraint family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UcRowKind {
    ThermalInitialOnFix,
    ThermalInitialOffFix,
    ThermalMinUp,
    ThermalMinDown,
    ThermalTransition,
    ThermalStartupShutdownExclusive,
    ThermalRampLower,
    ThermalRampUpper,
    HydroChannelingUpper,
    HydroChannelingLower,
}

/// A constraint row named by its kind, the unit and the period.
///
/// `unit` is the 0-based position of the unit in the order the constructor builds them
/// (`0..unit_count`, or the unit slice it receives) and `period` is 0-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UcRowRef {
    pub kind: UcRowKind,
    unit: u32,
    period: u32,
}

impl UcRowRef {
    #[must_use]
    pub fn new(kind: UcRowKind, unit: usize, period: usize) -> Self {
        debug_assert!(
            u32::try_from(unit).is_ok() && u32::try_from(period).is_ok(),
            "UcRowRef unit {unit} or period {period} exceeds u32"
        );
        Self {
            kind,
            unit: unit as u32,
            period: period as u32,
        }
    }

    #[must_use]
    pub fn unit(self) -> usize {
        self.unit as usize
    }

    #[must_use]
    pub fn period(self) -> usize {
        self.period as usize
    }
}

/// A linear constraint in unit commitment formulation.
#[derive(Debug, Clone, PartialEq)]
pub struct UcConstraint {
    pub row: UcRowRef,
    pub terms: Vec<UcTerm>,
    pub sense: ConstraintSense,
    pub rhs: f64,
}

impl UcConstraint {
    #[must_use]
    pub fn new(row: UcRowRef, terms: Vec<UcTerm>, sense: ConstraintSense, rhs: f64) -> Self {
        Self {
            row,
            terms,
            sense,
            rhs,
        }
    }

    /// Create an equality constraint.
    #[must_use]
    pub fn equal(row: UcRowRef, terms: Vec<UcTerm>, rhs: f64) -> Self {
        Self::new(row, terms, ConstraintSense::Equal, rhs)
    }

    /// Create a less-or-equal constraint.
    #[must_use]
    pub fn leq(row: UcRowRef, terms: Vec<UcTerm>, rhs: f64) -> Self {
        Self::new(row, terms, ConstraintSense::LessOrEqual, rhs)
    }

    /// Create a greater-or-equal constraint.
    #[must_use]
    pub fn geq(row: UcRowRef, terms: Vec<UcTerm>, rhs: f64) -> Self {
        Self::new(row, terms, ConstraintSense::GreaterOrEqual, rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commitment_domain_fixed_value() {
        assert_eq!(CommitmentDomain::Binary.fixed_value(), None);
        assert_eq!(CommitmentDomain::Fixed(1).fixed_value(), Some(1.0));
        assert_eq!(CommitmentDomain::Fixed(0).fixed_value(), Some(0.0));
        assert_eq!(CommitmentDomain::Inactive.fixed_value(), None);
    }

    #[test]
    fn commitment_domain_is_active() {
        assert!(CommitmentDomain::Binary.is_active());
        assert!(CommitmentDomain::Fixed(1).is_active());
        assert!(!CommitmentDomain::Inactive.is_active());
    }

    #[test]
    fn uc_variable_binary() {
        let var = UcVariable::binary();
        assert_eq!(var.lower_bound, 0.0);
        assert_eq!(var.upper_bound, 1.0);
        assert_eq!(var.domain, CommitmentDomain::Binary);
    }

    #[test]
    fn uc_variable_fixed() {
        let var = UcVariable::fixed(1);
        assert_eq!(var.lower_bound, 0.0);
        assert_eq!(var.upper_bound, 1.0);
        assert_eq!(var.domain, CommitmentDomain::Fixed(1));
    }

    #[test]
    fn uc_variable_unit_interval() {
        let var = UcVariable::unit_interval();
        assert_eq!(var.lower_bound, 0.0);
        assert_eq!(var.upper_bound, 1.0);
        assert_eq!(var.domain, CommitmentDomain::Binary);
    }

    #[test]
    fn uc_constraint_constructors() {
        let row = UcRowRef::new(UcRowKind::ThermalTransition, 1, 2);
        let terms = vec![
            UcTerm::new(UcVarRef::new(UcVarFamily::ThermalCommitment, 5), 1.0),
            UcTerm::new(UcVarRef::new(UcVarFamily::ThermalStartup, 6), -1.0),
        ];

        let eq = UcConstraint::equal(row, terms.clone(), 0.0);
        assert_eq!(eq.sense, ConstraintSense::Equal);
        assert_eq!(eq.row, row);
        assert_eq!(eq.terms, terms);
        assert_eq!(eq.rhs, 0.0);

        let leq = UcConstraint::leq(row, terms.clone(), 1.0);
        assert_eq!(leq.sense, ConstraintSense::LessOrEqual);
        assert_eq!(leq.row, row);
        assert_eq!(leq.terms, terms);
        assert_eq!(leq.rhs, 1.0);

        let geq = UcConstraint::geq(row, terms.clone(), -1.0);
        assert_eq!(geq.sense, ConstraintSense::GreaterOrEqual);
        assert_eq!(geq.row, row);
        assert_eq!(geq.terms, terms);
        assert_eq!(geq.rhs, -1.0);
    }

    #[test]
    fn var_ref_round_trips_family_and_index() {
        let var = UcVarRef::new(UcVarFamily::HydroCommitment, 7);
        assert_eq!(var.family, UcVarFamily::HydroCommitment);
        assert_eq!(var.idx(), 7);
        assert_ne!(var, UcVarRef::new(UcVarFamily::HydroGeneration, 7));
        assert_ne!(var, UcVarRef::new(UcVarFamily::HydroCommitment, 8));
    }

    #[test]
    fn row_ref_round_trips_unit_and_period() {
        let row = UcRowRef::new(UcRowKind::HydroChannelingLower, 3, 11);
        assert_eq!(row.kind, UcRowKind::HydroChannelingLower);
        assert_eq!(row.unit(), 3);
        assert_eq!(row.period(), 11);
        assert_ne!(row, UcRowRef::new(UcRowKind::HydroChannelingLower, 11, 3));
        assert_ne!(row, UcRowRef::new(UcRowKind::HydroChannelingUpper, 3, 11));
    }
}
