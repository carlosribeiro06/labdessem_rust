# DEBT register

Tracked technical debt for this repository. Each entry is cited in source by a greppable
`// DEBT(DEBT-<nnn>): ...` breadcrumb; `grep -rn 'DEBT-<nnn>' crates/` lists every site.

**Ids.** Zero-padded: `DEBT-001`, `DEBT-002`, ... Allocate the next id as `max+1` over this file.
An id is unique within this register and is never reused: a breadcrumb cites it permanently.

**Lifecycle.** An entry's state is the section it sits in (`## Open` or `## Paid`); there is no
`status:` field. Paying an entry moves it verbatim from `## Open` to `## Paid` with its `paid:` line
appended. An entry is never deleted and never renumbered.

## Entry Format

```
### DEBT-<nnn>
what:      one-line description of the shortcut/smell and where (file:symbol)
why-now:   the deliberate-prudent reason it was taken (or "inadvertent — found")
quadrant:  deliberate|inadvertent x prudent|reckless
interest:  what it slows / risks, and whether it compounds
payoff:    the concrete remediation
trigger:   the event that forces payoff
owner:     who closes this entry
blast:     files & consumers affected; tests that must pass
origin:    the plan and ticket that minted this entry
paid:      the ticket that paid it off (written only on retirement)
```

## Open

No open debt.

## Paid

### DEBT-001
what:      `#[allow(clippy::expect_used)]` on the `validate().expect(..)` calls in crates/labdessem-solver/src/backends/highs.rs: `HighsSolver::load_model` (LpTemplate) and `HighsSolver::add_rows` (RowBatch); 2 sites
why-now:   the only clean fix turns the panic into a `Result` from `SolverInterface::load_model` / `add_rows`, a public-signature and error-path change that the clippy-baseline ticket must not make; the panic on a structurally invalid template/batch (a caller bug) is kept bit-for-bit
quadrant:  deliberate x prudent
interest:  low and non-compounding: the panic path already exists and is unchanged; the suppression hides two `expect` calls on solver-facing input from the workspace `expect_used` lint, and `solver-contract.md` §6 asks for typed errors on this boundary
payoff:    remove both `#[allow]` attributes and their breadcrumbs when `load_model` / `add_rows` return a typed `Result` (E6 typed-error work: patches / threads / solver status as `Result`, tickets 069-071 of plan eficiencia-memoria-robustez); E6 absorbs these sites
trigger:   E6 tickets 069-071 land (or any change that alters the `SolverInterface` signatures)
owner:     solver maintainer (hpc-rust-developer, E6 owner)
blast:     crates/labdessem-solver/src/backends/highs.rs and every `SolverInterface` caller (labdessem-simulation, labdessem-cli, labdessem-uc via the trait); tests: `cargo test -p labdessem-solver`, `cargo clippy -p labdessem-solver --no-deps --all-targets --all-features -- -D warnings`
origin:    plan eficiencia-memoria-robustez, ticket-000e-zerar-clippy-do-solver
paid:      plan eficiencia-memoria-robustez: ticket-023 (`load_model` returns `Result`, site gone) and ticket-026 (`add_rows` returns `Result`, last site gone; `grep -rn DEBT-001 crates/` is empty)

### DEBT-002
what:      `#[allow(clippy::cast_possible_wrap)]` on the `usize as i32` casts for HiGHS CSC indices: crates/labdessem-solver/src/conversion.rs `model_to_lp_template` (`col_starts[..] = ..len() as i32` x2, `row_indices.push(row as i32)` x1; 3 sites); the crates/labdessem-solver/src/backends/highs.rs site (`HighsSolver::add_rows`) left with ticket-051d
why-now:   HiGHS CSC index arrays are `i32` by API contract; replacing the casts with checked conversions adds a new error path (`TryFrom`) in the solver production path, which the clippy-baseline ticket must not introduce; the model is far below 2^31 rows / non-zeros so the cast never wraps in practice
quadrant:  deliberate x prudent
interest:  low and non-compounding: a model above i32::MAX non-zeros would wrap silently instead of failing with a typed error; not reachable at current study sizes, and `memory.md` §3 (estimate before the first solve) is the intended guard
payoff:    replace the casts with checked conversions that surface a typed error (or a size check before the first solve) and remove the `#[allow]` attributes and breadcrumbs, as part of the E6 typed-error work (tickets 069-071 of plan eficiencia-memoria-robustez); E6 absorbs these sites
trigger:   E6 tickets 069-071 land (or a study dimension approaches 2^31 rows / non-zeros)
owner:     solver maintainer (hpc-rust-developer, E6 owner)
blast:     crates/labdessem-solver/src/conversion.rs, crates/labdessem-solver/src/backends/highs.rs; every LpTemplate producer/consumer; tests: `cargo test -p labdessem-solver` (conversion + highs backend + integration), `cargo clippy -p labdessem-solver --no-deps --all-targets --all-features -- -D warnings`
origin:    plan eficiencia-memoria-robustez, ticket-000e-zerar-clippy-do-solver
paid:      plan eficiencia-memoria-robustez: ticket-069a (the three `usize as i32` casts in `model_to_lp_template` are `to_i32(..)?` conversions that return `SolverError::InternalError`; the `add_rows` site was already gone; `grep -rn DEBT-002 crates/` is empty)
