//! Seeded synthetic `System` generator (ADR-018).
//!
//! The same `(seed, dims)` pair yields the same `System` on every machine: the generator is
//! integer-only (`SplitMix64`) and uses no libm function. The draw order is part of the
//! contract: buses, then branches, then thermals, then hydros.

use crate::entities::Branch;
use crate::ids::{BranchId, BusId};
use crate::system::{StudyHorizon, System};

use super::{minimal_bus, minimal_hydro, minimal_submarket, minimal_system, minimal_thermal};

const SLACK_COST_PER_MWH: f64 = 5000.0;
const HYDRO_MAX_TURBINING_HM3: f64 = 0.1;
const UNIT_SCALE: f64 = 1.0 / (1u64 << 53) as f64;

/// Dimensions of a synthetic system.
///
/// `thermals` counts the drawn plants only: one slack thermal per submarket is added on top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyntheticDims {
    pub buses: usize,
    pub branches: usize,
    pub thermals: usize,
    pub hydros: usize,
    pub submarkets: usize,
    pub periods: usize,
    pub line_capacity_factor: f64,
}

/// A named synthetic measurement case.
///
/// The measurement reports and the tests cite a case by its `name`. Changing `seed` or `dims`
/// changes the `System` and invalidates every number already measured on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyntheticCase {
    pub name: &'static str,
    pub seed: u64,
    pub dims: SyntheticDims,
}

/// The case of the measurement reports.
pub const SYNTHETIC: SyntheticCase = SyntheticCase {
    name: "synthetic",
    seed: 2026,
    dims: SyntheticDims {
        buses: 150,
        branches: 250,
        thermals: 60,
        hydros: 20,
        submarkets: 4,
        periods: 24,
        line_capacity_factor: 4.0,
    },
};

/// The small case of the allocation ceiling test.
pub const SYNTHETIC_SMALL: SyntheticCase = SyntheticCase {
    name: "synthetic-small",
    seed: 19,
    dims: SyntheticDims {
        buses: 30,
        branches: 45,
        thermals: 10,
        hydros: 4,
        submarkets: 2,
        periods: 24,
        line_capacity_factor: 2.0,
    },
};

/// More of everything than `SYNTHETIC`, over two days; validates the memory estimate outside its
/// calibration.
pub const SYNTHETIC_LARGE: SyntheticCase = SyntheticCase {
    name: "synthetic-large",
    seed: 2026,
    dims: SyntheticDims {
        buses: 250,
        branches: 400,
        thermals: 120,
        hydros: 40,
        submarkets: 4,
        periods: 48,
        line_capacity_factor: 4.0,
    },
};

/// Many buses and branches with few units, so few injections per bus; validates the memory
/// estimate outside its calibration.
pub const SYNTHETIC_LOW_INJECTION: SyntheticCase = SyntheticCase {
    name: "synthetic-low-injection",
    seed: 2026,
    dims: SyntheticDims {
        buses: 200,
        branches: 400,
        thermals: 15,
        hydros: 5,
        submarkets: 4,
        periods: 24,
        line_capacity_factor: 4.0,
    },
};

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * UNIT_SCALE
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

fn triangle(t: usize, periods: usize) -> f64 {
    let span = (periods - 1).max(1) as f64;
    1.0 - (2.0 * t as f64 / span - 1.0).abs()
}

