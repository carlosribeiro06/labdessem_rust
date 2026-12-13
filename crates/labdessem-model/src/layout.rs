//! Typed addressing of LP columns: a column is a family plus a local index, and the global column
//! comes from a layout computed on the model as built (ADR-010).

use std::ops::Range;

use crate::variables::Variables;

/// One variant per field of [`Variables`]. The declaration order is the global LP column order;
/// reordering the variants reorders every column of every LP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VarFamily {
    ThermalGeneration,
    HydroGeneration,
    HydroTurbining,
    HydroSpillage,
    HydroDiversion,
    Pumping,
    HydroVolume,
    FutureCost,
    RenewableGeneration,
    Interchange,
    ThermalCommitment,
    ThermalStartup,
    ThermalShutdown,
    HydroCommitment,
    NetworkFlowSlack,
    OperationalLimitSlack,
}

impl VarFamily {
    pub const COUNT: usize = 16;

    pub const ALL: [Self; Self::COUNT] = [
        Self::ThermalGeneration,
        Self::HydroGeneration,
        Self::HydroTurbining,
        Self::HydroSpillage,
        Self::HydroDiversion,
        Self::Pumping,
        Self::HydroVolume,
        Self::FutureCost,
        Self::RenewableGeneration,
        Self::Interchange,
        Self::ThermalCommitment,
        Self::ThermalStartup,
        Self::ThermalShutdown,
        Self::HydroCommitment,
        Self::NetworkFlowSlack,
        Self::OperationalLimitSlack,
    ];
}

const _: () = {
    let mut i = 0;
    while i < VarFamily::COUNT {
        assert!(VarFamily::ALL[i] as usize == i);
        i += 1;
    }
};

/// A variable named by its family and its index inside that family.
///
/// The index is stored as `u32`, so a family is limited to `u32::MAX` variables; a larger family
/// would need more than 160 GiB of `Variable` alone and is not supported. [`VarRef::new`] checks
/// the limit with a `debug_assert!`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VarRef {
    pub family: VarFamily,
    idx: u32,
}

impl VarRef {
    pub fn new(family: VarFamily, idx: usize) -> Self {
        debug_assert!(u32::try_from(idx).is_ok(), "VarRef index {idx} exceeds u32");
        Self {
            family,
            idx: idx as u32,
        }
    }

    pub fn idx(self) -> usize {
        self.idx as usize
    }
}

/// Start of each family in the global column order, computed from the families of a [`Variables`]
/// as they are when the layout is built. Recompute it after anything is appended to a family: the
/// network and operational-limit slacks are appended after construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnLayout {
    starts: [usize; VarFamily::COUNT + 1],
}

impl ColumnLayout {
    pub fn from_variables(variables: &Variables) -> Self {
        let mut starts = [0; VarFamily::COUNT + 1];
        for (i, family) in VarFamily::ALL.into_iter().enumerate() {
            starts[i + 1] = starts[i] + variables.family(family).len();
        }
        Self { starts }
    }

    pub fn range(&self, family: VarFamily) -> Range<usize> {
        let i = family as usize;
        self.starts[i]..self.starts[i + 1]
    }

    /// Global column of `var`, or `None` when its index is past the end of its family.
    pub fn column(&self, var: VarRef) -> Option<usize> {
        let range = self.range(var.family);
        let column = range.start + var.idx();
        (column < range.end).then_some(column)
    }

    pub fn num_cols(&self) -> usize {
        self.starts[VarFamily::COUNT]
    }
}

#[cfg(test)]
mod tests {
    use super::{ColumnLayout, VarFamily, VarRef};
    use crate::variables::{Variable, VariableDomain, Variables};

    const SIZES: [usize; VarFamily::COUNT] = [2, 7, 3, 11, 5, 0, 13, 1, 17, 4, 19, 6, 23, 8, 29, 9];

