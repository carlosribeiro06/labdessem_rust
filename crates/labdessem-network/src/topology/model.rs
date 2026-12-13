//! DC network model for power flow analysis.

use std::collections::HashMap;

use labdessem_core::{ids::BusId, system::System};

use super::ptdf::compute_ptdf;
use crate::error::NetworkError;
use crate::linalg::Matrix;

/// Key identifying a flow cut by branch index and period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FlowCutKey {
    pub branch_idx: usize,
    pub period: usize,
}

/// DC network model with PTDF matrix for power flow analysis.
///
/// The PTDF (Power Transfer Distribution Factor) matrix maps bus power injections
/// to branch power flows in a linearized DC power flow model.
#[derive(Debug, Clone)]
pub struct DcNetworkModel {
    pub(crate) non_slack_bus_ids: Vec<BusId>,
    pub(crate) non_slack_bus_indices: Vec<usize>,
    pub(crate) non_slack_bus_positions: HashMap<BusId, usize>,
    pub(crate) ptdf: Matrix,
}

impl DcNetworkModel {
    /// Build a DC network model from a system.
    ///
    /// # Errors
    ///
    /// Returns `NetworkError::NoReferenceBus` if the system has no angle reference bus.
    /// Returns `NetworkError::SingularMatrix` if the reduced susceptance matrix is singular.
    pub fn from_system(system: &System) -> Result<Self, NetworkError> {
        let _slack_bus = system
            .buses
            .iter()
            .find(|bus| bus.angle_reference)
            .ok_or(NetworkError::NoReferenceBus)?;

        let (non_slack_bus_indices, non_slack_bus_ids): (Vec<usize>, Vec<BusId>) = system
            .buses
            .iter()
            .enumerate()
            .filter(|(_, bus)| !bus.angle_reference)
            .map(|(bus_idx, bus)| (bus_idx, bus.id))
            .unzip();
        let non_slack_bus_positions = non_slack_bus_ids
            .iter()
            .enumerate()
            .map(|(idx, bus_id)| (*bus_id, idx))
            .collect::<HashMap<_, _>>();

        if non_slack_bus_ids.is_empty() || system.branches.is_empty() {
            return Ok(Self {
                non_slack_bus_ids,
                non_slack_bus_indices,
                non_slack_bus_positions,
                ptdf: Matrix::zeros(system.branches.len(), 0),
            });
        }

        let ptdf = compute_ptdf(system, &non_slack_bus_positions)?;

        Ok(Self {
            non_slack_bus_ids,
            non_slack_bus_indices,
            non_slack_bus_positions,
            ptdf,
        })
    }

    /// Get the PTDF row for a specific branch.
    pub fn ptdf_row_for_branch(&self, branch_idx: usize) -> &[f64] {
        self.ptdf.row(branch_idx)
    }

    /// Get the position of a bus in the non-slack bus list.
    pub fn position_of_bus(&self, bus_id: BusId) -> Option<usize> {
        self.non_slack_bus_positions.get(&bus_id).copied()
    }

    /// Get the list of non-slack bus IDs.
    pub fn non_slack_bus_ids(&self) -> &[BusId] {
        &self.non_slack_bus_ids
    }

    /// Get the number of branches.
    pub fn branch_count(&self) -> usize {
        self.ptdf.rows()
    }

    /// Get the number of non-slack buses.
    pub fn bus_count(&self) -> usize {
        self.non_slack_bus_ids.len()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::DcNetworkModel;
    use labdessem_core::{
        entities::{Branch, Bus},
        ids::{BranchId, BusId, SubmarketId},
        system::{StudyHorizon, System},
    };

    fn make_branch(id: usize, from: usize, to: usize) -> Branch {
        Branch {
            id: BranchId(id),
            name: format!("branch_{id}"),
            from_bus_id: BusId(from),
            to_bus_id: BusId(to),
            reactance_pu: 0.1,
            thermal_limit_mw: 100.0,
        }
    }

    fn reference_bus_only_system() -> System {
        System {
            horizon: StudyHorizon {
                periods: 1,
                period_duration_hours: 1.0,
                original_periods: 1,
                original_period_durations_hours: vec![1.0],
                internal_to_original_period: vec![1],
                internal_subperiod_index: vec![1],
            },
            branches: vec![make_branch(1, 0, 0), make_branch(2, 0, 0)],
            buses: vec![Bus {
                id: BusId(0),
                name: "bus_0".to_owned(),
                submarket_id: SubmarketId(1),
                angle_reference: true,
                demand_mw: vec![0.0],
            }],
            thermal_unit_commitment_enabled: false,
            hydro_unit_commitment_enabled: false,
            ton_residual_enabled: false,
            fpha_enabled: false,
            future_cost_enabled: false,
            residual_costs: vec![],
            future_cost_cuts: vec![],
            submarkets: vec![],
            interchange_limits: vec![],
            operational_limits: vec![],
            thermal_plants: vec![],
            hydro_plants: vec![],
            renewable_plants: vec![],
            pumping_plants: vec![],
            inflow_history: vec![],
        }
    }

    #[test]
    fn dc_network_model_without_non_slack_buses_has_empty_rows() {
        let model = DcNetworkModel::from_system(&reference_bus_only_system()).unwrap();

        assert_eq!(model.branch_count(), 2);
        assert_eq!(model.bus_count(), 0);
        for branch_idx in 0..2 {
            assert_eq!(model.ptdf_row_for_branch(branch_idx), [] as [f64; 0]);
        }
    }

    #[test]
    fn non_slack_bus_indices_follow_non_slack_ids() {
        let mut system = reference_bus_only_system();
        system.buses = (1..=4)
            .map(|id| Bus {
                id: BusId(id),
                name: format!("bus_{id}"),
                submarket_id: SubmarketId(1),
                angle_reference: id == 2,
                demand_mw: vec![0.0],
            })
            .collect();
        system.branches = vec![
            make_branch(1, 1, 2),
            make_branch(2, 2, 3),
            make_branch(3, 3, 4),
            make_branch(4, 4, 1),
        ];

        let model = DcNetworkModel::from_system(&system).unwrap();

        assert_eq!(model.non_slack_bus_indices, [0, 2, 3]);
        for (position, &bus_idx) in model.non_slack_bus_indices.iter().enumerate() {
            assert_eq!(system.buses[bus_idx].id, model.non_slack_bus_ids[position]);
        }
    }
}
