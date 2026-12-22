//! Constant load shift computation for PTDF constraints.

use labdessem_core::system::System;

use crate::topology::model::DcNetworkModel;

/// Compute the constant load shift for a branch and period.
pub fn constant_load_shift(
    system: &System,
    dc_network: &DcNetworkModel,
    branch_idx: usize,
    period: usize,
) -> f64 {
    let row = dc_network.ptdf_row_for_branch(branch_idx);
    debug_assert_eq!(row.len(), dc_network.non_slack_bus_indices.len());
    row.iter()
        .zip(&dc_network.non_slack_bus_indices)
        .enumerate()
        .map(|(bus_pos, (&ptdf, &bus_idx))| {
            let bus = &system.buses[bus_idx];
            debug_assert_eq!(bus.id, dc_network.non_slack_bus_ids[bus_pos]);
            ptdf * bus.demand_mw[period]
        })
        .sum()
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use labdessem_core::{
        system::System,
        test_support::{
            minimal_branch, minimal_bus, minimal_system,
            synthetic::{SyntheticDims, synthetic_system},
        },
    };

    use super::constant_load_shift;
    use crate::topology::model::DcNetworkModel;

    // The linear-search version, copied literally from before the bus indices: the oracle that the
    // indexed path is compared against bit by bit. It must not change.
    fn reference_constant_load_shift(
        system: &System,
        dc_network: &DcNetworkModel,
        branch_idx: usize,
        period: usize,
    ) -> f64 {
        dc_network
            .non_slack_bus_ids
            .iter()
            .enumerate()
            .map(|(bus_pos, bus_id)| {
                let bus = system
                    .buses
                    .iter()
                    .find(|candidate| candidate.id == *bus_id)
                    .expect("bus should exist for non-slack PTDF position");
                dc_network.ptdf_row_for_branch(branch_idx)[bus_pos] * bus.demand_mw[period]
            })
            .sum()
    }

    fn reference_bus_only_system() -> System {
        let mut system = minimal_system();
        let periods = system.horizon.periods;
        system.buses = vec![minimal_bus(1, 1, 5.0, periods)];
        system.branches = vec![
            minimal_branch(1, 1, 1, 0.1, 100.0),
            minimal_branch(2, 1, 1, 0.2, 100.0),
        ];
        system
    }

    /// Synthetic systems with the angle reference first and in the middle, plus a system whose
    /// only bus is the reference: its empty sum is `-0.0`, which a fold from `+0.0` would turn
    /// into `+0.0`.
    fn cases() -> Vec<System> {
        let mut cases = vec![reference_bus_only_system()];
        for (buses, branches) in [(24, 38), (60, 100)] {
            let dims = SyntheticDims {
                buses,
                branches,
                thermals: 4,
                hydros: 2,
                submarkets: 2,
                periods: 2,
                line_capacity_factor: 4.0,
            };
            for seed in 1..=3 {
                let mut system = synthetic_system(seed, &dims);
                // The synthetic profile gives every period the same demand for `periods: 2`.
                for bus in &mut system.buses {
                    for (period, demand) in bus.demand_mw.iter_mut().enumerate() {
                        *demand *= 1.0 + 0.3 * period as f64;
                    }
                }
                let mut reference_in_middle = system.clone();
                reference_in_middle.buses[0].angle_reference = false;
                reference_in_middle.buses[buses / 2].angle_reference = true;
                cases.push(system);
                cases.push(reference_in_middle);
            }
        }
        cases
    }

    #[test]
    fn constant_load_shift_matches_linear_find_reference_bits() {
        for system in cases() {
            let dc_network = DcNetworkModel::from_system(&system).unwrap();
            for branch_idx in 0..system.branches.len() {
                for period in 0..system.horizon.periods {
                    assert_eq!(
                        constant_load_shift(&system, &dc_network, branch_idx, period).to_bits(),
                        reference_constant_load_shift(&system, &dc_network, branch_idx, period)
                            .to_bits(),
                        "branch {branch_idx}, period {period}"
                    );
                }
            }
        }
    }
}
