//! Criterion bench of one full simulation run of the `SYNTHETIC` case of
//! `labdessem_core::test_support::synthetic`.
//!
//! The function `run_synthetic`, in the criterion group `simulation`, measures
//! `run_simulation_with_max_swallowing` with the arguments `heap_profile` uses for the synthetic
//! cases: network enabled, `ExecutionOption::Iterative`, max swallowing off and one thread. It
//! times the whole run. The `stages` module is private, so no stage can be called alone; the time
//! of each phase inside a run is in the `step=` lines of `heap_profile`.
//!
//! The progress lines of each run (`Resolvendo LP #..`, `LP #.. concluido | ..`) and the memory
//! estimate line appear mixed with the criterion output. They do not change the measurement.
//!
//! `HiGHS` fixes its thread pool at the first solve of each OS thread, and a later solve with
//! another thread count on the same thread returns `SolverError::ThreadCountConflict`. Every call
//! here passes one thread, as `heap_profile` does. A bench added to this binary with another thread
//! count must run on its own OS thread.
//!
//! The bench reports times and asserts none.

// Setup failures abort the measurement binary with their message, which is the report.
#![allow(clippy::expect_used)]

use std::hint::black_box;
use std::num::NonZeroU32;
use std::time::Duration;

use criterion::{Criterion, SamplingMode, criterion_group, criterion_main};
use labdessem_core::test_support::synthetic::{SYNTHETIC, synthetic_system};
use labdessem_simulation::{ExecutionOption, run_simulation_with_max_swallowing};

fn simulation_run(c: &mut Criterion) {
    let system = synthetic_system(SYNTHETIC.seed, &SYNTHETIC.dims);

    let mut group = c.benchmark_group("simulation");
    group.sample_size(10);
    group.sampling_mode(SamplingMode::Flat);
    group.measurement_time(Duration::from_secs(10));

    group.bench_function("run_synthetic", |b| {
        b.iter(|| {
            run_simulation_with_max_swallowing(
                black_box(&system),
                true,
                ExecutionOption::Iterative,
                false,
                NonZeroU32::new(1),
            )
            .expect("the synthetic run completes");
        });
    });

    group.finish();
}

criterion_group!(benches, simulation_run);
criterion_main!(benches);
