use std::{
    env, fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::ExitCode,
};

use labdessem_io::{
    StudyConfig,
    output::{write_all_results, write_fpha_computed},
    read_study_config, read_study_from_path,
};
use labdessem_simulation::{
    ExecutionOption, MaxSwallowingDiagnostic, run_simulation_with_max_swallowing,
};
use labdessem_solver::{
    ActiveProfile, ActiveSolver, SolverError, StageProfiles, active_solver_name,
};

mod args;
mod banner;
mod conversions;
mod fpha_integration;
mod logging;
mod output_prep;

use crate::args::{RunArgs, parse_run_args};

fn main() -> ExitCode {
    if let Err(error) = logging::init() {
        eprintln!("Warning: log output disabled: {error}");
    }

    let args: Vec<String> = env::args().collect();

    match args.get(1).map(std::string::String::as_str) {
        Some("run") => match parse_run_args(&args[2..]) {
            Ok(RunArgs::Help) => {
                print_run_help();
                ExitCode::SUCCESS
            }
            Ok(RunArgs::Run { case_dir, threads }) => {
                let case_path = case_dir
                    .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

                match run_and_print(&case_path, threads) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("Error: {error}");
                        ExitCode::FAILURE
                    }
                }
            }
            Err(error) => {
                eprintln!("Error: {error}");
                eprintln!();
                eprintln!("Run 'labdessem run --help' for usage.");
                ExitCode::FAILURE
            }
        },
        Some("--help" | "-h") | None => {
            print_help();
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("labdessem {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(unknown) => {
            eprintln!("Unknown command: {unknown}");
            eprintln!();
            eprintln!("Run 'labdessem --help' for usage.");
            ExitCode::FAILURE
        }
    }
}

/// What the solver of this build does with its threads when `--threads` is absent.
#[cfg(feature = "highs")]
const AUTOMATIC_THREADS: &str = "half the logical CPUs rounded up";
/// What the solver of this build does with its threads when `--threads` is absent.
#[cfg(all(feature = "cplex", not(feature = "highs")))]
const AUTOMATIC_THREADS: &str = "CPLEX chooses the count";

fn print_help() {
    let solver = active_solver_name();
    println!("labdessem - Hydrothermal dispatch optimization");
    println!();
    println!("USAGE:");
    println!("    labdessem <COMMAND>");
    println!();
    println!("COMMANDS:");
    println!("    run [CASE_DIR] [--threads N]");
    println!("                      Run simulation for a study case");
    println!("                      If CASE_DIR is omitted, uses current directory");
    println!("                      --threads N sets the {solver} solver threads");
    println!("                      See 'labdessem run --help'");
    println!();
    println!("OPTIONS:");
    println!("    -h, --help        Print help information");
    println!("    -V, --version     Print version information");
    println!();
    println!("EXAMPLES:");
    println!("    labdessem run /path/to/case");
    println!("    labdessem run                   # uses current directory");
    println!("    labdessem run /path/to/case --threads 4");
}

fn print_run_help() {
    let solver = active_solver_name();
    println!("Run simulation for a study case");
    println!();
    println!("USAGE:");
    println!("    labdessem run [CASE_DIR] [--threads N]");
    println!();
    println!("ARGS:");
    println!("    [CASE_DIR]     Path to study case directory");
    println!("                   Defaults to current directory if not specified");
    println!();
    println!("OPTIONS:");
    println!("    --threads N    Number of threads the {solver} solver uses (N >= 1;");
    println!("                   also --threads=N). Default: {solver} automatic,");
    println!("                   {AUTOMATIC_THREADS}. Only the solver");
    println!("                   is multi-threaded: reading the case, fitting FPHA");
    println!("                   and writing results stay serial");
    println!("    -h, --help     Print help information");
    println!();
    println!("EXAMPLES:");
    println!("    labdessem run /path/to/case");
    println!("    labdessem run /path/to/case --threads 4");
    println!("    labdessem run --threads=2       # uses current directory");
    println!();
    println!("The case directory must contain a study_config.json file.");
}

/// The solver profiles of the run, built right after `study_config.json` is read so that an
/// option the solver of this build cannot honor fails before the case is read. The error names
/// the file and the key that asked for the option.
fn stage_profiles(
    config_path: &Path,
    config: &StudyConfig,
    threads: Option<NonZeroU32>,
) -> Result<StageProfiles<ActiveProfile>, String> {
    StageProfiles::new(config.solver_options(threads)).map_err(|error| {
        let path = config_path.display();
        match error {
            SolverError::UnsupportedLpMethod { .. } => {
                format!("{path}: metodo_pl \"{}\": {error}", config.metodo_pl)
            }
            SolverError::UnsupportedPreset { .. } => {
                format!(
                    "{path}: perfil_solver \"{}\": {error}",
                    config.perfil_solver
                )
            }
            SolverError::UnsupportedCplexAdjustments { .. } => {
                format!("{path}: ajustes_cplex ({}): {error}", config.ajustes_cplex)
            }
            other => format!("{path}: {other}"),
        }
    })
}

