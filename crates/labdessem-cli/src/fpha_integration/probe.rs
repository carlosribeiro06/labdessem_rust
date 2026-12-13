//! Test-only LP envelope probe for computed FPHA.
//!
//! The probe reads the `hydro_fpha[...]` rows that `labdessem_model` builds from a computed system
//! and evaluates the generation cap they imply, independently of the `HydroFphaSegment` structs.
//! It also rebuilds the fit context (`ProductionFunction`, `FittingBounds`) of each plant so tests
//! can compare the LP envelope with the production function on the same grids.
//!
//! Derived cases are `labdessem_core::test_support` copies of `examples/24Barras` inside a
//! temporary directory; the source case is only ever read.

use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::path::Path;

use labdessem_core::entities::HydroFphaSegment;
use labdessem_core::ids::HydroPlantId;
use labdessem_core::system::System;
use labdessem_io::read_study_from_path;
use labdessem_io::readers::read_fpha_config;
use labdessem_model::constraints::{ConstraintSense, LinearConstraint};
use labdessem_model::production::{
    FitPlantParams, FittingBounds, ProductionFunction, build_fit_params, build_grid,
    build_long_term_mean_inflow_table, compute_alpha_fpha, fit_context,
};
use labdessem_model::{Model, RowRef, SolveMode, VarFamily};

use super::{FphaComputeError, FphaComputeResult, fit_failure_text};

pub(crate) use labdessem_core::test_support::derived_case::DerivedCase;

fn fast_study_config(fpha_mode: &str) -> String {
    format!(
        r#"{{
  "opcao_execucao": 2,
  "rede": 0,
  "UCT": 0,
  "UCH": 0,
  "TON_Residual": 0,
  "FPHA": "{fpha_mode}",
  "FCF": 1,
  "EngMax": 0
}}
"#
    )
}

pub(crate) fn fast_case(fpha_mode: &str) -> io::Result<DerivedCase> {
    let case = DerivedCase::from_example("24Barras")?;
    case.write_config(&fast_study_config(fpha_mode))?;
    Ok(case)
}

/// Runs the computed-FPHA sequence of `run_and_print` in `main.rs` (`compute_fpha`,
/// `finalize_fpha_injection`). `write_fpha_computed` is not called.
pub(super) fn computed_system(case: &Path) -> Result<(System, FphaComputeResult), Box<dyn Error>> {
    let mut system = read_study_from_path(case)?;
    let result = super::compute_fpha(case, &system)?;
    super::finalize_fpha_injection(&mut system, &result.plant_results)?;
    Ok((system, result))
}

/// One period-2 `hydro_fpha` row rewritten as a generation cap:
/// `g <= rhs_mw + volume_mw_per_hm3 * V + turbining_mw_per_m3s * Q + spillage_mw_per_m3s * S`,
/// with `V` the period-mean volume in hm3 and `Q`, `S` in m3/s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct EnvelopeRow {
    pub(super) rhs_mw: f64,
    pub(super) volume_mw_per_hm3: f64,
    pub(super) turbining_mw_per_m3s: f64,
    pub(super) spillage_mw_per_m3s: f64,
}

fn coefficients_of(row: &LinearConstraint, family: VarFamily) -> Vec<f64> {
    row.terms
        .iter()
        .filter(|term| term.var.family == family)
        .map(|term| term.coefficient)
        .collect()
}

fn single_coefficient(row: &LinearConstraint, family: VarFamily) -> f64 {
    let coefficients = coefficients_of(row, family);
    assert!(
        coefficients.len() == 1,
        "{:?}: expected exactly one {family:?} term, found {}",
        row.row,
        coefficients.len()
    );
    coefficients[0]
}

