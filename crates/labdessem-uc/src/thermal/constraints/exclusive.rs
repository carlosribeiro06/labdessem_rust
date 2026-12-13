//! Startup/shutdown exclusivity constraint construction.

use crate::types::{UcConstraint, UcRowKind, UcRowRef, UcTerm, UcVarFamily, UcVarRef};

#[must_use]
pub fn build_startup_shutdown_exclusive_constraints(
    unit_count: usize,
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::with_capacity(unit_count * horizon);

    for unit_idx in 0..unit_count {
        for period in 0..horizon {
            let var_idx = unit_idx * horizon + period;

            constraints.push(UcConstraint::leq(
                UcRowRef::new(UcRowKind::ThermalStartupShutdownExclusive, unit_idx, period),
                vec![
                    UcTerm::new(UcVarRef::new(UcVarFamily::ThermalStartup, var_idx), 1.0),
                    UcTerm::new(UcVarRef::new(UcVarFamily::ThermalShutdown, var_idx), 1.0),
                ],
                1.0,
            ));
        }
    }

    constraints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_correct_count() {
        let constraints = build_startup_shutdown_exclusive_constraints(1, 3);
        assert_eq!(constraints.len(), 3);
    }

    #[test]
    fn constraint_is_leq() {
        let constraints = build_startup_shutdown_exclusive_constraints(1, 1);

        assert_eq!(
            constraints[0].sense,
            crate::types::ConstraintSense::LessOrEqual
        );
        assert_eq!(constraints[0].rhs, 1.0);
    }

    #[test]
    fn constraint_has_correct_terms() {
        let constraints = build_startup_shutdown_exclusive_constraints(1, 1);

        assert_eq!(constraints[0].terms.len(), 2);
        assert_eq!(constraints[0].terms[0].coefficient, 1.0);
        assert_eq!(constraints[0].terms[1].coefficient, 1.0);
    }

    #[test]
    fn terms_reference_typed_columns() {
        let constraints = build_startup_shutdown_exclusive_constraints(2, 3);

        assert_eq!(constraints.len(), 6);

        let expected = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)];
        for (idx, (constraint, (unit, period))) in constraints.iter().zip(expected).enumerate() {
            assert_eq!(
                constraint.row,
                UcRowRef::new(UcRowKind::ThermalStartupShutdownExclusive, unit, period)
            );
            assert_eq!(
                constraint.terms,
                vec![
                    UcTerm::new(UcVarRef::new(UcVarFamily::ThermalStartup, idx), 1.0),
                    UcTerm::new(UcVarRef::new(UcVarFamily::ThermalShutdown, idx), 1.0),
                ]
            );
        }
    }
}