    const FIELDS: [(VarFamily, &str); VarFamily::COUNT] = [
        (VarFamily::ThermalGeneration, "thermal_generation"),
        (VarFamily::HydroGeneration, "hydro_generation"),
        (VarFamily::HydroTurbining, "hydro_turbining"),
        (VarFamily::HydroSpillage, "hydro_spillage"),
        (VarFamily::HydroDiversion, "hydro_diversion"),
        (VarFamily::Pumping, "pumping"),
        (VarFamily::HydroVolume, "hydro_volume"),
        (VarFamily::FutureCost, "future_cost"),
        (VarFamily::RenewableGeneration, "renewable_generation"),
        (VarFamily::Interchange, "interchange"),
        (VarFamily::ThermalCommitment, "thermal_commitment"),
        (VarFamily::ThermalStartup, "thermal_startup"),
        (VarFamily::ThermalShutdown, "thermal_shutdown"),
        (VarFamily::HydroCommitment, "hydro_commitment"),
        (VarFamily::NetworkFlowSlack, "network_flow_slack"),
        (VarFamily::OperationalLimitSlack, "operational_limit_slack"),
    ];

    fn named(field: &str, len: usize) -> Vec<Variable> {
        (0..len)
            .map(|k| Variable {
                name: format!("{field}[{k}]"),
                lower_bound: 0.0,
                upper_bound: None,
                domain: VariableDomain::Continuous,
                fixed_value: None,
            })
            .collect()
    }

    fn fixture() -> Variables {
        Variables {
            thermal_generation: named("thermal_generation", SIZES[0]),
            hydro_generation: named("hydro_generation", SIZES[1]),
            hydro_turbining: named("hydro_turbining", SIZES[2]),
            hydro_spillage: named("hydro_spillage", SIZES[3]),
            hydro_diversion: named("hydro_diversion", SIZES[4]),
            pumping: named("pumping", SIZES[5]),
            hydro_volume: named("hydro_volume", SIZES[6]),
            future_cost: named("future_cost", SIZES[7]),
            renewable_generation: named("renewable_generation", SIZES[8]),
            interchange: named("interchange", SIZES[9]),
            thermal_commitment: named("thermal_commitment", SIZES[10]),
            thermal_startup: named("thermal_startup", SIZES[11]),
            thermal_shutdown: named("thermal_shutdown", SIZES[12]),
            hydro_commitment: named("hydro_commitment", SIZES[13]),
            network_flow_slack: named("network_flow_slack", SIZES[14]),
            operational_limit_slack: named("operational_limit_slack", SIZES[15]),
        }
    }

    #[test]
    fn column_layout_ranges_follow_family_order() {
        let layout = ColumnLayout::from_variables(&fixture());

        let mut start = 0;
        for (i, family) in VarFamily::ALL.into_iter().enumerate() {
            let len = SIZES[i];
            assert_eq!(layout.range(family), start..start + len, "{family:?}");
            for idx in 0..len {
                assert_eq!(
                    layout.column(VarRef::new(family, idx)),
                    Some(start + idx),
                    "{family:?} {idx}"
                );
            }
            assert_eq!(layout.column(VarRef::new(family, len)), None, "{family:?}");
            start += len;
        }
        assert_eq!(layout.num_cols(), start);
        assert_eq!(layout.num_cols(), SIZES.iter().sum::<usize>());
    }

    #[test]
    fn variables_family_matches_fields() {
        let variables = fixture();

        for (i, (family, field)) in FIELDS.into_iter().enumerate() {
            let names: Vec<&str> = variables
                .family(family)
                .iter()
                .map(|v| v.name.as_str())
                .collect();
            let expected: Vec<String> = (0..SIZES[i]).map(|k| format!("{field}[{k}]")).collect();
            assert_eq!(names, expected, "{family:?}");

            for (k, name) in expected.iter().enumerate() {
                assert_eq!(
                    variables
                        .get(VarRef::new(family, k))
                        .map(|v| v.name.as_str()),
                    Some(name.as_str()),
                    "{family:?} {k}"
                );
            }
            assert_eq!(variables.get(VarRef::new(family, SIZES[i])), None);
        }
    }

    #[test]
    fn var_ref_round_trips_index() {
        for family in VarFamily::ALL {
            for idx in [0, 7, u32::MAX as usize] {
                let var = VarRef::new(family, idx);

                assert_eq!(var.family, family);
                assert_eq!(var.idx(), idx);
            }
        }
    }
}
