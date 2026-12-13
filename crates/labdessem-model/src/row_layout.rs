//! Typed addressing of LP rows: a row is a family plus the indices that name it, and the position of
//! each family comes from a layout computed on the model as built (ADR-010).

use std::ops::Range;

use labdessem_uc::{UcRowKind, UcRowRef};

use crate::ModelError;
use crate::constraints::ConstraintSet;

/// Which bound of a two-sided limit a row enforces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundSide {
    Lower,
    Upper,
}

/// One variant per block of contiguous rows. The declaration order is the row order of the model
/// as built (contract C2); a family that interleaves two sides is still one family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowFamily {
    DemandBalance,
    HydroBalance,
    InterchangeLimit,
    HydroTurbiningLimit,
    HydroSpillageNonnegative,
    HydroFpha,
    HydroGenerationTurbiningCoupling,
    HydroProductivity,
    FutureCostCut,
    OperationalLimit,
    ThermalInitialStateFix,
    ThermalMinUp,
    ThermalMinDown,
    ThermalTransition,
    ThermalStartupShutdownExclusive,
    ThermalRamp,
    HydroChanneling,
    NetworkFlowCutsMarker,
    UnitCommitmentMarker,
    MaxSwallowing,
    FlowCut,
}

impl RowFamily {
    pub const COUNT: usize = 21;

    pub const ALL: [Self; Self::COUNT] = [
        Self::DemandBalance,
        Self::HydroBalance,
        Self::InterchangeLimit,
        Self::HydroTurbiningLimit,
        Self::HydroSpillageNonnegative,
        Self::HydroFpha,
        Self::HydroGenerationTurbiningCoupling,
        Self::HydroProductivity,
        Self::FutureCostCut,
        Self::OperationalLimit,
        Self::ThermalInitialStateFix,
        Self::ThermalMinUp,
        Self::ThermalMinDown,
        Self::ThermalTransition,
        Self::ThermalStartupShutdownExclusive,
        Self::ThermalRamp,
        Self::HydroChanneling,
        Self::NetworkFlowCutsMarker,
        Self::UnitCommitmentMarker,
        Self::MaxSwallowing,
        Self::FlowCut,
    ];
}

const _: () = {
    let mut i = 0;
    while i < RowFamily::COUNT {
        assert!(RowFamily::ALL[i] as usize == i);
        i += 1;
    }
};

/// A row named by its family and the indices its builder uses, with 0-based periods.
///
/// `plant` indexes `Indexing::hydro_plant_entries` (`system.hydro_plants` for `MaxSwallowing`),
/// `unit` indexes `Indexing::hydro_unit_entries`, `entry` indexes `Indexing::interchange_entries`,
/// `limit` indexes `System::operational_limits`, `segment` is `HydroFphaSegment::segment`, `cut`
/// is `FutureCostCut::cut_id` and `branch` indexes `System::branches`.
///
/// The indices are `u32`, like `VarRef::idx`: a study with more entities of one kind than
/// `u32::MAX` is not supported, and the future-cost builder checks `cut_id` against the limit with
/// a `debug_assert!`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowRef {
    DemandBalance {
        submarket: u32,
        period: u32,
    },
    HydroBalance {
        plant: u32,
        period: u32,
    },
    InterchangeLimit {
        entry: u32,
    },
    HydroTurbiningLimit {
        unit: u32,
        period: u32,
        side: BoundSide,
    },
    HydroSpillageNonnegative {
        plant: u32,
        period: u32,
    },
    HydroFpha {
        plant: u32,
        segment: u32,
        period: u32,
    },
    HydroGenerationTurbiningCoupling {
        unit: u32,
        period: u32,
    },
    HydroProductivity {
        plant: u32,
        period: u32,
    },
    FutureCostCut {
        cut: u32,
    },
    OperationalLimit {
        limit: u32,
        period: u32,
        side: BoundSide,
    },
    Uc(UcRowRef),
    NetworkFlowCutsMarker,
    UnitCommitmentMarker,
    MaxSwallowing {
        plant: u32,
        period: u32,
    },
    FlowCut {
        branch: u32,
        period: u32,
        side: BoundSide,
    },
}

