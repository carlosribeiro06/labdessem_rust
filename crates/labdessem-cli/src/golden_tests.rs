//! In-process golden harness (ADR-004): each variant edits a derived copy of `examples/24Barras`,
//! runs `run_case` (the composition `labdessem run` executes) and compares the numeric keys and the
//! `RESULTADOS` CSV files with `testdata/golden/<variant>/`. See `testdata/golden/README.md`.

#![allow(clippy::expect_used, clippy::panic)]

use std::{collections::BTreeSet, env, error::Error, fs, io, num::NonZeroU32, path::Path};

use labdessem_core::test_support::{
    derived_case::{CsvRow, DerivedCase},
    golden::{
        CsvBundle, GoldenCapture, GoldenHeader, GoldenRecord, bless_requested,
        check_or_bless_capture, compare, compare_bundle, fnv1a64, golden_path, render_bundle,
    },
};

use labdessem_io::{
    output::{OutputPlan, RUN_COMPLETE_MARKER, RUN_PARTIAL_MARKER},
    read_study_config,
};
use labdessem_model::{Model, SolveMode, indexing::Indexing};
use labdessem_simulation::{IterationStage, SimulationError};
use labdessem_solver::model_to_lp_template;

use crate::run::{RunOutcome, run_case};

const REPO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
const THREADS_ENV: &str = "LABDESSEM_GOLDEN_THREADS";
const LINES_CSV: &str = "OPER/OPER_LINHA.csv";
const MASKS: &[(&str, &str)] = &[("resultado_processo_iter.csv", "TempoResolucaoSeg")];

enum Tier {
    Fast,
    Slow,
}

