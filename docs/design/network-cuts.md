# Network Cuts

This document describes the DC network flow model and cut generation in labdessem.

## Overview

When `rede = 1` in `study_config.json`, labdessem computes DC power flows and adds linear constraints to enforce transmission line limits. The network model uses the Power Transfer Distribution Factor (PTDF) matrix to express line flows as linear functions of bus injections.

## DC Power Flow Model

### Assumptions

The DC power flow model makes standard assumptions:

1. Voltage magnitudes are 1.0 p.u. at all buses
2. Phase angle differences are small (sin(θ) ≈ θ)
3. Line resistances are negligible (R << X)
4. No reactive power flow

### PTDF Matrix

The PTDF matrix relates line flows to bus injections:

```
flow[line] = Σ(PTDF[line, bus] × injection[bus])
```

Where `injection[bus] = generation[bus] - demand[bus]`.

The PTDF is computed from:

```
PTDF = diag(1/X) × A × B⁻¹
```

Where:
- `X` = vector of line reactances
- `A` = branch-bus incidence matrix
- `B` = susceptance matrix (with slack bus row/column removed)

## Flow Constraint Generation

### Constraint Form

For each (line, period) pair, two constraints enforce the line limit:

```
-limit ≤ Σ(PTDF[line, bus] × (generation - demand)[bus]) ≤ limit
```

This is implemented as two inequality constraints:
- Upper bound: `Σ(...) ≤ limit`
- Lower bound: `-Σ(...) ≤ limit` (equivalently: `Σ(...) ≥ -limit`)

### Iterative Addition

In mode 1 (iterative), constraints are added incrementally:

1. Solve LP without network constraints
2. Compute flows using PTDF × injections
3. Identify lines where |flow| > limit (violations)
4. Add constraints only for violated (line, period) pairs
5. Re-solve and repeat until no violations

This iterative approach is more efficient than adding all constraints upfront, especially for large networks with few binding lines.

### Single-Shot Addition

In mode 2 (single MILP) with network enabled, all line constraints are added initially to ensure the MILP solution respects all limits.

## Network Slack Variables

When a flow violation cannot be eliminated (e.g., insufficient generation capacity), the model introduces slack variables with a high penalty cost:

```
flow + slack_plus - slack_minus ≤ limit
objective += penalty × (slack_plus + slack_minus)
```

The penalty cost is set high (1,000,000 R$/MW) to ensure slacks are only used when necessary, making the solution infeasible-indicating rather than silently violating limits.

## Implementation Details

### DcNetworkModel

`DcNetworkModel::from_system` computes the PTDF matrix once per study, with one row per branch and one column per bus other than the reference bus. `ptdf_row_for_branch` gives a row and `position_of_bus` gives the column of a bus. The limits stay in `System::branches`.

### Flow Terms

`build_flow_cut_terms` builds the terms of a cut:

```rust
pub fn build_flow_cut_terms<K: Clone>(
    dc_network: &DcNetworkModel,
    branch_idx: usize,
    input: &FlowCutInput<K>,
    out: &mut Vec<NetworkTerm<K>>,
)
```

It goes over the thermal, hydro, renewable and pumping entries of `input` and multiplies each by the PTDF entry of its bus; pumping enters with the opposite sign and scaled by its specific consumption over the flow conversion. `add_flow_cuts` of `labdessem-simulation` calls it once per (line, period) pair and adds the upper and the lower row to the model. The demand goes to the right-hand side through `constant_load_shift`.

## Key Files

- [`crates/labdessem-network/src/topology/model.rs`](../../crates/labdessem-network/src/topology/model.rs) - `DcNetworkModel`
- [`crates/labdessem-network/src/topology/ptdf.rs`](../../crates/labdessem-network/src/topology/ptdf.rs) - PTDF matrix computation
- [`crates/labdessem-network/src/flow/`](../../crates/labdessem-network/src/flow/) - Flow computation, violation detection and the demand shift
- [`crates/labdessem-network/src/constraints/flow_cut.rs`](../../crates/labdessem-network/src/constraints/flow_cut.rs) - Terms of a flow cut
- [`crates/labdessem-simulation/src/stages/helpers.rs`](../../crates/labdessem-simulation/src/stages/helpers.rs) - `add_flow_cuts`, which adds the rows to the model
- [`crates/labdessem-io/src/readers/network.rs`](../../crates/labdessem-io/src/readers/network.rs) - Network data readers

## References

The DC power flow linearization is a standard technique in power system operations. See:
- Wood, Wollenberg, Sheblé - "Power Generation, Operation and Control" (Chapter 3)
