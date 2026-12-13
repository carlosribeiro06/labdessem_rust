//! Thermal state transition constraint construction.

use crate::types::{UcConstraint, UcRowKind, UcRowRef, UcTerm, UcVarFamily, UcVarRef};

pub struct ThermalUnitTransitionInfo<'a> {
    pub plant_name: &'a str,
    pub unit_name: &'a str,
    pub initial_is_on: bool,
}

#[must_use]
pub fn build_thermal_transition_constraints(
    units: &[ThermalUnitTransitionInfo<'_>],
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::with_capacity(units.len() * horizon);

    for (unit_idx, unit) in units.iter().enumerate() {
        let initial_status = if unit.initial_is_on { 1.0 } else { 0.0 };

        for period in 0..horizon {
            let var_idx = unit_idx * horizon + period;

            let mut terms = vec![
                UcTerm::new(UcVarRef::new(UcVarFamily::ThermalCommitment, var_idx), 1.0),
                UcTerm::new(UcVarRef::new(UcVarFamily::ThermalStartup, var_idx), -1.0),
                UcTerm::new(UcVarRef::new(UcVarFamily::ThermalShutdown, var_idx), 1.0),
            ];

            let rhs = if period == 0 {
                initial_status
            } else {
                terms.push(UcTerm::new(
                    UcVarRef::new(UcVarFamily::ThermalCommitment, var_idx - 1),
                    -1.0,
                ));
                0.0
            };

            constraints.push(UcConstraint::equal(
                UcRowRef::new(UcRowKind::ThermalTransition, unit_idx, period),
                format!(
                    "thermal_transition[p={},u={},t={}]",
                    unit.plant_name,
                    unit.unit_name,
                    period + 1
                ),
                terms,
                rhs,
            ));
        }
    }

    constraints
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(initial_is_on: bool) -> ThermalUnitTransitionInfo<'static> {
        ThermalUnitTransitionInfo {
            plant_name: "UTE1",
            unit_name: "UTE1-1",
            initial_is_on,
        }
    }

    fn column(family: UcVarFamily, idx: usize, coefficient: f64) -> UcTerm {
        UcTerm::new(UcVarRef::new(family, idx), coefficient)
    }

    #[test]
    fn builds_correct_count() {
        let constraints = build_thermal_transition_constraints(&[unit(false)], 3);
        assert_eq!(constraints.len(), 3);
    }

    #[test]
    fn period_0_uses_initial_status_off() {
        let constraints = build_thermal_transition_constraints(&[unit(false)], 2);

        assert_eq!(constraints[0].rhs, 0.0);
        assert_eq!(constraints[0].terms.len(), 3);
    }

    #[test]
    fn period_0_uses_initial_status_on() {
        let constraints = build_thermal_transition_constraints(&[unit(true)], 2);

        assert_eq!(constraints[0].rhs, 1.0);
    }

    #[test]
    fn subsequent_periods_use_previous_commitment() {
        let constraints = build_thermal_transition_constraints(&[unit(false)], 2);

        assert_eq!(constraints[1].rhs, 0.0);
        assert_eq!(constraints[1].terms.len(), 4);
    }

    #[test]
    fn terms_reference_typed_columns() {
        let constraints = build_thermal_transition_constraints(&[unit(true), unit(false)], 3);

        assert_eq!(constraints.len(), 6);

        let first = &constraints[3];
        assert_eq!(first.row, UcRowRef::new(UcRowKind::ThermalTransition, 1, 0));
        assert_eq!(
            first.terms,
            vec![
                column(UcVarFamily::ThermalCommitment, 3, 1.0),
                column(UcVarFamily::ThermalStartup, 3, -1.0),
                column(UcVarFamily::ThermalShutdown, 3, 1.0),
            ]
        );

        let last = &constraints[5];
        assert_eq!(last.row, UcRowRef::new(UcRowKind::ThermalTransition, 1, 2));
        assert_eq!(
            last.terms,
            vec![
                column(UcVarFamily::ThermalCommitment, 5, 1.0),
                column(UcVarFamily::ThermalStartup, 5, -1.0),
                column(UcVarFamily::ThermalShutdown, 5, 1.0),
                column(UcVarFamily::ThermalCommitment, 4, -1.0),
            ]
        );
    }
}
