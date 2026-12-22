# Golden results

Bit-for-bit reference of what `labdessem run` computes (ADR-004). A change that alters a result
byte or a result bit fails here, so every speed or memory change of the project is accepted only
when these files still match.

The harness is `crates/labdessem-cli/src/golden_tests.rs`. It captures a variant in-process: it
copies `examples/24Barras` into a temporary directory, applies the variant's edits to the copy,
calls `run_case` (the same composition `labdessem run` executes) and compares the outcome with the
files of `testdata/golden/<variant>/`. `examples/` is only read.

Reference commit: fc74a1c4edcf424befbf6911dc230b3641d14449, the commit of the first capture, which completed the 11
variants. The golden files changed after it; the later changes, by commit:

- e7b8c2b: the `lock=` line of all 11 `bits.golden` files lost `good_lp`; no key changed.
- feaaaec: `v2_laco_de_cortes/bits.golden` was recaptured; the objective of LP #02 and LP #03 of the
  flow-cut loop moved by 4 ulp (the cut loop patches the max swallowing rows and solves from the
  basis HiGHS kept).
- 66dace7: the `csv.golden` of the nine variants without hydro unit commitment (all but `r77_uch1`
  and `g6_erro_engolimento`) were recaptured; only `StatusOn` and `StatusOff` of
  `resultado_hidreletricas.csv` changed, now derived from the generation (DEBT-003), and no
  `bits.golden` changed.

Debug and release builds give identical bits (ticket-016)

## Variants

| Variant | Tier | Case |
| --- | --- | --- |
| `v0_oficial` | slow | `examples/24Barras` without edits |
| `v4b_sem_rede_lp` | fast | network 0, execution option 2, UCT 0, UCH 0, EngMax 0, FCF 0: a plain LP of about one second |
| `v1_congestao_dois_sentidos` | slow | the capacity of the 34 lines set to 200 MW: flow cuts bind in both directions |
| `v2_laco_de_cortes` | slow | execution option 1 and the capacity of the 34 lines set to 200 MW: the flow-cut loop, with LP steps and network infeasibility records |
| `v3_lp_fixed` | slow | execution option 1 and the capacity of line 10 set to 380 MW: network infeasibility records in the LP-FIXED step |
| `v4a_sem_rede_modo1` | slow | network 0, execution option 1: the LP, MILP and LP-CALC-CMO steps without a network |
| `r77_engmax0` | slow | EngMax 0: no max swallowing bounds |
| `r77_fpha_calculada` | slow | FPHA computed, EngMax 0: `resultado_fpha_computed.csv` has data rows |
| `r77_uch1` | slow | UCH 1: hydro unit commitment, with a MILP step |
| `g6_erro_engolimento` | slow | FPHA computed with EngMax on: the run fails with `MaxSwallowingInfeasible`, and the golden stores the error instead of results |
| `g8_familias` | slow | appended rows: one pumping plant (`EEL-G8`), one renewable plant (`EOL-G8`, 30 MW in 48 periods) and two operational limits |

The variants are one table, `VARIANTS`, in `golden_tests.rs`. Each has a test `golden_<id>`, and the
test `golden_directories_match_the_variant_table` fails when the subdirectories of this directory
and the ids of the table differ.

- A fast variant runs in a plain `cargo test`.
- A slow variant is ignored unless the `slow-tests` feature is on:
  `cargo test -p labdessem-cli --features slow-tests golden`.

## Files of a variant (format v2)

`bits.golden` holds the numeric keys. Four header lines come first:

```
# labdessem golden v2
# lock=rustc <channel>, highs <version>, highs-sys <version>
# profile=<debug|release>
# threads=<1|auto>
```

Then one line per key, sorted by key and separated by tabs: `key`, `f64`, the bits as
`0x<16 hex digits>` and the decimal value, or `key`, `text`, the text. A check compares `f64` by
bits, with no tolerance; the decimal column is for reading only. `lock` is compared, so a
different solver or toolchain fails before any key is compared. `profile` and `threads` are
informational.

The keys:

- `step/NN/<label>#II/objective`, `.../rows` and `.../cols`: objective value, constraint count
  and variable count of each iteration step (`NN` is the step position, `II` the iteration);
