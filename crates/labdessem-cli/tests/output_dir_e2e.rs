//! End-to-end cases of what `labdessem run` does to `RESULTADOS` before the solve: the real binary
//! runs in a subprocess on a derived copy of `examples/24Barras`, so the example is never touched.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::process::{Command, Output};

use labdessem_core::test_support::derived_case::DerivedCase;

/// Fast derivative of `examples/24Barras`: one LP, no network and no unit commitment.
const STUDY_CONFIG: &str = r#"{
  "opcao_execucao": 2,
  "rede": 0,
  "UCT": 0,
  "UCH": 0,
  "TON_Residual": 0,
  "FPHA": "constant_productivity",
  "FCF": 0,
  "EngMax": 0
}
"#;

fn derived_case() -> DerivedCase {
    let case = DerivedCase::from_example("24Barras").expect("copy examples/24Barras");
    case.write_config(STUDY_CONFIG)
        .expect("write study_config.json of the derived case");
    case
}

fn run(case: &DerivedCase) -> (Output, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_labdessem"))
        .arg("run")
        .arg(case.path())
        .output()
        .expect("run the labdessem binary");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output, stderr)
}

#[test]
fn an_unusable_output_dir_fails_before_the_solve() {
    let case = derived_case();
    let results = case.path().join("RESULTADOS");
    fs::write(&results, "not a directory").expect("put a file where RESULTADOS goes");

    let (output, stderr) = run(&case);

    assert_eq!(output.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains(&format!("Error: failed to write {}", results.display())),
        "stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("Reading input data..."),
        "stderr:\n{stderr}"
    );
    assert!(!stderr.contains("Solving..."), "stderr:\n{stderr}");
    assert_eq!(fs::read(&results).unwrap(), b"not a directory");
}

#[test]
fn a_run_replaces_the_previous_results() {
    let case = derived_case();
    let results = case.path().join("RESULTADOS");
    fs::create_dir(&results).expect("create RESULTADOS");
    fs::write(results.join("resultado_rede.csv"), "from the previous run")
        .expect("seed a previous result");
    fs::write(results.join("anotacoes.txt"), "my notes").expect("seed a foreign file");

    let (output, stderr) = run(&case);

    assert_eq!(output.status.code(), Some(0), "stderr:\n{stderr}");
    assert!(results.join("resultado_hidreletricas.csv").is_file());
    assert!(!results.join("resultado_rede.csv").exists());
    assert!(!results.join("execucao.partial").exists());
    assert_eq!(
        fs::read(results.join("anotacoes.txt")).unwrap(),
        b"my notes"
    );
}

#[test]
fn a_failed_run_records_its_error() {
    let case = derived_case();
    case.remove_file("OPER/OPER_DURACAO.csv")
        .expect("remove a required input");
    let results = case.path().join("RESULTADOS");

    let (output, stderr) = run(&case);

    assert_eq!(output.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(!stderr.contains("Solving..."), "stderr:\n{stderr}");
    let message = stderr
        .lines()
        .find_map(|line| line.strip_prefix("Error: "))
        .expect("an Error line on stderr");
    let marker = fs::read_to_string(results.join("execucao.partial")).expect("read the marker");
    assert!(
        marker.starts_with(&format!(
            "{{\n  \"versao_formato\": 1,\n  \"status\": \"falhou\",\n  \"cadeia_erro\": [\n    \"{}\"",
            message.replace('\\', "\\\\")
        )),
        "marker:\n{marker}\nstderr:\n{stderr}"
    );
    assert!(!results.join("execucao_completa.json").exists());
}
