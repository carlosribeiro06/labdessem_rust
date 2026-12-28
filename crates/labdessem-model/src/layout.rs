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

    fn tagged(family_idx: usize, len: usize) -> Vec<Variable> {
        (0..len)
            .map(|k| Variable {
                lower_bound: tag(family_idx, k),
                upper_bound: None,
                domain: VariableDomain::Continuous,
                fixed_value: None,
            })
            .collect()
    }

    fn tag(family_idx: usize, k: usize) -> f64 {
        (family_idx * 1000 + k) as f64
    }

    fn fixture() -> Variables {
        Variables {
            thermal_generation: tagged(0, SIZES[0]),
            hydro_generation: tagged(1, SIZES[1]),
            hydro_turbining: tagged(2, SIZES[2]),
            hydro_spillage: tagged(3, SIZES[3]),
            hydro_diversion: tagged(4, SIZES[4]),
            pumping: tagged(5, SIZES[5]),
            hydro_volume: tagged(6, SIZES[6]),
            future_cost: tagged(7, SIZES[7]),
            renewable_generation: tagged(8, SIZES[8]),
            interchange: tagged(9, SIZES[9]),
            thermal_commitment: tagged(10, SIZES[10]),
            thermal_startup: tagged(11, SIZES[11]),
            thermal_shutdown: tagged(12, SIZES[12]),
            hydro_commitment: tagged(13, SIZES[13]),
            network_flow_slack: tagged(14, SIZES[14]),
            operational_limit_slack: tagged(15, SIZES[15]),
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

        for (i, family) in VarFamily::ALL.into_iter().enumerate() {
            let bounds: Vec<f64> = variables
                .family(family)
                .iter()
                .map(|v| v.lower_bound)
                .collect();
            let expected: Vec<f64> = (0..SIZES[i]).map(|k| tag(i, k)).collect();
            assert_eq!(bounds, expected, "{family:?}");

            for (k, tagged) in expected.iter().enumerate() {
                assert_eq!(
                    variables.get(VarRef::new(family, k)).map(|v| v.lower_bound),
                    Some(*tagged),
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