fn envelope_row(row: &LinearConstraint, flow_conversion: f64) -> EnvelopeRow {
    assert!(
        row.sense == ConstraintSense::LessOrEqual,
        "{:?}: an FPHA row must be an upper bound on generation",
        row.row
    );
    let generation = coefficients_of(row, VarFamily::HydroGeneration);
    assert!(
        !generation.is_empty() && generation.iter().all(|coefficient| *coefficient == 1.0),
        "{:?}: every generation term must have coefficient 1",
        row.row
    );
    let turbining = coefficients_of(row, VarFamily::HydroTurbining);
    let unit_turbining = *turbining
        .first()
        .expect("an FPHA row must contain at least one turbining term");
    assert!(
        turbining
            .iter()
            .all(|coefficient| *coefficient == unit_turbining),
        "{:?}: unit turbining coefficients differ: {turbining:?}",
        row.row
    );

    let volume = coefficients_of(row, VarFamily::HydroVolume);
    assert!(
        volume.len() == 2 && volume[0] == volume[1],
        "{:?}: expected two equal hydro_volume terms (the halves on the period-mean volume), found {volume:?}",
        row.row
    );

    // The row carries turbining and spillage in hm3 per period; `flow_conversion` converts back
    // to m3/s. The two volume terms are the halves on the volume slots `t` and `t + 1`; their sum
    // is the coefficient on the period-mean volume, evaluated at the caller's `v_hm3` for both
    // slots: the probe measures the row's algebra, not a period trajectory.
    EnvelopeRow {
        rhs_mw: row.rhs,
        volume_mw_per_hm3: -(volume[0] + volume[1]),
        turbining_mw_per_m3s: -unit_turbining * flow_conversion,
        spillage_mw_per_m3s: -single_coefficient(row, VarFamily::HydroSpillage) * flow_conversion,
    }
}

/// Period-2 `hydro_fpha` rows of the plant named `plant_name` in `system`.
///
/// Period 2 is the first period whose row has both volume slots free: the period-1 row has no
/// slot-0 term and carries half the initial-volume term in its right-hand side.
///
/// `flow_conversion` is `period_duration_hours * 0.0036`, the factor the model uses between
/// m3/s and hm3 per period. A plant without rows yields an empty vector.
pub(super) fn lp_fpha_rows(
    model: &Model,
    system: &System,
    plant_name: &str,
    flow_conversion: f64,
) -> Vec<EnvelopeRow> {
    let entry = model
        .indexing
        .hydro_plant_entries
        .iter()
        .position(|entry| system.hydro_plants[entry.plant_idx].name == plant_name);
    model
        .constraints
        .hydro_fpha()
        .into_iter()
        .filter(|row| {
            // Base-0 period 1 is `t=2`; `RowRef::HydroFpha::plant` indexes the plant entries.
            matches!(
                row.row,
                RowRef::HydroFpha { plant, period: 1, .. } if Some(plant as usize) == entry
            )
        })
        .map(|row| envelope_row(row, flow_conversion))
        .collect()
}

/// Generation cap in MW implied by the rows: the minimum over rows, `f64::INFINITY` when empty.
pub(super) fn envelope_mw(rows: &[EnvelopeRow], v_hm3: f64, q_m3s: f64, s_m3s: f64) -> f64 {
    rows.iter()
        .map(|row| {
            row.rhs_mw
                + row.volume_mw_per_hm3 * v_hm3
                + row.turbining_mw_per_m3s * q_m3s
                + row.spillage_mw_per_m3s * s_m3s
        })
        .fold(f64::INFINITY, f64::min)
}

/// Generation cap in MW of the injected segments: `min(cf * (rhs + vc*v + tc*q + lc*s))`.
pub(super) fn segment_envelope_mw(
    segments: &[HydroFphaSegment],
    v_hm3: f64,
    q_m3s: f64,
    s_m3s: f64,
) -> f64 {
    segments
        .iter()
        .map(|segment| {
            segment.correction_factor
                * (segment.rhs
                    + segment.volume_coefficient * v_hm3
                    + segment.turbining_coefficient * q_m3s
                    + segment.lateral_flow_coefficient * s_m3s)
        })
        .fold(f64::INFINITY, f64::min)
}

