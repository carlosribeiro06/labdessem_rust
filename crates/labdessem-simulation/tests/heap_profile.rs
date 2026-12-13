//! Heap profile of one case under dhat (ADR-006, R9).
//!
//! A measurement binary, not a gate: it runs one case per process and prints the heap peak and the
//! allocation counts. It does nothing without the `slow-tests` feature, so `cargo test --workspace`
//! does not run it. Arguments it does not know, such as the filters `cargo test` forwards, are ignored.
//!
//! ```bash
//! cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile -- synthetic
//! /usr/bin/time -v cargo test --profile profiling -p labdessem-simulation --features slow-tests --test heap_profile -- synthetic --no-dhat
//! ```
//!
//! With `--no-dhat` the `dhat::Alloc` stays installed but no `Profiler` runs: allocations go straight
//! to the system allocator, with one check per call. The RSS that `/usr/bin/time -v` reports then
//! belongs to the test binary and the `cargo` process around it. To measure only the binary, run the
//! executable `target/profiling/build/labdessem-simulation/<hash>/out/heap_profile-<hash>` directly.
//!
//! `wall_s` covers reading or generating the case plus the simulation. The dhat profile is written to
//! `target/tmp/dhat-heap-<case>.json`, which the DHAT viewer opens.

// Rationale: measurement binary
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroU32;
use std::time::Instant;

use labdessem_core::system::System;
use labdessem_core::test_support::synthetic::{SyntheticDims, synthetic_system};
use labdessem_io::{read_study_config, read_study_from_path};
use labdessem_simulation::{
    ExecutionOption, IterativeSimulationResult, run_simulation_with_max_swallowing,
};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const CASE_24BARRAS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/24Barras");

/// Synthetic case of the E0 report (ticket-022) and of the E1..E4 before/after tables.
const E0_REPORT_SEED: u64 = 2026;
const E0_REPORT_DIMS: SyntheticDims = SyntheticDims {
    buses: 150,
    branches: 250,
    thermals: 60,
    hydros: 20,
    submarkets: 4,
    periods: 24,
    line_capacity_factor: 4.0,
};

fn run_case(case: &str) -> IterativeSimulationResult {
    let threads = NonZeroU32::new(1);
    let failed = format!("heap_profile: {case} failed");
    if case == "24barras" {
        let config = read_study_config(format!("{CASE_24BARRAS}/study_config.json")).expect(&failed);
        let system = read_study_from_path(CASE_24BARRAS).expect(&failed);
        run_simulation_with_max_swallowing(
            &system,
            config.rede != 0,
            ExecutionOption::from_config_value(config.opcao_execucao).expect(&failed),
            config.max_swallowing != 0,
            threads,
        )
    } else {
        let dims = &E0_REPORT_DIMS;
        println!(
            "heap_profile case=synthetic seed={E0_REPORT_SEED} dims=buses:{},branches:{},thermals:{},hydros:{},submarkets:{},periods:{},factor:{:?}",
            dims.buses,
            dims.branches,
            dims.thermals,
            dims.hydros,
            dims.submarkets,
            dims.periods,
            dims.line_capacity_factor
        );
        let system: System = synthetic_system(E0_REPORT_SEED, dims);
        run_simulation_with_max_swallowing(
            &system,
            true,
            ExecutionOption::Iterative,
            false,
            threads,
        )
    }
    .expect(&failed)
}

fn main() {
    if !cfg!(feature = "slow-tests") {
        println!("heap_profile: skipped (run with --features slow-tests)");
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(case) = args
        .iter()
        .map(String::as_str)
        .find(|arg| matches!(*arg, "24barras" | "synthetic"))
    else {
        println!("heap_profile: no case selected (24barras|synthetic)");
        return;
    };
    let no_dhat = args.iter().any(|arg| arg == "--no-dhat");

    let profiler = (!no_dhat).then(|| {
        dhat::Profiler::builder()
            .file_name(format!(
                "{}/dhat-heap-{case}.json",
                env!("CARGO_TARGET_TMPDIR")
            ))
            .build()
    });
    let started = Instant::now();
    if case == "24barras" {
        println!("heap_profile case=24barras");
    }
    let result = run_case(case);
    let wall_s = started.elapsed().as_secs_f64();
    let stats = profiler.is_some().then(dhat::HeapStats::get);

    for step in &result.steps {
        let phases = &step.phase_times;
        println!(
            "heap_profile step={}#{:02} rows={} cols={} status={} solve_s={:.3} build_s={:.6} template_s={:.6} solver_s={:.6} extract_s={:.6} total_s={:.6} relaxed={}",
            step.stage.label(),
            step.iteration,
            step.constraint_count,
            step.variable_count,
            step.solution_status,
            step.solve_time.as_secs_f64(),
            phases.model_build.as_secs_f64(),
            phases.template.as_secs_f64(),
            phases.solver.as_secs_f64(),
            phases.extraction.as_secs_f64(),
            phases.stage_total.as_secs_f64(),
            phases.relaxed_resolves
        );
    }
    println!(
        "heap_profile cuts={} network_slack={} limit_slack={} wall_s={wall_s:.3}",
        result.accumulated_flow_cuts,
        result.network_infeasibilities.len(),
        result.operational_limit_infeasibilities.len()
    );
    if let Some(stats) = stats {
        println!(
            "heap_profile max_bytes={} max_blocks={} total_bytes={} total_blocks={}",
            stats.max_bytes, stats.max_blocks, stats.total_bytes, stats.total_blocks
        );
    }
    drop(profiler);
}
