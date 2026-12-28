//! Thermal commitment variable construction.

use crate::types::{CommitmentDomain, UcVariable};

#[must_use]
pub fn build_thermal_commitment_variables(
    unit_count: usize,
    horizon: usize,
    domain: CommitmentDomain,
) -> Vec<UcVariable> {
    let variable = match domain {
        CommitmentDomain::Binary => UcVariable::binary(),
        CommitmentDomain::Fixed(v) => UcVariable::fixed(v),
        CommitmentDomain::Inactive => return Vec::new(),
    };
    vec![variable; unit_count * horizon]
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT_COUNT: usize = 3;
    const HORIZON: usize = 4;

    fn unit_interval(domain: CommitmentDomain) -> UcVariable {
        UcVariable {
            lower_bound: 0.0,
            upper_bound: 1.0,
            domain,
        }
    }

    #[test]
    fn commitment_variables_follow_domain() {
        let milp =
            build_thermal_commitment_variables(UNIT_COUNT, HORIZON, CommitmentDomain::Binary);
        assert_eq!(
            milp,
            vec![unit_interval(CommitmentDomain::Binary); UNIT_COUNT * HORIZON]
        );

        let lp_fixed =
            build_thermal_commitment_variables(UNIT_COUNT, HORIZON, CommitmentDomain::Fixed(0));
        assert_eq!(
            lp_fixed,
            vec![unit_interval(CommitmentDomain::Fixed(0)); UNIT_COUNT * HORIZON]
        );

        let lp =
            build_thermal_commitment_variables(UNIT_COUNT, HORIZON, CommitmentDomain::Inactive);
        assert_eq!(lp, [] as [UcVariable; 0]);
    }

    #[test]
    fn variable_count_is_unit_count_times_horizon() {
        let domain = CommitmentDomain::Binary;
        assert_eq!(build_thermal_commitment_variables(1, 1, domain).len(), 1);
        assert_eq!(build_thermal_commitment_variables(2, 5, domain).len(), 10);
        assert_eq!(
            build_thermal_commitment_variables(0, HORIZON, domain).len(),
            0
        );
        assert_eq!(
            build_thermal_commitment_variables(UNIT_COUNT, 0, domain).len(),
            0
        );
    }

    #[test]
    fn fixed_domain_sets_value() {
        let vars = build_thermal_commitment_variables(2, 3, CommitmentDomain::Fixed(1));
        assert_eq!(vars, vec![unit_interval(CommitmentDomain::Fixed(1)); 6]);
    }
}