/// Inputs `labdessem_model::production::fit_plant` derives for one plant.
#[derive(Debug)]
pub(super) struct FitContext {
    pub(super) params: FitPlantParams,
    pub(super) pf: ProductionFunction,
    pub(super) bounds: FittingBounds,
}

/// Fit contexts keyed by plant id. Loads the data as `compute_fpha` does; plants without VHA
/// rows are omitted, every other failure is returned.
pub(super) fn fit_contexts(
    case: &Path,
    system: &System,
) -> Result<BTreeMap<HydroPlantId, FitContext>, Box<dyn Error>> {
    let period_duration_hours = system.horizon.period_duration_hours;
    let mlt_table = build_long_term_mean_inflow_table(&system.inflow_history);
    let history_present = !system.inflow_history.is_empty();
    let fpha_config = read_fpha_config(case)?;

    let mut contexts = BTreeMap::new();
    for plant in &system.hydro_plants {
        if plant.volume_level_table.is_none() {
            continue;
        }
        let params = build_fit_params(
            plant,
            fpha_config.get(&plant.id),
            period_duration_hours,
            &mlt_table,
            history_present,
        )
        .map_err(FphaComputeError::from)?
        .map_err(|reason| fit_failure_text(&reason))?;

        let (pf, bounds) = fit_context(&params)?;

        contexts.insert(params.id, FitContext { params, pf, bounds });
    }
    Ok(contexts)
}

/// The `(V hm3, Q m3/s)` nodes of the fit grid: `build_grid` `v_points` x `q_points`.
pub(super) fn fit_grid_nodes(ctx: &FitContext) -> Vec<(f64, f64)> {
    let grid = build_grid(&ctx.pf, &ctx.bounds);
    grid.v_points
        .iter()
        .flat_map(|&v| grid.q_points.iter().map(move |&q| (v, q)))
        .collect()
}

fn linspace(min: f64, max: f64, n: usize) -> Vec<f64> {
    match n {
        0 => Vec::new(),
        1 => vec![min],
        _ => (0..n)
            .map(|i| {
                if i + 1 == n {
                    max
                } else {
                    min + (max - min) * (i as f64) / ((n - 1) as f64)
                }
            })
            .collect(),
    }
}

/// `n` x `n` uniform `(V hm3, Q m3/s)` nodes over `[bounds.v_min, bounds.v_max]` x
/// `[0, pf.max_turbined_m3s()]`, endpoints included.
pub(super) fn evaluation_grid_nodes(ctx: &FitContext, n: usize) -> Vec<(f64, f64)> {
    let volumes = linspace(ctx.bounds.v_min, ctx.bounds.v_max, n);
    let flows = linspace(0.0, ctx.pf.max_turbined_m3s(), n);
    volumes
        .iter()
        .flat_map(|&v| flows.iter().map(move |&q| (v, q)))
        .collect()
}

#[test]
fn probe_lp_rows_match_injected_segments() {
    // Arrange
    let case = fast_case("computed").expect("derived case from examples/24Barras");
    let (system, _result) = computed_system(case.path()).expect("computed system");
    let contexts = fit_contexts(case.path(), &system).expect("fit contexts");
    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    let flow_conversion = system.horizon.period_duration_hours * 0.0036;
    assert_eq!(system.hydro_plants.len(), 4, "24Barras has 4 hydro plants");

    for plant in &system.hydro_plants {
        let code = plant.id.0;
        assert!(
            contexts.contains_key(&plant.id),
            "no fit context for plant {code} ({})",
            plant.name
        );
        let ctx = &contexts[&plant.id];
        // Q_max is the plant total `pf.max_turbined_m3s()`: the axis of `evaluation_grid_nodes`
        // and the spillage axis of `build_grid`.
        let q_max = ctx.pf.max_turbined_m3s();

        // Act
        let rows = lp_fpha_rows(&model, &system, &plant.name, flow_conversion);

        // Assert
        assert!(
            !plant.fpha_segments.is_empty(),
            "plant {} has no injected segments",
            plant.name
        );
        assert_eq!(
            rows.len(),
            plant.fpha_segments.len(),
            "plant {}: period-2 rows vs segments",
            plant.name
        );
        let nodes = fit_grid_nodes(ctx);
        assert!(
            !nodes.is_empty(),
            "plant {} has an empty fit grid",
            plant.name
        );
        for (v, q) in nodes {
            for s in [0.0, 0.5 * q_max, q_max] {
                let from_rows = envelope_mw(&rows, v, q, s);
                let from_segments = segment_envelope_mw(&plant.fpha_segments, v, q, s);
                assert!(
                    (from_rows - from_segments).abs() <= 1e-9 * from_segments.abs().max(1.0),
                    "plant {} at v={v}, q={q}, s={s}: LP rows give {from_rows}, segments give {from_segments}",
                    plant.name
                );
            }
        }
    }
}