fn run_and_print(
    case_path: &PathBuf,
    threads: Option<NonZeroU32>,
) -> Result<(), Box<dyn std::error::Error>> {
    let config_path = case_path.join("study_config.json");

    if !config_path.exists() {
        return Err(format!(
            "Configuration file not found.\n\
             Expected: {}\n\n\
             Each study case must contain a study_config.json file in its root directory.",
            config_path.display()
        )
        .into());
    }

    let config = read_study_config(&config_path)?;
    let profiles = stage_profiles(&config_path, &config, threads)?;
    let display_path = fs::canonicalize(case_path).unwrap_or_else(|_| case_path.clone());
    let execution_option = ExecutionOption::from_config_value(config.opcao_execucao)?;

    banner::print_banner();
    banner::print_execution_info(&banner::ExecutionInfo {
        case_path: &display_path.display().to_string(),
        execution_mode: execution_option.description(),
        network_enabled: config.rede != 0,
        uct_enabled: config.uct != 0,
        uch_enabled: config.uch != 0,
        fpha_mode: config.fpha,
        fcf_enabled: config.fcf != 0,
        ton_residual_enabled: config.ton_residual != 0,
        max_swallowing_enabled: config.max_swallowing != 0,
        lp_method: config.metodo_pl,
        solver_preset: config.perfil_solver,
        cplex_adjustments: config.ajustes_cplex,
        threads,
    });

    eprintln!("Reading input data...");
    let mut system = read_study_from_path(case_path)?;

    eprintln!(
        "Loaded: {} submarkets, {} thermal plants, {} hydro plants",
        system.submarkets.len(),
        system.thermal_plants.len(),
        system.hydro_plants.len(),
    );

    if config.fpha.is_computed() {
        eprintln!("Computing FPHA hyperplanes from VHA geometry...");
        let fpha_result = fpha_integration::compute_fpha(case_path, &system)?;
        fpha_integration::finalize_fpha_injection(&mut system, &fpha_result.plant_results)?;
        write_fpha_computed(case_path, &system, &fpha_result.plant_results)?;
        eprintln!(
            "  Processed {} plants, {} skipped",
            fpha_result.plants_processed, fpha_result.plants_skipped
        );
    }

    // Created before the solve: the solver log is written there as the run goes.
    let output_dir = case_path.join("RESULTADOS");
    fs::create_dir_all(&output_dir)?;
    if let Some(log_file) = ActiveSolver::LOG_FILE {
        eprintln!("Solver log: {}", shown(&output_dir.join(log_file)));
    }

    eprintln!("Solving...");
    let network_enabled = config.rede != 0;
    let max_swallowing_enabled = config.max_swallowing != 0;
    let result = run_simulation_with_max_swallowing(
        &system,
        network_enabled,
        execution_option,
        max_swallowing_enabled,
        &profiles,
        &output_dir,
    )?;

    let output_data = conversions::convert_to_output_data(&system, &result);

    eprintln!("Writing output files...");

    let variable_values = output_prep::build_variable_values(&system, &result.cmo_solution);
    let constraint_duals = output_prep::build_constraint_duals(&system, &result.cmo_solution);

    write_all_results(
        &system,
        &output_data,
        &variable_values,
        &constraint_duals,
        &output_dir,
        network_enabled,
        result.max_swallowing.as_ref().map(|outcome| &outcome.used),
    )?;

    eprintln!();
    eprintln!("Process");
    for step in &result.steps {
        eprintln!(
            "  {} #{:02} | obj = {:.4} | violations = {} | time = {:.3}s",
            step.stage.label(),
            step.iteration,
            step.objective_value,
            step.violation_count,
            step.solve_time.as_secs_f64()
        );
    }

    eprintln!();
    eprintln!("Summary");
    eprintln!("  Objective:   {:.4}", result.cmo_solution.objective);
    eprintln!("  Flow cuts:   {}", result.accumulated_flow_cuts);
    eprintln!("  Violations:  {}", result.final_violations.len());
    if let Some(outcome) = &result.max_swallowing {
        for line in render_max_swallowing_summary(&outcome.diagnostic) {
            eprintln!("{line}");
        }
    }
    eprintln!("  Output:      {}", shown(&output_dir));
    Ok(())
}

