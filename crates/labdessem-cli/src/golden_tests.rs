//! In-process golden harness (ADR-004): each variant edits a derived copy of `examples/24Barras`,
//! runs `run_case` (the composition `labdessem run` executes) and compares the numeric keys and the
//! `RESULTADOS` CSV files with `testdata/golden/<variant>/`. See `testdata/golden/README.md`.

#![allow(clippy::expect_used, clippy::panic)]

use std::{collections::BTreeSet, env, error::Error, fs, io, num::NonZeroU32, path::Path};

use labdessem_core::test_support::{
    derived_case::DerivedCase,
    golden::{
        CsvBundle, GoldenCapture, GoldenHeader, GoldenRecord, bless_requested,
        check_or_bless_capture, fnv1a64, golden_path,
    },
};

use crate::run::{RunOutcome, run_case};

const REPO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
const THREADS_ENV: &str = "LABDESSEM_GOLDEN_THREADS";
const RUN_MARKERS: &[&str] = &["execucao_completa.json", "execucao.partial"];
const MASKS: &[(&str, &str)] = &[("resultado_processo_iter.csv", "TempoResolucaoSeg")];

enum Tier {
    Fast,
    Slow,
}

struct VariantSpec {
    id: &'static str,
    edits: fn(&DerivedCase) -> io::Result<()>,
    tier: Tier,
    coverage: fn(&RunOutcome) -> Result<(), String>,
}

const VARIANTS: &[VariantSpec] = &[
    VariantSpec {
        id: "v0_oficial",
        edits: |_| Ok(()),
        tier: Tier::Slow,
        coverage: cover_v0_oficial,
    },
    VariantSpec {
        id: "v4b_sem_rede_lp",
        edits: edit_v4b_sem_rede_lp,
        tier: Tier::Fast,
        coverage: cover_v4b_sem_rede_lp,
    },
];

fn edit_v4b_sem_rede_lp(case: &DerivedCase) -> io::Result<()> {
    for (key, value) in [
        ("opcao_execucao", "2"),
        ("rede", "0"),
        ("UCT", "0"),
        ("UCH", "0"),
        ("EngMax", "0"),
        ("FCF", "0"),
    ] {
        case.set_config(key, value)?;
    }
    Ok(())
}

fn cover_v0_oficial(outcome: &RunOutcome) -> Result<(), String> {
    if outcome.result.cmb_records.is_empty() {
        return Err("cmb_records is empty".to_owned());
    }
    if outcome.result.max_swallowing.is_none() {
        return Err("max_swallowing is None".to_owned());
    }
    Ok(())
}

fn cover_v4b_sem_rede_lp(outcome: &RunOutcome) -> Result<(), String> {
    if !outcome.result.cmb_records.is_empty() {
        return Err("cmb_records is not empty".to_owned());
    }
    if outcome.result.flow_cut_mapping.is_some() {
        return Err("flow_cut_mapping is Some".to_owned());
    }
    if outcome.result.max_swallowing.is_some() {
        return Err("max_swallowing is Some".to_owned());
    }
    Ok(())
}

fn threads() -> Option<NonZeroU32> {
    if env::var(THREADS_ENV).is_ok_and(|value| value == "auto") {
        None
    } else {
        NonZeroU32::new(1)
    }
}

