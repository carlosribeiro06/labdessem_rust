//! Minimum up/down time and initial state fixing constraints.

use crate::types::{UcConstraint, UcRowKind, UcRowRef, UcTerm, UcVarFamily, UcVarRef};

pub struct ThermalUnitMinUpDownInfo<'a> {
    pub plant_name: &'a str,
    pub unit_name: &'a str,
    pub min_up_time: usize,
    pub min_down_time: usize,
    pub initial_is_on: bool,
    pub initial_time_in_state: usize,
}

#[must_use]
pub fn build_initial_state_fixing_constraints(
    units: &[ThermalUnitMinUpDownInfo<'_>],
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::new();

    for (unit_idx, unit) in units.iter().enumerate() {
        let remaining_on = if unit.initial_is_on {
            unit.min_up_time.saturating_sub(unit.initial_time_in_state)
        } else {
            0
        };
        let remaining_off = if unit.initial_is_on {
            0
        } else {
            unit.min_down_time
                .saturating_sub(unit.initial_time_in_state)
        };

        for period in 0..remaining_on.min(horizon) {
            let var_idx = unit_idx * horizon + period;
            constraints.push(UcConstraint::equal(
                UcRowRef::new(UcRowKind::ThermalInitialOnFix, unit_idx, period),
                format!(
                    "thermal_initial_on_fix[p={},u={},t={}]",
                    unit.plant_name,
                    unit.unit_name,
                    period + 1
                ),
                vec![UcTerm::new(
                    UcVarRef::new(UcVarFamily::ThermalCommitment, var_idx),
                    1.0,
                )],
                1.0,
            ));
        }

        for period in 0..remaining_off.min(horizon) {
            let var_idx = unit_idx * horizon + period;
            constraints.push(UcConstraint::equal(
                UcRowRef::new(UcRowKind::ThermalInitialOffFix, unit_idx, period),
                format!(
                    "thermal_initial_off_fix[p={},u={},t={}]",
                    unit.plant_name,
                    unit.unit_name,
                    period + 1
                ),
                vec![UcTerm::new(
                    UcVarRef::new(UcVarFamily::ThermalCommitment, var_idx),
                    1.0,
                )],
                0.0,
            ));
        }
    }

    constraints
}

#[must_use]
pub fn build_min_up_time_constraints(
    units: &[ThermalUnitMinUpDownInfo<'_>],
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::new();

    for (unit_idx, unit) in units.iter().enumerate() {
        let initial_status = if unit.initial_is_on { 1.0 } else { 0.0 };

        for period in 0..horizon {
            let min_up_window = unit.min_up_time.min(horizon - period);

            let mut terms: Vec<UcTerm> = (period..(period + min_up_window))
                .map(|ts| {
                    let var_idx = unit_idx * horizon + ts;
                    UcTerm::new(UcVarRef::new(UcVarFamily::ThermalCommitment, var_idx), 1.0)
                })
                .collect();

            let current_var_idx = unit_idx * horizon + period;
            terms.push(UcTerm::new(
                UcVarRef::new(UcVarFamily::ThermalCommitment, current_var_idx),
                -(min_up_window as f64),
            ));

            let rhs = if period == 0 {
                -(min_up_window as f64) * initial_status
            } else {
                let prev_var_idx = unit_idx * horizon + period - 1;
                terms.push(UcTerm::new(
                    UcVarRef::new(UcVarFamily::ThermalCommitment, prev_var_idx),
                    min_up_window as f64,
                ));
                0.0
            };

            constraints.push(UcConstraint::geq(
                UcRowRef::new(UcRowKind::ThermalMinUp, unit_idx, period),
                format!(
                    "thermal_min_up[p={},u={},t={}]",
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

#[must_use]
pub fn build_min_down_time_constraints(
    units: &[ThermalUnitMinUpDownInfo<'_>],
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::new();

    for (unit_idx, unit) in units.iter().enumerate() {
        let initial_status = if unit.initial_is_on { 1.0 } else { 0.0 };

        for period in 0..horizon {
            let min_down_window = unit.min_down_time.min(horizon - period);

            let mut terms: Vec<UcTerm> = (period..(period + min_down_window))
                .map(|ts| {
                    let var_idx = unit_idx * horizon + ts;
                    UcTerm::new(UcVarRef::new(UcVarFamily::ThermalCommitment, var_idx), 1.0)
                })
                .collect();

            let current_var_idx = unit_idx * horizon + period;
            terms.push(UcTerm::new(
                UcVarRef::new(UcVarFamily::ThermalCommitment, current_var_idx),
                -(min_down_window as f64),
            ));

            let rhs = if period == 0 {
                (min_down_window as f64) * (1.0 - initial_status)
            } else {
                let prev_var_idx = unit_idx * horizon + period - 1;
                terms.push(UcTerm::new(
                    UcVarRef::new(UcVarFamily::ThermalCommitment, prev_var_idx),
                    min_down_window as f64,
                ));
                min_down_window as f64
            };

            constraints.push(UcConstraint::leq(
                UcRowRef::new(UcRowKind::ThermalMinDown, unit_idx, period),
                format!(
                    "thermal_min_down[p={},u={},t={}]",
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

    fn sample_unit(is_on: bool, time_in_state: usize) -> ThermalUnitMinUpDownInfo<'static> {
        ThermalUnitMinUpDownInfo {
            plant_name: "UTE1",
            unit_name: "UTE1-1",
            min_up_time: 3,
            min_down_time: 2,
            initial_is_on: is_on,
            initial_time_in_state: time_in_state,
        }
    }

    fn col(idx: usize, coefficient: f64) -> UcTerm {
        UcTerm::new(
            UcVarRef::new(UcVarFamily::ThermalCommitment, idx),
            coefficient,
        )
    }

    #[test]
    fn initial_fixing_on_remaining() {
        let constraints = build_initial_state_fixing_constraints(&[sample_unit(true, 1)], 5);

        assert_eq!(constraints.len(), 2);
        assert_eq!(constraints[0].rhs, 1.0);
        assert_eq!(constraints[1].rhs, 1.0);
    }

    #[test]
    fn initial_fixing_off_remaining() {
        let constraints = build_initial_state_fixing_constraints(&[sample_unit(false, 0)], 5);

        assert_eq!(constraints.len(), 2);
        assert_eq!(constraints[0].rhs, 0.0);
        assert_eq!(constraints[1].rhs, 0.0);
    }

    #[test]
    fn initial_fixing_references_typed_columns() {
        let units = [sample_unit(true, 1), sample_unit(false, 0)];
        let constraints = build_initial_state_fixing_constraints(&units, 4);

        assert_eq!(constraints.len(), 4);
        let expected = [
            (UcRowKind::ThermalInitialOnFix, 0, 0, 0, 1.0),
            (UcRowKind::ThermalInitialOnFix, 0, 1, 1, 1.0),
            (UcRowKind::ThermalInitialOffFix, 1, 0, 4, 0.0),
            (UcRowKind::ThermalInitialOffFix, 1, 1, 5, 0.0),
        ];
        for (constraint, (kind, unit, period, idx, rhs)) in constraints.iter().zip(expected) {
            assert_eq!(constraint.row, UcRowRef::new(kind, unit, period));
            assert_eq!(constraint.terms, vec![col(idx, 1.0)]);
            assert_eq!(constraint.rhs, rhs);
        }
    }

    #[test]
    fn min_up_creates_constraints_for_all_periods() {
        let constraints = build_min_up_time_constraints(&[sample_unit(false, 3)], 5);

        assert_eq!(constraints.len(), 5);
    }

    #[test]
    fn min_down_creates_constraints_for_all_periods() {
        let constraints = build_min_down_time_constraints(&[sample_unit(true, 3)], 5);

        assert_eq!(constraints.len(), 5);
    }

    #[test]
    fn min_up_references_typed_columns() {
        let units = [sample_unit(true, 1), sample_unit(false, 0)];
        let constraints = build_min_up_time_constraints(&units, 4);

        assert_eq!(constraints.len(), 8);

        let first = &constraints[4];
        assert_eq!(first.row, UcRowRef::new(UcRowKind::ThermalMinUp, 1, 0));
        assert_eq!(
            first.terms,
            vec![col(4, 1.0), col(5, 1.0), col(6, 1.0), col(4, -3.0)]
        );
        assert_eq!(first.rhs, 0.0);

        let tail = &constraints[7];
        assert_eq!(tail.row, UcRowRef::new(UcRowKind::ThermalMinUp, 1, 3));
        assert_eq!(tail.terms, vec![col(7, 1.0), col(7, -1.0), col(6, 1.0)]);
    }

    #[test]
    fn min_down_references_typed_columns() {
        let units = [sample_unit(true, 1), sample_unit(false, 0)];
        let constraints = build_min_down_time_constraints(&units, 4);

        assert_eq!(constraints.len(), 8);

        let first = &constraints[4];
        assert_eq!(first.row, UcRowRef::new(UcRowKind::ThermalMinDown, 1, 0));
        assert_eq!(first.terms, vec![col(4, 1.0), col(5, 1.0), col(4, -2.0)]);
        assert_eq!(first.rhs, 2.0);

        let middle = &constraints[6];
        assert_eq!(middle.row, UcRowRef::new(UcRowKind::ThermalMinDown, 1, 2));
        assert_eq!(
            middle.terms,
            vec![col(6, 1.0), col(7, 1.0), col(6, -2.0), col(5, 2.0)]
        );
        assert_eq!(middle.rhs, 2.0);
    }
}
