//! Flow computation for DC power flow analysis.

use std::collections::HashMap;

use labdessem_core::{ColumnOffsets, ids::BusId, system::System};

use crate::linalg::dot;
use crate::topology::model::DcNetworkModel;
use crate::types::{FlowBuffers, LineFlowResult};

/// Compute line flows for all branches and periods.
pub fn compute_line_flows(
    system: &System,
    dc_network: &DcNetworkModel,
    primal_values: &[f64],
    col_offsets: &ColumnOffsets,
) -> Vec<LineFlowResult> {
    let mut buffers = FlowBuffers::new(system, dc_network);
    compute_flow_values(system, dc_network, primal_values, col_offsets, &mut buffers);

    let bus_names: HashMap<BusId, &str> = system
        .buses
        .iter()
        .map(|bus| (bus.id, bus.name.as_str()))
        .collect();
    let bus_name = |bus_id: BusId| {
        bus_names
            .get(&bus_id)
            .map_or_else(|| format!("BUS-{}", bus_id.0), |name| (*name).to_string())
    };

    let branch_count = system.branches.len();
    let mut line_flows = Vec::with_capacity(system.horizon.periods * branch_count);
    for period in 0..system.horizon.periods {
        for (branch_idx, branch) in system.branches.iter().enumerate() {
            line_flows.push(LineFlowResult {
                branch_id: branch.id,
                branch_name: branch.name.clone(),
                from_bus_name: bus_name(branch.from_bus_id),
                to_bus_name: bus_name(branch.to_bus_id),
                period: period + 1,
                flow_mw: buffers.flows[period * branch_count + branch_idx],
                limit_mw: branch.thermal_limit_mw,
            });
        }
    }

    line_flows
}

#[allow(clippy::expect_used)]
pub(crate) fn compute_flow_values(
    system: &System,
    dc_network: &DcNetworkModel,
    primal_values: &[f64],
    col_offsets: &ColumnOffsets,
    buffers: &mut FlowBuffers,
) {
    let horizon = system.horizon.periods;
    let bus_count = dc_network.non_slack_bus_ids.len();
    let branch_count = system.branches.len();
    debug_assert!(
        buffers.injections.capacity() >= horizon * bus_count
            && buffers.flows.capacity() >= horizon * branch_count,
        "FlowBuffers must come from FlowBuffers::new for this system and network"
    );
    buffers.injections.clear();
    buffers.injections.resize(horizon * bus_count, 0.0);
    let injections = &mut buffers.injections;

    // Thermal generation
    let mut thermal_unit_idx = 0;
    for plant in &system.thermal_plants {
        let bus_pos = dc_network.non_slack_bus_positions.get(&plant.bus_id);
        for _unit in &plant.units {
            if let Some(&bus_pos) = bus_pos {
                for period in 0..horizon {
                    let idx = col_offsets.thermal_generation + thermal_unit_idx * horizon + period;
                    injections[period * bus_count + bus_pos] += primal_values[idx];
                }
            }
            thermal_unit_idx += 1;
        }
    }

    // Hydro generation
    let mut hydro_unit_idx = 0;
    for plant in &system.hydro_plants {
        let bus_pos = dc_network.non_slack_bus_positions.get(&plant.bus_id);
        for group in &plant.groups {
            for _unit in &group.units {
                if let Some(&bus_pos) = bus_pos {
                    for period in 0..horizon {
                        let idx = col_offsets.hydro_generation + hydro_unit_idx * horizon + period;
                        injections[period * bus_count + bus_pos] += primal_values[idx];
                    }
                }
                hydro_unit_idx += 1;
            }
        }
    }

    // Renewable generation
    for (plant_idx, plant) in system.renewable_plants.iter().enumerate() {
        let Some(&bus_pos) = dc_network.non_slack_bus_positions.get(&plant.bus_id) else {
            continue;
        };
        for period in 0..horizon {
            let idx = col_offsets.renewable_generation + plant_idx * horizon + period;
            injections[period * bus_count + bus_pos] += primal_values[idx];
        }
    }

    // Pumping (negative injection - consumption)
    let flow_conversion = system.horizon.period_duration_hours * 0.0036;
    for (plant_idx, plant) in system.pumping_plants.iter().enumerate() {
        let Some(&bus_pos) = dc_network.non_slack_bus_positions.get(&plant.bus_id) else {
            continue;
        };
        for period in 0..horizon {
            let idx = col_offsets.pumping + plant_idx * horizon + period;
            let pumping_hm3 = primal_values[idx];
            let consumption_mw =
                pumping_hm3 * plant.specific_consumption_mw_per_m3s / flow_conversion;
            injections[period * bus_count + bus_pos] -= consumption_mw;
        }
    }

    // Demand (negative injection)
    for bus_id in &dc_network.non_slack_bus_ids {
        let Some(&bus_pos) = dc_network.non_slack_bus_positions.get(bus_id) else {
            continue;
        };
        let bus = system
            .buses
            .iter()
            .find(|bus| bus.id == *bus_id)
            .expect("bus should exist for non-slack PTDF position");
        for (period, demand_mw) in bus.demand_mw[..horizon].iter().enumerate() {
            injections[period * bus_count + bus_pos] -= demand_mw;
        }
    }

    // Every element is written below, so the flows of the previous call need no clearing.
    buffers.flows.resize(horizon * branch_count, 0.0);
    for period in 0..horizon {
        let period_injections = &buffers.injections[period * bus_count..(period + 1) * bus_count];
        for branch_idx in 0..branch_count {
            buffers.flows[period * branch_count + branch_idx] = dot(
                dc_network.ptdf_row_for_branch(branch_idx),
                period_injections,
            );
        }
    }
}