fn read_repo_file(name: &str) -> String {
    let path = Path::new(REPO_ROOT).join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn toolchain_channel(text: &str) -> Result<&str, String> {
    text.lines()
        .find_map(|line| line.strip_prefix("channel = \"")?.strip_suffix('"'))
        .ok_or_else(|| "no `channel = \"...\"` line".to_owned())
}

fn locked_version(lock: &str, package: &str) -> Result<String, String> {
    let name_line = format!("name = \"{package}\"");
    let lines: Vec<&str> = lock.lines().collect();
    let versions: BTreeSet<&str> = lines
        .windows(2)
        .filter(|pair| pair[0] == name_line)
        .filter_map(|pair| pair[1].strip_prefix("version = \"")?.strip_suffix('"'))
        .collect();
    let mut found = versions.into_iter();
    match (found.next(), found.next()) {
        (Some(version), None) => Ok(version.to_owned()),
        (None, _) => Err(format!("package {package} not found")),
        (Some(first), Some(second)) => Err(format!(
            "package {package} has several versions ({first}, {second}, ...)"
        )),
    }
}

fn lock_line() -> String {
    let toolchain = read_repo_file("rust-toolchain.toml");
    let lock = read_repo_file("Cargo.lock");
    let channel = toolchain_channel(&toolchain).unwrap_or_else(|reason| {
        panic!("{REPO_ROOT}rust-toolchain.toml: {reason}");
    });
    let version = |package| {
        locked_version(&lock, package).unwrap_or_else(|reason| {
            panic!("{REPO_ROOT}Cargo.lock: {reason}");
        })
    };
    format!(
        "rustc {channel}, good_lp {}, highs {}, highs-sys {}",
        version("good_lp"),
        version("highs"),
        version("highs-sys")
    )
}

fn header() -> GoldenHeader {
    GoldenHeader {
        lock: lock_line(),
        threads: threads().map_or_else(|| "auto".to_owned(), |count| count.to_string()),
    }
}

fn mask_column(csv: &str, column: &str) -> Result<String, String> {
    let mut out = String::with_capacity(csv.len());
    let mut index = None;
    for line in csv.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let terminator = &line[body.len()..];
        match index {
            None => {
                index = body.split(';').position(|field| field == column);
                out.push_str(line);
            }
            Some(position) => {
                let masked: Vec<&str> = body
                    .split(';')
                    .enumerate()
                    .map(|(i, field)| if i == position { "X" } else { field })
                    .collect();
                out.push_str(&masked.join(";"));
                out.push_str(terminator);
            }
        }
    }
    index
        .map(|_| out)
        .ok_or_else(|| format!("mask column {column} missing"))
}

fn masked(name: &str, bytes: Vec<u8>) -> Vec<u8> {
    let Some((_, column)) = MASKS.iter().find(|(file, _)| *file == name) else {
        return bytes;
    };
    let text = String::from_utf8(bytes).unwrap_or_else(|_| panic!("{name}: not UTF-8"));
    mask_column(&text, column)
        .unwrap_or_else(|reason| panic!("{name}: {reason}"))
        .into_bytes()
}

fn csv_bundle(output_dir: &Path) -> CsvBundle {
    let mut bundle = CsvBundle::new();
    let entries = fs::read_dir(output_dir)
        .unwrap_or_else(|error| panic!("{}: {error}", output_dir.display()));
    for entry in entries {
        let entry = entry.expect("directory entry of RESULTADOS");
        let name = entry
            .file_name()
            .into_string()
            .expect("UTF-8 file name in RESULTADOS");
        assert!(
            entry
                .file_type()
                .expect("file type in RESULTADOS")
                .is_file(),
            "RESULTADOS/{name} is not a regular file"
        );
        if RUN_MARKERS.contains(&name.as_str()) {
            continue;
        }
        let bytes = fs::read(entry.path()).expect("read a RESULTADOS file");
        bundle.insert(name.clone(), masked(&name, bytes));
    }
    bundle
}

fn digest(values: &[f64]) -> String {
    let bytes: Vec<u8> = values
        .iter()
        .flat_map(|value| value.to_bits().to_le_bytes())
        .collect();
    format!("len={} fnv1a64=0x{:016x}", values.len(), fnv1a64(&bytes))
}

fn record_of(outcome: &RunOutcome) -> GoldenRecord {
    let result = &outcome.result;
    let mut record = GoldenRecord::new();

    for (index, step) in result.steps.iter().enumerate() {
        let key = format!(
            "step/{index:02}/{}#{:02}",
            step.stage.label(),
            step.iteration
        );
        record.f64(format!("{key}/objective"), step.objective_value);
        record.text(format!("{key}/rows"), step.constraint_count.to_string());
        record.text(format!("{key}/cols"), step.variable_count.to_string());
    }

    record.f64("cmo/objective", result.cmo_solution.objective);
    record.text("cmo/primal", digest(&result.cmo_solution.primal));
    record.text("cmo/dual", digest(&result.cmo_solution.dual));

    if let Some(swallowing) = &result.max_swallowing {
        for plant in 0..outcome.system.hydro_plants.len() {
            for period in 0..outcome.system.horizon.periods {
                if let Some(value) = swallowing.used.get(plant, period) {
                    record.f64(format!("engmax/used/p{plant:03}/t{period:03}"), value);
                }
                if let Some(value) = swallowing.recomputed.get(plant, period) {
                    record.f64(format!("engmax/recomputed/p{plant:03}/t{period:03}"), value);
                }
            }
        }
    }

    for cmb in &result.cmb_records {
        record.f64(
            format!("cmb/b{:03}/t{:03}", cmb.bus_id.0, cmb.period),
            cmb.cmb,
        );
    }

    for ((submarket, period), value) in &result.cmo_values {
        record.f64(format!("cmo/s{:02}/t{period:03}", submarket.0), *value);
    }

    record.text(
        "flow_cuts/accumulated",
        result.accumulated_flow_cuts.to_string(),
    );
    record
}

