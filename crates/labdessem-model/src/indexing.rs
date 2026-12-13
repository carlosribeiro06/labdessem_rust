use labdessem_core::{ids::SubmarketId, system::System};

pub use labdessem_core::ColumnOffsets;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThermalUnitIndex {
    pub plant_idx: usize,
    pub unit_idx: usize,
    pub submarket_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydroUnitIndex {
    pub plant_idx: usize,
    pub group_idx: usize,
    pub unit_idx: usize,
    pub submarket_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenewablePlantIndex {
    pub plant_idx: usize,
    pub submarket_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydroPlantIndex {
    pub plant_idx: usize,
    pub submarket_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PumpingPlantIndex {
    pub plant_idx: usize,
    pub submarket_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterchangeIndex {
    pub from_submarket_idx: usize,
    pub to_submarket_idx: usize,
    pub period: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indexing {
    pub hydro_plant_entries: Vec<HydroPlantIndex>,
    pub thermal_unit_entries: Vec<ThermalUnitIndex>,
    pub hydro_unit_entries: Vec<HydroUnitIndex>,
    pub renewable_plant_entries: Vec<RenewablePlantIndex>,
    pub pumping_plant_entries: Vec<PumpingPlantIndex>,
    pub interchange_entries: Vec<InterchangeIndex>,
    pub submarket_ids: Vec<SubmarketId>,
    pub thermal_units: usize,
    pub hydro_units: usize,
    pub renewable_plants: usize,
    pub pumping_plants: usize,
    pub buses: usize,
    pub submarkets: usize,
    pub future_cost_enabled: bool,
    pub thermal_unit_commitment_enabled: bool,
    pub hydro_unit_commitment_enabled: bool,
}

impl Indexing {
    pub fn from_system(system: &System) -> Self {
        let submarket_ids: Vec<_> = system
            .submarkets
            .iter()
            .map(|submarket| submarket.id)
            .collect();

        let thermal_unit_entries = system
            .thermal_plants
            .iter()
            .enumerate()
            .flat_map(|(plant_idx, plant)| {
                let submarket_idx = submarket_position(&submarket_ids, plant.submarket_id);
                plant
                    .units
                    .iter()
                    .enumerate()
                    .map(move |(unit_idx, _)| ThermalUnitIndex {
                        plant_idx,
                        unit_idx,
                        submarket_idx,
                    })
            })
            .collect::<Vec<_>>();

        let hydro_unit_entries =
            system
                .hydro_plants
                .iter()
                .enumerate()
                .flat_map(|(plant_idx, plant)| {
                    let submarket_idx = submarket_position(&submarket_ids, plant.submarket_id);
                    plant
                        .groups
                        .iter()
                        .enumerate()
                        .flat_map(move |(group_idx, group)| {
                            group.units.iter().enumerate().map(move |(unit_idx, _)| {
                                HydroUnitIndex {
                                    plant_idx,
                                    group_idx,
                                    unit_idx,
                                    submarket_idx,
                                }
                            })
                        })
                })
                .collect::<Vec<_>>();

        let hydro_plant_entries = system
            .hydro_plants
            .iter()
            .enumerate()
            .map(|(plant_idx, plant)| HydroPlantIndex {
                plant_idx,
                submarket_idx: submarket_position(&submarket_ids, plant.submarket_id),
            })
            .collect::<Vec<_>>();

        let renewable_plant_entries = system
            .renewable_plants
            .iter()
            .enumerate()
            .map(|(plant_idx, plant)| RenewablePlantIndex {
                plant_idx,
                submarket_idx: submarket_position(&submarket_ids, plant.submarket_id),
            })
            .collect::<Vec<_>>();

        let pumping_plant_entries = system
            .pumping_plants
            .iter()
            .enumerate()
            .map(|(plant_idx, plant)| PumpingPlantIndex {
                plant_idx,
                submarket_idx: submarket_position(&submarket_ids, plant.submarket_id),
            })
            .collect::<Vec<_>>();

        let interchange_entries = (0..system.horizon.periods)
            .flat_map(|period| {
                (0..system.submarkets.len()).flat_map(move |from_submarket_idx| {
                    (0..system.submarkets.len())
                        .filter(move |to_submarket_idx| *to_submarket_idx != from_submarket_idx)
                        .map(move |to_submarket_idx| InterchangeIndex {
                            from_submarket_idx,
                            to_submarket_idx,
                            period,
                        })
                })
            })
            .collect::<Vec<_>>();

        Self {
            thermal_units: thermal_unit_entries.len(),
            hydro_units: hydro_unit_entries.len(),
            renewable_plants: renewable_plant_entries.len(),
            pumping_plants: pumping_plant_entries.len(),
            buses: system.buses.len(),
            submarkets: system.submarkets.len(),
            future_cost_enabled: system.future_cost_enabled,
            thermal_unit_commitment_enabled: system.thermal_unit_commitment_enabled,
            hydro_unit_commitment_enabled: system.hydro_unit_commitment_enabled,
            hydro_plant_entries,
            thermal_unit_entries,
            hydro_unit_entries,
            renewable_plant_entries,
            pumping_plant_entries,
            interchange_entries,
            submarket_ids,
        }
    }

    /// Compute column offsets for variable types.
    ///
    /// Variable ordering follows the layout in `Variables::for_system`.
    pub fn compute_column_offsets(&self, horizon: usize) -> ColumnOffsets {
        let mut offset = 0;

        let thermal_generation = offset;
        offset += self.thermal_units * horizon;

        let hydro_generation = offset;
        offset += self.hydro_units * horizon;

        let hydro_turbining = offset;
        offset += self.hydro_units * horizon;

        let hydro_spillage = offset;
        offset += self.hydro_plant_entries.len() * horizon;

        let hydro_diversion = offset;
        offset += self.hydro_plant_entries.len() * horizon;

        let pumping = offset;
        offset += self.pumping_plants * horizon;

        let hydro_volume = offset;
        offset += self.hydro_plant_entries.len() * (horizon + 1);

        let future_cost = offset;
        if self.future_cost_enabled {
            offset += 1;
        }

        let renewable_generation = offset;
        offset += self.renewable_plants * horizon;

        let interchange = offset;
        offset += self.interchange_entries.len();

        let thermal_commitment = offset;
        if self.thermal_unit_commitment_enabled {
            offset += self.thermal_units * horizon;
        }

        let thermal_startup = offset;
        if self.thermal_unit_commitment_enabled {
            offset += self.thermal_units * horizon;
        }

        let thermal_shutdown = offset;
        if self.thermal_unit_commitment_enabled {
            offset += self.thermal_units * horizon;
        }

        let hydro_commitment = offset;
        if self.hydro_unit_commitment_enabled {
            offset += self.hydro_units * horizon;
        }

        // network_flow_slack and operational_limit_slack are dynamic
        let network_flow_slack = offset;
        let operational_limit_slack = offset;

        ColumnOffsets {
            thermal_generation,
            hydro_generation,
            hydro_turbining,
            hydro_spillage,
            hydro_diversion,
            pumping,
            hydro_volume,
            future_cost,
            renewable_generation,
            interchange,
            thermal_commitment,
            thermal_startup,
            thermal_shutdown,
            hydro_commitment,
            network_flow_slack,
            operational_limit_slack,
            total: offset,
        }
    }
}

fn submarket_position(submarket_ids: &[SubmarketId], submarket_id: SubmarketId) -> usize {
    // Rationale: expect() is safe because System validation guarantees valid submarket IDs
    #[allow(clippy::expect_used)]
    submarket_ids
        .iter()
        .position(|candidate| *candidate == submarket_id)
        .expect("system validation should guarantee known submarket ids")
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{HydroPlantIndex, HydroUnitIndex, Indexing, RenewablePlantIndex, ThermalUnitIndex};

    fn minimal_indexing() -> Indexing {
        Indexing {
            hydro_plant_entries: vec![
                HydroPlantIndex {
                    plant_idx: 0,
                    submarket_idx: 0,
                },
                HydroPlantIndex {
                    plant_idx: 1,
                    submarket_idx: 0,
                },
            ],
            thermal_unit_entries: vec![ThermalUnitIndex {
                plant_idx: 0,
                unit_idx: 0,
                submarket_idx: 0,
            }],
            hydro_unit_entries: vec![
                HydroUnitIndex {
                    plant_idx: 0,
                    group_idx: 0,
                    unit_idx: 0,
                    submarket_idx: 0,
                },
                HydroUnitIndex {
                    plant_idx: 1,
                    group_idx: 0,
                    unit_idx: 0,
                    submarket_idx: 0,
                },
            ],
            renewable_plant_entries: vec![RenewablePlantIndex {
                plant_idx: 0,
                submarket_idx: 0,
            }],
            pumping_plant_entries: vec![],
            interchange_entries: vec![],
            submarket_ids: vec![labdessem_core::ids::SubmarketId(1)],
            thermal_units: 1,
            hydro_units: 2,
            renewable_plants: 1,
            pumping_plants: 0,
            buses: 1,
            submarkets: 1,
            future_cost_enabled: true,
            thermal_unit_commitment_enabled: true,
            hydro_unit_commitment_enabled: true,
        }
    }

    #[test]
    fn column_offsets_basic_layout() {
        let indexing = minimal_indexing();
        let offsets = indexing.compute_column_offsets(3);

        // thermal_generation: 1 unit × 3 periods = 3
        assert_eq!(offsets.thermal_generation, 0);
        // hydro_generation: 2 units × 3 periods = 6
        assert_eq!(offsets.hydro_generation, 3);
        // hydro_turbining: 2 units × 3 periods = 6
        assert_eq!(offsets.hydro_turbining, 9);
    }

    #[test]
    fn column_offsets_match_variable_counts() {
        use crate::{SolveMode, variables::Variables};
        use labdessem_io::read_study_from_path;
        use std::path::PathBuf;

        let case_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
        let system = read_study_from_path(case_path).expect("24Barras should be readable");
        let indexing = Indexing::from_system(&system);
        let variables =
            Variables::for_system(&system, &indexing, SolveMode::MixedIntegerLinearProgramming);
        let col_offsets = indexing.compute_column_offsets(system.horizon.periods);

        let mut expected_offset = 0;

        assert_eq!(
            col_offsets.thermal_generation, expected_offset,
            "thermal_generation offset mismatch"
        );
        expected_offset += variables.thermal_generation.len();

        assert_eq!(
            col_offsets.hydro_generation, expected_offset,
            "hydro_generation offset mismatch"
        );
        expected_offset += variables.hydro_generation.len();

        assert_eq!(
            col_offsets.hydro_turbining, expected_offset,
            "hydro_turbining offset mismatch"
        );
        expected_offset += variables.hydro_turbining.len();

        assert_eq!(
            col_offsets.hydro_spillage, expected_offset,
            "hydro_spillage offset mismatch"
        );
        expected_offset += variables.hydro_spillage.len();

        assert_eq!(
            col_offsets.hydro_diversion, expected_offset,
            "hydro_diversion offset mismatch"
        );
        expected_offset += variables.hydro_diversion.len();

        assert_eq!(
            col_offsets.pumping, expected_offset,
            "pumping offset mismatch"
        );
        expected_offset += variables.pumping.len();

        assert_eq!(
            col_offsets.hydro_volume, expected_offset,
            "hydro_volume offset mismatch"
        );
        expected_offset += variables.hydro_volume.len();

        assert_eq!(
            col_offsets.future_cost, expected_offset,
            "future_cost offset mismatch"
        );
        expected_offset += variables.future_cost.len();

        assert_eq!(
            col_offsets.renewable_generation, expected_offset,
            "renewable_generation offset mismatch"
        );
        expected_offset += variables.renewable_generation.len();

        assert_eq!(
            col_offsets.interchange, expected_offset,
            "interchange offset mismatch"
        );
        expected_offset += variables.interchange.len();

        assert_eq!(
            col_offsets.thermal_commitment, expected_offset,
            "thermal_commitment offset mismatch"
        );
        expected_offset += variables.thermal_commitment.len();

        assert_eq!(
            col_offsets.thermal_startup, expected_offset,
            "thermal_startup offset mismatch"
        );
        expected_offset += variables.thermal_startup.len();

        assert_eq!(
            col_offsets.thermal_shutdown, expected_offset,
            "thermal_shutdown offset mismatch"
        );
        expected_offset += variables.thermal_shutdown.len();

        assert_eq!(
            col_offsets.hydro_commitment, expected_offset,
            "hydro_commitment offset mismatch"
        );
        expected_offset += variables.hydro_commitment.len();

        // network_flow_slack and operational_limit_slack are dynamic (empty in base model)
        assert_eq!(
            col_offsets.network_flow_slack, expected_offset,
            "network_flow_slack offset mismatch"
        );
        expected_offset += variables.network_flow_slack.len();

        assert_eq!(
            col_offsets.operational_limit_slack, expected_offset,
            "operational_limit_slack offset mismatch"
        );
        expected_offset += variables.operational_limit_slack.len();

        assert_eq!(
            col_offsets.total, expected_offset,
            "total offset mismatch: expected {} but got {}",
            expected_offset, col_offsets.total
        );
    }
}
