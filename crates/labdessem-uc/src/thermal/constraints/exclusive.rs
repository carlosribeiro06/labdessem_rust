//! Startup/shutdown exclusivity constraint construction.

use crate::types::{UcConstraint, UcRowKind, UcRowRef, UcTerm, UcVarFamily, UcVarRef};

pub struct ThermalUnitExclusiveInfo<'a> {
    pub plant_name: &'a str,
    pub unit_name: &'a str,
}

#[must_use]
pub fn build_startup_shutdown_exclusive_constraints(
    units: &[ThermalUnitExclusiveInfo<'_>],
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::with_capacity(units.len() * horizon);

    for (unit_idx, unit) in units.iter().enumerate() {
        for period in 0..horizon {
            let var_idx = unit_idx * horizon + period;

            constraints.push(UcConstraint::leq(
                UcRowRef::new(UcRowKind::ThermalStartupShutdownExclusive, unit_idx, period),
                format!(
                    "thermal_startup_shutdown_exclusive[p={},u={},t={}]",
                    unit.plant_name,
                    unit.unit_name,
                    period + 1
                ),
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

    fn sample_units() -> Vec<ThermalUnitExclusiveInfo<'static>> {
        vec![ThermalUnitExclusiveInfo {
            plant_name: "UTE1",
            unit_name: "UTE1-1",
        }]
    }

    #[test]
    fn builds_correct_count() {
        let constraints = build_startup_shutdown_exclusive_constraints(&sample_units(), 3);
        assert_eq!(constraints.len(), 3);
    }

    #[test]
    fn constraint_is_leq() {
        let constraints = build_startup_shutdown_exclusive_constraints(&sample_units(), 1);

        assert_eq!(
            constraints[0].sense,
            crate::types::ConstraintSense::LessOrEqual
        );
        assert_eq!(constraints[0].rhs, 1.0);
    }

    #[test]
    fn constraint_has_correct_terms() {
        let constraints = build_startup_shutdown_exclusive_constraints(&sample_units(), 1);

        assert_eq!(constraints[0].terms.len(), 2);
        assert_eq!(constraints[0].terms[0].coefficient, 1.0);
        assert_eq!(constraints[0].terms[1].coefficient, 1.0);
    }

    #[test]
    fn terms_reference_typed_columns() {
        let units = [
            ThermalUnitExclusiveInfo {
                plant_name: "UTE1",
                unit_name: "UTE1-1",
            },
            ThermalUnitExclusiveInfo {
                plant_name: "UTE2",
                unit_name: "UTE2-1",
            },
        ];
        let constraints = build_startup_shutdown_exclusive_constraints(&units, 3);

        assert_eq!(constraints.len(), 6);

        let row = &constraints[5];
        assert_eq!(
            row.row,
            UcRowRef::new(UcRowKind::ThermalStartupShutdownExclusive, 1, 2)
        );
        assert_eq!(
            row.terms,
            vec![
                UcTerm::new(UcVarRef::new(UcVarFamily::ThermalStartup, 5), 1.0),
                UcTerm::new(UcVarRef::new(UcVarFamily::ThermalShutdown, 5), 1.0),
            ]
        );
    }
}