fn error_chain(error: &dyn Error) -> String {
    std::iter::successors(Some(error), |&error| error.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

fn capture(spec: &VariantSpec) -> GoldenCapture {
    let case = DerivedCase::from_example("24Barras").expect("derived case from examples/24Barras");
    (spec.edits)(&case).unwrap_or_else(|error| panic!("edits: {}: {error}", spec.id));
    let outcome = run_case(case.path(), threads())
        .unwrap_or_else(|error| panic!("run_case: {}: {}", spec.id, error_chain(&*error)));
    if let Err(reason) = (spec.coverage)(&outcome) {
        panic!("coverage: {}: {reason}", spec.id);
    }
    GoldenCapture {
        record: record_of(&outcome),
        csv: csv_bundle(&outcome.output_dir),
    }
}

fn check_variant(id: &str) {
    let spec = VARIANTS
        .iter()
        .find(|spec| spec.id == id)
        .unwrap_or_else(|| panic!("variant {id} is not in VARIANTS"));
    assert!(
        matches!(spec.tier, Tier::Fast) || cfg!(feature = "slow-tests"),
        "variant {id} is Slow and ran without the slow-tests feature: pass --features slow-tests \
         (--include-ignored runs ignored tests without it) or add the slow-tests ignore attribute \
         to its test"
    );
    if let Err(failure) = check_or_bless_capture(id, &header(), || capture(spec)) {
        panic!("golden {id}:\n{failure}");
    }
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_v0_oficial() {
    check_variant("v0_oficial");
}

#[test]
fn golden_v4b_sem_rede_lp() {
    check_variant("v4b_sem_rede_lp");
}

#[test]
fn golden_directories_match_the_variant_table() {
    if bless_requested() {
        println!("golden_directories_match_the_variant_table: skipped while blessing");
        return;
    }
    let root = golden_path("");
    let mut directories: Vec<String> = fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("{}: {error}", root.display()))
        .map(|entry| entry.expect("directory entry of testdata/golden"))
        .filter(|entry| {
            entry
                .file_type()
                .expect("file type in testdata/golden")
                .is_dir()
        })
        .map(|entry| {
            entry
                .file_name()
                .into_string()
                .expect("UTF-8 directory name in testdata/golden")
        })
        .collect();
    directories.sort();
    let mut ids: Vec<&str> = VARIANTS.iter().map(|spec| spec.id).collect();
    ids.sort_unstable();
    assert_eq!(
        directories, ids,
        "testdata/golden subdirectories differ from the VARIANTS ids"
    );
}

#[test]
fn mask_replaces_only_the_timing_column() {
    let csv = "preamble: text\n\nEtapa;Tempo;Fim\nLP;1.5;a\nMILP;2.5;b\n";

    let masked = mask_column(csv, "Tempo").expect("column present");

    assert_eq!(
        masked,
        "preamble: text\n\nEtapa;Tempo;Fim\nLP;X;a\nMILP;X;b\n"
    );
}

#[test]
fn mask_fails_when_the_timing_column_is_missing() {
    let csv = "Etapa;Fim\nLP;a\n";

    let error = mask_column(csv, "TempoResolucaoSeg").expect_err("column absent");

    assert_eq!(error, "mask column TempoResolucaoSeg missing");
}

#[test]
fn locked_version_rejects_missing_and_conflicting_entries() {
    let lock = "[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"a\"\nversion = \"2.0.0\"\n\n[[package]]\nname = \"b\"\nversion = \"3.0.0\"\n\n[[package]]\nname = \"b\"\nversion = \"3.0.0\"\n";

    assert_eq!(locked_version(lock, "b"), Ok("3.0.0".to_owned()));
    assert!(locked_version(lock, "a").is_err());
    assert!(locked_version(lock, "c").is_err());
}
