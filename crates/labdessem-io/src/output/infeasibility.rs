//! Infeasibility result writers.

use std::{
    io::{self, Write},
    path::Path,
};

use crate::error::IoError;
use crate::output::{
    NetworkInfeasibilityDto, OperationalLimitInfeasibilityDto, OutputFile,
    common::{write_atomic, write_csv_header},
    operational_limit_variable_label,
};

/// Write network infeasibilities to CSV.
pub fn write_network_infeasibility_csv(
    infeasibilities: &[NetworkInfeasibilityDto],
    output_dir: &Path,
) -> Result<(), IoError> {
    let path = output_dir.join(OutputFile::NetworkInfeasibility.file_name());
    write_atomic(&path, |writer| {
        write_network_infeasibility_rows(writer, infeasibilities)
    })
}

fn write_network_infeasibility_rows<W: Write>(
    writer: &mut W,
    infeasibilities: &[NetworkInfeasibilityDto],
) -> io::Result<()> {
    write_csv_header(
        writer,
        "Estagio;Iteracao;Periodo;Ramo;Violacao_MW",
        &[
            ("Estagio", "estagio do processo iterativo"),
            ("Iteracao", "numero da iteracao"),
            ("Periodo", "periodo original"),
            ("Ramo", "identificador do ramo violado"),
            ("Violacao_MW", "magnitude da violacao em MW"),
        ],
    )?;

    for record in infeasibilities {
        writeln!(
            writer,
            "{};{};{};{};{:.4}",
            record.stage.label(),
            record.iteration,
            record.period,
            record.branch_name,
            record.violation_mw
        )?;
    }

    Ok(())
}

/// Write operational limit infeasibilities to CSV.
pub fn write_operational_limit_infeasibility_csv(
    infeasibilities: &[OperationalLimitInfeasibilityDto],
    output_dir: &Path,
) -> Result<(), IoError> {
    let path = output_dir.join(OutputFile::OperationalLimitInfeasibility.file_name());
    write_atomic(&path, |writer| {
        write_operational_limit_infeasibility_rows(writer, infeasibilities)
    })
}

fn write_operational_limit_infeasibility_rows<W: Write>(
    writer: &mut W,
    infeasibilities: &[OperationalLimitInfeasibilityDto],
) -> io::Result<()> {
    write_csv_header(
        writer,
        "Estagio;Iteracao;Periodo;CodigoUsina;NomeUsina;Variavel;Unidade;ViolacaoInf;ViolacaoSup",
        &[
            ("Estagio", "estagio do processo iterativo"),
            ("Iteracao", "numero da iteracao"),
            ("Periodo", "periodo original"),
            ("CodigoUsina", "codigo da usina"),
            ("NomeUsina", "nome da usina"),
            ("Variavel", "variavel do limite operativo"),
            ("Unidade", "unidade de medida da variavel"),
            ("ViolacaoInf", "violacao do limite inferior"),
            ("ViolacaoSup", "violacao do limite superior"),
        ],
    )?;

    for record in infeasibilities {
        writeln!(
            writer,
            "{};{};{};{};{};{};{};{:.4};{:.4}",
            record.stage.label(),
            record.iteration,
            record.period,
            record.plant_code,
            record.plant_name,
            operational_limit_variable_label(record.variable),
            record.unit,
            record.lower_violation,
            record.upper_violation
        )?;
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::output::{IterationStageLabel, OperationalLimitInfeasibilityDto};
    use labdessem_core::system::OperationalLimitVariable;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn write_network_infeasibility_csv_creates_file() {
        let temp_dir = TempDir::new().unwrap();
        let infeasibilities = vec![NetworkInfeasibilityDto {
            stage: IterationStageLabel::Milp,
            iteration: 1,
            period: 5,
            branch_name: "L01-02".to_string(),
            violation_mw: 12.5,
        }];

        let result = write_network_infeasibility_csv(&infeasibilities, temp_dir.path());
        assert!(result.is_ok());

        let file_path = temp_dir.path().join("resultado_inviabilidade_rede.csv");
        assert!(file_path.exists());

        let contents = fs::read_to_string(file_path).unwrap();
        assert!(contents.contains("MILP;1;5;L01-02;12.5000"));
    }

    #[test]
    fn write_operational_limit_infeasibility_csv_creates_file() {
        let temp_dir = TempDir::new().unwrap();
        let infeasibilities = vec![OperationalLimitInfeasibilityDto {
            stage: IterationStageLabel::LpFixed,
            iteration: 2,
            period: 10,
            plant_code: 123,
            plant_name: "PLANT_A".to_string(),
            variable: OperationalLimitVariable::Generation,
            unit: "MW",
            lower_violation: 5.0,
            upper_violation: 0.0,
        }];

        let result = write_operational_limit_infeasibility_csv(&infeasibilities, temp_dir.path());
        assert!(result.is_ok());

        let file_path = temp_dir.path().join("resultado_inviabilidade_lim.csv");
        assert!(file_path.exists());

        let contents = fs::read_to_string(file_path).unwrap();
        assert_eq!(
            contents,
            "ONS - Operador Nacional do Sistema Eletrico\nLabDessem\n\nDescricao das colunas:\n\
             Estagio: estagio do processo iterativo\n\
             Iteracao: numero da iteracao\n\
             Periodo: periodo original\n\
             CodigoUsina: codigo da usina\n\
             NomeUsina: nome da usina\n\
             Variavel: variavel do limite operativo\n\
             Unidade: unidade de medida da variavel\n\
             ViolacaoInf: violacao do limite inferior\n\
             ViolacaoSup: violacao do limite superior\n\
             \n\
             Estagio;Iteracao;Periodo;CodigoUsina;NomeUsina;Variavel;Unidade;ViolacaoInf;ViolacaoSup\n\
             LP-FIXED;2;10;123;PLANT_A;GER;MW;5.0000;0.0000\n"
        );
    }
}
