//! Terminal banner and display utilities for the labdessem CLI.

use std::io::{IsTerminal, stderr};
use std::num::NonZeroU32;

use labdessem_io::{CplexAdjustmentsOption, FphaOption, LpMethodOption, SolverPresetOption};
use labdessem_solver::{active_solver_name, active_solver_version};

/// Check if colored output should be used.
/// Returns true when stderr is connected to a TTY.
pub fn use_colors() -> bool {
    stderr().is_terminal()
}

/// Print the labdessem banner to stderr.
pub fn print_banner() {
    let colored = use_colors();
    let banner = render_banner(colored);
    eprint!("{banner}");
}

fn render_banner(use_color: bool) -> String {
    let version = env!("CARGO_PKG_VERSION");
    if use_color {
        format!(
            "\n\x1b[1;38;5;39m  ⚡ LABDESSEM\x1b[0m v{version}\n     \
             \x1b[38;5;245mHydrothermal dispatch optimization\x1b[0m\n\n"
        )
    } else {
        format!(
            "\n  ⚡ LABDESSEM v{version}\n     \
             Hydrothermal dispatch optimization\n\n"
        )
    }
}

/// Execution configuration for display.
pub struct ExecutionInfo<'a> {
    pub case_path: &'a str,
    pub execution_mode: &'a str,
    pub network_enabled: bool,
    pub uct_enabled: bool,
    pub uch_enabled: bool,
    pub fpha_mode: FphaOption,
    pub fcf_enabled: bool,
    pub ton_residual_enabled: bool,
    pub max_swallowing_enabled: bool,
    /// `metodo_pl`; the default, `automatico`, adds no flag.
    pub lp_method: LpMethodOption,
    /// `perfil_solver`; the default, `padrao`, adds no flag.
    pub solver_preset: SolverPresetOption,
    /// `ajustes_cplex`; adds a flag when it sets a key.
    pub cplex_adjustments: CplexAdjustmentsOption,
    /// `--threads N`; `None` is the automatic default and prints no line.
    pub threads: Option<NonZeroU32>,
}

/// The solver of this build, with its version when the backend reports one.
fn solver_label() -> String {
    match active_solver_version() {
        Some(version) => format!("{} {version}", active_solver_name()),
        None => active_solver_name().to_string(),
    }
}

/// Print execution configuration to stderr.
pub fn print_execution_info(info: &ExecutionInfo) {
    let colored = use_colors();
    let output = render_execution_info(info, colored);
    eprint!("{output}");
}

