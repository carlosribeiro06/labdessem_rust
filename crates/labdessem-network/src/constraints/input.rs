//! Input types for flow constraint generation.
//!
//! These types decouple the network constraint builder from simulation-specific
//! data structures, enabling a clean boundary between crates.

use labdessem_core::ids::BusId;

/// Entry for a generator connected to a bus.
///
/// `key` identifies the generator's LP column to the caller. This crate never interprets it.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratorEntry<K> {
    pub bus_id: BusId,
    pub key: K,
}

impl<K> GeneratorEntry<K> {
    #[must_use]
    pub fn new(bus_id: BusId, key: K) -> Self {
        Self { bus_id, key }
    }
}

/// Entry for a pumping plant with consumption factor.
///
/// `key` identifies the plant's LP column to the caller. This crate never interprets it.
#[derive(Debug, Clone, PartialEq)]
pub struct PumpingEntry<K> {
    pub bus_id: BusId,
    pub key: K,
    pub specific_consumption_mw_per_m3s: f64,
}

impl<K> PumpingEntry<K> {
    #[must_use]
    pub fn new(bus_id: BusId, key: K, specific_consumption_mw_per_m3s: f64) -> Self {
        Self {
            bus_id,
            key,
            specific_consumption_mw_per_m3s,
        }
    }
}

/// Input data for building flow cut constraints.
///
/// Gathers all generator and pumping entries needed to construct
/// the linearized flow constraint for a given period.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowCutInput<K> {
    pub thermal_entries: Vec<GeneratorEntry<K>>,
    pub hydro_entries: Vec<GeneratorEntry<K>>,
    pub renewable_entries: Vec<GeneratorEntry<K>>,
    pub pumping_entries: Vec<PumpingEntry<K>>,
    pub flow_conversion: f64,
}

impl<K> FlowCutInput<K> {
    #[must_use]
    pub fn new(flow_conversion: f64) -> Self {
        Self {
            thermal_entries: Vec::new(),
            hydro_entries: Vec::new(),
            renewable_entries: Vec::new(),
            pumping_entries: Vec::new(),
            flow_conversion,
        }
    }

    pub fn add_thermal(&mut self, entry: GeneratorEntry<K>) {
        self.thermal_entries.push(entry);
    }

    pub fn add_hydro(&mut self, entry: GeneratorEntry<K>) {
        self.hydro_entries.push(entry);
    }

    pub fn add_renewable(&mut self, entry: GeneratorEntry<K>) {
        self.renewable_entries.push(entry);
    }

    pub fn add_pumping(&mut self, entry: PumpingEntry<K>) {
        self.pumping_entries.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generator_entry_construction() {
        let entry = GeneratorEntry::new(BusId(1), "gt_1_gen");
        assert_eq!(entry.bus_id, BusId(1));
        assert_eq!(entry.key, "gt_1_gen");
    }

    #[test]
    fn test_pumping_entry_construction() {
        let entry = PumpingEntry::new(BusId(2), "pump_1", 1.5);
        assert_eq!(entry.bus_id, BusId(2));
        assert_eq!(entry.key, "pump_1");
        assert!((entry.specific_consumption_mw_per_m3s - 1.5).abs() < 1e-9);
    }

    #[test]
    fn test_flow_cut_input_building() {
        let mut input = FlowCutInput::new(0.0036);
        input.add_thermal(GeneratorEntry::new(BusId(1), "th_1"));
        input.add_hydro(GeneratorEntry::new(BusId(2), "hy_1"));
        input.add_renewable(GeneratorEntry::new(BusId(3), "ren_1"));
        input.add_pumping(PumpingEntry::new(BusId(4), "pump_1", 1.0));

        assert_eq!(input.thermal_entries.len(), 1);
        assert_eq!(input.hydro_entries.len(), 1);
        assert_eq!(input.renewable_entries.len(), 1);
        assert_eq!(input.pumping_entries.len(), 1);
        assert!((input.flow_conversion - 0.0036).abs() < 1e-9);
    }
}
