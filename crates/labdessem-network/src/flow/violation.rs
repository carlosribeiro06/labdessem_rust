//! Flow violation detection.

use labdessem_core::{ColumnOffsets, system::System};

use crate::linalg::round_to_digits;
use crate::topology::model::DcNetworkModel;
use crate::types::{FlowBuffers, FlowViolation};

use super::computation::compute_flow_values;

/// Detect flow violations from primal solution values.
///
/// Clears `out` and fills it with the violations, period by period and branch by branch. The
/// flows go through `buffers`, which must come from `FlowBuffers::new` for the same system and
/// network; with `buffers` and `out` at capacity the only allocation is the name of each violated
/// branch.
pub fn detect_flow_violations(
    system: &System,
    dc_network: &DcNetworkModel,
    primal_values: &[f64],
    col_offsets: &ColumnOffsets,
    buffers: &mut FlowBuffers,
    out: &mut Vec<FlowViolation>,
) {
    out.clear();
    compute_flow_values(system, dc_network, primal_values, col_offsets, buffers);

    let branch_count = system.branches.len();
    for period in 0..system.horizon.periods {
        for (branch_idx, branch) in system.branches.iter().enumerate() {
            let flow = buffers.flows[period * branch_count + branch_idx];
            if round_to_digits(flow, 4).abs() > branch.thermal_limit_mw {
                out.push(FlowViolation {
                    branch_idx,
                    branch_id: branch.id,
                    branch_name: branch.name.clone(),
                    period: period + 1,
                    flow_mw: flow,
                    limit_mw: branch.thermal_limit_mw,
                });
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::detect_flow_violations;
    use crate::flow::compute_line_flows;
    use crate::linalg::{dot, round_to_digits};
    use crate::topology::model::DcNetworkModel;
    use crate::types::{FlowBuffers, LineFlowResult};
    use labdessem_core::{
        ColumnOffsets,
        entities::{PumpingPlant, RenewablePlant},
        ids::{BusId, HydroPlantId, PumpingPlantId, RenewablePlantId, SubmarketId},
        system::System,
        test_support::synthetic::{SyntheticDims, synthetic_system},
    };

    /// One period of bus injections of the pre-buffer code, which kept one row per period.
    type PeriodRow = Vec<f64>;

    // The pre-buffer path, copied literally from before the buffers: the oracle that the numeric
    // path is compared against bit by bit. It must not change.

    fn reference_bus_name(system: &System, bus_id: BusId) -> String {
        system
            .buses
            .iter()
            .find(|bus| bus.id == bus_id)
            .map_or_else(|| format!("BUS-{}", bus_id.0), |bus| bus.name.clone())
    }

    fn reference_injections_by_period(
        system: &System,
        dc_network: &DcNetworkModel,
        primal_values: &[f64],
        col_offsets: &ColumnOffsets,
    ) -> Vec<PeriodRow> {
        let horizon = system.horizon.periods;
        let bus_count = dc_network.non_slack_bus_ids.len();
        let mut injections = vec![vec![0.0; bus_count]; horizon];

        let mut thermal_unit_idx = 0;
        for plant in &system.thermal_plants {
            let bus_pos = dc_network.non_slack_bus_positions.get(&plant.bus_id);
            for _unit in &plant.units {
                if let Some(&bus_pos) = bus_pos {
                    for (period, period_injections) in injections.iter_mut().enumerate() {
                        let idx =
                            col_offsets.thermal_generation + thermal_unit_idx * horizon + period;
                        period_injections[bus_pos] += primal_values[idx];
                    }
                }
                thermal_unit_idx += 1;
            }
        }

        let mut hydro_unit_idx = 0;
        for plant in &system.hydro_plants {
            let bus_pos = dc_network.non_slack_bus_positions.get(&plant.bus_id);
            for group in &plant.groups {
                for _unit in &group.units {
                    if let Some(&bus_pos) = bus_pos {
                        for (period, period_injections) in injections.iter_mut().enumerate() {
                            let idx =
                                col_offsets.hydro_generation + hydro_unit_idx * horizon + period;
                            period_injections[bus_pos] += primal_values[idx];
                        }
                    }
                    hydro_unit_idx += 1;
                }
            }
        }

        for (plant_idx, plant) in system.renewable_plants.iter().enumerate() {
            let Some(&bus_pos) = dc_network.non_slack_bus_positions.get(&plant.bus_id) else {
                continue;
            };
            for (period, period_injections) in injections.iter_mut().enumerate() {
                let idx = col_offsets.renewable_generation + plant_idx * horizon + period;
                period_injections[bus_pos] += primal_values[idx];
            }
        }

        let flow_conversion = system.horizon.period_duration_hours * 0.0036;
        for (plant_idx, plant) in system.pumping_plants.iter().enumerate() {
            let Some(&bus_pos) = dc_network.non_slack_bus_positions.get(&plant.bus_id) else {
                continue;
            };
            for (period, period_injections) in injections.iter_mut().enumerate() {
                let idx = col_offsets.pumping + plant_idx * horizon + period;
                let pumping_hm3 = primal_values[idx];
                let consumption_mw =
                    pumping_hm3 * plant.specific_consumption_mw_per_m3s / flow_conversion;
                period_injections[bus_pos] -= consumption_mw;
            }
        }

        for bus_id in &dc_network.non_slack_bus_ids {
            let Some(&bus_pos) = dc_network.non_slack_bus_positions.get(bus_id) else {
                continue;
            };
            let bus = system
                .buses
                .iter()
                .find(|bus| bus.id == *bus_id)
                .expect("bus should exist for non-slack PTDF position");
            for period in 0..horizon {
                injections[period][bus_pos] -= bus.demand_mw[period];
            }
        }

        injections
    }

    fn reference_line_flows(
        system: &System,
        dc_network: &DcNetworkModel,
        primal_values: &[f64],
        col_offsets: &ColumnOffsets,
    ) -> Vec<LineFlowResult> {
        let injections =
            reference_injections_by_period(system, dc_network, primal_values, col_offsets);
        let mut line_flows = Vec::with_capacity(system.horizon.periods * system.branches.len());

        for (period, period_injections) in injections.iter().enumerate() {
            for (branch_idx, branch) in system.branches.iter().enumerate() {
                let flow = dot(
                    dc_network.ptdf_row_for_branch(branch_idx),
                    period_injections,
                );
                line_flows.push(LineFlowResult {
                    branch_id: branch.id,
                    branch_name: branch.name.clone(),
                    from_bus_name: reference_bus_name(system, branch.from_bus_id),
                    to_bus_name: reference_bus_name(system, branch.to_bus_id),
                    period: period + 1,
                    flow_mw: flow,
                    limit_mw: branch.thermal_limit_mw,
                });
            }
        }

        line_flows
    }

    /// The entries of the old `detect_flow_violations` loop, which kept the line flows over the
    /// limit; `FlowViolation` is built from the same fields.
    fn reference_violations(
        system: &System,
        dc_network: &DcNetworkModel,
        primal_values: &[f64],
        col_offsets: &ColumnOffsets,
    ) -> Vec<LineFlowResult> {
        reference_line_flows(system, dc_network, primal_values, col_offsets)
            .into_iter()
            .filter(|line_flow| round_to_digits(line_flow.flow_mw, 4).abs() > line_flow.limit_mw)
            .collect()
    }

    struct Case {
        system: System,
        dc_network: DcNetworkModel,
        col_offsets: ColumnOffsets,
        primal: Vec<f64>,
    }

    fn seeded_values(seed: u64, count: usize) -> Vec<f64> {
        let mut state = seed;
        (0..count)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 11) as f64 / (1u64 << 53) as f64
            })
            .collect()
    }

    /// A synthetic system with every injection family: a second thermal unit, a second unit in
    /// each hydro plant, and renewable and pumping plants on the angle reference bus (skipped)
    /// and on other buses, two of each on buses 2 and 3.
    fn case(buses: usize, branches: usize, seed: u64) -> Case {
        let dims = SyntheticDims {
            buses,
            branches,
            thermals: 4,
            hydros: 2,
            submarkets: 2,
            periods: 2,
            line_capacity_factor: 4.0,
        };
        let mut system = synthetic_system(seed, &dims);
        for bus in &mut system.buses {
            bus.name = format!("NODE-{}", bus.id.0);
        }
        // Bus 2 gets a plant of every family, so the order of the five sums on one element shows;
        // the first hydro plant sits on the angle reference bus, so its units are skipped.
        system.thermal_plants[0].bus_id = BusId(2);
        system.hydro_plants[0].bus_id = BusId(1);
        system.hydro_plants[1].bus_id = BusId(2);
        let extra_thermal_unit = system.thermal_plants[0].units[0].clone();
        system.thermal_plants[0].units.push(extra_thermal_unit);
        for plant in &mut system.hydro_plants {
            let extra_hydro_unit = plant.groups[0].units[0].clone();
            plant.groups[0].units.push(extra_hydro_unit);
        }
        let periods = system.horizon.periods;
        let renewable_buses = [1, 3, 2, 2, 3, buses];
        system.renewable_plants = renewable_buses
            .iter()
            .enumerate()
            .map(|(idx, &bus)| RenewablePlant {
                id: RenewablePlantId(idx + 1),
                name: format!("RENEW-{}", idx + 1),
                submarket_id: SubmarketId(1),
                bus_id: BusId(bus),
                available_generation_mw: vec![0.0; periods],
            })
            .collect();
        let pumping_buses = [1, 2, 3, 2, 3, buses - 1];
        system.pumping_plants = pumping_buses
            .iter()
            .enumerate()
            .map(|(idx, &bus)| PumpingPlant {
                id: PumpingPlantId(idx + 1),
                name: format!("PUMP-{}", idx + 1),
                submarket_id: SubmarketId(1),
                bus_id: BusId(bus),
                downstream_hydro_id: HydroPlantId(1),
                upstream_hydro_id: HydroPlantId(2),
                min_pumping_hm3: 0.0,
                max_pumping_hm3: 1.0,
                specific_consumption_mw_per_m3s: 0.002 + 0.001 * idx as f64,
            })
            .collect();
        let dc_network = DcNetworkModel::from_system(&system).unwrap();

        let thermal_units: usize = system.thermal_plants.iter().map(|p| p.units.len()).sum();
        let hydro_units: usize = system
            .hydro_plants
            .iter()
            .flat_map(|plant| &plant.groups)
            .map(|group| group.units.len())
            .sum();
        let renewable_plants = system.renewable_plants.len();
        let pumping_plants = system.pumping_plants.len();
        let col_offsets = ColumnOffsets {
            thermal_generation: 0,
            hydro_generation: thermal_units * periods,
            renewable_generation: (thermal_units + hydro_units) * periods,
            pumping: (thermal_units + hydro_units + renewable_plants) * periods,
            ..ColumnOffsets::default()
        };
        let total = (thermal_units + hydro_units + renewable_plants + pumping_plants) * periods;
        let mut primal = seeded_values(seed, total);
        // Hydro and pumping values are large and thermal and renewable ones small: a small term
        // added before or after a large one rounds differently, so the order of the five sums on
        // one bus shows in the bits.
        for (start, end, scale) in [
            (0, col_offsets.hydro_generation, 3.0),
            (
                col_offsets.hydro_generation,
                col_offsets.renewable_generation,
                2e16,
            ),
            (col_offsets.renewable_generation, col_offsets.pumping, 3.0),
            (col_offsets.pumping, total, 2e16),
        ] {
            for value in &mut primal[start..end] {
                *value *= scale;
            }
        }

        // Each limit is the mean |flow| of its branch over the periods, so some branches are
        // above it in one period and below it in another.
        let flows = reference_line_flows(&system, &dc_network, &primal, &col_offsets);
        for branch in &mut system.branches {
            let total_flow: f64 = flows
                .iter()
                .filter(|line_flow| line_flow.branch_id == branch.id)
                .map(|line_flow| line_flow.flow_mw.abs())
                .sum();
            branch.thermal_limit_mw = total_flow / periods as f64;
        }

        Case {
            system,
            dc_network,
            col_offsets,
            primal,
        }
    }

    fn cases() -> Vec<Case> {
        let mut cases = Vec::new();
        for (buses, branches) in [(24, 38), (60, 100)] {
            for seed in 1..=3 {
                cases.push(case(buses, branches, seed));
            }
        }
        cases
    }

    fn assert_same_line_flow(actual: &LineFlowResult, expected: &LineFlowResult) {
        assert_eq!(actual.branch_id, expected.branch_id);
        assert_eq!(actual.branch_name, expected.branch_name);
        assert_eq!(actual.from_bus_name, expected.from_bus_name);
        assert_eq!(actual.to_bus_name, expected.to_bus_name);
        assert_eq!(actual.period, expected.period);
        assert_eq!(actual.flow_mw.to_bits(), expected.flow_mw.to_bits());
        assert_eq!(actual.limit_mw.to_bits(), expected.limit_mw.to_bits());
    }

    #[test]
    fn flow_violations_match_reference_named_path() {
        for Case {
            system,
            dc_network,
            col_offsets,
            primal,
        } in cases()
        {
            let expected_flows = reference_line_flows(&system, &dc_network, &primal, &col_offsets);
            let flows = compute_line_flows(&system, &dc_network, &primal, &col_offsets);
            assert_eq!(flows.len(), expected_flows.len());
            for (actual, expected) in flows.iter().zip(&expected_flows) {
                assert_same_line_flow(actual, expected);
            }

            // Without the angle reference bus in `system.buses`, its name falls back to `BUS-<id>`.
            // The model must come from the system it is used with, so the reference bus is moved
            // last (a stable sort keeps the order of the others) before the model is rebuilt and
            // the bus is dropped: every non-slack bus index stays valid.
            let mut without_reference = system.clone();
            without_reference
                .buses
                .sort_by_key(|bus| bus.angle_reference);
            let reference_last = DcNetworkModel::from_system(&without_reference).unwrap();
            assert_eq!(
                reference_last.non_slack_bus_ids,
                dc_network.non_slack_bus_ids
            );
            for branch_idx in 0..system.branches.len() {
                let rebuilt = reference_last.ptdf_row_for_branch(branch_idx);
                let original = dc_network.ptdf_row_for_branch(branch_idx);
                assert!(
                    rebuilt
                        .iter()
                        .zip(original)
                        .all(|(a, b)| a.to_bits() == b.to_bits())
                );
            }
            without_reference.buses.retain(|bus| !bus.angle_reference);
            let expected_flows =
                reference_line_flows(&without_reference, &reference_last, &primal, &col_offsets);
            let flows =
                compute_line_flows(&without_reference, &reference_last, &primal, &col_offsets);
            assert!(
                flows
                    .iter()
                    .any(|line_flow| line_flow.from_bus_name == "BUS-1"
                        || line_flow.to_bus_name == "BUS-1")
            );
            assert_eq!(flows.len(), expected_flows.len());
            for (actual, expected) in flows.iter().zip(&expected_flows) {
                assert_same_line_flow(actual, expected);
            }

            let expected = reference_violations(&system, &dc_network, &primal, &col_offsets);
            let mut buffers = FlowBuffers::new(&system, &dc_network);
            let mut violations = Vec::new();
            detect_flow_violations(
                &system,
                &dc_network,
                &primal,
                &col_offsets,
                &mut buffers,
                &mut violations,
            );
            let expected_injections =
                reference_injections_by_period(&system, &dc_network, &primal, &col_offsets);
            let bus_count = dc_network.bus_count();
            assert_eq!(
                buffers.injections.len(),
                expected_injections.len() * bus_count
            );
            for (period, period_injections) in expected_injections.iter().enumerate() {
                for (bus_pos, injection) in period_injections.iter().enumerate() {
                    assert_eq!(
                        buffers.injections[period * bus_count + bus_pos].to_bits(),
                        injection.to_bits()
                    );
                }
            }
            assert!(!violations.is_empty(), "no branch above its limit");
            assert!(
                violations.len() < flows.len(),
                "no branch below its limit: {} of {}",
                violations.len(),
                flows.len()
            );
            assert_eq!(violations.len(), expected.len());
            for (violation, expected) in violations.iter().zip(&expected) {
                assert_eq!(violation.branch_id, expected.branch_id);
                assert_eq!(violation.branch_name, expected.branch_name);
                assert_eq!(violation.period, expected.period);
                assert_eq!(violation.flow_mw.to_bits(), expected.flow_mw.to_bits());
                assert_eq!(violation.limit_mw.to_bits(), expected.limit_mw.to_bits());
                assert_eq!(
                    system.branches[violation.branch_idx].id,
                    violation.branch_id
                );
            }
        }
    }

    #[test]
    fn detect_flow_violations_reuses_buffers() {
        for Case {
            system,
            dc_network,
            col_offsets,
            primal,
        } in cases()
        {
            let mut buffers = FlowBuffers::new(&system, &dc_network);
            let mut out = Vec::new();
            detect_flow_violations(
                &system,
                &dc_network,
                &primal,
                &col_offsets,
                &mut buffers,
                &mut out,
            );
            let first_out = out.clone();
            let first_flows = buffers.flows.clone();
            assert!(!first_out.is_empty(), "no branch above its limit");
            let pointers = (
                buffers.injections.as_ptr(),
                buffers.flows.as_ptr(),
                out.as_ptr(),
            );

            detect_flow_violations(
                &system,
                &dc_network,
                &primal,
                &col_offsets,
                &mut buffers,
                &mut out,
            );
            assert_eq!(
                pointers,
                (
                    buffers.injections.as_ptr(),
                    buffers.flows.as_ptr(),
                    out.as_ptr()
                ),
                "a buffer was reallocated"
            );
            assert_eq!(out, first_out);
            assert_eq!(
                buffers.flows, first_flows,
                "the second call changed the flows"
            );

            // Another input through the used buffers gives what fresh buffers give.
            let other: Vec<f64> = primal.iter().rev().copied().collect();
            detect_flow_violations(
                &system,
                &dc_network,
                &other,
                &col_offsets,
                &mut buffers,
                &mut out,
            );
            let mut fresh_buffers = FlowBuffers::new(&system, &dc_network);
            let mut fresh_out = Vec::new();
            detect_flow_violations(
                &system,
                &dc_network,
                &other,
                &col_offsets,
                &mut fresh_buffers,
                &mut fresh_out,
            );
            assert_eq!(out, fresh_out, "the previous call leaked into `out`");
            assert_eq!(
                buffers.flows, fresh_buffers.flows,
                "the previous call leaked into the flows"
            );
        }
    }
}