fn render_execution_info(info: &ExecutionInfo, use_color: bool) -> String {
    let mut flags = Vec::new();
    if info.uct_enabled {
        flags.push("UCT".to_string());
    }
    if info.uch_enabled {
        flags.push("UCH".to_string());
    }
    flags.push(format!("FPHA={}", info.fpha_mode));
    if info.fcf_enabled {
        flags.push("FCF".to_string());
    }
    if info.ton_residual_enabled {
        flags.push("TON_Residual".to_string());
    }
    if info.max_swallowing_enabled {
        flags.push("EngMax".to_string());
    }
    if info.network_enabled {
        flags.push("rede".to_string());
    }
    if info.lp_method != LpMethodOption::Automatic {
        flags.push(format!("metodo_pl={}", info.lp_method));
    }
    if info.solver_preset != SolverPresetOption::Standard {
        flags.push(format!("perfil_solver={}", info.solver_preset));
    }
    if !info.cplex_adjustments.is_empty() {
        flags.push(format!("ajustes_cplex({})", info.cplex_adjustments));
    }

    let flags_str = flags.join(", ");
    let solver = solver_label();

    // Only an explicit `--threads` is shown; the automatic default adds no line.
    if use_color {
        let threads_line = info.threads.map_or_else(String::new, |threads| {
            format!("  \x1b[38;5;245mThreads:\x1b[0m   {threads}\n")
        });
        format!(
            "\x1b[1mExecution\x1b[0m\n  \
             \x1b[38;5;245mCase:\x1b[0m      {}\n  \
             \x1b[38;5;245mSolver:\x1b[0m    {}\n\
             {}  \
             \x1b[38;5;245mMode:\x1b[0m      {}\n  \
             \x1b[38;5;245mFlags:\x1b[0m     {}\n\n",
            info.case_path, solver, threads_line, info.execution_mode, flags_str
        )
    } else {
        let threads_line = info
            .threads
            .map_or_else(String::new, |threads| format!("  Threads:   {threads}\n"));
        format!(
            "Execution\n  \
             Case:      {}\n  \
             Solver:    {}\n\
             {}  \
             Mode:      {}\n  \
             Flags:     {}\n\n",
            info.case_path, solver, threads_line, info.execution_mode, flags_str
        )
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::{ExecutionInfo, render_banner, render_execution_info, solver_label};
    use labdessem_io::{CplexAdjustmentsOption, FphaOption, LpMethodOption, SolverPresetOption};
    use labdessem_solver::active_solver_name;

    #[test]
    fn render_banner_plain_contains_version() {
        let banner = render_banner(false);
        assert!(banner.contains("LABDESSEM v"));
        assert!(!banner.contains("\x1b["));
    }

    #[test]
    fn render_banner_colored_contains_ansi() {
        let banner = render_banner(true);
        assert!(banner.contains("\x1b["));
        assert!(banner.contains("\x1b[0m"));
    }

    #[test]
    fn render_banner_contains_tagline() {
        let banner = render_banner(false);
        assert!(banner.contains("Hydrothermal dispatch optimization"));
    }

    #[test]
    fn render_banner_contains_lightning() {
        let banner = render_banner(false);
        assert!(banner.contains("⚡"));
    }

    #[test]
    fn render_execution_info_shows_enabled_flags() {
        let info = ExecutionInfo {
            case_path: "/test/path",
            execution_mode: "MILP único",
            network_enabled: false,
            uct_enabled: true,
            uch_enabled: false,
            fpha_mode: FphaOption::ConstantProductivity,
            fcf_enabled: true,
            ton_residual_enabled: false,
            max_swallowing_enabled: false,
            lp_method: LpMethodOption::Automatic,
            solver_preset: SolverPresetOption::Standard,
            cplex_adjustments: CplexAdjustmentsOption::default(),
            threads: None,
        };
        let output = render_execution_info(&info, false);
        assert!(output.contains("UCT"));
        assert!(output.contains("FCF"));
        assert!(!output.contains("UCH"));
        assert!(output.contains("FPHA=constant_productivity"));
        assert!(!output.contains("rede"));
    }

    #[test]
    fn render_execution_info_shows_fpha_mode() {
        let info = ExecutionInfo {
            case_path: "/test/path",
            execution_mode: "MILP único",
            network_enabled: false,
            uct_enabled: false,
            uch_enabled: false,
            fpha_mode: FphaOption::Computed,
            fcf_enabled: false,
            ton_residual_enabled: false,
            max_swallowing_enabled: false,
            lp_method: LpMethodOption::Automatic,
            solver_preset: SolverPresetOption::Standard,
            cplex_adjustments: CplexAdjustmentsOption::default(),
            threads: None,
        };
        let output = render_execution_info(&info, false);
        assert!(output.contains("FPHA=computed"));
    }

    #[test]
    fn render_execution_info_shows_fpha_precomputed() {
        let info = ExecutionInfo {
            case_path: "/test/path",
            execution_mode: "MILP único",
            network_enabled: false,
            uct_enabled: false,
            uch_enabled: false,
            fpha_mode: FphaOption::Precomputed,
            fcf_enabled: false,
            ton_residual_enabled: false,
            max_swallowing_enabled: false,
            lp_method: LpMethodOption::Automatic,
            solver_preset: SolverPresetOption::Standard,
            cplex_adjustments: CplexAdjustmentsOption::default(),
            threads: None,
        };
        let output = render_execution_info(&info, false);
        assert!(output.contains("FPHA=precomputed"));
    }

    #[test]
    fn render_execution_info_colored_contains_ansi() {
        let info = ExecutionInfo {
            case_path: "/test/path",
            execution_mode: "MILP único",
            network_enabled: false,
            uct_enabled: true,
            uch_enabled: false,
            fpha_mode: FphaOption::ConstantProductivity,
            fcf_enabled: false,
            ton_residual_enabled: false,
            max_swallowing_enabled: false,
            lp_method: LpMethodOption::Automatic,
            solver_preset: SolverPresetOption::Standard,
            cplex_adjustments: CplexAdjustmentsOption::default(),
            threads: None,
        };
        let output = render_execution_info(&info, true);
        assert!(output.contains("\x1b[1m"));
        assert!(output.contains("\x1b[0m"));
    }

    #[test]
    fn render_execution_info_shows_case_and_mode() {
        let info = ExecutionInfo {
            case_path: "/my/case",
            execution_mode: "LP iterativo",
            network_enabled: false,
            uct_enabled: false,
            uch_enabled: false,
            fpha_mode: FphaOption::ConstantProductivity,
            fcf_enabled: false,
            ton_residual_enabled: false,
            max_swallowing_enabled: false,
            lp_method: LpMethodOption::Automatic,
            solver_preset: SolverPresetOption::Standard,
            cplex_adjustments: CplexAdjustmentsOption::default(),
            threads: None,
        };
        let output = render_execution_info(&info, false);
        assert!(output.contains("/my/case"));
        assert!(output.contains("LP iterativo"));
        assert!(output.contains(&format!("Solver:    {}\n", solver_label())));
    }

    fn info_with_threads(threads: Option<NonZeroU32>) -> ExecutionInfo<'static> {
        ExecutionInfo {
            case_path: "/my/case",
            execution_mode: "LP iterativo",
            network_enabled: false,
            uct_enabled: false,
            uch_enabled: false,
            fpha_mode: FphaOption::ConstantProductivity,
            fcf_enabled: false,
            ton_residual_enabled: false,
            max_swallowing_enabled: false,
            lp_method: LpMethodOption::Automatic,
            solver_preset: SolverPresetOption::Standard,
            cplex_adjustments: CplexAdjustmentsOption::default(),
            threads,
        }
    }

    #[test]
    fn render_execution_info_flags_only_a_non_default_lp_method() {
        let automatic = render_execution_info(&info_with_threads(None), false);
        assert!(!automatic.contains("metodo_pl"), "{automatic:?}");

        let info = ExecutionInfo {
            lp_method: LpMethodOption::BarrierWithoutCrossover,
            ..info_with_threads(None)
        };
        let output = render_execution_info(&info, false);
        assert!(
            output.contains("FPHA=constant_productivity, metodo_pl=pontos_interiores\n"),
            "{output:?}"
        );
    }

    #[test]
    fn render_execution_info_flags_a_non_default_preset_and_each_cplex_adjustment() {
        use labdessem_io::solver_config::MipStartAlgorithmOption;

        let default = render_execution_info(&info_with_threads(None), false);
        assert!(!default.contains("perfil_solver"), "{default:?}");
        assert!(!default.contains("ajustes_cplex"), "{default:?}");

        let info = ExecutionInfo {
            solver_preset: SolverPresetOption::LargeScale,
            cplex_adjustments: CplexAdjustmentsOption {
                algoritmo_raiz_milp: Some(MipStartAlgorithmOption::Dual),
                enfase_numerica: Some(true),
                ..CplexAdjustmentsOption::default()
            },
            ..info_with_threads(None)
        };
        let output = render_execution_info(&info, false);
        assert!(
            output.contains(
                "FPHA=constant_productivity, perfil_solver=grande_porte, \
                 ajustes_cplex(algoritmo_raiz_milp=simplex_dual enfase_numerica=1)\n"
            ),
            "{output:?}"
        );
    }

    #[test]
    fn render_execution_info_shows_threads_aligned_below_solver() {
        let info = info_with_threads(NonZeroU32::new(4));
        let solver = solver_label();
        assert!(render_execution_info(&info, false).contains(&format!(
            "\n  Solver:    {solver}\n  Threads:   4\n  Mode:      "
        )));
        assert!(render_execution_info(&info, true).contains(&format!(
            "\x1b[38;5;245mSolver:\x1b[0m    {solver}\n  \x1b[38;5;245mThreads:\x1b[0m   4\n  \x1b[38;5;245mMode:"
        )));
    }

    #[test]
    fn render_execution_info_omits_threads_when_automatic() {
        let info = info_with_threads(None);
        for use_color in [false, true] {
            let output = render_execution_info(&info, use_color);
            assert!(!output.contains("Threads"), "{output:?}");
            assert!(
                output.contains(&format!("{}\n  ", solver_label())),
                "{output:?}"
            );
        }
    }

    #[test]
    fn solver_label_names_the_solver_of_the_build() {
        let expected = if cfg!(feature = "highs") {
            "HiGHS"
        } else {
            "CPLEX"
        };
        assert_eq!(active_solver_name(), expected);
        assert!(solver_label().starts_with(expected), "{}", solver_label());
    }
}
