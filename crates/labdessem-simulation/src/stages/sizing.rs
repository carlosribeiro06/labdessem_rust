//! Dimensions of every per-run buffer, derived once from the `System` (`memory.md` §1 and §2).

use labdessem_core::system::System;
use labdessem_model::constraints::{LinearConstraint, LinearTerm};
use labdessem_model::objective::ObjectiveTerm;
use labdessem_model::variables::Variable;
use labdessem_model::{ColumnLayout, Model, RowFamily, RowLayout, SolveMode};
use labdessem_network::{FlowCutKey, LineFlowResult};
use labdessem_solver::VariableDomain;

use crate::error::SimulationError;

fn dim(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

fn bytes_of<T>(count: u64) -> u64 {
    count.saturating_mul(dim(size_of::<T>()))
}

fn sum(parts: &[u64]) -> u64 {
    parts
        .iter()
        .fold(0, |total, &part| total.saturating_add(part))
}

/// Fixed part, in bytes, of the calibrated term of [`Sizing::resident_terms`]: the idle process
/// (about 8 MiB of resident set with no case) and the work area of the one MILP solve of the
/// calibration cases. Fitted on the highest resident set recorded for each calibration case, so the
/// logged estimate covers every recorded run, not only the median. Fitted, not derived:
/// `docs/perf/e4-results.md`, section Calibration, has the measurements, the fit and its validation.
const HIGHS_WORKSPACE_FIXED_BYTES: u64 = 21 * 1_048_576;

/// Bytes per nonzero of the largest model in the calibrated term of [`Sizing::resident_terms`]: the
/// slope of the memory the formula terms leave out, on the median resident sets of the two LP-only
/// calibration cases.
/// Fitted, not derived: `docs/perf/e4-results.md`, section Calibration.
const HIGHS_WORKSPACE_BYTES_PER_NONZERO: u64 = 64;

// Rationale: an estimate printed with one decimal does not need the 53 bits `f64` loses above 2^53
#[allow(clippy::cast_precision_loss)]
fn mib(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

/// Dimensions of the models one simulation run builds, and the upper bounds of what the cut loop
/// appends to them.
///
/// The base shape is measured on a `LinearProgrammingWithFixedCommitment` model: it has every row,
/// column and term of the LP and of the MILP (the commitment families enter both), so it bounds the
/// three solve modes. Fields marked "closed form" are read from the `System`; fields marked
/// "measured" are read from that model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizing {
    /// Closed form: `system.horizon.periods`.
    pub periods: usize,
    /// Closed form: `system.buses.len()`; 0 with the network off.
    pub buses: usize,
    /// Closed form: buses without `angle_reference`, the rule of `DcNetworkModel::from_system`; 0
    /// with the network off.
    pub non_slack_buses: usize,
    /// Closed form: `system.branches.len()`; 0 with the network off.
    pub branches: usize,
    /// Measured: thermal, hydro, renewable and pumping entries of the model's `Indexing`, the
    /// injections of one period in `flow_cut_input`.
    pub injections_per_period: usize,
    /// Measured: rows of the base model, markers included.
    pub base_rows: usize,
    /// Measured: columns of the base model, before any slack.
    pub base_cols: usize,
    /// Measured: terms of the base model rows.
    pub base_nnz: usize,
    /// Measured: terms of the base model objective.
    pub base_objective_terms: usize,
    /// Measured: rows of the `OperationalLimit` family of the base model.
    pub operational_limit_rows: usize,
    /// Closed form: hydro plants with at least one unit entry times `periods`; 0 with max
    /// swallowing off.
    pub max_swallowing_rows: usize,
    /// Closed form: hydro unit entries times `periods`; 0 with max swallowing off.
    pub max_swallowing_nnz: usize,
}

impl Sizing {
    /// Derives the sizing of a run of `system`. Builds one base model and drops it before returning.
    ///
    /// # Errors
    ///
    /// Returns [`SimulationError::Model`] when the base model has no valid row layout, the error
    /// the first stage build would give.
    pub fn from_system(
        system: &System,
        network_enabled: bool,
        max_swallowing_enabled: bool,
    ) -> Result<Self, SimulationError> {
        let periods = system.horizon.periods;
        let (buses, non_slack_buses, branches) = if network_enabled {
            let non_slack = system.buses.iter().filter(|bus| !bus.angle_reference);
            (system.buses.len(), non_slack.count(), system.branches.len())
        } else {
            (0, 0, 0)
        };

        let model = Model::from_system(system, SolveMode::LinearProgrammingWithFixedCommitment);
        let indexing = &model.indexing;
        let operational_limit_rows = RowLayout::from_constraints(&model.constraints, periods)?
            .range(RowFamily::OperationalLimit)
            .len();

        let (max_swallowing_rows, max_swallowing_nnz) = if max_swallowing_enabled {
            let mut has_units = vec![false; system.hydro_plants.len()];
            for entry in &indexing.hydro_unit_entries {
                has_units[entry.plant_idx] = true;
            }
            let plants = has_units.into_iter().filter(|&has| has).count();
            (
                plants.saturating_mul(periods),
                indexing.hydro_unit_entries.len().saturating_mul(periods),
            )
        } else {
            (0, 0)
        };

        Ok(Self {
            periods,
            buses,
            non_slack_buses,
            branches,
            injections_per_period: indexing.thermal_unit_entries.len()
                + indexing.hydro_unit_entries.len()
                + indexing.renewable_plant_entries.len()
                + indexing.pumping_plant_entries.len(),
            base_rows: model.constraints.linear_constraints.len(),
            base_cols: ColumnLayout::from_variables(&model.variables).num_cols(),
            base_nnz: model
                .constraints
                .linear_constraints
                .iter()
                .map(|row| row.terms.len())
                .sum(),
            base_objective_terms: model.objective.terms.len(),
            operational_limit_rows,
            max_swallowing_rows,
            max_swallowing_nnz,
        })
    }

    /// Distinct (branch, period) keys `add_flow_cuts` can receive: every branch in every period.
    pub fn flow_cut_keys_max(&self) -> usize {
        self.branches.saturating_mul(self.periods)
    }

    /// Rows `add_flow_cuts` appends with every key: an upper and a lower row per key. It is also
    /// the number of network flow slack columns and objective terms of a relaxed solve.
    pub fn flow_cut_rows_max(&self) -> usize {
        self.flow_cut_keys_max().saturating_mul(2)
    }

    /// Terms `add_flow_cuts` appends with every key: at most one per injection entry of the period
    /// (the builder drops coefficients of magnitude 1e-12 or less), plus one for the slack.
    pub fn flow_cut_nnz_max(&self) -> usize {
        self.flow_cut_rows_max()
            .saturating_mul(self.injections_per_period.saturating_add(1))
    }

    /// Rows of the largest model: the base rows, the `build_max_swallowing_constraints` rows and
    /// every `add_flow_cuts` row.
    pub fn rows_max(&self) -> usize {
        self.base_rows
            .saturating_add(self.max_swallowing_rows)
            .saturating_add(self.flow_cut_rows_max())
    }

    /// Columns of the largest model: the base columns, the two slacks per key of `add_flow_cuts`
    /// and the one slack per limit row of `add_operational_limit_slacks`.
    pub fn cols_max(&self) -> usize {
        self.base_cols
            .saturating_add(self.flow_cut_rows_max())
            .saturating_add(self.operational_limit_rows)
    }

    /// Terms of the largest model: the base terms, the `build_max_swallowing_constraints` terms,
    /// the `add_flow_cuts` terms and one slack term per limit row of `add_operational_limit_slacks`.
    pub fn nnz_max(&self) -> usize {
        self.base_nnz
            .saturating_add(self.max_swallowing_nnz)
            .saturating_add(self.flow_cut_nnz_max())
            .saturating_add(self.operational_limit_rows)
    }

    /// Objective terms of the largest model: the base terms and one per slack column that
    /// `add_flow_cuts` and `add_operational_limit_slacks` append.
    pub fn objective_terms_max(&self) -> usize {
        self.base_objective_terms
            .saturating_add(self.flow_cut_rows_max())
            .saturating_add(self.operational_limit_rows)
    }

    /// Bytes of each resident or transient structure of a run, by log label (`memory.md` section
    /// 3). The terms are upper bounds built from the maxima of this `Sizing`, with the size of the
    /// real element types.
    ///
    /// With `rows`, `cols` and `nnz` the `rows_max`, `cols_max` and `nnz_max`, `cut_rows`,
    /// `cut_nnz` and `keys` the `flow_cut_rows_max`, `flow_cut_nnz_max` and `flow_cut_keys_max`,
    /// `n` the non-slack buses, `branches` and `periods` as in the fields:
    ///
    /// 1. `PTDF`: the `branches` x `n` matrix, `labdessem-network` `topology/ptdf.rs`.
    /// 2. `susceptance B`: the `n` x `n` reduced susceptance matrix, the same file.
    /// 3. `B inverse`: the `n` x `n` inverse of B, `linalg/invert.rs`.
    /// 4. `inversion workspace`: the `n` x 2`n` augmented matrix `[B | I]` of `invert_matrix`, the
    ///    same file.
    /// 5. `scaled incidence`: the `branches` x `n` incidence matrix scaled by the branch
    ///    susceptances, in `ptdf.rs`.
    /// 6. `flow buffers`: `FlowBuffers` of `labdessem-network` `types.rs`, `periods` x (`buses` +
    ///    `branches`) `f64`.
    /// 7. `stage models`: two `Model`s of the base rows, columns and terms alive together, the
    ///    first solve and the relaxed one (`solve_stage_in` of `solve.rs`), without the cut rows and
    ///    slacks of term 8.
    /// 8. `LP-CALC-CMO flow cuts`: the rows, terms, slack columns and slack objective terms of the
    ///    `2 * branches * periods` cuts, in each of those two models.
    /// 9. `LP template`: the `LpTemplate` of `labdessem-solver` `types.rs` (CSC arrays, the three
    ///    column vectors, `col_domains` and the two row vectors).
    /// 10. `solver buffers`: the `Vec` fields of `HighsSolver` (`backends/highs.rs`), `RowStorage`
    ///     (`backends/row_storage.rs`) and `Staging`, each with the length the backend gives it:
    ///     - `bool`: `row_dual_negated` `rows`;
    ///     - `usize`: `objective_order` `cols`, `RowStorage` `row_starts` `rows` + 1, `row_cols`
    ///       `nnz` and `cursor` `rows`, `Staging.cursor` `cols` + 1, and `RowStorage.order` at most
    ///       one flow cut row of `injections_per_period` + 1 terms;
    ///     - `f64`: `declared_row_lower` and `declared_row_upper` `rows` each, the cached
    ///       `objective` `cols`, `RowStorage.row_vals` `nnz`, `Staging` `row_lower` and `row_upper`
    ///       `rows` each and `values` `nnz`, `primal_buffer` `cols`, `dual_buffer` `rows` and
    ///       `reduced_cost_buffer` `cols`;
    ///     - `HighsInt` (`i32`): `Staging` `starts` `cols` + 1, `indices` `nnz` and `integrality`
    ///       `cols`, and `Staging.set`, the distinct rows or columns of one patch, at most
    ///       max(`rows`, `cols`).
    /// 11. `HiGHS model copy`: the LP in the format `HiGHS` keeps (CSC matrix, costs and bounds)
    ///     after `pass_lp`.
    /// 12. `cut loop buffers`: the accumulated and the new `FlowCutKey` sets, and the `RowBatch` of
    ///     the cuts of one iteration (`row_starts` only when there is a cut).
    /// 13. `solutions`: three `LpSolution`s alive together, the LP, the MILP and the LP-CALC-CMO
    ///     one, each with two vectors per column and one per row.
    /// 14. `line flows`: one `LineFlowResult` per (branch, period).
    /// 15. `HiGHS workspace and process (calibrated)`: `HIGHS_WORKSPACE_FIXED_BYTES` plus
    ///     `HIGHS_WORKSPACE_BYTES_PER_NONZERO` per nonzero of `nnz_max`. It covers what terms 1 to
    ///     14 do not see and has no formula: the C++ work area of `HiGHS` (simplex and
    ///     factorization, and the extra of a MILP solve), the allocator overhead and the idle
    ///     process. Its two constants are fitted on measured runs, see `docs/perf/e4-results.md`,
    ///     section Calibration.
    ///
    /// The terms 2 to 5 and the term 8 are the dense ones. The sum is conservative: the transients
    /// of the network build (terms 2 to 5) are added to the resident terms, though the matrices
    /// are dropped before the solves.
    ///
    /// Left out: the loaded `System`, which the calibration subtracts from the measured peak, and
    /// the C++ work area of a MILP larger than the calibrated one, which has no measurement. Term 15
    /// absorbs, by fit, the heap of the `String`s of a `LineFlowResult` and the nodes of the
    /// `BTreeSet` beyond its keys. A new resident structure or another `HiGHS` version invalidates
    /// the two constants of term 15.
    pub fn resident_terms(&self) -> [(&'static str, u64); 15] {
        let (branches, periods) = (dim(self.branches), dim(self.periods));
        let n = dim(self.non_slack_buses);
        let (rows, cols, nnz) = (
            dim(self.rows_max()),
            dim(self.cols_max()),
            dim(self.nnz_max()),
        );
        let (cut_rows, cut_nnz, keys) = (
            dim(self.flow_cut_rows_max()),
            dim(self.flow_cut_nnz_max()),
            dim(self.flow_cut_keys_max()),
        );
        let objective_terms = dim(self.objective_terms_max());
        let (branch_by_bus, bus_by_bus) = (branches.saturating_mul(n), n.saturating_mul(n));
        let f64s = bytes_of::<f64>;
        let i32s = bytes_of::<i32>;
        let col_starts = cols.saturating_add(1);

        let csc = sum(&[
            i32s(col_starts),
            i32s(nnz),
            f64s(nnz),
            f64s(cols.saturating_mul(3)),
            f64s(rows.saturating_mul(2)),
        ]);
        let solver_buffers = sum(&[
            bytes_of::<bool>(rows),
            bytes_of::<usize>(sum(&[
                cols,
                rows.saturating_add(1),
                nnz,
                rows,
                col_starts,
                dim(self.injections_per_period).saturating_add(1),
            ])),
            f64s(sum(&[
                rows.saturating_mul(5),
                cols.saturating_mul(3),
                nnz.saturating_mul(2),
            ])),
            i32s(sum(&[col_starts, nnz, cols, rows.max(cols)])),
        ]);
        let batch_starts = if cut_rows == 0 {
            0
        } else {
            cut_rows.saturating_add(1)
        };

        [
            ("PTDF", f64s(branch_by_bus)),
            ("susceptance B", f64s(bus_by_bus)),
            ("B inverse", f64s(bus_by_bus)),
            ("inversion workspace", f64s(bus_by_bus.saturating_mul(2))),
            ("scaled incidence", f64s(branch_by_bus)),
            (
                "flow buffers",
                f64s(periods.saturating_mul(dim(self.buses).saturating_add(branches))),
            ),
            (
                "stage models",
                sum(&[
                    bytes_of::<LinearConstraint>(rows.saturating_sub(cut_rows)),
                    bytes_of::<LinearTerm>(nnz.saturating_sub(cut_nnz)),
                    bytes_of::<Variable>(cols.saturating_sub(cut_rows)),
                    bytes_of::<ObjectiveTerm>(objective_terms.saturating_sub(cut_rows)),
                ])
                .saturating_mul(2),
            ),
            (
                "LP-CALC-CMO flow cuts",
                sum(&[
                    bytes_of::<LinearConstraint>(cut_rows),
                    bytes_of::<LinearTerm>(cut_nnz),
                    bytes_of::<Variable>(cut_rows),
                    bytes_of::<ObjectiveTerm>(cut_rows),
                ])
                .saturating_mul(2),
            ),
            (
                "LP template",
                csc.saturating_add(bytes_of::<VariableDomain>(cols)),
            ),
            ("solver buffers", solver_buffers),
            ("HiGHS model copy", csc),
            (
                "cut loop buffers",
                sum(&[
                    bytes_of::<FlowCutKey>(keys.saturating_mul(2)),
                    i32s(batch_starts),
                    i32s(cut_nnz),
                    f64s(cut_nnz),
                    f64s(cut_rows.saturating_mul(2)),
                ]),
            ),
            (
                "solutions",
                f64s(
                    cols.saturating_mul(2)
                        .saturating_add(rows)
                        .saturating_mul(3),
                ),
            ),
            ("line flows", bytes_of::<LineFlowResult>(keys)),
            (
                "HiGHS workspace and process (calibrated)",
                HIGHS_WORKSPACE_FIXED_BYTES
                    .saturating_add(HIGHS_WORKSPACE_BYTES_PER_NONZERO.saturating_mul(nnz)),
            ),
        ]
    }

    /// Estimated resident bytes of a run besides the loaded `System`: the saturated sum of
    /// [`Self::resident_terms`]. The one place of the estimate (`memory.md` section 3). The estimate
    /// plus the `System` bounds the resident set of the process, so that set can be above this value.
    pub fn estimate_resident_bytes(&self) -> u64 {
        sum(&self.resident_terms().map(|(_, bytes)| bytes))
    }

    /// The line logged at the start of a run: the total in MiB, then each term of
    /// [`Self::resident_terms`] in order.
    pub(crate) fn estimate_line(&self) -> String {
        let terms = self
            .resident_terms()
            .map(|(name, bytes)| format!("{name} {:.1} MiB", mib(bytes)))
            .join(", ");
        format!(
            "Estimated resident memory besides the loaded system: {:.1} MiB ({terms})",
            mib(self.estimate_resident_bytes())
        )
    }
}

#[cfg(test)]
// Rationale: tests use expect() for clearer failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use labdessem_core::system::{
        OperationalLimit, OperationalLimitTarget, OperationalLimitVariable, System,
    };
    use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};
    use labdessem_io::read_study_from_path;
    use labdessem_model::{Model, SolveMode};
    use labdessem_network::{DcNetworkModel, all_flow_constraints};

    use super::{HIGHS_WORKSPACE_BYTES_PER_NONZERO, HIGHS_WORKSPACE_FIXED_BYTES, Sizing};
    use crate::max_swallowing::MaxSwallowingState;
    use crate::stages::common::model_dimensions;
    use crate::stages::helpers::{add_flow_cuts, add_operational_limit_slacks};

    const DIMS: SyntheticDims = SyntheticDims {
        buses: 30,
        branches: 45,
        thermals: 10,
        hydros: 4,
        submarkets: 2,
        periods: 24,
        line_capacity_factor: 2.0,
    };

    fn synthetic() -> System {
        let mut system = synthetic_system(19, &DIMS);
        system.thermal_unit_commitment_enabled = true;
        system
    }

    /// Adds a two-sided generation limit on a thermal plant and an upper volume limit on a hydro
    /// plant, over every period: the fixtures of the case files have no limit row.
    fn with_limits(mut system: System) -> System {
        let periods = system.horizon.periods;
        let thermal = &system.thermal_plants[0];
        let hydro = &system.hydro_plants[0];
        let limits = [
            (
                OperationalLimitTarget::ThermalPlant(thermal.id),
                thermal.name.clone(),
                OperationalLimitVariable::Generation,
                (Some(0.0), Some(1.0e6)),
            ),
            (
                OperationalLimitTarget::HydroPlant(hydro.id),
                hydro.name.clone(),
                OperationalLimitVariable::Volume,
                (None, Some(1.0e6)),
            ),
        ];
        system.operational_limits = limits
            .into_iter()
            .map(
                |(target, plant_name, variable, (lower_bound, upper_bound))| OperationalLimit {
                    target,
                    plant_name,
                    variable,
                    start_period: 1,
                    end_period: periods,
                    lower_bound,
                    upper_bound,
                },
            )
            .collect();
        system
    }

    /// Two buses and one line with every plant on the bus that is not the angle reference, so
    /// every injection has a nonzero coefficient on the line.
    fn single_line_system() -> System {
        let dims = SyntheticDims {
            buses: 2,
            branches: 1,
            thermals: 3,
            hydros: 2,
            submarkets: 2,
            periods: 4,
            line_capacity_factor: 2.0,
        };
        let mut system = synthetic_system(7, &dims);
        system.thermal_unit_commitment_enabled = true;
        let bus = system
            .buses
            .iter()
            .find(|bus| !bus.angle_reference)
            .expect("two buses have one non-reference bus")
            .id;
        for plant in &mut system.thermal_plants {
            plant.bus_id = bus;
        }
        for plant in &mut system.hydro_plants {
            plant.bus_id = bus;
        }
        with_limits(system)
    }

    fn case_24_barras() -> System {
        let case = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
        let mut system = read_study_from_path(case).expect("24Barras should be readable");
        system.thermal_unit_commitment_enabled = true;
        system
    }

    /// (rows, columns, terms, objective terms) of `model`.
    fn shape(model: &Model) -> (usize, usize, usize, usize) {
        let (cols, rows) = model_dimensions(model);
        let nnz = model
            .constraints
            .linear_constraints
            .iter()
            .map(|row| row.terms.len())
            .sum();
        (rows, cols, nnz, model.objective.terms.len())
    }

    /// The stage model of `mode` with every flow cut, as `stage_model` and the cut loop build it,
    /// with the slacks of a relaxed solve when `relaxed`.
    fn stage_model(system: &System, mode: SolveMode, max_swallowing: bool, relaxed: bool) -> Model {
        let mut model = Model::from_system(system, mode);
        if max_swallowing {
            let state = MaxSwallowingState::new(system).expect("the plants have a valid head");
            model
                .constraints
                .extend_with_max_swallowing(system, &model.indexing, state.bounds())
                .expect("the bounds cover every plant and period");
        }
        let dc_network = DcNetworkModel::from_system(system).expect("the network is valid");
        add_flow_cuts(
            &mut model,
            system,
            &all_flow_constraints(system),
            &dc_network,
            relaxed,
        );
        if relaxed {
            add_operational_limit_slacks(&mut model, system);
        }
        model
    }

    #[test]
    fn sizing_bounds_every_stage_model() {
        let fixtures = [
            ("synthetic", synthetic()),
            ("synthetic with limits", with_limits(synthetic())),
            ("24Barras", case_24_barras()),
        ];
        for (name, system) in fixtures {
            for max_swallowing in [false, true] {
                let sizing = Sizing::from_system(&system, true, max_swallowing)
                    .expect("the base model has a row layout");
                for mode in [
                    SolveMode::LinearProgramming,
                    SolveMode::MixedIntegerLinearProgramming,
                    SolveMode::LinearProgrammingWithFixedCommitment,
                ] {
                    for relaxed in [false, true] {
                        let case = format!(
                            "{name}, max swallowing {max_swallowing}, {mode:?}, relaxed {relaxed}"
                        );
                        let model = stage_model(&system, mode, max_swallowing, relaxed);

                        let (rows, cols, nnz, objective_terms) = shape(&model);
                        assert!(rows <= sizing.rows_max(), "{case}: rows {rows}");
                        assert!(cols <= sizing.cols_max(), "{case}: columns {cols}");
                        assert!(nnz <= sizing.nnz_max(), "{case}: terms {nnz}");
                        assert!(
                            objective_terms <= sizing.objective_terms_max(),
                            "{case}: objective terms {objective_terms}"
                        );
                        if relaxed && mode == SolveMode::LinearProgrammingWithFixedCommitment {
                            assert_eq!(rows, sizing.rows_max(), "{case}: rows");
                            assert_eq!(cols, sizing.cols_max(), "{case}: columns");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn sizing_maxima_are_reached_when_every_injection_couples_to_a_line() {
        let system = single_line_system();
        let sizing =
            Sizing::from_system(&system, true, true).expect("the base model has a row layout");
        let model = stage_model(
            &system,
            SolveMode::LinearProgrammingWithFixedCommitment,
            true,
            true,
        );

        assert!(sizing.operational_limit_rows > 0 && sizing.max_swallowing_rows > 0);
        assert_eq!(
            shape(&model),
            (
                sizing.rows_max(),
                sizing.cols_max(),
                sizing.nnz_max(),
                sizing.objective_terms_max()
            )
        );
    }

    #[test]
    fn sizing_without_network_has_no_flow_cut_room() {
        let system = synthetic();
        for max_swallowing in [false, true] {
            let sizing = Sizing::from_system(&system, false, max_swallowing)
                .expect("the base model has a row layout");

            assert_eq!(
                (sizing.buses, sizing.non_slack_buses, sizing.branches),
                (0, 0, 0)
            );
            assert_eq!(sizing.flow_cut_rows_max(), 0);
            assert_eq!(
                sizing.rows_max(),
                sizing.base_rows + sizing.max_swallowing_rows
            );
        }
    }

    #[test]
    fn sizing_with_network_counts_the_system_dimensions() {
        let system = synthetic();
        let sizing =
            Sizing::from_system(&system, true, false).expect("the base model has a row layout");

        assert_eq!(sizing.periods, DIMS.periods);
        assert_eq!(sizing.buses, DIMS.buses);
        assert_eq!(sizing.non_slack_buses, DIMS.buses - 1);
        assert_eq!(sizing.branches, DIMS.branches);
        assert_eq!(sizing.flow_cut_keys_max(), DIMS.branches * DIMS.periods);
    }

    fn by_hand(non_slack_buses: usize) -> Sizing {
        Sizing {
            periods: 24,
            buses: 31,
            non_slack_buses,
            branches: 45,
            injections_per_period: 14,
            base_rows: 2000,
            base_cols: 1500,
            base_nnz: 9000,
            base_objective_terms: 800,
            operational_limit_rows: 10,
            max_swallowing_rows: 20,
            max_swallowing_nnz: 60,
        }
    }

    fn term(sizing: &Sizing, name: &str) -> u64 {
        sizing
            .resident_terms()
            .into_iter()
            .find(|&(label, _)| label == name)
            .expect("the estimate has the term")
            .1
    }

    #[test]
    fn resident_terms_sum_to_the_estimate() {
        let sizing =
            Sizing::from_system(&synthetic(), true, true).expect("the base model has a row layout");
        let terms = sizing.resident_terms();

        assert!(terms.iter().all(|&(_, bytes)| bytes > 0), "{terms:?}");
        assert_eq!(
            sizing.estimate_resident_bytes(),
            terms.iter().map(|&(_, bytes)| bytes).sum::<u64>()
        );
    }

    #[test]
    fn estimate_saturates_instead_of_overflowing() {
        let sizing = Sizing {
            periods: usize::MAX,
            ..by_hand(30)
        };

        assert_eq!(sizing.estimate_resident_bytes(), u64::MAX);
    }

    #[test]
    fn network_terms_vanish_without_network() {
        let sizing = Sizing::from_system(&synthetic(), false, true)
            .expect("the base model has a row layout");

        for name in [
            "PTDF",
            "susceptance B",
            "B inverse",
            "inversion workspace",
            "scaled incidence",
            "flow buffers",
            "LP-CALC-CMO flow cuts",
            "cut loop buffers",
            "line flows",
        ] {
            assert_eq!(term(&sizing, name), 0, "{name}");
        }
        for name in [
            "stage models",
            "LP template",
            "solver buffers",
            "HiGHS model copy",
            "solutions",
            "HiGHS workspace and process (calibrated)",
        ] {
            assert!(term(&sizing, name) > 0, "{name}");
        }
    }

    #[test]
    fn calibrated_term_is_fixed_part_plus_bytes_per_nonzero() {
        let sizing = by_hand(30);

        assert_eq!(
            term(&sizing, "HiGHS workspace and process (calibrated)"),
            HIGHS_WORKSPACE_FIXED_BYTES
                + HIGHS_WORKSPACE_BYTES_PER_NONZERO * sizing.nnz_max() as u64
        );
    }

    #[test]
    fn dense_terms_scale_with_buses() {
        let (small, large) = (by_hand(30), by_hand(60));

        let (branches, n, f) = (45, 30, size_of::<f64>() as u64);
        assert_eq!(term(&small, "PTDF"), branches * n * f);
        assert_eq!(term(&small, "scaled incidence"), branches * n * f);
        assert_eq!(term(&small, "susceptance B"), n * n * f);
        assert_eq!(term(&small, "B inverse"), n * n * f);
        assert_eq!(term(&small, "inversion workspace"), 2 * n * n * f);
        for name in ["susceptance B", "B inverse", "inversion workspace"] {
            assert!(term(&small, name) > 0, "{name}");
            assert_eq!(term(&large, name), 4 * term(&small, name), "{name}");
        }
        for name in ["PTDF", "scaled incidence"] {
            assert!(term(&small, name) > 0, "{name}");
            assert_eq!(term(&large, name), 2 * term(&small, name), "{name}");
        }
    }

    #[test]
    fn estimate_line_names_every_term() {
        let sizing = by_hand(30);
        let line = sizing.estimate_line();

        let mut rest = line
            .strip_prefix("Estimated resident memory besides the loaded system: ")
            .expect("the line starts with the label");
        for (name, _) in sizing.resident_terms() {
            let at = rest.find(&format!("{name} ")).expect(name);
            rest = &rest[at + name.len()..];
        }
        assert_eq!(line.matches(" MiB").count(), 16);
        assert!(line.ends_with(')'));
    }
}