#[test]
fn probe_fit_context_reproduces_pipeline_alpha() -> Result<(), Box<dyn Error>> {
    // Arrange
    let case = fast_case("computed")?;
    let (system, result) = computed_system(case.path())?;
    let evaluation_nodes_per_axis = 7;

    // Act
    let contexts = fit_contexts(case.path(), &system)?;

    // Assert
    assert_eq!(contexts.len(), result.plant_results.len());
    for plant_result in &result.plant_results {
        let ctx = contexts.get(&plant_result.id).ok_or_else(|| {
            format!(
                "no fit context for plant {} ({})",
                plant_result.id.0, plant_result.name
            )
        })?;
        assert_eq!(ctx.params.id, plant_result.id);
        assert_eq!(ctx.params.name, plant_result.name);

        let alpha = compute_alpha_fpha(&plant_result.planes, &ctx.pf, &ctx.bounds);
        assert_eq!(
            alpha.to_bits(),
            plant_result.alpha.to_bits(),
            "plant {}: probe alpha {alpha} vs pipeline alpha {}",
            plant_result.name,
            plant_result.alpha
        );

        let q_max = ctx.pf.max_turbined_m3s();
        let nodes = evaluation_grid_nodes(ctx, evaluation_nodes_per_axis);
        assert_eq!(
            nodes.len(),
            evaluation_nodes_per_axis * evaluation_nodes_per_axis
        );
        assert_eq!(nodes.first(), Some(&(ctx.bounds.v_min, 0.0)));
        assert_eq!(nodes.last(), Some(&(ctx.bounds.v_max, q_max)));
        for (v, q) in nodes {
            assert!(
                (ctx.bounds.v_min..=ctx.bounds.v_max).contains(&v) && (0.0..=q_max).contains(&q),
                "plant {}: evaluation node ({v}, {q}) outside the fit bounds",
                plant_result.name
            );
        }
    }
    Ok(())
}

#[test]
fn pipeline_alpha_matches_adr033_values() -> Result<(), Box<dyn Error>> {
    // ADR-033 brief S5: alpha on the 30 evaluation points of the final planes, and plane count.
    const EXPECTED: [(&str, f64, usize); 4] = [
        ("CAMARGOS", 0.968_663, 6),
        ("ITUTINGA", 1.014_733, 3),
        ("FUNIL-GRANDE", 1.011_552, 3),
        ("FURNAS", 0.989_872, 5),
    ];
    let case = fast_case("computed")?;
    let (_, result) = computed_system(case.path())?;

    assert_eq!(result.plant_results.len(), EXPECTED.len());
    for (name, alpha, plane_count) in EXPECTED {
        let plant = result
            .plant_results
            .iter()
            .find(|plant| plant.name == name)
            .ok_or_else(|| format!("no fit result for plant {name}"))?;
        assert!(
            (plant.alpha - alpha).abs() <= 5e-7,
            "plant {name}: alpha {} vs ADR-033 {alpha}",
            plant.alpha
        );
        assert_eq!(plant.planes.len(), plane_count, "plant {name}: plane count");
    }
    Ok(())
}
