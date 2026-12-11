//! CMB (Custo Marginal de Barra) computation.
//!
//! Implements eq. 2.43: CMB(i,t) = λ_DS(Sb_i,t) + Σ[k(B_i,l) × λ_L(l,t)]

use std::collections::HashMap;

use labdessem_core::ids::{BusId, SubmarketId};
use labdessem_core::system::System;

use crate::topology::model::DcNetworkModel;

/// CMB record for a single bus and period.
#[derive(Debug, Clone, PartialEq)]
pub struct CmbRecord {
    pub bus_id: BusId,
    pub period: usize,
    pub cmb: f64,
    pub submarket_id: SubmarketId,
}

/// Compute CMB per bus for given periods.
///
/// One record per period and, within it, per bus in `system.buses` order. The angle reference
/// (swing) bus has no PTDF column, so its CMB is λ_DS of its submarket.
///
/// The network term is summed in ascending `branch_idx` order, starting from `0.0`, so the bits of
/// the result do not depend on the iteration order of `flow_duals`.
///
/// # Arguments
///
/// * `system` - System with bus and branch data
/// * `dc_network` - DC network model with PTDF matrix
/// * `demand_duals` - λ_DS per (submarket_id, period)
/// * `flow_duals` - λ_L per (branch_idx, period)
/// * `periods` - List of periods to compute (0-based internal)
pub fn compute_cmb_per_bus(
    system: &System,
    dc_network: &DcNetworkModel,
    demand_duals: &HashMap<(SubmarketId, usize), f64>,
    flow_duals: &HashMap<(usize, usize), f64>,
    periods: &[usize],
) -> Vec<CmbRecord> {
    let mut records = Vec::with_capacity(system.buses.len() * periods.len());

    let mut flow_terms: Vec<(usize, usize, f64)> = flow_duals
        .iter()
        .map(|(&(branch_idx, period), &lambda_l)| (period, branch_idx, lambda_l))
        .collect();
    flow_terms.sort_unstable_by_key(|&(period, branch_idx, _)| (period, branch_idx));

    for &period in periods {
        let first = flow_terms.partition_point(|&(p, _, _)| p < period);
        let last = flow_terms.partition_point(|&(p, _, _)| p <= period);
        let period_terms = &flow_terms[first..last];

        for bus in &system.buses {
            let lambda_ds = demand_duals
                .get(&(bus.submarket_id, period))
                .copied()
                .unwrap_or(0.0);

            let mut network_component = 0.0;
            if let Some(bus_pos) = dc_network.position_of_bus(bus.id) {
                for &(_, branch_idx, lambda_l) in period_terms {
                    let ptdf_row = dc_network.ptdf_row_for_branch(branch_idx);
                    if bus_pos < ptdf_row.len() {
                        network_component += ptdf_row[bus_pos] * lambda_l;
                    }
                }
            }

            let cmb = lambda_ds + network_component;

            records.push(CmbRecord {
                bus_id: bus.id,
                period,
                cmb,
                submarket_id: bus.submarket_id,
            });
        }
    }

    records
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::HashMap;

    use labdessem_core::ids::SubmarketId;
    use labdessem_core::system::System;
    use labdessem_core::test_support::{minimal_branch, minimal_bus, minimal_system};

    use super::compute_cmb_per_bus;
    use crate::topology::model::DcNetworkModel;

    const LAMBDAS: [f64; 5] = [1e16, 3.0, -1e16, 7.0, 0.5];
    const PERIODS: [usize; 2] = [0, 1];

    fn four_bus_mesh() -> System {
        let mut system = minimal_system();
        let periods = system.horizon.periods;
        system.buses = (1..=4)
            .map(|id| minimal_bus(id, 1, 100.0, periods))
            .collect();
        system.branches = [
            (1, 2, 0.01),
            (2, 3, 0.02),
            (3, 4, 0.03),
            (4, 1, 0.04),
            (1, 3, 0.05),
        ]
        .into_iter()
        .enumerate()
        .map(|(idx, (from, to, reactance))| minimal_branch(idx + 1, from, to, reactance, 100.0))
        .collect();
        system
    }

    fn demand_duals() -> HashMap<(SubmarketId, usize), f64> {
        HashMap::from([((SubmarketId(1), 0), 12.5), ((SubmarketId(1), 1), 20.0)])
    }

    fn flow_duals() -> HashMap<(usize, usize), f64> {
        PERIODS
            .into_iter()
            .flat_map(|period| {
                LAMBDAS
                    .into_iter()
                    .enumerate()
                    .map(move |(branch_idx, lambda)| ((branch_idx, period), lambda))
            })
            .collect()
    }

    #[test]
    fn cmb_bits_are_identical_across_rebuilt_flow_dual_maps() {
        let system = four_bus_mesh();
        let dc = DcNetworkModel::from_system(&system).unwrap();
        let demand = demand_duals();
        let cmb_bits = || -> Vec<u64> {
            compute_cmb_per_bus(&system, &dc, &demand, &flow_duals(), &PERIODS)
                .iter()
                .map(|record| record.cmb.to_bits())
                .collect()
        };

        let first = cmb_bits();
        for _ in 1..20 {
            assert_eq!(cmb_bits(), first);
        }
    }

    #[test]
    fn cmb_network_term_sums_branches_in_ascending_order() {
        let system = four_bus_mesh();
        let dc = DcNetworkModel::from_system(&system).unwrap();
        let demand = demand_duals();

        let records = compute_cmb_per_bus(&system, &dc, &demand, &flow_duals(), &PERIODS);

        assert_eq!(records.len(), system.buses.len() * PERIODS.len());
        for record in &records {
            let lambda_ds = demand[&(record.submarket_id, record.period)];
            let mut network_component = 0.0;
            for (branch_idx, lambda_l) in LAMBDAS.into_iter().enumerate() {
                let ptdf = dc
                    .position_of_bus(record.bus_id)
                    .map_or(0.0, |pos| dc.ptdf_row_for_branch(branch_idx)[pos]);
                network_component += ptdf * lambda_l;
            }
            assert_eq!(
                record.cmb.to_bits(),
                (lambda_ds + network_component).to_bits(),
                "bus {:?} period {}",
                record.bus_id,
                record.period
            );
        }
    }
}
