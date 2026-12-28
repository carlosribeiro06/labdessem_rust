# Dense network: memory and build time by size

This document records what the dense network structures cost in memory and in build time as the network grows, and the size at which a sparse form is worth designing. It measures and reads; it changes no result and no golden file.

## Dense structures

`DcNetworkModel::from_system` (`crates/labdessem-network/src/topology/model.rs`) calls `compute_ptdf` (`topology/ptdf.rs`) once per run with a network, when the system has non-reference buses and branches. `compute_ptdf` builds five dense `f64` matrices. With `n` the buses without the angle reference, `L` the branches and 8 bytes per `f64`, they are the five dense terms of `Sizing::resident_terms` (`crates/labdessem-simulation/src/stages/sizing.rs`):

| Term | Shape | Bytes |
| --- | --- | --- |
| `PTDF` | `L × n` | `8·L·n` |
| `susceptance B` | `n × n` | `8·n²` |
| `B inverse` | `n × n` | `8·n²` |
| `inversion workspace` | `n × 2n`, the augmented matrix of the inversion | `16·n²` |
| `scaled incidence` | `L × n` | `8·L·n` |

Together they take `16·L·n + 32·n²` bytes. The augmented matrix is `[B | I]`, and the inversion is one elimination over it (`invert_matrix`, `crates/labdessem-network/src/linalg/invert.rs`), which costs `O(n³)`.

The estimate adds all five to the other terms, though only `PTDF` stays resident after the build and the other four are dropped before the solves. The dense share below is therefore the share of the estimate, an upper bound of the share of the resident memory.

## Method

- case: `synthetic_system` (`labdessem_core::test_support::synthetic`) with the dimensions of `SYNTHETIC` (seed 2026, 60 thermals, 20 hydros, 4 submarkets, 24 periods, factor 4.0), the buses varying and the branches `buses * 5 / 3`, the ratio of `SYNTHETIC` (150 buses, 250 branches);
- memory: `Sizing::from_system(&system, true, true).resident_terms()`, the estimate of a run with the network on and maximum swallowing on. The columns of memory are deterministic;
- time: `DcNetworkModel::from_system`, the best of 5 executions up to 600 buses and one execution above. The cases of 4800 and 7000 buses are not timed: at the growth measured, each would take minutes and would not change the decision;
- the sweep is the test below, `dense_network_sweep`. It is not part of the repository: save it as `crates/labdessem-simulation/tests/dense_network_sweep.rs`, run the command, and delete the file. Cargo discovers any file in `tests/` as an integration test, so a file left behind joins the test suite.

```rust
//! The sweep of docs/perf/dense-network.md. Not part of the repository: save it, run it, delete it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Instant;

use labdessem_core::test_support::synthetic::{SYNTHETIC, SyntheticDims, synthetic_system};
use labdessem_network::DcNetworkModel;
use labdessem_simulation::Sizing;

const DENSE: [&str; 5] = [
    "PTDF",
    "susceptance B",
    "B inverse",
    "inversion workspace",
    "scaled incidence",
];

#[test]
#[ignore = "scratch measurement"]
fn dense_network_sweep() {
    for buses in [150_usize, 300, 600, 1200, 2400, 4800, 7000] {
        let dims = SyntheticDims {
            buses,
            branches: buses * 5 / 3,
            ..SYNTHETIC.dims
        };
        let system = synthetic_system(SYNTHETIC.seed, &dims);
        let terms = Sizing::from_system(&system, true, true)
            .expect("sizing")
            .resident_terms();
        let mib = |bytes: u64| bytes as f64 / 1_048_576.0;
        let total: u64 = terms.iter().map(|&(_, bytes)| bytes).sum();
        let dense: u64 = terms
            .iter()
            .filter(|(name, _)| DENSE.contains(name))
            .map(|&(_, bytes)| bytes)
            .sum();
        let mut line = format!(
            "sweep buses={buses} branches={} estimate_mib={:.1} dense_mib={:.1} dense_share={:.4}",
            dims.branches,
            mib(total),
            mib(dense),
            dense as f64 / total as f64
        );
        if buses <= 2400 {
            let repetitions = if buses <= 600 { 5 } else { 1 };
            let best = (0..repetitions)
                .map(|_| {
                    let started = Instant::now();
                    std::hint::black_box(DcNetworkModel::from_system(&system).expect("connected"));
                    started.elapsed().as_secs_f64()
                })
                .fold(f64::MAX, f64::min);
            line.push_str(&format!(" ptdf_min_s={best:.6}"));
        }
        println!("{line}");
    }
}
```

```bash
cargo test --profile profiling -p labdessem-simulation --test dense_network_sweep -- --ignored --nocapture
```

- commit: `cd93944` (`git rev-parse --short HEAD`), the last commit before the one that adds this document. The tree was clean except for the temporary sweep file;
- machine: the reference machine of `## Environment` in `docs/perf/e4-results.md` (Intel(R) Core(TM) Ultra 7 265U, 14 CPUs, 15.35 GiB, 6.18.58.1-microsoft-standard-WSL2, glibc 2.39, cc 13.3.0), with `rustc 1.100.0` and `cargo 1.100.0`, profile `profiling`;
- date and load: 2026-12-17 (UTC-3), one process at a time, no other build or run active; the load average was 1.42 before the run and 1.32 after it.

## Results

| Buses | Branches | Estimate (MiB) | Dense (MiB) | Dense share | PTDF build (s) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 150 | 250 | 187.7 | 1.2 | 0.7 % | 0.000763 |
| 300 | 500 | 354.0 | 5.0 | 1.4 % | 0.00527 |
| 600 | 1000 | 694.2 | 20.1 | 2.9 % | 0.0561 |
| 1200 | 2000 | 1404.8 | 80.5 | 5.7 % | 1.12 |
| 2400 | 4000 | 2946.8 | 322.1 | 10.9 % | 10.2 |
| 4800 | 8000 | 6514.3 | 1288.6 | 19.8 % | not timed |
| 7000 | 11666 | 10350.2 | 2740.8 | 26.5 % | not timed |

The build time grows with the cube of the buses: each doubling from 150 to 2400 buses multiplied it by 7 to 20 (cubic growth gives 8), and the largest step, from 600 to 1200 buses, is probably a cache effect, which this document did not measure. The times come from one execution of the sweep, and executions on the same machine differed by up to about 50 % in the smaller sizes, so read them for their growth and not as exact values.

The dense terms depend only on the buses and the branches, so more plants or more periods lower the dense share for the same network.

## Decision

The dense network stays.

- The largest example case has `24 buses` (`examples/24Barras`).
- Up to `1200 buses`, the dense part is below 6 % of the estimate and the PTDF takes about 1 s, once per run.
- Above `1200 buses` the build passes 1 s and grows with the cube of the buses, and at 2400 buses the dense share passes 10 %. At 7000 buses, the largest size measured, it is still under a third of the estimate.
- A sparse form (sparse factorization, or the PTDF computed on demand) is a design of its own, to start when a case with a network above `1200 buses` is going to be run.
