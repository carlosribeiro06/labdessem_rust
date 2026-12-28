//! Process iteration reporting output.

use std::{
    io::{self, Write},
    path::Path,
};

use crate::error::IoError;

use super::{
    IterationReportDto, OutputFile,
    common::{write_atomic, write_csv_header},
};

/// Write process iteration report to CSV.
///
/// Output file: `resultado_processo_iter.csv`
///
/// Columns:
/// - `Etapa`: iteration stage label
/// - `Iteracao`: iteration number within stage
/// - `NumeroRestricoes`: constraint count
/// - `NumeroVariaveis`: variable count
/// - `ValorFuncaoObjetivo`: objective value in R$
/// - `StatusSolucao`: solution status
/// - `TempoResolucaoSeg`: solve time in seconds
pub fn write_process_iterations_csv(
    steps: &[IterationReportDto],
    output_dir: impl AsRef<Path>,
) -> Result<(), IoError> {
    let path = output_dir
        .as_ref()
        .join(OutputFile::ProcessIterations.file_name());
    write_atomic(&path, |writer| write_process_iterations_rows(writer, steps))
}

fn write_process_iterations_rows<W: Write>(
    writer: &mut W,
    steps: &[IterationReportDto],
) -> io::Result<()> {
    write_csv_header(
        writer,
        "Etapa;Iteracao;NumeroRestricoes;NumeroVariaveis;ValorFuncaoObjetivo;StatusSolucao;TempoResolucaoSeg",
        &[
            ("Etapa", "etapa do processo iterativo"),
            ("Iteracao", "numero da iteracao dentro da etapa"),
            (
                "NumeroRestricoes",
                "quantidade de restricoes do problema resolvido",
            ),
            (
                "NumeroVariaveis",
                "quantidade de variaveis do problema resolvido",
            ),
            ("ValorFuncaoObjetivo", "valor da funcao objetivo em R$"),
            ("StatusSolucao", "status retornado para a solucao"),
            ("TempoResolucaoSeg", "tempo de resolucao em segundos"),
        ],
    )?;

    for step in steps {
        writeln!(
            writer,
            "{};{};{};{};{:.6};{};{:.6}",
            step.stage.label(),
            step.iteration,
            step.constraint_count,
            step.variable_count,
            step.objective_value,
            step.solution_status,
            step.solve_time_seconds
        )?;
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::write_process_iterations_csv;
    use crate::output::{IterationReportDto, IterationStageLabel};

    fn step(
        stage: IterationStageLabel,
        iteration: usize,
        constraint_count: usize,
        variable_count: usize,
        objective_value: f64,
        solve_time_seconds: f64,
    ) -> IterationReportDto {
        IterationReportDto {
            stage,
            iteration,
            variable_count,
            constraint_count,
            objective_value,
            solution_status: "Optimal".to_string(),
            solve_time_seconds,
            violation_count: 0,
        }
    }

    #[test]
    fn process_iterations_csv_is_pinned() {
        let temp_dir = TempDir::new().unwrap();
        let steps = [
            step(IterationStageLabel::Lp, 1, 120, 80, 1234.5, 0.123_456_5),
            step(IterationStageLabel::Milp, 2, 130, 85, -50.25, 12.0),
        ];

        write_process_iterations_csv(&steps, temp_dir.path()).unwrap();

        let contents = fs::read_to_string(temp_dir.path().join("resultado_processo_iter.csv"))
            .expect("read file");
        assert_eq!(
            contents,
            "ONS - Operador Nacional do Sistema Eletrico\nLabDessem\n\nDescricao das colunas:\n\
             Etapa: etapa do processo iterativo\n\
             Iteracao: numero da iteracao dentro da etapa\n\
             NumeroRestricoes: quantidade de restricoes do problema resolvido\n\
             NumeroVariaveis: quantidade de variaveis do problema resolvido\n\
             ValorFuncaoObjetivo: valor da funcao objetivo em R$\n\
             StatusSolucao: status retornado para a solucao\n\
             TempoResolucaoSeg: tempo de resolucao em segundos\n\
             \n\
             Etapa;Iteracao;NumeroRestricoes;NumeroVariaveis;ValorFuncaoObjetivo;StatusSolucao;TempoResolucaoSeg\n\
             LP;1;120;80;1234.500000;Optimal;0.123456\n\
             MILP;2;130;85;-50.250000;Optimal;12.000000\n"
        );
    }
}