impl RowRef {
    pub fn family(&self) -> RowFamily {
        match self {
            Self::DemandBalance { .. } => RowFamily::DemandBalance,
            Self::HydroBalance { .. } => RowFamily::HydroBalance,
            Self::InterchangeLimit { .. } => RowFamily::InterchangeLimit,
            Self::HydroTurbiningLimit { .. } => RowFamily::HydroTurbiningLimit,
            Self::HydroSpillageNonnegative { .. } => RowFamily::HydroSpillageNonnegative,
            Self::HydroFpha { .. } => RowFamily::HydroFpha,
            Self::HydroGenerationTurbiningCoupling { .. } => {
                RowFamily::HydroGenerationTurbiningCoupling
            }
            Self::HydroProductivity { .. } => RowFamily::HydroProductivity,
            Self::FutureCostCut { .. } => RowFamily::FutureCostCut,
            Self::OperationalLimit { .. } => RowFamily::OperationalLimit,
            Self::Uc(row) => match row.kind {
                UcRowKind::ThermalInitialOnFix | UcRowKind::ThermalInitialOffFix => {
                    RowFamily::ThermalInitialStateFix
                }
                UcRowKind::ThermalMinUp => RowFamily::ThermalMinUp,
                UcRowKind::ThermalMinDown => RowFamily::ThermalMinDown,
                UcRowKind::ThermalTransition => RowFamily::ThermalTransition,
                UcRowKind::ThermalStartupShutdownExclusive => {
                    RowFamily::ThermalStartupShutdownExclusive
                }
                UcRowKind::ThermalRampLower | UcRowKind::ThermalRampUpper => RowFamily::ThermalRamp,
                UcRowKind::HydroChannelingUpper | UcRowKind::HydroChannelingLower => {
                    RowFamily::HydroChanneling
                }
            },
            Self::NetworkFlowCutsMarker => RowFamily::NetworkFlowCutsMarker,
            Self::UnitCommitmentMarker => RowFamily::UnitCommitmentMarker,
            Self::MaxSwallowing { .. } => RowFamily::MaxSwallowing,
            Self::FlowCut { .. } => RowFamily::FlowCut,
        }
    }
}

/// Position of each family in the rows of a [`ConstraintSet`], computed on the set as built.
/// Recompute it after anything is appended: the flow cuts and the max swallowing rows are added
/// after construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowLayout {
    horizon: usize,
    ranges: [(usize, usize); RowFamily::COUNT],
}

impl RowLayout {
    /// Reads the layout of `constraints` in one pass.
    ///
    /// Fails with [`ModelError::RowFamilyNotContiguous`] when a family is split in two blocks, and
    /// with [`ModelError::RowLayoutMismatch`] (the row is its index in `constraints`) when
    /// - the k-th `DemandBalance` row is not `{ submarket: k / horizon, period: k % horizon }`, or
    ///   the same for `HydroBalance` with `plant`;
    /// - the `FlowCut` rows are not pairs (`Upper`, `Lower`) of one (branch, period) in strictly
    ///   increasing (branch, period) order, which holds while each solve of the flow-cut loop
    ///   rebuilds the model from an ordered set of cuts.
    pub fn from_constraints(
        constraints: &ConstraintSet,
        horizon: usize,
    ) -> Result<Self, ModelError> {
        let mut ranges = [(0, 0); RowFamily::COUNT];
        let mut last_cut = None;

        for (row, constraint) in constraints.linear_constraints.iter().enumerate() {
            let family = constraint.row.family();
            let (start, end) = &mut ranges[family as usize];
            if start == end {
                (*start, *end) = (row, row + 1);
            } else if *end == row {
                *end += 1;
            } else {
                return Err(ModelError::RowFamilyNotContiguous { family });
            }

            let k = row - *start;
            let in_place = match constraint.row {
                RowRef::DemandBalance { submarket, period } => {
                    on_grid(k, horizon, submarket, period)
                }
                RowRef::HydroBalance { plant, period } => on_grid(k, horizon, plant, period),
                RowRef::FlowCut {
                    branch,
                    period,
                    side,
                } => {
                    let key = (branch, period);
                    match (k % 2, side) {
                        (0, BoundSide::Upper) => {
                            let ordered = last_cut.is_none_or(|previous| previous < key);
                            last_cut = Some(key);
                            ordered
                        }
                        (1, BoundSide::Lower) => last_cut == Some(key),
                        _ => false,
                    }
                }
                _ => true,
            };
            if !in_place {
                return Err(ModelError::RowLayoutMismatch { family, row });
            }
        }

        let (start, end) = ranges[RowFamily::FlowCut as usize];
        if (end - start) % 2 == 1 {
            return Err(ModelError::RowLayoutMismatch {
                family: RowFamily::FlowCut,
                row: end - 1,
            });
        }
        Ok(Self { horizon, ranges })
    }

