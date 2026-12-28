//! Criterion benches of the network-crate phases that a run with a network repeats.
//!
//! All three functions run on the `SYNTHETIC` case of `labdessem_core::test_support::synthetic`, in
//! the criterion group `network`:
//!
//! - `ptdf`: `DcNetworkModel::from_system`, the reduced incidence and susceptance, the inversion
//!   and the product with the sparse left-hand side. A run does it once.
//! - `line_flows`: `compute_line_flows`, the flows of every branch in every period. It includes
//!   the copies of the branch and bus names into the `String` fields of each `LineFlowResult`, and
//!   the `FlowBuffers` it builds on each call.
//! - `flow_violations`: `detect_flow_violations`, with the `FlowBuffers` and the output `Vec`
//!   created once outside the timed routine, as the production path reuses them.
//!
//! The injection columns and the primal are synthetic: four contiguous families in the order
//! thermal, hydro, renewable, pumping, and `primal[c] = 1.0 + (c * 37 % 101) * 0.5`. It is not the
//! solution of a stage, and the number of violations that `flow_violations` records depends on it.
//! The bench reports times and asserts none.

// Setup failures abort the measurement binary with their message, which is the report.
#![allow(clippy::expect_used)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use labdessem_core::test_support::synthetic::{SYNTHETIC, synthetic_system};
use labdessem_network::{
    DcNetworkModel, FlowBuffers, InjectionColumns, compute_line_flows, detect_flow_violations,
};

fn network_phases(c: &mut Criterion) {
    let system = synthetic_system(SYNTHETIC.seed, &SYNTHETIC.dims);
    let dc_network =
        DcNetworkModel::from_system(&system).expect("the synthetic system has a DC network");

    let periods = system.horizon.periods;
    let thermal_units: usize = system
        .thermal_plants
        .iter()
        .map(|plant| plant.units.len())
        .sum();
    let hydro_units: usize = system
        .hydro_plants
        .iter()
        .flat_map(|plant| &plant.groups)
        .map(|group| group.units.len())
        .sum();
    let renewable_plants = system.renewable_plants.len();
    let pumping_plants = system.pumping_plants.len();
    let columns = InjectionColumns {
        thermal_generation: 0,
        hydro_generation: thermal_units * periods,
        renewable_generation: (thermal_units + hydro_units) * periods,
        pumping: (thermal_units + hydro_units + renewable_plants) * periods,
    };
    let total = (thermal_units + hydro_units + renewable_plants + pumping_plants) * periods;
    let primal: Vec<f64> = (0..total)
        .map(|column| 1.0 + (column * 37 % 101) as f64 * 0.5)
        .collect();

    let mut group = c.benchmark_group("network");

    group.bench_function("ptdf", |b| {
        b.iter(|| {
            DcNetworkModel::from_system(black_box(&system)).expect("the synthetic system converts")
        });
    });

    group.bench_function("line_flows", |b| {
        b.iter(|| {
            compute_line_flows(
                black_box(&system),
                black_box(&dc_network),
                black_box(&primal),
                columns,
            )
        });
    });

    let mut buffers = FlowBuffers::new(&system, &dc_network);
    let mut violations = Vec::new();
    group.bench_function("flow_violations", |b| {
        b.iter(|| {
            detect_flow_violations(
                black_box(&system),
                black_box(&dc_network),
                black_box(&primal),
                columns,
                &mut buffers,
                &mut violations,
            );
        });
    });

    group.finish();
}

criterion_group!(benches, network_phases);
criterion_main!(benches);
