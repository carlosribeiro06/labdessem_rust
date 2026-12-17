//! Allocation pins for the resident `HighsSolver` (ADR-007, `testing.md` section 3).
//!
//! After one warm-up load, loading a template of the same size must not allocate: the template is
//! consumed by value and the row-wise copy reuses its grow-only buffers. A `clone`, a `collect` or a
//! fresh `Vec` inside `load_model` makes this binary exit non-zero with the block count.
//!
//! The binary pins to zero, after warm-up, the whole solve loop of the resident backend: load,
//! column and row patches, `add_rows`, solve and the read of the solution. A failure names the step.
//! `first_add_rows_after_reserve_no_alloc` pins the first `add_rows` of a fresh solver built by
//! `HighsSolver::with_capacity` to zero, with no warm-up. Allocations made by `HiGHS` in C++ are
//! outside the count: `dhat` only sees the Rust global allocator.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use labdessem_solver::{HighsSolver, LpTemplate, RowBatch, SolverInterface, VariableDomain};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const NUM_ROWS: usize = 200;
const NUM_COLS: usize = 150;
const BATCH_ROWS: usize = 20;
const COL_PATCH: [usize; 3] = [0, 1, 2];
const ROW_PATCH: [usize; 3] = [0, 1, 2];

fn index(value: usize) -> i32 {
    i32::try_from(value).expect("fixture index fits i32")
}

/// Row `r` has `r % 5 + 1` terms on distinct columns of `0..NUM_COLS - 1`, so the last column is
/// empty. Only the coefficients depend on `variant`: every variant has the same dimensions and `num_nz`.
fn template(variant: u32) -> LpTemplate {
    let scale = f64::from(variant + 1);
    let mut columns: Vec<Vec<(i32, f64)>> = vec![Vec::new(); NUM_COLS];
    for row in 0..NUM_ROWS {
        for term in 0..=row % 5 {
            let col = (13 * row + 29 * term) % (NUM_COLS - 1);
            columns[col].push((index(row), scale * (1.0 + (row + 3 * term) as f64 / 8.0)));
        }
    }

    let mut col_starts = vec![0];
    let mut row_indices = Vec::new();
    let mut values = Vec::new();
    for column in &columns {
        for &(row, value) in column {
            row_indices.push(row);
            values.push(value);
        }
        col_starts.push(index(row_indices.len()));
    }

    let template = LpTemplate {
        num_cols: NUM_COLS,
        num_rows: NUM_ROWS,
        num_nz: values.len(),
        col_starts,
        row_indices,
        values,
        col_lower: vec![0.0; NUM_COLS],
        col_upper: vec![100.0; NUM_COLS],
        objective: (0..NUM_COLS).map(|col| scale + col as f64 / 16.0).collect(),
        row_lower: vec![f64::NEG_INFINITY; NUM_ROWS],
        row_upper: (0..NUM_ROWS).map(|row| 50.0 + row as f64).collect(),
        col_domains: vec![VariableDomain::Continuous; NUM_COLS],
    };
    template.validate().expect("fixture template is valid");
    template
}

/// `BATCH_ROWS` rows `<= 10` with one term each, on distinct columns: `x = 0` stays feasible.
fn row_batch() -> RowBatch {
    let batch = RowBatch {
        num_rows: BATCH_ROWS,
        row_starts: (0..=BATCH_ROWS).map(index).collect(),
        col_indices: (0..BATCH_ROWS).map(index).collect(),
        values: (0..BATCH_ROWS).map(|row| 1.0 + row as f64 / 4.0).collect(),
        row_lower: vec![f64::NEG_INFINITY; BATCH_ROWS],
        row_upper: vec![10.0; BATCH_ROWS],
    };
    batch.validate(NUM_COLS).expect("fixture batch is valid");
    batch
}

fn blocks_during(f: impl FnOnce()) -> u64 {
    let before = dhat::HeapStats::get().total_blocks;
    f();
    dhat::HeapStats::get().total_blocks - before
}

