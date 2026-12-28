//! Criterion benches of the solver-crate phases that a run repeats at every stage.
//!
//! All four functions run on the `SYNTHETIC` case of `labdessem_core::test_support::synthetic`, in
//! the criterion group `solver`:
//!
//! - `model_build`: `Model::from_system` in linear-programming mode, the base model assembly.
//! - `lp_template`: `model_to_lp_template`, the COO buffer, the sort and the CSC build.
//! - `load_model`: `HighsSolver::load_model` on a solver sized by `HighsSolver::with_capacity`.
//!   The template clone is made in the untimed setup of `iter_batched`, because `load_model` takes
//!   the template by value. The row-wise transposition of the matrix (`RowStorage`, private to the
//!   crate) runs inside this call and is measured only as part of it.
//! - `row_batch`: `conversion::rows_to_row_batch` of the last 500 rows of the base model into a
//!   `RowBatch` reused across calls. These are rows of the base model, not network-flow cuts.
//!
//! The model with all the flow cuts, as the `LP-CALC-CMO` stage builds it, exists only inside the
//! simulation. The full-run bench of the simulation crate times it as part of a whole run; the
//! `step=` lines of the simulation heap profile time it alone.
//!
//! No `solve` is benched: it would start the `HiGHS` thread pool, which the phases above do not need.
//! The bench reports times and asserts none.

// Setup failures abort the measurement binary with their message, which is the report.
#![allow(clippy::expect_used)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use labdessem_core::test_support::synthetic::{SYNTHETIC, synthetic_system};
use labdessem_model::{Model, SolveMode};
use labdessem_solver::conversion::rows_to_row_batch;
use labdessem_solver::{HighsSolver, RowBatch, SolverInterface, model_to_lp_template};

const BATCH_ROWS: usize = 500;

fn solver_phases(c: &mut Criterion) {
    let system = synthetic_system(SYNTHETIC.seed, &SYNTHETIC.dims);
    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    let template =
        model_to_lp_template(&model).expect("the synthetic model converts to a template");
    let rows = model.constraints.linear_constraints.len();

    let mut group = c.benchmark_group("solver");

    group.bench_function("model_build", |b| {
        b.iter(|| Model::from_system(black_box(&system), SolveMode::LinearProgramming));
    });

    group.bench_function("lp_template", |b| {
        b.iter(|| model_to_lp_template(black_box(&model)).expect("template"));
    });

    let mut solver =
        HighsSolver::with_capacity(template.num_rows, template.num_cols, template.num_nz)
            .expect("the solver is created");
    group.bench_function("load_model", |b| {
        b.iter_batched(
            || template.clone(),
            |t| solver.load_model(t).expect("the template loads"),
            BatchSize::LargeInput,
        );
    });

    let mut batch = RowBatch {
        num_rows: 0,
        row_starts: Vec::new(),
        col_indices: Vec::new(),
        values: Vec::new(),
        row_lower: Vec::new(),
        row_upper: Vec::new(),
    };
    group.bench_function("row_batch", |b| {
        b.iter(|| {
            rows_to_row_batch(black_box(&model), rows - BATCH_ROWS..rows, &mut batch)
                .expect("the last rows of the model convert");
        });
    });

    group.finish();
}

criterion_group!(benches, solver_phases);
criterion_main!(benches);
