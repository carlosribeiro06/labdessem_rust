//! Allocation pin for the flow and load-shift kernels (ADR-007, `testing.md` section 3).
//!
//! After one warm-up call per case, `detect_flow_violations` allocates only the name of each
//! violation it records, and `constant_load_shift` does not allocate. A `clone`, a `collect` or a
//! fresh `Vec` inside either kernel makes this binary exit non-zero with the block count.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::hint::black_box;

use labdessem_core::{
    ColumnOffsets,
    system::System,
    test_support::synthetic::{SyntheticDims, synthetic_system},
};
use labdessem_network::{
    DcNetworkModel, FlowBuffers, FlowViolation, constant_load_shift, detect_flow_violations,
};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// A limit no flow reaches, and a limit every non-zero flow exceeds.
const LIMIT_NEVER_REACHED_MW: f64 = 1e12;
const LIMIT_ALWAYS_EXCEEDED_MW: f64 = 0.0;

struct Fixture {
    within_limits: System,
    over_limits: System,
    dc_network: DcNetworkModel,
    col_offsets: ColumnOffsets,
    primal: Vec<f64>,
    buffers: FlowBuffers,
    out: Vec<FlowViolation>,
}

impl Fixture {
    fn detect(&mut self, over_limits: bool) {
        let system = if over_limits {
            &self.over_limits
        } else {
            &self.within_limits
        };
        detect_flow_violations(
            system,
            &self.dc_network,
            &self.primal,
            &self.col_offsets,
            &mut self.buffers,
            &mut self.out,
        );
    }
}

/// Builds the case and warms up `buffers` and `out` with one call of each kind, so that the
/// measured calls find them at capacity.
fn fixture() -> Fixture {
    let dims = SyntheticDims {
        buses: 30,
        branches: 45,
        thermals: 8,
        hydros: 4,
        submarkets: 2,
        periods: 24,
        line_capacity_factor: 4.0,
    };
    let system = synthetic_system(1, &dims);
    let dc_network =
        DcNetworkModel::from_system(&system).expect("synthetic system has a DC network");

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
    let col_offsets = ColumnOffsets {
        thermal_generation: 0,
        hydro_generation: thermal_units * periods,
        renewable_generation: (thermal_units + hydro_units) * periods,
        pumping: (thermal_units + hydro_units + renewable_plants) * periods,
        ..ColumnOffsets::default()
    };
    let columns = (thermal_units + hydro_units + renewable_plants + pumping_plants) * periods;
    let primal = (0..columns)
        .map(|column| 1.0 + (column * 37 % 101) as f64 * 0.5)
        .collect();

    let with_limit = |limit_mw: f64| {
        let mut clone = system.clone();
        for branch in &mut clone.branches {
            branch.thermal_limit_mw = limit_mw;
        }
        clone
    };
    let mut fixture = Fixture {
        within_limits: with_limit(LIMIT_NEVER_REACHED_MW),
        over_limits: with_limit(LIMIT_ALWAYS_EXCEEDED_MW),
        buffers: FlowBuffers::new(&system, &dc_network),
        out: Vec::new(),
        dc_network,
        col_offsets,
        primal,
    };
    fixture.detect(true);
    fixture.detect(false);
    fixture
}

fn blocks_during(f: impl FnOnce()) -> u64 {
    let before = dhat::HeapStats::get().total_blocks;
    f();
    dhat::HeapStats::get().total_blocks - before
}

fn canary_counts_one_allocation() {
    let blocks = blocks_during(|| {
        black_box(Vec::<u64>::with_capacity(4));
    });
    dhat::assert_eq!(blocks, 1, "the counting allocator saw {blocks} blocks");
    println!("canary_counts_one_allocation: {blocks} block");
}

fn line_flow_no_alloc(fixture: &mut Fixture) {
    let blocks = blocks_during(|| fixture.detect(false));
    dhat::assert_eq!(
        blocks,
        0,
        "detect_flow_violations allocated {blocks} blocks without a violation"
    );
    dhat::assert!(
        fixture.out.is_empty(),
        "the within-limits case recorded {} violations",
        fixture.out.len()
    );
    let flows = fixture.within_limits.horizon.periods * fixture.within_limits.branches.len();
    println!("line_flow_no_alloc: {blocks} blocks over {flows} flows");
}

fn flow_violation_no_alloc(fixture: &mut Fixture) {
    let blocks = blocks_during(|| fixture.detect(true));
    let violations = u64::try_from(fixture.out.len()).expect("violation count fits u64");
    dhat::assert!(violations > 0, "the over-limits case recorded no violation");
    dhat::assert_eq!(
        blocks,
        violations,
        "detect_flow_violations allocated {blocks} blocks for {violations} violations"
    );
    println!("flow_violation_no_alloc: {blocks} blocks for {violations} violations");
}

fn constant_load_shift_no_alloc(fixture: &Fixture) {
    let system = &fixture.within_limits;
    let mut calls = 0_u64;
    let mut sum = 0.0;
    let blocks = blocks_during(|| {
        for branch_idx in 0..system.branches.len() {
            for period in 0..system.horizon.periods {
                sum += constant_load_shift(system, &fixture.dc_network, branch_idx, period);
                calls += 1;
            }
        }
        black_box(sum);
    });
    dhat::assert!(calls > 0, "constant_load_shift was never called");
    dhat::assert_eq!(
        blocks,
        0,
        "constant_load_shift allocated {blocks} blocks over {calls} calls"
    );
    println!("constant_load_shift_no_alloc: {blocks} blocks over {calls} calls");
}

fn main() {
    let _profiler = dhat::Profiler::builder()
        .testing()
        .file_name(concat!(
            env!("CARGO_TARGET_TMPDIR"),
            "/dhat-heap-network-no_alloc.json"
        ))
        .build();
    let mut fixture = fixture();
    canary_counts_one_allocation();
    line_flow_no_alloc(&mut fixture);
    flow_violation_no_alloc(&mut fixture);
    constant_load_shift_no_alloc(&fixture);
}