fn canary_counts_one_allocation() {
    let blocks = blocks_during(|| {
        std::hint::black_box(Vec::<u64>::with_capacity(4));
    });
    dhat::assert_eq!(blocks, 1, "the counting allocator saw {blocks} blocks");
    println!("canary_counts_one_allocation: {blocks} block");
}

fn load_model_no_alloc() {
    let mut solver = HighsSolver::new().expect("solver creation");
    let [warm_up, second, third] = [0, 1, 2].map(template);

    solver.load_model(warm_up).expect("warm-up load");
    let mut total = 0;
    for template in [second, third] {
        let blocks = blocks_during(|| solver.load_model(template).expect("measured load"));
        dhat::assert_eq!(
            blocks,
            0,
            "load_model allocated {blocks} blocks after warm-up"
        );
        total += blocks;
    }
    println!("load_model_no_alloc: {total} blocks over 2 loads");
}

fn solve_and_read(solver: &mut HighsSolver) {
    let view = solver.solve(None).expect("fixture solve");
    std::hint::black_box(view.objective);
    std::hint::black_box(view.primal);
    std::hint::black_box(view.dual);
}

/// One round of the solve loop; returns the blocks each step allocated.
fn solve_round(
    solver: &mut HighsSolver,
    template: LpTemplate,
    batch: &RowBatch,
) -> [(&'static str, u64); 6] {
    let load = blocks_during(|| solver.load_model(template).expect("fixture load"));
    let col_bounds = blocks_during(|| {
        solver
            .set_col_bounds(&COL_PATCH, &[0.0; 3], &[1.0; 3])
            .expect("fixture col patch");
    });
    let row_bounds = blocks_during(|| {
        solver
            .set_row_bounds(&ROW_PATCH, &[f64::NEG_INFINITY; 3], &[60.0; 3])
            .expect("fixture row patch");
    });
    let first_solve = blocks_during(|| solve_and_read(solver));
    let add_rows = blocks_during(|| solver.add_rows(batch).expect("fixture add_rows"));
    let second_solve = blocks_during(|| solve_and_read(solver));
    [
        ("load_model", load),
        ("set_col_bounds", col_bounds),
        ("set_row_bounds", row_bounds),
        ("solve", first_solve),
        ("add_rows", add_rows),
        ("solve after add_rows", second_solve),
    ]
}

fn solve_loop_no_alloc() {
    let mut solver = HighsSolver::new().expect("solver creation");
    let [warm_up, second, third] = [0, 1, 2].map(template);
    let batch = row_batch();

    solve_round(&mut solver, warm_up, &batch);
    let mut total = 0;
    for template in [second, third] {
        for (step, blocks) in solve_round(&mut solver, template, &batch) {
            dhat::assert_eq!(blocks, 0, "{step} allocated {blocks} blocks after warm-up");
            total += blocks;
        }
    }
    println!("solve_loop_no_alloc: {total} blocks over 2 rounds");
}

fn first_add_rows_after_reserve_no_alloc() {
    let first = template(0);
    let batch = row_batch();
    let nnz = first.num_nz + batch.values.len();
    let mut solver =
        HighsSolver::with_capacity(NUM_ROWS + BATCH_ROWS, NUM_COLS, nnz).expect("solver creation");

    solver.load_model(first).expect("first load");
    let blocks = blocks_during(|| solver.add_rows(&batch).expect("first add_rows"));
    dhat::assert_eq!(
        blocks,
        0,
        "add_rows allocated {blocks} blocks on a reserved fresh solver"
    );
    println!("first_add_rows_after_reserve_no_alloc: {blocks} blocks");
}

fn main() {
    let _profiler = dhat::Profiler::builder()
        .testing()
        .file_name(concat!(
            env!("CARGO_TARGET_TMPDIR"),
            "/dhat-heap-no_alloc.json"
        ))
        .build();
    canary_counts_one_allocation();
    load_model_no_alloc();
    solve_loop_no_alloc();
    first_add_rows_after_reserve_no_alloc();
}
