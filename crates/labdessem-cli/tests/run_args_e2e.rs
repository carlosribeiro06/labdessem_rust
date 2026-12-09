//! End-to-end cases of the `labdessem run` arguments: the real binary runs in a subprocess, from an
//! empty temp dir for argument errors and help, and on a derived copy of `examples/24Barras` for
//! `--threads`. A subprocess keeps HiGHS's per-thread pool out of the test harness. Every case
//! lives in this one file, so the suite links a single extra test binary.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const SOURCE_CASE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/24Barras");

/// Fast derivative of `examples/24Barras`: a single MILP with thermal unit commitment and no
/// network, so HiGHS solves a MIP (the path that uses its thread pool) in about 2 s in a debug
/// build and reaches the example's documented objective.
const STUDY_CONFIG: &str = r#"{
  "opcao_execucao": 2,
  "rede": 0,
  "UCT": 1,
  "UCH": 0,
  "TON_Residual": 0,
  "FPHA": "constant_productivity",
  "FCF": 1,
  "EngMax": 0
}
"#;

const USAGE_HINT: &str = "Run 'labdessem run --help' for usage.";

/// Same copy as in `fpha_e2e.rs`; an integration test cannot import another one's helpers.
fn copy_dir(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).expect("create a directory of the derived case");
    for entry in fs::read_dir(source).expect("list a directory of examples/24Barras") {
        let entry = entry.expect("read a directory entry of examples/24Barras");
        let target = destination.join(entry.file_name());
        let file_type = entry
            .file_type()
            .expect("stat an entry of examples/24Barras");
        if file_type.is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy a file of examples/24Barras");
        }
    }
}

/// Copies `examples/24Barras/CAD` and `OPER` into a fresh temp dir with [`STUDY_CONFIG`]. The
/// CLI only ever runs on such a copy.
fn derived_case() -> TempDir {
    let dir = TempDir::new().expect("create the derived-case temp dir");
    let source = Path::new(SOURCE_CASE);
    for subdir in ["CAD", "OPER"] {
        copy_dir(&source.join(subdir), &dir.path().join(subdir));
    }
    fs::write(dir.path().join("study_config.json"), STUDY_CONFIG)
        .expect("write study_config.json of the derived case");
    dir
}

fn labdessem(current_dir: &Path, args: &[&str]) -> (Output, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_labdessem"))
        .current_dir(current_dir)
        .args(args)
        .output()
        .expect("run the labdessem binary");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output, stderr)
}

/// The value of the `Objective:` summary line, verbatim.
fn objective(stderr: &str) -> Option<&str> {
    stderr
        .lines()
        .find_map(|line| line.trim().strip_prefix("Objective:"))
        .map(str::trim)
}

#[test]
fn argument_errors_exit_1_with_a_usage_hint_before_reading_the_case() {
    let empty = TempDir::new().expect("create an empty working dir");
    for (args, error) in [
        (
            &["run", "--threads"][..],
            "Error: --threads requires a value",
        ),
        (
            &["run", "--threads", "0"],
            "Error: invalid value '0' for --threads",
        ),
        (
            &["run", "--threads=-1"],
            "Error: invalid value '-1' for --threads",
        ),
        (
            &["run", "--threads", "2", "--threads", "2"],
            "Error: --threads was given more than once",
        ),
        (&["run", "--bogus"], "Error: unknown option '--bogus'"),
        (&["run", "a", "b"], "Error: unexpected argument 'b'"),
    ] {
        let (output, stderr) = labdessem(empty.path(), args);
        assert_eq!(output.status.code(), Some(1), "{args:?}; stderr:\n{stderr}");
        assert!(stderr.contains(error), "{args:?}; stderr:\n{stderr}");
        assert!(stderr.contains(USAGE_HINT), "{args:?}; stderr:\n{stderr}");
        assert!(!stderr.contains("LABDESSEM"), "{args:?} printed the banner");
        assert!(output.stdout.is_empty(), "{args:?} wrote to stdout");
    }
}

#[test]
fn help_documents_threads_and_is_honoured_in_any_position() {
    let empty = TempDir::new().expect("create an empty working dir");
    for args in [
        &["--help"][..],
        &["run", "--help"],
        &["run", "case", "--threads", "2", "-h"],
    ] {
        let (output, stderr) = labdessem(empty.path(), args);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{args:?}; stderr:\n{stderr}");
        assert!(
            stdout.contains("run [CASE_DIR] [--threads N]"),
            "{args:?}; stdout:\n{stdout}"
        );
    }
}

#[test]
#[cfg(feature = "highs")]
fn a_barrier_lp_method_fails_on_highs_before_the_case_is_read() {
    // No CAD or OPER: reading the case would fail with another error.
    let dir = TempDir::new().expect("create the temp dir of the config");
    for (value, method) in [
        ("pontos_interiores_simplex", "barrier with crossover"),
        ("pontos_interiores", "barrier without crossover"),
    ] {
        let config = STUDY_CONFIG.replacen(
            "\"EngMax\": 0\n",
            &format!("\"EngMax\": 0,\n  \"metodo_pl\": \"{value}\"\n"),
            1,
        );
        fs::write(dir.path().join("study_config.json"), config).expect("write study_config.json");

        let (output, stderr) = labdessem(dir.path(), &["run"]);
        assert_eq!(output.status.code(), Some(1), "{value}; stderr:\n{stderr}");
        assert!(
            stderr.contains(&format!(
                "study_config.json: metodo_pl \"{value}\": the HiGHS backend cannot solve LPs by \
                 {method}"
            )),
            "{value}; stderr:\n{stderr}"
        );
        assert!(
            !stderr.contains("Reading input data"),
            "{value}; stderr:\n{stderr}"
        );
    }
}

#[test]
fn threads_show_in_the_banner_and_keep_the_objective() {
    let case = derived_case();
    let elsewhere = TempDir::new().expect("create an unrelated working dir");
    let case_dir = case.path().to_str().expect("temp dir path is UTF-8");

    let (automatic, automatic_stderr) = labdessem(elsewhere.path(), &["run", case_dir]);
    assert!(
        automatic.status.success(),
        "run without --threads failed; stderr:\n{automatic_stderr}"
    );
    assert!(
        !automatic_stderr.contains("Threads:"),
        "the automatic default printed a Threads line:\n{automatic_stderr}"
    );

    // No CASE_DIR: the flag alone must leave the current directory as the case.
    let (explicit, explicit_stderr) = labdessem(case.path(), &["run", "--threads", "2"]);
    assert!(
        explicit.status.success(),
        "run with --threads 2 failed; stderr:\n{explicit_stderr}"
    );
    assert!(
        explicit_stderr.contains("\n  Threads:   2\n"),
        "no aligned Threads line:\n{explicit_stderr}"
    );

    let automatic_objective = objective(&automatic_stderr);
    assert!(
        automatic_objective.is_some(),
        "no Objective line:\n{automatic_stderr}"
    );
    assert_eq!(objective(&explicit_stderr), automatic_objective);
}