fn peak(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

/// Builds a connected, feasible-without-deficit `System` from a seed and its dimensions.
///
/// # Panics
///
/// Panics when a dimension precondition is violated.
pub fn synthetic_system(seed: u64, dims: &SyntheticDims) -> System {
    assert!(dims.buses >= 2, "synthetic_system: buses must be >= 2");
    assert!(
        dims.submarkets >= 1,
        "synthetic_system: submarkets must be >= 1"
    );
    assert!(
        dims.buses >= dims.submarkets,
        "synthetic_system: buses must be >= submarkets"
    );
    assert!(
        dims.branches >= dims.buses - 1,
        "synthetic_system: branches must be >= buses - 1"
    );
    assert!(dims.periods >= 1, "synthetic_system: periods must be >= 1");
    assert!(
        dims.line_capacity_factor > 0.0,
        "synthetic_system: line_capacity_factor must be > 0"
    );

    let periods = dims.periods;
    let mut rng = SplitMix64(seed);
    let submarket_of = |bus: usize| 1 + (bus - 1) % dims.submarkets;

    let horizon = StudyHorizon {
        periods,
        period_duration_hours: 1.0,
        original_periods: periods,
        original_period_durations_hours: vec![1.0; periods],
        internal_to_original_period: (1..=periods).collect(),
        internal_subperiod_index: vec![1; periods],
    };

    let profile: Vec<f64> = (0..periods)
        .map(|t| 0.8 + 0.4 * triangle(t, periods))
        .collect();
    let mut buses = Vec::with_capacity(dims.buses);
    for id in 1..=dims.buses {
        let base = rng.range(20.0, 80.0);
        let mut bus = minimal_bus(id, submarket_of(id), 0.0, periods);
        for (demand, scale) in bus.demand_mw.iter_mut().zip(&profile) {
            *demand = base * scale;
        }
        buses.push(bus);
    }

    let mut total_demand = vec![0.0; periods];
    let mut submarket_demand = vec![vec![0.0; periods]; dims.submarkets];
    for bus in &buses {
        let by_submarket = &mut submarket_demand[bus.submarket_id.0 - 1];
        for ((total, in_submarket), demand) in total_demand
            .iter_mut()
            .zip(by_submarket.iter_mut())
            .zip(&bus.demand_mw)
        {
            *total += demand;
            *in_submarket += demand;
        }
    }
    let line_capacity_mw = dims.line_capacity_factor * (peak(&total_demand) / dims.buses as f64);

    let mut branches = Vec::with_capacity(dims.branches);
    for id in 1..=dims.branches {
        let (from, to) = if id < dims.buses {
            let from = id + 1;
            (from, 1 + rng.below(from - 1))
        } else {
            let from = 1 + rng.below(dims.buses);
            let to = 1 + rng.below(dims.buses - 1);
            (from, if to >= from { to + 1 } else { to })
        };
        branches.push(Branch {
            id: BranchId(id),
            name: format!("SYN-L{id}"),
            from_bus_id: BusId(from),
            to_bus_id: BusId(to),
            reactance_pu: rng.range(0.01, 0.2),
            thermal_limit_mw: line_capacity_mw,
        });
    }

    let mut thermal_plants = Vec::with_capacity(dims.thermals + dims.submarkets);
    for id in 1..=dims.thermals {
        let bus = 1 + rng.below(dims.buses);
        let cost = rng.range(50.0, 500.0);
        let capacity = rng.range(50.0, 300.0);
        thermal_plants.push(minimal_thermal(id, submarket_of(bus), bus, cost, capacity));
    }
    for (index, demand) in submarket_demand.iter().enumerate() {
        let submarket = index + 1;
        thermal_plants.push(minimal_thermal(
            dims.thermals + submarket,
            submarket,
            submarket,
            SLACK_COST_PER_MWH,
            peak(demand),
        ));
    }

    let mut hydro_plants = Vec::with_capacity(dims.hydros);
    for id in 1..=dims.hydros {
        let bus = 1 + rng.below(dims.buses);
        let productivity = rng.range(0.8, 1.0);
        let inflow = rng.range(1.0, 10.0);
        hydro_plants.push(minimal_hydro(
            id,
            submarket_of(bus),
            bus,
            productivity,
            HYDRO_MAX_TURBINING_HM3,
            inflow,
            periods,
        ));
    }

    let submarkets = submarket_demand
        .into_iter()
        .enumerate()
        .map(|(index, demand)| {
            let mut submarket = minimal_submarket(index + 1, 0.0, 0);
            submarket.demand_mw = demand;
            submarket
        })
        .collect();

    System {
        horizon,
        submarkets,
        buses,
        branches,
        thermal_plants,
        hydro_plants,
        ..minimal_system()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::VecDeque;

    use super::{SplitMix64, SyntheticDims, synthetic_system};
    use crate::system::System;

    const DIMS: SyntheticDims = SyntheticDims {
        buses: 24,
        branches: 34,
        thermals: 10,
        hydros: 5,
        submarkets: 4,
        periods: 48,
        line_capacity_factor: 2.0,
    };

    fn total_peak(system: &System) -> f64 {
        (0..system.horizon.periods)
            .map(|t| {
                system
                    .buses
                    .iter()
                    .fold(0.0, |sum, bus| sum + bus.demand_mw[t])
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn splitmix64_matches_reference_vector() {
        assert_eq!(SplitMix64(0).next_u64(), 0xE220_A839_7B1D_CDAF);
    }

    #[test]
    fn synthetic_system_is_deterministic_for_a_seed() {
        assert_eq!(synthetic_system(7, &DIMS), synthetic_system(7, &DIMS));
        assert_ne!(synthetic_system(7, &DIMS), synthetic_system(8, &DIMS));
    }

    #[test]
    fn synthetic_system_validates() {
        let tiny = SyntheticDims {
            buses: 2,
            branches: 1,
            thermals: 0,
            hydros: 0,
            submarkets: 1,
            periods: 1,
            line_capacity_factor: 1.0,
        };
        let large = SyntheticDims {
            buses: 300,
            branches: 450,
            thermals: 60,
            hydros: 30,
            submarkets: 4,
            periods: 24,
            line_capacity_factor: 4.0,
        };
        for dims in [tiny, DIMS, large] {
            synthetic_system(1, &dims).validate().unwrap();
        }
    }

    #[test]
    fn synthetic_network_is_connected() {
        let system = synthetic_system(3, &DIMS);
        let mut adjacency = vec![Vec::new(); DIMS.buses + 1];
        for branch in &system.branches {
            adjacency[branch.from_bus_id.0].push(branch.to_bus_id.0);
            adjacency[branch.to_bus_id.0].push(branch.from_bus_id.0);
        }
        let mut visited = [false; DIMS.buses + 1];
        visited[1] = true;
        let mut reached = 1;
        let mut queue = VecDeque::from([1]);
        while let Some(bus) = queue.pop_front() {
            for &next in &adjacency[bus] {
                if !visited[next] {
                    visited[next] = true;
                    reached += 1;
                    queue.push_back(next);
                }
            }
        }
        assert_eq!(reached, DIMS.buses);
    }

    #[test]
    fn synthetic_dims_are_honoured() {
        let system = synthetic_system(5, &DIMS);
        assert_eq!(system.buses.len(), DIMS.buses);
        assert_eq!(system.branches.len(), DIMS.branches);
        assert_eq!(system.thermal_plants.len(), DIMS.thermals + DIMS.submarkets);
        assert_eq!(system.hydro_plants.len(), DIMS.hydros);
        assert_eq!(system.submarkets.len(), DIMS.submarkets);
        assert_eq!(system.horizon.periods, DIMS.periods);
    }

    #[test]
    fn submarket_demand_is_sum_of_bus_demand() {
        let system = synthetic_system(5, &DIMS);
        for submarket in &system.submarkets {
            for (t, demand) in submarket.demand_mw.iter().enumerate() {
                let sum = system
                    .buses
                    .iter()
                    .filter(|bus| bus.submarket_id == submarket.id)
                    .fold(0.0, |sum, bus| sum + bus.demand_mw[t]);
                assert_eq!(demand.to_bits(), sum.to_bits());
            }
        }
    }

    #[test]
    fn slack_thermals_cover_peak_demand_per_submarket() {
        let system = synthetic_system(9, &DIMS);
        for submarket in &system.submarkets {
            let plant = &system.thermal_plants[DIMS.thermals + submarket.id.0 - 1];
            let unit = &plant.units[0];
            let peak = submarket.demand_mw.iter().copied().fold(0.0, f64::max);
            assert_eq!(plant.id.0, DIMS.thermals + submarket.id.0);
            assert_eq!(plant.submarket_id, submarket.id);
            assert_eq!(plant.bus_id.0, submarket.id.0);
            assert_eq!(unit.variable_cost_per_mwh, 5000.0);
            assert_eq!(unit.max_generation_mw.to_bits(), peak.to_bits());
        }
    }

    #[test]
    fn synthetic_line_capacity_is_factor_times_mean_bus_peak() {
        for buses in [30, 300] {
            let dims = SyntheticDims {
                buses,
                branches: buses + buses / 2,
                ..DIMS
            };
            let system = synthetic_system(11, &dims);
            let expected = dims.line_capacity_factor * (total_peak(&system) / buses as f64);
            for branch in &system.branches {
                assert_eq!(branch.thermal_limit_mw.to_bits(), expected.to_bits());
                assert!(branch.thermal_limit_mw <= dims.line_capacity_factor * 96.0);
            }
        }
    }

    #[test]
    fn synthetic_hydros_use_fixed_max_turbining() {
        let system = synthetic_system(13, &DIMS);
        for plant in &system.hydro_plants {
            for unit in plant.groups.iter().flat_map(|group| &group.units) {
                let expected = plant.specific_productivity_mw_per_m3s * 0.1 * 1000.0;
                assert_eq!(unit.max_turbining_hm3, 0.1);
                assert_eq!(unit.max_generation_mw.to_bits(), expected.to_bits());
            }
        }
    }
}