    /// Rows of `family`; empty (`0..0`) when the model has none.
    pub fn range(&self, family: RowFamily) -> Range<usize> {
        let (start, end) = self.ranges[family as usize];
        start..end
    }

    pub fn num_rows(&self) -> usize {
        self.ranges.iter().map(|(start, end)| end - start).sum()
    }

    /// Row of the demand balance of `submarket` in `period`, or `None` when it is not in the model.
    pub fn demand_balance(&self, submarket: usize, period: usize) -> Option<usize> {
        self.grid_row(RowFamily::DemandBalance, submarket, period)
    }

    /// Row of the hydro balance of `plant` in `period`, or `None` when it is not in the model.
    pub fn hydro_balance(&self, plant: usize, period: usize) -> Option<usize> {
        self.grid_row(RowFamily::HydroBalance, plant, period)
    }

    fn grid_row(&self, family: RowFamily, major: usize, period: usize) -> Option<usize> {
        if period >= self.horizon {
            return None;
        }
        let range = self.range(family);
        let k = major.checked_mul(self.horizon)?.checked_add(period)?;
        (k < range.len()).then(|| range.start + k)
    }
}

fn on_grid(k: usize, horizon: usize, major: u32, period: u32) -> bool {
    horizon != 0 && k / horizon == major as usize && k % horizon == period as usize
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::BTreeSet;

    use labdessem_uc::{UcRowKind, UcRowRef};

    use super::{BoundSide, RowFamily, RowLayout, RowRef};
    use crate::ModelError;
    use crate::constraints::{ConstraintSense, ConstraintSet, LinearConstraint};

    fn set(rows: &[RowRef]) -> ConstraintSet {
        ConstraintSet {
            linear_constraints: rows
                .iter()
                .map(|&row| LinearConstraint {
                    row,
                    name: String::new(),
                    terms: Vec::new(),
                    sense: ConstraintSense::Equal,
                    rhs: 0.0,
                })
                .collect(),
        }
    }

    fn demand(submarket: u32, period: u32) -> RowRef {
        RowRef::DemandBalance { submarket, period }
    }

    fn hydro(plant: u32, period: u32) -> RowRef {
        RowRef::HydroBalance { plant, period }
    }

    fn interchange(entry: u32) -> RowRef {
        RowRef::InterchangeLimit { entry }
    }

    fn cut(branch: u32, period: u32, side: BoundSide) -> RowRef {
        RowRef::FlowCut {
            branch,
            period,
            side,
        }
    }

    fn pair(branch: u32, period: u32) -> [RowRef; 2] {
        [
            cut(branch, period, BoundSide::Upper),
            cut(branch, period, BoundSide::Lower),
        ]
    }

    #[test]
    fn row_ref_family_is_total() {
        let (lower, upper) = (BoundSide::Lower, BoundSide::Upper);
        let refs = [
            (demand(1, 2), RowFamily::DemandBalance),
            (hydro(1, 2), RowFamily::HydroBalance),
            (interchange(7), RowFamily::InterchangeLimit),
            (
                RowRef::HydroTurbiningLimit {
                    unit: 1,
                    period: 2,
                    side: lower,
                },
                RowFamily::HydroTurbiningLimit,
            ),
            (
                RowRef::HydroSpillageNonnegative {
                    plant: 1,
                    period: 2,
                },
                RowFamily::HydroSpillageNonnegative,
            ),
            (
                RowRef::HydroFpha {
                    plant: 1,
                    segment: 3,
                    period: 2,
                },
                RowFamily::HydroFpha,
            ),
            (
                RowRef::HydroGenerationTurbiningCoupling { unit: 1, period: 2 },
                RowFamily::HydroGenerationTurbiningCoupling,
            ),
            (
                RowRef::HydroProductivity {
                    plant: 1,
                    period: 2,
                },
                RowFamily::HydroProductivity,
            ),
            (RowRef::FutureCostCut { cut: 4 }, RowFamily::FutureCostCut),
            (
                RowRef::OperationalLimit {
                    limit: 1,
                    period: 2,
                    side: upper,
                },
                RowFamily::OperationalLimit,
            ),
            (
                RowRef::NetworkFlowCutsMarker,
                RowFamily::NetworkFlowCutsMarker,
            ),
            (
                RowRef::UnitCommitmentMarker,
                RowFamily::UnitCommitmentMarker,
            ),
            (
                RowRef::MaxSwallowing {
                    plant: 1,
                    period: 2,
                },
                RowFamily::MaxSwallowing,
            ),
            (cut(1, 2, upper), RowFamily::FlowCut),
        ];
        let uc_kinds = [
            (
                UcRowKind::ThermalInitialOnFix,
                RowFamily::ThermalInitialStateFix,
            ),
            (
                UcRowKind::ThermalInitialOffFix,
                RowFamily::ThermalInitialStateFix,
            ),
            (UcRowKind::ThermalMinUp, RowFamily::ThermalMinUp),
            (UcRowKind::ThermalMinDown, RowFamily::ThermalMinDown),
            (UcRowKind::ThermalTransition, RowFamily::ThermalTransition),
            (
                UcRowKind::ThermalStartupShutdownExclusive,
                RowFamily::ThermalStartupShutdownExclusive,
            ),
            (UcRowKind::ThermalRampLower, RowFamily::ThermalRamp),
            (UcRowKind::ThermalRampUpper, RowFamily::ThermalRamp),
            (UcRowKind::HydroChannelingUpper, RowFamily::HydroChanneling),
            (UcRowKind::HydroChannelingLower, RowFamily::HydroChanneling),
        ];

        let mut seen = BTreeSet::new();
        for (row, family) in refs {
            assert_eq!(row.family(), family, "{row:?}");
            seen.insert(family);
        }
        for (kind, family) in uc_kinds {
            assert_eq!(
                RowRef::Uc(UcRowRef::new(kind, 3, 5)).family(),
                family,
                "{kind:?}"
            );
            seen.insert(family);
        }
        assert_eq!(seen, BTreeSet::from(RowFamily::ALL));
    }

    #[test]
    fn row_layout_rejects_split_family() {
        let demand_split = set(&[demand(0, 0), hydro(0, 0), demand(0, 1)]);
        let interchange_split = set(&[
            interchange(0),
            RowRef::NetworkFlowCutsMarker,
            interchange(1),
        ]);

        assert_eq!(
            RowLayout::from_constraints(&demand_split, 2),
            Err(ModelError::RowFamilyNotContiguous {
                family: RowFamily::DemandBalance
            })
        );
        assert_eq!(
            RowLayout::from_constraints(&interchange_split, 2),
            Err(ModelError::RowFamilyNotContiguous {
                family: RowFamily::InterchangeLimit
            })
        );
    }

    #[test]
    fn row_layout_rejects_misordered_demand_balance() {
        let mismatch = |row| {
            Err(ModelError::RowLayoutMismatch {
                family: RowFamily::DemandBalance,
                row,
            })
        };

        let period_major = set(&[demand(0, 0), demand(1, 0), demand(0, 1)]);
        let skipped_period = set(&[demand(0, 0), demand(0, 2)]);
        let late_submarket = set(&[demand(0, 0), demand(0, 1), demand(0, 2), demand(1, 1)]);
        let no_horizon = set(&[demand(0, 0)]);

        assert_eq!(RowLayout::from_constraints(&period_major, 3), mismatch(1));
        assert_eq!(RowLayout::from_constraints(&skipped_period, 3), mismatch(1));
        assert_eq!(RowLayout::from_constraints(&late_submarket, 3), mismatch(3));
        assert_eq!(RowLayout::from_constraints(&no_horizon, 0), mismatch(0));
    }

    #[test]
    fn row_layout_rejects_misordered_hydro_balance() {
        let mismatch = |row| {
            Err(ModelError::RowLayoutMismatch {
                family: RowFamily::HydroBalance,
                row,
            })
        };

        let period_major = set(&[hydro(0, 0), hydro(1, 0), hydro(0, 1)]);
        let swapped_keys = set(&[hydro(0, 0), hydro(0, 1), hydro(1, 0), hydro(0, 2)]);

        assert_eq!(RowLayout::from_constraints(&period_major, 2), mismatch(1));
        assert_eq!(RowLayout::from_constraints(&swapped_keys, 2), mismatch(3));
    }

    #[test]
    fn row_layout_checks_the_grid_from_the_start_of_its_family() {
        let shifted = set(&[
            interchange(0),
            interchange(1),
            demand(0, 0),
            demand(0, 1),
            demand(1, 0),
            demand(1, 1),
            hydro(0, 0),
            hydro(0, 1),
        ]);

        let layout = RowLayout::from_constraints(&shifted, 2).unwrap();

        assert_eq!(layout.range(RowFamily::DemandBalance), 2..6);
        assert_eq!(layout.range(RowFamily::HydroBalance), 6..8);
    }

    #[test]
    fn row_layout_checks_flow_cuts_as_ordered_pairs() {
        let (upper, lower) = (BoundSide::Upper, BoundSide::Lower);
        let flat = |pairs: &[[RowRef; 2]]| pairs.concat();

        let valid = [
            flat(&[pair(0, 3), pair(1, 2)]),
            flat(&[pair(0, 5), pair(1, 0)]),
            flat(&[pair(0, 2), pair(0, 3), pair(4, 1)]),
        ];
        for rows in valid {
            let mut all = vec![
                RowRef::NetworkFlowCutsMarker,
                RowRef::MaxSwallowing {
                    plant: 0,
                    period: 0,
                },
            ];
            all.extend(rows);
            let layout = RowLayout::from_constraints(&set(&all), 2).unwrap();
            assert_eq!(layout.range(RowFamily::FlowCut), 2..all.len(), "{all:?}");
        }

        let invalid = [
            (vec![cut(0, 0, lower), cut(0, 0, upper)], 0),
            (vec![cut(0, 0, upper), cut(0, 0, upper)], 1),
            (vec![cut(0, 0, upper), cut(0, 1, lower)], 1),
            (vec![cut(0, 0, upper), cut(1, 0, lower)], 1),
            (flat(&[pair(1, 2), pair(1, 2)]), 2),
            (flat(&[pair(1, 2), pair(0, 5)]), 2),
            (flat(&[pair(0, 3), pair(0, 2)]), 2),
            (
                vec![cut(0, 0, upper), cut(0, 0, lower), cut(1, 1, upper)],
                2,
            ),
        ];
        for (rows, row) in invalid {
            assert_eq!(
                RowLayout::from_constraints(&set(&rows), 2),
                Err(ModelError::RowLayoutMismatch {
                    family: RowFamily::FlowCut,
                    row
                }),
                "{rows:?}"
            );
        }
    }

    #[test]
    fn row_layout_locates_rows_by_family_and_grid() {
        let mut rows = vec![interchange(0), interchange(1)];
        rows.extend((0..2).flat_map(|s| (0..3).map(move |t| demand(s, t))));
        rows.extend((0..3).flat_map(|p| (0..3).map(move |t| hydro(p, t))));
        rows.push(RowRef::NetworkFlowCutsMarker);
        rows.push(RowRef::MaxSwallowing {
            plant: 0,
            period: 0,
        });

        let layout = RowLayout::from_constraints(&set(&rows), 3).unwrap();

        let expected = [
            (RowFamily::InterchangeLimit, 0..2),
            (RowFamily::DemandBalance, 2..8),
            (RowFamily::HydroBalance, 8..17),
            (RowFamily::NetworkFlowCutsMarker, 17..18),
            (RowFamily::MaxSwallowing, 18..19),
        ];
        let mut occupied = 0;
        for family in RowFamily::ALL {
            let range = expected
                .iter()
                .find(|(f, _)| *f == family)
                .map_or(0..0, |(_, range)| range.clone());
            occupied += range.len();
            assert_eq!(layout.range(family), range, "{family:?}");
        }
        assert_eq!(layout.num_rows(), occupied);
        assert_eq!(layout.num_rows(), rows.len());

        assert_eq!(layout.demand_balance(0, 0), Some(2));
        assert_eq!(layout.demand_balance(1, 2), Some(7));
        assert_eq!(layout.hydro_balance(2, 1), Some(15));
        assert_eq!(layout.hydro_balance(1, 0), Some(11));
        assert_eq!(layout.demand_balance(2, 0), None);
        assert_eq!(layout.demand_balance(0, 3), None);
        assert_eq!(layout.demand_balance(usize::MAX, 0), None);
        assert_eq!(layout.hydro_balance(3, 0), None);
        assert_eq!(layout.hydro_balance(0, 3), None);

        let empty = RowLayout::from_constraints(&set(&[]), 3).unwrap();
        assert_eq!(empty.num_rows(), 0);
        assert_eq!(empty.demand_balance(0, 0), None);
        assert_eq!(empty.hydro_balance(0, 0), None);
    }
}
