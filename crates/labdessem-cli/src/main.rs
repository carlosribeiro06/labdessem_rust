use std::{
    env,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::ExitCode,
};

use labdessem_simulation::MaxSwallowingDiagnostic;

mod args;
mod banner;
mod conversions;
mod fpha_integration;
#[cfg(test)]
mod golden_tests;
mod logging;
mod output_prep;
mod run;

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

fn print_help() {
    println!("labdessem - Hydrothermal dispatch optimization");
    println!();
    println!("USAGE:");
    println!("    labdessem <COMMAND>");
    println!();
    println!("COMMANDS:");
    println!("    run [CASE_DIR] [--threads N]");
    println!("                      Run simulation for a study case");
    println!("                      If CASE_DIR is omitted, uses current directory");
    println!("                      --threads N sets the HiGHS solver threads");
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
    println!("    --threads N    Number of threads the HiGHS solver uses (N >= 1;");
    println!("                   also --threads=N). Default: HiGHS automatic,");
    println!("                   half the logical CPUs rounded up. Only the solver");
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

fn run_and_print(
    case_path: &Path,
    threads: Option<NonZeroU32>,
) -> Result<(), Box<dyn std::error::Error>> {
    let outcome = run::run_case(case_path, threads)?;
    let result = &outcome.result;
    let output_dir = &outcome.output_dir;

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
        let phases = &step.phase_times;
        eprintln!(
            "    phases: build {:.3}s | template {:.3}s | solver {:.3}s | extract {:.3}s | relaxed {}",
            phases.model_build.as_secs_f64(),
            phases.template.as_secs_f64(),
            phases.solver.as_secs_f64(),
            phases.extraction.as_secs_f64(),
            phases.relaxed_resolves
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
    eprintln!(
        "  Output:      {}",
        output_dir.display().to_string().trim_start_matches(r"\\?\")
    );
    Ok(())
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
    use std::num::NonZeroU32;

    use labdessem_simulation::MaxSwallowingDiagnostic;

    use super::{render_max_swallowing_summary, run_and_print};
    use crate::fpha_integration::probe::fast_case;

    #[test]
    #[allow(clippy::expect_used)]
    fn run_and_print_forwards_threads_to_highs() {
        // HiGHS fixes its thread pool on the first solve of an OS thread and the `highs` crate
        // panics when a later solve on that thread asks for a different count, so the panic proves
        // `run_and_print` hands `threads` to the simulation, not only to the banner. Running on a
        // dedicated thread turns that panic into a value the test can check.
        let case = fast_case("constant_productivity").expect("derived case from examples/24Barras");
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