- `cmo/objective`, and `cmo/primal` and `cmo/dual` as `len=<n> fnv1a64=0x<hex>`, a digest over the
  concatenated `to_le_bytes(to_bits())` of the final LP-CALC-CMO vectors;
- `engmax/used/pPPP/tTTT` and `engmax/recomputed/pPPP/tTTT`: the max swallowing bounds the final
  model used and the ones recomputed from its solution;
- `cmb/bBBB/tTTT`: the CMB of each bus and period;
- `cmo/sSS/tTTT`: the CMO of each submarket and period;
- `flow_cuts/accumulated`: the number of accumulated flow cuts.

The per-step keys are deliberate. `rust.md` advises that a golden digest never cover
intermediate state, but ADR-016 requires every gain of this plan to preserve the iteration path
(objective, rows and columns at each step), so ADR-004 keeps them.

`csv.golden` holds every regular file of the `RESULTADOS` directory, byte for byte, one after the
other as `=== <name> bytes=<N>`, the `N` bytes and a newline. Only file names are stored, never a
path.

- Masked: the `TempoResolucaoSeg` field of every data row of `resultado_processo_iter.csv`
  becomes `X`. It is wall-clock time. The mask list is the single `MASKS` constant. If a masked
  file has no such column in its header, the capture fails with `mask column TempoResolucaoSeg
  missing`.
- Excluded: `execucao_completa.json` and `execucao.partial`, the run markers of the E5 plan
  (ADR-013), which are not part of the result. They are `RUN_COMPLETE_MARKER` and
  `RUN_PARTIAL_MARKER` of `labdessem_io::output`.
- A subdirectory in `RESULTADOS` fails the capture.

## Threads

A capture runs the solver with `threads=1`, which the header records. Setting
`LABDESSEM_GOLDEN_THREADS=auto` runs with the HiGHS automatic thread count instead and writes
`auto` in the header; use it to compare, never to capture. HiGHS fixes its thread pool per OS
thread, and each test runs on its own thread, so a test never mixes two thread counts.

## Recapturing

A golden is recaptured only:

- in a ticket marked `changes_results`, with the operator's approval; or
- after a toolchain or lock change, as `ARCHITECTURE.md` (Result contract) describes.

Either way the change carries a `CHANGELOG.md` entry, and the recapture commit adds itself to the
list of later changes under `Reference commit` above. A speed or memory change is never a reason
to recapture.

```bash
LABDESSEM_BLESS_GOLDEN=1 cargo test -p labdessem-cli --features slow-tests golden
```

Blessing runs three captures of each variant and writes the two files only when the three agree;
otherwise it prints `CLARIFICATION REQUIRED: UNSTABLE golden capture` with the keys and files
that differ, and writes nothing.

While blessing, `golden_directories_match_the_variant_table` checks nothing and prints
`skipped while blessing`: the `golden` filter selects it, and it would run in parallel with the
capture, before the directory of a new variant exists. The check comes from the next run, without
the variable. Review `git diff testdata/golden` before committing.

## Reading a failure

A failure reports both files at once.

- A `bits.golden` failure first names a `lock` difference, which is a result change by itself.
  Otherwise it lists each differing key with the expected and actual bits and the distance in ulps,
  plus keys that are missing from or extra in the capture.
- A `csv.golden` failure lists each differing file with its first differing line, expected and
  actual, counted from the first line of the file (the description preamble included).
- The `fnv1a64` digests of `cmo/primal` and `cmo/dual` say only that the vector changed, not which
  index differed. To find the index, compare the vectors in a local test.
- `coverage: <id>: <reason>` means the variant no longer exercises what it is meant to (for
  example, `v0_oficial` has no CMB records); it fails before any comparison.

## Known limitation of the `lock` line

The channel in `lock` comes from the text of `rust-toolchain.toml`, not from the `rustc` that
compiled the tests, and the versions come from the text of `Cargo.lock`. An override by
`RUSTUP_TOOLCHAIN` or `cargo +<channel>` therefore passes the header without a warning, and the
golden may then fail on bits with a header that does not show the switch. The system glibc libm,
the system C/C++ compiler and the CPU class that the result bits also depend on are not in the
header either; see `ARCHITECTURE.md`, section `## Result contract`, for these assumptions.
