//! Hydro commitment channeling constraint construction.

use crate::types::{UcConstraint, UcRowKind, UcRowRef, UcTerm, UcVarFamily, UcVarRef};

pub struct HydroUnitChannelingInfo<'a> {
    pub plant_name: &'a str,
    pub group_name: &'a str,
    pub unit_name: &'a str,
    pub min_generation_mw: f64,
    pub max_generation_mw: f64,
}

#[must_use]
pub fn build_hydro_channeling_constraints(
    units: &[HydroUnitChannelingInfo<'_>],
    horizon: usize,
) -> Vec<UcConstraint> {
    let mut constraints = Vec::with_capacity(units.len() * horizon * 2);

    for (unit_idx, unit) in units.iter().enumerate() {
        for period in 0..horizon {
            let var_idx = unit_idx * horizon + period;
            let gen_var = UcVarRef::new(UcVarFamily::HydroGeneration, var_idx);
            let on_var = UcVarRef::new(UcVarFamily::HydroCommitment, var_idx);

            constraints.push(UcConstraint::leq(
                UcRowRef::new(UcRowKind::HydroChannelingUpper, unit_idx, period),
                format!(
                    "channeling_hydro_upper[p={},g={},u={},t={}]",
                    unit.plant_name,
                    unit.group_name,
                    unit.unit_name,
                    period + 1
                ),
                vec![
                    UcTerm::new(gen_var, 1.0),
                    UcTerm::new(on_var, -unit.max_generation_mw),
                ],
                0.0,
            ));

            constraints.push(UcConstraint::geq(
                UcRowRef::new(UcRowKind::HydroChannelingLower, unit_idx, period),
                format!(
                    "channeling_hydro_lower[p={},g={},u={},t={}]",
                    unit.plant_name,
                    unit.group_name,
                    unit.unit_name,
                    period + 1
                ),
                vec![
                    UcTerm::new(gen_var, 1.0),
                    UcTerm::new(on_var, -unit.min_generation_mw),
                ],
                0.0,
            ));
        }
    }

    constraints
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_unit() -> HydroUnitChannelingInfo<'static> {
        HydroUnitChannelingInfo {
            plant_name: "UHE1",
            group_name: "CJ1",
            unit_name: "UG1",
            min_generation_mw: 50.0,
            max_generation_mw: 200.0,
        }
    }

    #[test]
    fn builds_two_constraints_per_period() {
        let constraints = build_hydro_channeling_constraints(&[sample_unit()], 3);

        assert_eq!(constraints.len(), 6);
    }

    #[test]
    fn upper_and_lower_constraints_alternate() {
        let constraints = build_hydro_channeling_constraints(&[sample_unit()], 1);

        assert!(constraints[0].name.contains("channeling_hydro_upper"));
        assert!(constraints[1].name.contains("channeling_hydro_lower"));
    }

    #[test]
    fn upper_bound_uses_max_generation() {
        let constraints = build_hydro_channeling_constraints(&[sample_unit()], 1);

        let upper = &constraints[0];
        assert_eq!(upper.terms[1].coefficient, -200.0);
    }

    #[test]
    fn lower_bound_uses_min_generation() {
        let constraints = build_hydro_channeling_constraints(&[sample_unit()], 1);

        let lower = &constraints[1];
        assert_eq!(lower.terms[1].coefficient, -50.0);
    }

    #[test]
    fn terms_reference_typed_columns() {
        let units = [
            sample_unit(),
            HydroUnitChannelingInfo {
                plant_name: "UHE2",
                group_name: "CJ2",
                unit_name: "UG2",
                min_generation_mw: 7.0,
                max_generation_mw: 90.0,
            },
        ];
        let constraints = build_hydro_channeling_constraints(&units, 3);

        assert_eq!(constraints.len(), 12);

        let upper = &constraints[2 * (3 + 2)];
        assert_eq!(
            upper.row,
            UcRowRef::new(UcRowKind::HydroChannelingUpper, 1, 2)
        );
        assert_eq!(
            upper.terms,
            vec![
                UcTerm::new(UcVarRef::new(UcVarFamily::HydroGeneration, 5), 1.0),
                UcTerm::new(UcVarRef::new(UcVarFamily::HydroCommitment, 5), -90.0),
            ]
        );

        let lower = &constraints[2 * (3 + 2) + 1];
        assert_eq!(
            lower.row,
            UcRowRef::new(UcRowKind::HydroChannelingLower, 1, 2)
        );
        assert_eq!(
            lower.terms,
            vec![
                UcTerm::new(UcVarRef::new(UcVarFamily::HydroGeneration, 5), 1.0),
                UcTerm::new(UcVarRef::new(UcVarFamily::HydroCommitment, 5), -7.0),
            ]
        );
    }
}
