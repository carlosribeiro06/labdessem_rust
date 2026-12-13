//! Startup/shutdown trajectory bounds constraint construction.

use crate::types::{UcConstraint, UcRowKind, UcRowRef, UcTerm, UcVarFamily, UcVarRef};

pub struct ThermalUnitTrajectoryInfo<'a> {
    pub plant_name: &'a str,
    pub unit_name: &'a str,
    pub min_generation_mw: f64,
    pub max_generation_mw: f64,
    pub startup_trajectory_mw: &'a [f64],
    pub shutdown_trajectory_mw: &'a [f64],
    pub initial_startup_remaining: Option<&'a [f64]>,
    pub initial_shutdown_remaining: Option<&'a [f64]>,
}

#[must_use]
pub fn build_trajectory_bounds_constraints(
    units: &[ThermalUnitTrajectoryInfo<'_>],
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::new();

    for (unit_idx, unit) in units.iter().enumerate() {
        for period in 0..horizon {
            let var_idx = unit_idx * horizon + period;
            let gen_var = UcVarRef::new(UcVarFamily::ThermalGeneration, var_idx);
            let on_var = UcVarRef::new(UcVarFamily::ThermalCommitment, var_idx);

            let (startup_sum_terms, startup_weighted_terms) =
                build_startup_terms(unit, unit_idx, horizon, period);

            let (shutdown_sum_terms, shutdown_weighted_terms) =
                build_shutdown_terms(unit, unit_idx, horizon, period);

            let (initial_startup_active, initial_startup_generation) =
                compute_initial_startup_effect(unit, period);
            let (initial_shutdown_active, initial_shutdown_generation) =
                compute_initial_shutdown_effect(unit, period);

            // Lower bound
            let mut lower_terms = vec![
                UcTerm::new(gen_var, 1.0),
                UcTerm::new(on_var, -unit.min_generation_mw),
            ];
            for term in &startup_sum_terms {
                lower_terms.push(UcTerm::new(term.var, unit.min_generation_mw));
            }
            for term in &shutdown_sum_terms {
                lower_terms.push(UcTerm::new(term.var, unit.min_generation_mw));
            }
            for term in &startup_weighted_terms {
                lower_terms.push(UcTerm::new(term.var, -term.coefficient));
            }
            for term in &shutdown_weighted_terms {
                lower_terms.push(UcTerm::new(term.var, -term.coefficient));
            }

            let lower_rhs = -unit.min_generation_mw
                * (initial_startup_active + initial_shutdown_active)
                + initial_startup_generation
                + initial_shutdown_generation;

            constraints.push(UcConstraint::geq(
                UcRowRef::new(UcRowKind::ThermalRampLower, unit_idx, period),
                format!(
                    "thermal_ramp_lower[p={},u={},t={}]",
                    unit.plant_name,
                    unit.unit_name,
                    period + 1
                ),
                lower_terms,
                lower_rhs,
            ));

            // Upper bound
            let mut upper_terms = vec![
                UcTerm::new(gen_var, 1.0),
                UcTerm::new(on_var, -unit.max_generation_mw),
            ];
            for term in &startup_sum_terms {
                upper_terms.push(UcTerm::new(term.var, unit.max_generation_mw));
            }
            for term in &shutdown_sum_terms {
                upper_terms.push(UcTerm::new(term.var, unit.max_generation_mw));
            }
            for term in &startup_weighted_terms {
                upper_terms.push(UcTerm::new(term.var, -term.coefficient));
            }
            for term in &shutdown_weighted_terms {
                upper_terms.push(UcTerm::new(term.var, -term.coefficient));
            }

            let upper_rhs = -unit.max_generation_mw
                * (initial_startup_active + initial_shutdown_active)
                + initial_startup_generation
                + initial_shutdown_generation;

            constraints.push(UcConstraint::leq(
                UcRowRef::new(UcRowKind::ThermalRampUpper, unit_idx, period),
                format!(
                    "thermal_ramp_upper[p={},u={},t={}]",
                    unit.plant_name,
                    unit.unit_name,
                    period + 1
                ),
                upper_terms,
                upper_rhs,
            ));
        }
    }

    constraints
}

fn build_startup_terms(
    unit: &ThermalUnitTrajectoryInfo<'_>,
    unit_idx: usize,
    horizon: usize,
    period: usize,
) -> (Vec<UcTerm>, Vec<UcTerm>) {
    let mut sum_terms = Vec::new();
    let mut weighted_terms = Vec::new();

    for (k, startup_level) in unit.startup_trajectory_mw.iter().enumerate() {
        if period >= k {
            let var = UcVarRef::new(
                UcVarFamily::ThermalStartup,
                unit_idx * horizon + (period - k),
            );
            sum_terms.push(UcTerm::new(var, 1.0));
            weighted_terms.push(UcTerm::new(var, *startup_level));
        }
    }

    (sum_terms, weighted_terms)
}

fn build_shutdown_terms(
    unit: &ThermalUnitTrajectoryInfo<'_>,
    unit_idx: usize,
    horizon: usize,
    period: usize,
) -> (Vec<UcTerm>, Vec<UcTerm>) {
    let mut sum_terms = Vec::new();
    let mut weighted_terms = Vec::new();

    let shutdown_len = unit.shutdown_trajectory_mw.len();
    for k in 1..=shutdown_len {
        if period + k < horizon {
            let var = UcVarRef::new(
                UcVarFamily::ThermalShutdown,
                unit_idx * horizon + (period + k),
            );
            sum_terms.push(UcTerm::new(var, 1.0));
            weighted_terms.push(UcTerm::new(
                var,
                unit.shutdown_trajectory_mw[shutdown_len - k],
            ));
        }
    }

    (sum_terms, weighted_terms)
}

fn compute_initial_startup_effect(
    unit: &ThermalUnitTrajectoryInfo<'_>,
    period: usize,
) -> (f64, f64) {
    match unit.initial_startup_remaining {
        Some(remaining) if period < remaining.len() => (1.0, remaining[period]),
        _ => (0.0, 0.0),
    }
}

fn compute_initial_shutdown_effect(
    unit: &ThermalUnitTrajectoryInfo<'_>,
    period: usize,
) -> (f64, f64) {
    match unit.initial_shutdown_remaining {
        Some(remaining) if period < remaining.len() => (1.0, remaining[period]),
        _ => (0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HORIZON: usize = 3;

    fn sample_unit() -> ThermalUnitTrajectoryInfo<'static> {
        ThermalUnitTrajectoryInfo {
            plant_name: "UTE1",
            unit_name: "UTE1-1",
            min_generation_mw: 50.0,
            max_generation_mw: 200.0,
            startup_trajectory_mw: &[50.0, 100.0],
            shutdown_trajectory_mw: &[100.0, 50.0],
            initial_startup_remaining: None,
            initial_shutdown_remaining: None,
        }
    }

    fn two_units() -> [ThermalUnitTrajectoryInfo<'static>; 2] {
        [
            ThermalUnitTrajectoryInfo {
                plant_name: "UTE1",
                unit_name: "UTE1-1",
                min_generation_mw: 10.0,
                max_generation_mw: 40.0,
                startup_trajectory_mw: &[5.0, 15.0],
                shutdown_trajectory_mw: &[60.0, 20.0],
                initial_startup_remaining: None,
                initial_shutdown_remaining: None,
            },
            ThermalUnitTrajectoryInfo {
                plant_name: "UTE2",
                unit_name: "UTE2-1",
                min_generation_mw: 50.0,
                max_generation_mw: 200.0,
                startup_trajectory_mw: &[30.0, 70.0],
                shutdown_trajectory_mw: &[],
                initial_startup_remaining: None,
                initial_shutdown_remaining: None,
            },
        ]
    }

    fn lower(constraints: &[UcConstraint], unit: usize, period: usize) -> &UcConstraint {
        let row = &constraints[2 * (unit * HORIZON + period)];
        assert_eq!(
            row.row,
            UcRowRef::new(UcRowKind::ThermalRampLower, unit, period)
        );
        row
    }

    fn upper(constraints: &[UcConstraint], unit: usize, period: usize) -> &UcConstraint {
        let row = &constraints[2 * (unit * HORIZON + period) + 1];
        assert_eq!(
            row.row,
            UcRowRef::new(UcRowKind::ThermalRampUpper, unit, period)
        );
        row
    }

    fn col(family: UcVarFamily, idx: usize, coefficient: f64) -> UcTerm {
        UcTerm::new(UcVarRef::new(family, idx), coefficient)
    }

    #[test]
    fn builds_two_constraints_per_period() {
        let constraints = build_trajectory_bounds_constraints(&[sample_unit()], 3);

        assert_eq!(constraints.len(), 6);
    }

    #[test]
    fn lower_and_upper_constraints_alternate() {
        let constraints = build_trajectory_bounds_constraints(&[sample_unit()], 2);

        assert!(constraints[0].name.contains("thermal_ramp_lower"));
        assert!(constraints[1].name.contains("thermal_ramp_upper"));
    }

    #[test]
    fn trajectory_terms_reference_typed_columns() {
        let constraints = build_trajectory_bounds_constraints(&two_units(), HORIZON);

        assert_eq!(constraints.len(), 12);

        assert_eq!(
            lower(&constraints, 1, 1).terms,
            vec![
                col(UcVarFamily::ThermalGeneration, 4, 1.0),
                col(UcVarFamily::ThermalCommitment, 4, -50.0),
                col(UcVarFamily::ThermalStartup, 4, 50.0),
                col(UcVarFamily::ThermalStartup, 3, 50.0),
                col(UcVarFamily::ThermalStartup, 4, -30.0),
                col(UcVarFamily::ThermalStartup, 3, -70.0),
            ]
        );
        assert_eq!(
            upper(&constraints, 1, 1).terms,
            vec![
                col(UcVarFamily::ThermalGeneration, 4, 1.0),
                col(UcVarFamily::ThermalCommitment, 4, -200.0),
                col(UcVarFamily::ThermalStartup, 4, 200.0),
                col(UcVarFamily::ThermalStartup, 3, 200.0),
                col(UcVarFamily::ThermalStartup, 4, -30.0),
                col(UcVarFamily::ThermalStartup, 3, -70.0),
            ]
        );
    }

    #[test]
    fn startup_terms_skip_periods_before_the_horizon_start() {
        let constraints = build_trajectory_bounds_constraints(&two_units(), HORIZON);

        assert_eq!(
            lower(&constraints, 1, 0).terms,
            vec![
                col(UcVarFamily::ThermalGeneration, 3, 1.0),
                col(UcVarFamily::ThermalCommitment, 3, -50.0),
                col(UcVarFamily::ThermalStartup, 3, 50.0),
                col(UcVarFamily::ThermalStartup, 3, -30.0),
            ]
        );
    }

    #[test]
    fn shutdown_terms_reference_later_periods_inside_the_horizon() {
        let constraints = build_trajectory_bounds_constraints(&two_units(), HORIZON);

        assert_eq!(
            lower(&constraints, 0, 0).terms,
            vec![
                col(UcVarFamily::ThermalGeneration, 0, 1.0),
                col(UcVarFamily::ThermalCommitment, 0, -10.0),
                col(UcVarFamily::ThermalStartup, 0, 10.0),
                col(UcVarFamily::ThermalShutdown, 1, 10.0),
                col(UcVarFamily::ThermalShutdown, 2, 10.0),
                col(UcVarFamily::ThermalStartup, 0, -5.0),
                col(UcVarFamily::ThermalShutdown, 1, -20.0),
                col(UcVarFamily::ThermalShutdown, 2, -60.0),
            ]
        );
        assert_eq!(
            lower(&constraints, 0, 1).terms,
            vec![
                col(UcVarFamily::ThermalGeneration, 1, 1.0),
                col(UcVarFamily::ThermalCommitment, 1, -10.0),
                col(UcVarFamily::ThermalStartup, 1, 10.0),
                col(UcVarFamily::ThermalStartup, 0, 10.0),
                col(UcVarFamily::ThermalShutdown, 2, 10.0),
                col(UcVarFamily::ThermalStartup, 1, -5.0),
                col(UcVarFamily::ThermalStartup, 0, -15.0),
                col(UcVarFamily::ThermalShutdown, 2, -20.0),
            ]
        );
        assert_eq!(
            upper(&constraints, 0, 2).terms,
            vec![
                col(UcVarFamily::ThermalGeneration, 2, 1.0),
                col(UcVarFamily::ThermalCommitment, 2, -40.0),
                col(UcVarFamily::ThermalStartup, 2, 40.0),
                col(UcVarFamily::ThermalStartup, 1, 40.0),
                col(UcVarFamily::ThermalStartup, 2, -5.0),
                col(UcVarFamily::ThermalStartup, 1, -15.0),
            ]
        );
    }
}