/// `path` as the run prints it, without Windows' verbatim `\\?\` prefix.
fn shown(path: &Path) -> String {
    path.display()
        .to_string()
        .trim_start_matches(r"\\?\")
        .to_string()
}

/// The max swallowing lines of the Summary (ADR-011): how far the final turbining exceeds the max
/// swallowing recomputed from the final solution. The worst item and the relative excess are printed only
/// when some plant-period is counted.
fn render_max_swallowing_summary(diagnostic: &MaxSwallowingDiagnostic) -> Vec<String> {
    let mut lines = vec![format!(
        "  Swallowing:  {} plant-periods above the recomputed max swallowing bound ({} above a zero bound)",
        diagnostic.exceed_count, diagnostic.zero_bound_exceed_count
    )];
    if let Some((plant, period)) = &diagnostic.worst {
        lines.push(format!(
            "  Max excess:  {:.4} m3/s at {plant} period {period}",
            diagnostic.max_excess_m3s
        ));
        lines.push(format!(
            "  Max rel.:    {:.2}%",
            100.0 * diagnostic.max_relative_excess
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use labdessem_simulation::MaxSwallowingDiagnostic;

    use super::render_max_swallowing_summary;

    /// `study_config.json` with every required key and `extra` appended, as `labdessem run`
    /// reads it.
    #[allow(clippy::expect_used)]
    fn study_config(extra: &str) -> labdessem_io::StudyConfig {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("study_config.json");
        std::fs::write(
            &path,
            format!(
                r#"{{"FPHA": "constant_productivity", "opcao_execucao": 1, "rede": 0, "UCT": 0, "UCH": 0, "TON_Residual": 0{extra}}}"#
            ),
        )
        .expect("write study_config.json");
        labdessem_io::read_study_config(&path).expect("valid study_config.json")
    }

    #[test]
    #[cfg(feature = "highs")]
    fn each_solver_option_highs_rejects_is_named_by_its_key() {
        use std::path::Path;

        use super::stage_profiles;

        let path = Path::new("caso/study_config.json");
        for (extra, expected) in [
            (
                r#", "metodo_pl": "pontos_interiores_simplex_cmo""#,
                "caso/study_config.json: metodo_pl \"pontos_interiores_simplex_cmo\": the HiGHS \
                 backend cannot solve LPs by barrier without crossover",
            ),
            (
                r#", "perfil_solver": "grande_porte""#,
                "caso/study_config.json: perfil_solver \"grande_porte\": the HiGHS backend has no \
                 large-scale solver preset",
            ),
            (
                r#", "ajustes_cplex": {"probing": "desligado", "agregador": 1}"#,
                "caso/study_config.json: ajustes_cplex (probing=desligado agregador=1): the HiGHS \
                 backend takes no CPLEX adjustments",
            ),
        ] {
            assert_eq!(
                stage_profiles(path, &study_config(extra), None)
                    .err()
                    .as_deref(),
                Some(expected),
                "{extra}"
            );
        }
        assert!(stage_profiles(path, &study_config(""), None).is_ok());
    }

    #[test]
    #[cfg(not(feature = "highs"))]
    fn cplex_takes_every_solver_option() {
        use std::path::Path;

        use super::stage_profiles;

        let config = study_config(
            r#", "metodo_pl": "pontos_interiores_simplex_cmo", "perfil_solver": "grande_porte",
               "ajustes_cplex": {"probing": "desligado", "agregador": 1}"#,
        );
        assert!(stage_profiles(Path::new("study_config.json"), &config, None).is_ok());
    }

    #[test]
    #[cfg(feature = "highs")]
    #[allow(clippy::expect_used)]
    fn run_and_print_forwards_threads_to_highs() {
        use std::num::NonZeroU32;

        use super::run_and_print;
        use crate::fpha_integration::probe::DerivedCase;

        // HiGHS fixes its thread pool on the first solve of an OS thread and the `highs` crate
        // panics when a later solve on that thread asks for a different count, so the panic proves
        // `run_and_print` hands `threads` to the simulation, not only to the banner. Running on a
        // dedicated thread turns that panic into a value the test can check.
        let case =
            DerivedCase::new("constant_productivity").expect("derived case from examples/24Barras");
        let case_path = case.path().to_path_buf();
        let worker = std::thread::spawn(move || {
            run_and_print(&case_path, NonZeroU32::new(2))
                .expect("a run with 2 threads should succeed");
            let _ = run_and_print(&case_path, NonZeroU32::new(3));
        });

        let payload = worker
            .join()
            .expect_err("a different thread count on the same OS thread must be rejected");
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        assert!(
            message.contains("HiGHS error"),
            "expected the HiGHS thread-pool rejection, got: {message}"
        );
    }

    #[test]
    fn render_max_swallowing_summary_lists_worst_item() {
        let diagnostic = MaxSwallowingDiagnostic {
            exceed_count: 2,
            zero_bound_exceed_count: 1,
            max_excess_m3s: 2.0,
            max_relative_excess: 0.0204,
            worst: Some(("UHE-1".to_owned(), 2)),
        };

        assert_eq!(
            render_max_swallowing_summary(&diagnostic),
            [
                "  Swallowing:  2 plant-periods above the recomputed max swallowing bound (1 above a zero bound)",
                "  Max excess:  2.0000 m3/s at UHE-1 period 2",
                "  Max rel.:    2.04%",
            ]
        );
    }

    #[test]
    fn render_max_swallowing_summary_without_exceedance_is_one_line() {
        assert_eq!(
            render_max_swallowing_summary(&MaxSwallowingDiagnostic::default()),
            [
                "  Swallowing:  0 plant-periods above the recomputed max swallowing bound (0 above a zero bound)"
            ]
        );
    }
}