enum Expect {
    Run(fn(&RunOutcome) -> Result<(), String>),
    Error(fn(&(dyn Error + 'static)) -> Result<GoldenRecord, String>),
}

struct VariantSpec {
    id: &'static str,
    edits: fn(&DerivedCase) -> io::Result<()>,
    tier: Tier,
    expect: Expect,
}

const VARIANTS: &[VariantSpec] = &[
    VariantSpec {
        id: "v0_oficial",
        edits: |_| Ok(()),
        tier: Tier::Slow,
        expect: Expect::Run(cover_v0_oficial),
    },
    VariantSpec {
        id: "v4b_sem_rede_lp",
        edits: edit_v4b_sem_rede_lp,
        tier: Tier::Fast,
        expect: Expect::Run(cover_v4b_sem_rede_lp),
    },
    VariantSpec {
        id: "v1_congestao_dois_sentidos",
        edits: edit_v1_congestao_dois_sentidos,
        tier: Tier::Slow,
        expect: Expect::Run(cover_v1_congestao_dois_sentidos),
    },
    VariantSpec {
        id: "v2_laco_de_cortes",
        edits: edit_v2_laco_de_cortes,
        tier: Tier::Slow,
        expect: Expect::Run(cover_v2_laco_de_cortes),
    },
    VariantSpec {
        id: "v3_lp_fixed",
        edits: edit_v3_lp_fixed,
        tier: Tier::Slow,
        expect: Expect::Run(cover_v3_lp_fixed),
    },
    VariantSpec {
        id: "v4a_sem_rede_modo1",
        edits: edit_v4a_sem_rede_modo1,
        tier: Tier::Slow,
        expect: Expect::Run(cover_v4a_sem_rede_modo1),
    },
    VariantSpec {
        id: "r77_engmax0",
        edits: edit_r77_engmax0,
        tier: Tier::Slow,
        expect: Expect::Run(cover_r77_engmax0),
    },
    VariantSpec {
        id: "r77_fpha_calculada",
        edits: edit_r77_fpha_calculada,
        tier: Tier::Slow,
        expect: Expect::Run(cover_r77_fpha_calculada),
    },
    VariantSpec {
        id: "r77_uch1",
        edits: edit_r77_uch1,
        tier: Tier::Slow,
        expect: Expect::Run(cover_r77_uch1),
    },
    VariantSpec {
        id: "g6_erro_engolimento",
        edits: edit_g6_erro_engolimento,
        tier: Tier::Slow,
        expect: Expect::Error(error_record_g6),
    },
    VariantSpec {
        id: "g8_familias",
        edits: edit_g8_familias,
        tier: Tier::Slow,
        expect: Expect::Run(cover_g8_familias),
    },
];

fn set_line_capacity(
    case: &DerivedCase,
    capacity_mw: &str,
    select: fn(&CsvRow<'_>) -> bool,
    expected_rows: usize,
) -> io::Result<()> {
    let changed = case.set_cells(LINES_CSV, "Capacidade.mw", capacity_mw, select)?;
    if changed == expected_rows {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{LINES_CSV}: set {changed} rows, expected {expected_rows}"
        )))
    }
}

fn edit_v1_congestao_dois_sentidos(case: &DerivedCase) -> io::Result<()> {
    set_line_capacity(case, "200", |_| true, 34)
}

fn edit_v2_laco_de_cortes(case: &DerivedCase) -> io::Result<()> {
    case.set_config("opcao_execucao", "1")?;
    set_line_capacity(case, "200", |_| true, 34)
}

fn edit_v3_lp_fixed(case: &DerivedCase) -> io::Result<()> {
    case.set_config("opcao_execucao", "1")?;
    set_line_capacity(case, "380", |row| row.get("CodigoLinha") == Some("10"), 1)
}

fn edit_v4a_sem_rede_modo1(case: &DerivedCase) -> io::Result<()> {
    case.set_config("rede", "0")?;
    case.set_config("opcao_execucao", "1")
}

fn edit_r77_engmax0(case: &DerivedCase) -> io::Result<()> {
    case.set_config("EngMax", "0")
}

fn edit_r77_fpha_calculada(case: &DerivedCase) -> io::Result<()> {
    case.set_config("FPHA", "\"computed\"")?;
    case.set_config("EngMax", "0")
}

fn edit_r77_uch1(case: &DerivedCase) -> io::Result<()> {
    case.set_config("UCH", "1")
}

fn edit_g6_erro_engolimento(case: &DerivedCase) -> io::Result<()> {
    case.set_config("FPHA", "\"computed\"")
}

/// FURNAS (3) pumps into CAMARGOS (0). The water returns to FURNAS through CAMARGOS, ITUTINGA and
/// FUNIL-GRANDE, whose constant productivity is 1.0 MW/(m3/s) each, so a consumption above
/// 3.0 MW/(m3/s) keeps the closed cycle from creating energy: 3.75 is an 80% round trip.
const G8_PUMPING_PLANT: &[&str] = &["10;EEL-G8;Fic2;3;0;0;50;3.75;16"];
const G8_RENEWABLE_PLANT: &[&str] = &["20;EOL-G8;20;Fic2"];
const G8_RENEWABLE_GENERATION: &[&str] = &[
    "1;20;EOL-G8;30",
    "2;20;EOL-G8;30",
    "3;20;EOL-G8;30",
    "4;20;EOL-G8;30",
    "5;20;EOL-G8;30",
    "6;20;EOL-G8;30",
    "7;20;EOL-G8;30",
    "8;20;EOL-G8;30",
    "9;20;EOL-G8;30",
    "10;20;EOL-G8;30",
    "11;20;EOL-G8;30",
    "12;20;EOL-G8;30",
    "13;20;EOL-G8;30",
    "14;20;EOL-G8;30",
    "15;20;EOL-G8;30",
    "16;20;EOL-G8;30",
    "17;20;EOL-G8;30",
    "18;20;EOL-G8;30",
    "19;20;EOL-G8;30",
    "20;20;EOL-G8;30",
    "21;20;EOL-G8;30",
    "22;20;EOL-G8;30",
    "23;20;EOL-G8;30",
    "24;20;EOL-G8;30",
    "25;20;EOL-G8;30",
    "26;20;EOL-G8;30",
    "27;20;EOL-G8;30",
    "28;20;EOL-G8;30",
    "29;20;EOL-G8;30",
    "30;20;EOL-G8;30",
    "31;20;EOL-G8;30",
    "32;20;EOL-G8;30",
    "33;20;EOL-G8;30",
    "34;20;EOL-G8;30",
    "35;20;EOL-G8;30",
    "36;20;EOL-G8;30",
    "37;20;EOL-G8;30",
    "38;20;EOL-G8;30",
    "39;20;EOL-G8;30",
    "40;20;EOL-G8;30",
    "41;20;EOL-G8;30",
    "42;20;EOL-G8;30",
    "43;20;EOL-G8;30",
    "44;20;EOL-G8;30",
    "45;20;EOL-G8;30",
    "46;20;EOL-G8;30",
    "47;20;EOL-G8;30",
    "48;20;EOL-G8;30",
];
const G8_OPERATIONAL_LIMITS: &[&str] = &["1;48;0;CAMARGOS;TURB;;100", "1;48;10;EEL-G8;QBOM;;40"];

fn edit_g8_familias(case: &DerivedCase) -> io::Result<()> {
    case.append_rows("CAD/CAD_USIE.csv", G8_PUMPING_PLANT)?;
    case.append_rows("CAD/CAD_REN.csv", G8_RENEWABLE_PLANT)?;
    case.append_rows("OPER/OPER_REN.csv", G8_RENEWABLE_GENERATION)?;
    case.append_rows("OPER/OPER_REST_LIM.csv", G8_OPERATIONAL_LIMITS)
}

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

fn cover_v1_congestao_dois_sentidos(outcome: &RunOutcome) -> Result<(), String> {
    let mapping = outcome
        .result
        .flow_cut_mapping
        .as_ref()
        .ok_or_else(|| "flow_cut_mapping is None".to_owned())?;
    let dual = &outcome.result.cmo_solution.dual;
    let base_constraint_count = dual.len().saturating_sub(mapping.indices.len() * 2);
    let (mut upper, mut lower) = (0, 0);
    for &(upper_idx, lower_idx) in mapping.indices.values() {
        upper += usize::from(dual[base_constraint_count + upper_idx] != 0.0);
        lower += usize::from(dual[base_constraint_count + lower_idx] != 0.0);
    }
    if upper == 0 || lower == 0 {
        return Err(format!(
            "cuts with a nonzero dual: upper {upper}, lower {lower} of {}; both must be at least 1",
            mapping.indices.len()
        ));
    }
    Ok(())
}

fn cover_v2_laco_de_cortes(outcome: &RunOutcome) -> Result<(), String> {
    // The two conditions are independent: at 200 MW no LP step carries slack records, they come
    // from the MILP and LP-CALC-CMO steps, so this does not prove an LP step ran the relaxed model.
    let result = &outcome.result;
    let lp_steps = result
        .steps
        .iter()
        .filter(|step| step.stage == IterationStage::LinearProgramming)
        .count();
    if lp_steps < 2 {
        return Err(format!("LP steps: {lp_steps}, expected at least 2"));
    }
    if result.network_infeasibilities.is_empty() {
        return Err("network_infeasibilities is empty".to_owned());
    }
    Ok(())
}

fn cover_v3_lp_fixed(outcome: &RunOutcome) -> Result<(), String> {
    let relaxed_records = outcome
        .result
        .network_infeasibilities
        .iter()
        .filter(|record| record.stage == IterationStage::LinearProgrammingWithFixedCommitment)
        .count();
    if relaxed_records == 0 {
        return Err("no network infeasibility record in LP-FIXED".to_owned());
    }
    Ok(())
}

fn cover_v4a_sem_rede_modo1(outcome: &RunOutcome) -> Result<(), String> {
    if !outcome.result.cmb_records.is_empty() {
        return Err("cmb_records is not empty".to_owned());
    }
    let labels: Vec<&str> = outcome
        .result
        .steps
        .iter()
        .map(|step| step.stage.label())
        .collect();
    for expected in ["LP", "MILP", "LP-CALC-CMO"] {
        if !labels.contains(&expected) {
            return Err(format!("no {expected} step; step labels: {labels:?}"));
        }
    }
    if labels.contains(&"LP-FIXED") {
        return Err(format!(
            "unexpected LP-FIXED step in the no-network path; step labels: {labels:?}"
        ));
    }
    Ok(())
}

fn cover_r77_engmax0(outcome: &RunOutcome) -> Result<(), String> {
    if outcome.result.max_swallowing.is_some() {
        return Err("max_swallowing is Some".to_owned());
    }
    Ok(())
}

/// Non-blank lines after the header line, which is the first line starting with `header_prefix`.
fn data_rows(output_dir: &Path, file: &str, header_prefix: &str) -> Result<usize, String> {
    let path = output_dir.join(file);
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(text
        .lines()
        .skip_while(|line| !line.starts_with(header_prefix))
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .count())
}

fn cover_r77_fpha_calculada(outcome: &RunOutcome) -> Result<(), String> {
    if data_rows(
        &outcome.output_dir,
        "resultado_fpha_computed.csv",
        "codigo_usina;",
    )? == 0
    {
        return Err("resultado_fpha_computed.csv has no data row".to_owned());
    }
    Ok(())
}

fn cover_r77_uch1(outcome: &RunOutcome) -> Result<(), String> {
    if !outcome.system.hydro_unit_commitment_enabled {
        return Err("hydro_unit_commitment_enabled is false".to_owned());
    }
    let milp_steps = outcome
        .result
        .steps
        .iter()
        .filter(|step| step.stage == IterationStage::MixedIntegerLinearProgramming)
        .count();
    if milp_steps == 0 {
        return Err("no MILP step".to_owned());
    }
    Ok(())
}

fn cover_g8_familias(outcome: &RunOutcome) -> Result<(), String> {
    for (file, header_prefix) in [
        ("resultado_elevatorias.csv", "Periodo;"),
        ("resultado_renovaveis.csv", "Periodo;"),
        ("resultado_rest_lim.csv", "TipoUsina;"),
    ] {
        if data_rows(&outcome.output_dir, file, header_prefix)? == 0 {
            return Err(format!("{file} has no data rows"));
        }
    }
    let system = &outcome.system;
    let counts = (
        system.pumping_plants.len(),
        system.renewable_plants.len(),
        system.operational_limits.len(),
    );
    if counts != (1, 1, 2) {
        return Err(format!(
            "system has {} pumping plants, {} renewable plants and {} operational limits; \
             expected 1, 1 and 2",
            counts.0, counts.1, counts.2
        ));
    }
    Ok(())
}

fn error_record_g6(error: &(dyn Error + 'static)) -> Result<GoldenRecord, String> {
    let Some(SimulationError::MaxSwallowingInfeasible {
        stage,
        iteration,
        rows,
    }) = error.downcast_ref::<SimulationError>()
    else {
        return Err(format!(
            "expected SimulationError::MaxSwallowingInfeasible, got: {}",
            error_chain(error)
        ));
    };
    let mut record = GoldenRecord::new();
    record.text("error/kind", "MaxSwallowingInfeasible");
    record.text("error/stage", stage.label());
    record.text("error/iteration", iteration.to_string());
    record.text("error/rows/len", rows.len().to_string());
    for (index, row) in rows.iter().enumerate() {
        record.text(format!("error/rows/{index:03}"), row.as_str());
    }
    Ok(record)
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
        "rustc {channel}, highs {}, highs-sys {}",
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

fn is_run_marker(name: &str) -> bool {
    name == RUN_COMPLETE_MARKER || name == RUN_PARTIAL_MARKER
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
        if is_run_marker(&name) {
            continue;
        }
        let bytes = fs::read(entry.path()).expect("read a RESULTADOS file");
        let masked_bytes = masked(&name, bytes);
        bundle.insert(name, masked_bytes);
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

fn solve_mode(stage: IterationStage) -> SolveMode {
    match stage {
        IterationStage::LinearProgramming => SolveMode::LinearProgramming,
        IterationStage::MixedIntegerLinearProgramming => SolveMode::MixedIntegerLinearProgramming,
        IterationStage::LinearProgrammingWithFixedCommitment
        | IterationStage::LinearProgrammingCalculateCmo => {
            SolveMode::LinearProgrammingWithFixedCommitment
        }
    }
}

/// The base model of every mode the variant ran, with the max swallowing rows it used.
fn golden_base_models(id: &str, outcome: &RunOutcome) -> Vec<Model> {
    let mut modes: Vec<SolveMode> = Vec::new();
    for step in &outcome.result.steps {
        let mode = solve_mode(step.stage);
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    let swallowing = outcome.result.max_swallowing.as_ref();
    modes
        .into_iter()
        .map(|mode| {
            let mut model = Model::from_system(&outcome.system, mode);
            if let Some(swallowing) = swallowing {
                model
                    .constraints
                    .extend_with_max_swallowing(
                        &outcome.system,
                        &Indexing::from_system(&outcome.system),
                        &swallowing.used,
                    )
                    .unwrap_or_else(|error| panic!("conversion: {id}: {error}"));
            }
            model
        })
        .collect()
}

/// ADR-011 (Q8): the LP conversion must accept the base model of every mode the variant ran, with
/// the max swallowing rows it used. Runs inside each `Expect::Run` golden test. The flow cut rows
/// and slack columns the run adds are converted by the run itself, which fails on the same errors.
fn golden_models_convert_without_error(id: &str, outcome: &RunOutcome) {
    for model in golden_base_models(id, outcome) {
        if let Err(error) = model_to_lp_template(&model) {
            panic!("conversion: {id}: {error}");
        }
    }
}

/// The names in `RESULTADOS`, without the run markers, must be the files `plan` lists. Runs inside
/// each `Expect::Run` golden test.
fn result_names_match_the_catalog(id: &str, plan: &OutputPlan, output_dir: &Path) {
    let expected: BTreeSet<String> = plan
        .expected()
        .iter()
        .map(|file| file.file_name().to_owned())
        .collect();
    let found: BTreeSet<String> = fs::read_dir(output_dir)
        .unwrap_or_else(|error| panic!("{}: {error}", output_dir.display()))
        .map(|entry| {
            entry
                .expect("directory entry of RESULTADOS")
                .file_name()
                .into_string()
                .expect("UTF-8 file name in RESULTADOS")
        })
        .filter(|name| !is_run_marker(name))
        .collect();
    assert!(
        found == expected,
        "catalog: {id}: RESULTADOS holds {found:?} but OutputPlan expects {expected:?}"
    );
}

/// A finished run leaves no `execucao.partial`, and `execucao_completa.json` is the text the
/// version 1 format gives for the files of `plan` and their sizes. Runs inside each `Expect::Run`
/// golden test.
fn run_markers_match_the_plan(id: &str, plan: &OutputPlan, output_dir: &Path) {
    assert!(
        !output_dir.join(RUN_PARTIAL_MARKER).exists(),
        "markers: {id}: a finished run left {RUN_PARTIAL_MARKER}"
    );
    let entries: Vec<String> = plan
        .expected()
        .iter()
        .map(|file| {
            let name = file.file_name();
            let bytes = fs::metadata(output_dir.join(name))
                .unwrap_or_else(|error| panic!("markers: {id}: {name}: {error}"))
                .len();
            format!("    {{\n      \"nome\": \"{name}\",\n      \"bytes\": {bytes}\n    }}")
        })
        .collect();
    let expected = format!(
        "{{\n  \"versao_formato\": 1,\n  \"status\": \"completa\",\n  \"arquivos\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    let found = fs::read_to_string(output_dir.join(RUN_COMPLETE_MARKER))
        .unwrap_or_else(|error| panic!("markers: {id}: {RUN_COMPLETE_MARKER}: {error}"));
    assert!(
        found == expected,
        "markers: {id}: {RUN_COMPLETE_MARKER} differs\nexpected:\n{expected}\nfound:\n{found}"
    );
}

fn capture(spec: &VariantSpec) -> GoldenCapture {
    let case = DerivedCase::from_example("24Barras").expect("derived case from examples/24Barras");
    (spec.edits)(&case).unwrap_or_else(|error| panic!("edits: {}: {error}", spec.id));
    match (&spec.expect, run_case(case.path(), threads())) {
        (Expect::Run(coverage), Ok(outcome)) => {
            if let Err(reason) = coverage(&outcome) {
                panic!("coverage: {}: {reason}", spec.id);
            }
            golden_models_convert_without_error(spec.id, &outcome);
            let config = read_study_config(case.path().join("study_config.json"))
                .unwrap_or_else(|error| panic!("catalog: {}: {error}", spec.id));
            let plan = OutputPlan::from_config(&config);
            result_names_match_the_catalog(spec.id, &plan, &outcome.output_dir);
            run_markers_match_the_plan(spec.id, &plan, &outcome.output_dir);
            GoldenCapture {
                record: record_of(&outcome),
                csv: csv_bundle(&outcome.output_dir),
            }
        }
        (Expect::Run(_), Err(error)) => {
            panic!("run_case: {}: {}", spec.id, error_chain(&*error))
        }
        (Expect::Error(_), Ok(_)) => {
            panic!("coverage: {}: expected an error, run succeeded", spec.id)
        }
        (Expect::Error(record_of_error), Err(error)) => {
            let record = record_of_error(&*error)
                .unwrap_or_else(|reason| panic!("coverage: {}: {reason}", spec.id));
            let output_dir = case.path().join("RESULTADOS");
            let partial =
                fs::read_to_string(output_dir.join(RUN_PARTIAL_MARKER)).unwrap_or_else(|error| {
                    panic!("coverage: {}: {RUN_PARTIAL_MARKER}: {error}", spec.id)
                });
            assert!(
                partial.contains("\"status\": \"falhou\""),
                "coverage: {}: {RUN_PARTIAL_MARKER} is not marked falhou:\n{partial}",
                spec.id
            );
            assert!(
                !output_dir.join(RUN_COMPLETE_MARKER).exists(),
                "coverage: {}: a failed run wrote {RUN_COMPLETE_MARKER}",
                spec.id
            );
            GoldenCapture {
                record,
                csv: csv_bundle(&output_dir),
            }
        }
    }
}

fn variant(id: &str) -> &'static VariantSpec {
    VARIANTS
        .iter()
        .find(|spec| spec.id == id)
        .unwrap_or_else(|| panic!("variant {id} is not in VARIANTS"))
}

fn check_variant(id: &str) {
    let spec = variant(id);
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
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_v1_congestao_dois_sentidos() {
    check_variant("v1_congestao_dois_sentidos");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_v2_laco_de_cortes() {
    check_variant("v2_laco_de_cortes");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_v3_lp_fixed() {
    check_variant("v3_lp_fixed");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_v4a_sem_rede_modo1() {
    check_variant("v4a_sem_rede_modo1");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_r77_engmax0() {
    check_variant("r77_engmax0");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_r77_fpha_calculada() {
    check_variant("r77_fpha_calculada");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_r77_uch1() {
    check_variant("r77_uch1");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_g6_erro_engolimento() {
    check_variant("g6_erro_engolimento");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_g8_familias() {
    check_variant("g8_familias");
}

#[test]
#[cfg_attr(
    not(feature = "slow-tests"),
    ignore = "slow: run with --features slow-tests"
)]
fn golden_run_to_run_reproducible() {
    let spec = variant("v2_laco_de_cortes");
    let first = capture(spec);
    let second = capture(spec);
    assert!(
        !first.record.is_empty(),
        "run-to-run {}: the record is empty",
        spec.id
    );
    assert!(
        !render_bundle(&first.csv).is_empty(),
        "run-to-run {}: there are no CSV files",
        spec.id
    );
    let failures: Vec<String> = [
        compare(&first.record, &second.record).err(),
        compare_bundle(&first.csv, &second.csv).err(),
    ]
    .into_iter()
    .flatten()
    .map(|failure| failure.to_string())
    .collect();
    assert!(
        failures.is_empty(),
        "run-to-run {}:\n{}",
        spec.id,
        failures.join("\n")
    );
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
