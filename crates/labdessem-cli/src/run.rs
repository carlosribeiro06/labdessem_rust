use std::{
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
};

use labdessem_core::system::System;
use labdessem_io::{
    output::{write_all_results, write_fpha_computed},
    read_study_config, read_study_from_path,
};
use labdessem_simulation::{
    ExecutionOption, IterativeSimulationResult, run_simulation_with_max_swallowing,
};

use crate::{banner, conversions, fpha_integration, output_prep};

/// What `run_case` produced: the system used in the solve (with the computed FPHA injected), the
/// simulation result and the `RESULTADOS` directory the files were written to.
pub(crate) struct RunOutcome {
    #[expect(dead_code, reason = "read by the golden harness of ticket-012")]
    pub(crate) system: System,
    pub(crate) result: IterativeSimulationResult,
    pub(crate) output_dir: PathBuf,
}

/// The composition `labdessem run` executes: configuration, study, computed FPHA, solve, conversion,
/// variables and duals, and the result CSVs. The golden harness (ADR-004) calls this same function.
pub(crate) fn run_case(
    case_dir: &Path,
    threads: Option<NonZeroU32>,
) -> Result<RunOutcome, Box<dyn std::error::Error>> {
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
        write_fpha_computed(case_dir, &system, &fpha_result.plant_results)?;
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

    let output_dir = case_dir.join("RESULTADOS");
    fs::create_dir_all(&output_dir)?;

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

    Ok(RunOutcome {
        system,
        result,
        output_dir,
    })
}
