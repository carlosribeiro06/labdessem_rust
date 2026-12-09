//! Per-solve solver statistics output.

use std::fmt::{self, Write as _};
use std::path::Path;

use crate::error::IoError;

use super::{SolveStatisticsDto, csv_with_header, write_csv_file};

/// File name of the solver statistics, in the run's output directory.
pub const SOLVER_STATISTICS_FILE: &str = "estatisticas_solver.csv";

/// Write one row per solve of the run to [`SOLVER_STATISTICS_FILE`], in the order the solves
/// ran. A value the solver does not supply is an empty cell. The file holds times, so it changes
/// from run to run.
///
/// Columns:
/// - `Etapa`, `Iteracao`: the step of `resultado_processo_iter.csv` the solve belongs to
/// - `Resolucao`: `ETAPA` (the stage's model), `COM_FOLGAS` (with slacks, after the stage's
///   model was infeasible) or `DIAGNOSTICO_ENGOLIMENTO_MAXIMO`
/// - `NumeroRestricoes`, `NumeroVariaveis`, `NumeroNaoNulos`, `NumeroVariaveisInteiras`: the
///   model as loaded into the solver
/// - `StatusSolucao`: `OPTIMAL` or the solver error (`INFEASIBLE`, `DETERMINISTIC_TIME_LIMIT`,
///   ...)
/// - `TempoResolucaoSeg`, `TempoDeterministicoTicks`, `IteracoesSimplex`, `IteracoesBarreira`,
///   `NosMip`, `GapRelativoMip`: what the solver reported
pub fn write_solver_statistics_csv(
    solves: &[SolveStatisticsDto],
    output_dir: impl AsRef<Path>,
) -> Result<(), IoError> {
    let mut csv = csv_with_header(
        "Etapa;Iteracao;Resolucao;NumeroRestricoes;NumeroVariaveis;NumeroNaoNulos;\
         NumeroVariaveisInteiras;StatusSolucao;TempoResolucaoSeg;TempoDeterministicoTicks;\
         IteracoesSimplex;IteracoesBarreira;NosMip;GapRelativoMip",
        &[
            ("Etapa", "etapa do processo iterativo"),
            ("Iteracao", "numero da iteracao dentro da etapa"),
            (
                "Resolucao",
                "ETAPA (modelo da etapa), COM_FOLGAS (com folgas, apos o modelo da etapa ser \
                 inviavel) ou DIAGNOSTICO_ENGOLIMENTO_MAXIMO",
            ),
            (
                "NumeroRestricoes",
                "restricoes do problema enviado ao solver",
            ),
            ("NumeroVariaveis", "variaveis do problema enviado ao solver"),
            (
                "NumeroNaoNulos",
                "coeficientes nao nulos da matriz de restricoes, como o labdessem a monta",
            ),
            ("NumeroVariaveisInteiras", "variaveis inteiras (binarias)"),
            (
                "StatusSolucao",
                "OPTIMAL ou o erro do solver (INFEASIBLE, DETERMINISTIC_TIME_LIMIT, ...)",
            ),
            ("TempoResolucaoSeg", "tempo de resolucao em segundos"),
            (
                "TempoDeterministicoTicks",
                "tempo deterministico em ticks (CPLEX); vazio quando o solver nao informa",
            ),
            (
                "IteracoesSimplex",
                "iteracoes simplex (no MILP, as de toda a arvore); vazio quando o solver nao \
                 informa",
            ),
            (
                "IteracoesBarreira",
                "iteracoes de pontos interiores de um LP; vazio quando o solver nao informa",
            ),
            (
                "NosMip",
                "nos da arvore de branch-and-bound do MILP; vazio quando o solver nao informa",
            ),
            (
                "GapRelativoMip",
                "gap relativo do MILP ao final (fracao); vazio sem solucao inteira ou quando o \
                 solver nao informa",
            ),
        ],
    );

    for solve in solves {
        // Formatting into a `String` cannot fail.
        let _ = writeln!(
            csv,
            "{};{};{};{};{};{};{};{};{:.6};{:.6};{};{};{};{:.6}",
            solve.stage.label(),
            solve.iteration,
            solve.kind.label(),
            solve.rows,
            solve.columns,
            solve.nonzeros,
            solve.integer_columns,
            solve.status,
            solve.solve_time_seconds,
            Cell(solve.deterministic_ticks),
            Cell(solve.simplex_iterations),
            Cell(solve.barrier_iterations),
            Cell(solve.mip_nodes),
            Cell(solve.mip_relative_gap),
        );
    }

    write_csv_file(output_dir.as_ref().join(SOLVER_STATISTICS_FILE), csv)?;
    Ok(())
}

/// A cell that is empty for `None` and otherwise formats its value with the caller's format
/// options (`{:.6}` reaches the `f64`).
struct Cell<T>(Option<T>);

impl<T: fmt::Display> fmt::Display for Cell<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(value) => value.fmt(f),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::{SOLVER_STATISTICS_FILE, write_solver_statistics_csv};
    use crate::output::{IterationStageLabel, SolveKindLabel, SolveStatisticsDto};

    #[test]
    fn each_solve_is_a_row_and_what_the_solver_does_not_supply_is_an_empty_cell() {
        let dir = tempfile::TempDir::new().unwrap();
        let infeasible_milp = SolveStatisticsDto {
            stage: IterationStageLabel::Milp,
            iteration: 1,
            kind: SolveKindLabel::Stage,
            rows: 120,
            columns: 80,
            nonzeros: 450,
            integer_columns: 24,
            status: "INFEASIBLE",
            solve_time_seconds: 1.25,
            deterministic_ticks: Some(310.5),
            simplex_iterations: Some(37),
            barrier_iterations: None,
            mip_nodes: Some(3),
            mip_relative_gap: None,
        };
        let with_slacks = SolveStatisticsDto {
            kind: SolveKindLabel::WithSlacks,
            status: "OPTIMAL",
            columns: 96,
            mip_relative_gap: Some(0.0001),
            ..infeasible_milp.clone()
        };
        let highs_lp = SolveStatisticsDto {
            stage: IterationStageLabel::LpCalcCmo,
            kind: SolveKindLabel::Stage,
            integer_columns: 0,
            status: "OPTIMAL",
            solve_time_seconds: 0.5,
            deterministic_ticks: None,
            simplex_iterations: None,
            mip_nodes: None,
            mip_relative_gap: None,
            ..infeasible_milp.clone()
        };

        write_solver_statistics_csv(&[infeasible_milp, with_slacks, highs_lp], dir.path()).unwrap();

        let contents = std::fs::read_to_string(dir.path().join(SOLVER_STATISTICS_FILE)).unwrap();
        let rows: Vec<&str> = contents
            .lines()
            .skip_while(|line| !line.starts_with("Etapa;"))
            .collect();
        assert_eq!(
            rows,
            [
                "Etapa;Iteracao;Resolucao;NumeroRestricoes;NumeroVariaveis;NumeroNaoNulos;\
                 NumeroVariaveisInteiras;StatusSolucao;TempoResolucaoSeg;\
                 TempoDeterministicoTicks;IteracoesSimplex;IteracoesBarreira;NosMip;\
                 GapRelativoMip",
                "MILP;1;ETAPA;120;80;450;24;INFEASIBLE;1.250000;310.500000;37;;3;",
                "MILP;1;COM_FOLGAS;120;96;450;24;OPTIMAL;1.250000;310.500000;37;;3;0.000100",
                "LP-CALC-CMO;1;ETAPA;120;80;450;0;OPTIMAL;0.500000;;;;;",
            ]
        );
    }
}
