use std::{
    error::Error,
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
};

#[cfg(test)]
use labdessem_core::system::System;
use labdessem_io::{
    StudyConfig,
    output::{
        OutputPlan, prepare_output_dir, record_failure, remove_partial_marker, write_all_results,
        write_complete_marker, write_fpha_computed,
    },
    read_study_config, read_study_from_path,
};
use labdessem_simulation::{
    ExecutionOption, IterativeSimulationResult, run_simulation_with_max_swallowing,
};

use crate::{banner, conversions, fpha_integration, output_prep};

/// What `run_case` produced: the system used in the solve (with the computed FPHA injected), the
/// simulation result and the `RESULTADOS` directory the files were written to.
pub(crate) struct RunOutcome {
    #[cfg(test)]
    pub(crate) system: System,
    pub(crate) result: IterativeSimulationResult,
    pub(crate) output_dir: PathBuf,
}

/// The composition `labdessem run` executes: configuration, study, computed FPHA, solve, conversion,
/// variables and duals, and the result CSVs. The golden harness (ADR-004) calls this same function.
///
/// A failure after the output directory check is recorded in `execucao.partial` and the original
/// error is returned.
pub(crate) fn run_case(
    case_dir: &Path,
    threads: Option<NonZeroU32>,
) -> Result<RunOutcome, Box<dyn Error>> {
    let config_path = case_dir.join("study_config.json");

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
    let display_path = fs::canonicalize(case_dir).unwrap_or_else(|_| case_dir.to_path_buf());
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
        threads,
    });

    let output_dir = case_dir.join("RESULTADOS");
    let outcome = prepare_output_dir(&output_dir)
        .map_err(Box::<dyn Error>::from)
        .and_then(|()| execute(case_dir, &config, execution_option, threads, &output_dir));
    if let Err(error) = &outcome
        && let Err(marker_error) = record_failure(&output_dir, error.as_ref())
    {
        eprintln!("Warning: {marker_error}");
    }
    outcome
}

fn execute(
    case_dir: &Path,
    config: &StudyConfig,
    execution_option: ExecutionOption,
    threads: Option<NonZeroU32>,
    output_dir: &Path,
) -> Result<RunOutcome, Box<dyn Error>> {
    eprintln!("Reading input data...");
    let mut system = read_study_from_path(case_dir)?;

    eprintln!(
        "Loaded: {} submarkets, {} thermal plants, {} hydro plants",
        system.submarkets.len(),
        system.thermal_plants.len(),
        system.hydro_plants.len(),
    );

    if config.fpha.is_computed() {
        eprintln!("Computing FPHA hyperplanes from VHA geometry...");
        let fpha_result = fpha_integration::compute_fpha(case_dir, &system)?;
        fpha_integration::finalize_fpha_injection(&mut system, &fpha_result.plant_results)?;
        write_fpha_computed(output_dir, &system, &fpha_result.plant_results)?;
        eprintln!(
            "  Processed {} plants, {} skipped",
            fpha_result.plants_processed, fpha_result.plants_skipped
        );
    }

    eprintln!("Solving...");
    let network_enabled = config.rede != 0;
    let max_swallowing_enabled = config.max_swallowing != 0;
    let result = run_simulation_with_max_swallowing(
        &system,
        network_enabled,
        execution_option,
        max_swallowing_enabled,
        threads,
    )?;

    let output_data = conversions::convert_to_output_data(&system, &result);

    eprintln!("Writing output files...");

    let variable_values =
        output_prep::build_variable_values(&system, &result.cmo_solution, &result.cmo_columns);
    let constraint_duals = output_prep::build_constraint_duals(
        &system,
        &result.cmo_solution,
        &result.cmo_columns,
        &result.cmo_rows,
    )?;

    write_all_results(
        &system,
        &output_data,
        &variable_values,
        &constraint_duals,
        output_dir,
        network_enabled,
        result.max_swallowing.as_ref().map(|outcome| &outcome.used),
    )?;
    write_complete_marker(output_dir, &OutputPlan::from_config(config))?;

    if let Err(error) = remove_partial_marker(output_dir) {
        eprintln!("Warning: {error}");
    }

    Ok(RunOutcome {
        #[cfg(test)]
        system,
        result,
        output_dir: output_dir.to_path_buf(),
    })
}
