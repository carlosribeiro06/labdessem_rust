//! Network output writers.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

use labdessem_core::system::System;

use crate::error::IoError;
use crate::output::common::write_atomic;
use crate::output::{
    AddedFlowCutLineDto, CmbRecordDto, LineFlowResultDto, OutputFile, average_internal_values,
    original_period_internal_indices,
};

/// Write network flow results to CSV.
///
/// Produces `resultado_rede.csv` with columns:
/// `Linha;BarraDe;BarraPara;Periodo;FluxoMW;LimiteMW;Violacao`
pub fn write_network_csv(
    line_flows: &[LineFlowResultDto],
    output_dir: impl AsRef<Path>,
) -> Result<(), IoError> {
    let path = output_dir.as_ref().join(OutputFile::Network.file_name());
    write_atomic(&path, |writer| {
        writeln!(
            writer,
            "Linha;BarraDe;BarraPara;Periodo;FluxoMW;LimiteMW;Violacao"
        )?;

        for flow in line_flows {
            writeln!(
                writer,
                "{};{};{};{};{:.4};{:.4};{}",
                flow.branch_name,
                flow.from_bus_name,
                flow.to_bus_name,
                flow.original_period,
                flow.flow_mw,
                flow.limit_mw,
                i32::from(flow.violated)
            )?;
        }

        Ok(())
    })
}

/// Write added flow cut lines to CSV.
///
/// Produces `resultado_linhas_adicionadas.csv` with columns:
/// `NomeLinha;CodigoLinha;BarraDe;BarraPara;FluxoMW;CapacidadeMW`
pub fn write_added_flow_cut_lines_csv(
    added_lines: &[AddedFlowCutLineDto],
    output_dir: impl AsRef<Path>,
) -> Result<(), IoError> {
    let path = output_dir
        .as_ref()
        .join(OutputFile::AddedFlowCutLines.file_name());
    write_atomic(&path, |writer| {
        writeln!(
            writer,
            "NomeLinha;CodigoLinha;BarraDe;BarraPara;FluxoMW;CapacidadeMW"
        )?;

        for line in added_lines {
            writeln!(
                writer,
                "{};{};{};{};{:.4};{:.4}",
                line.branch_name,
                line.branch_id,
                line.from_bus_id,
                line.to_bus_id,
                line.flow_mw,
                line.limit_mw
            )?;
        }

        Ok(())
    })
}

/// Write nodal marginal costs (CMB) to CSV.
///
/// Produces `resultado_cmobar.csv` with columns:
/// `Periodo;CodigoBarra;NomeBarra;Submercado;CMB`
///
/// `cmb_records` carry the raw LP value per internal period (R$/MW per internal period).
/// Each row is one original period (numbered from 1) and one bus of `system.buses` that has
/// records, with the CMB in R$/MWh: the raw value divided by the internal period duration and
/// averaged over the internal periods of the original period, weighted by duration.
///
/// # Errors
/// Returns `IoError::InvalidData` when a record names a bus outside `system.buses` or a period
/// outside the horizon, or when a bus with records lacks one for some internal period.
pub fn write_cmb_csv(
    system: &System,
    cmb_records: &[CmbRecordDto],
    output_dir: impl AsRef<Path>,
) -> Result<(), IoError> {
    let periods = system.horizon.periods;
    let bus_position: HashMap<usize, usize> = system
        .buses
        .iter()
        .enumerate()
        .map(|(position, bus)| (bus.id.0, position))
        .collect();
    let mut records: Vec<Option<&CmbRecordDto>> = vec![None; system.buses.len() * periods];
    for record in cmb_records {
        let position = bus_position
            .get(&record.bus_id)
            .filter(|_| record.period < periods)
            .ok_or_else(|| {
                IoError::invalid_data(format!(
                    "CMB record for bus {} in internal period {} is outside the system",
                    record.bus_id, record.period
                ))
            })?;
        records[position * periods + record.period] = Some(record);
    }

    let mut published = Vec::new();
    for position in 0..system.buses.len() {
        let bus_records = &records[position * periods..][..periods];
        let Some(first) = bus_records.iter().find_map(|record| *record) else {
            continue;
        };
        if let Some(gap) = bus_records.iter().position(Option::is_none) {
            return Err(IoError::invalid_data(format!(
                "CMB record for bus {} lacks internal period {gap}",
                first.bus_id
            )));
        }
        published.push((position, first));
    }

    let path = output_dir.as_ref().join(OutputFile::Cmb.file_name());
    write_atomic(&path, |writer| {
        writeln!(writer, "Periodo;CodigoBarra;NomeBarra;Submercado;CMB")?;

        for original_period in 1..=system.horizon.original_periods {
            let internal_periods = original_period_internal_indices(system, original_period);
            for &(position, first) in &published {
                let bus_records = &records[position * periods..][..periods];
                let cmb = average_internal_values(system, &internal_periods, |period| {
                    // Every slot of a published bus is filled: the gap check above rejects the rest.
                    bus_records[period].map_or(0.0, |record| record.cmb)
                        / system.horizon.period_duration_hours
                });
                writeln!(
                    writer,
                    "{};{};{};{};{:.4}",
                    original_period, first.bus_id, first.bus_name, first.submarket_name, cmb
                )?;
            }
        }

        Ok(())
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use labdessem_core::system::StudyHorizon;
    use labdessem_core::test_support::{minimal_bus, two_bus_congested_system};
    use std::fs;

    fn read_file_lines(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .expect("read file")
            .lines()
            .map(std::string::ToString::to_string)
            .collect()
    }

    #[test]
    fn write_network_csv_produces_correct_format() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");

        let flows = vec![
            LineFlowResultDto {
                branch_name: "L1".to_string(),
                from_bus_name: "B1".to_string(),
                to_bus_name: "B2".to_string(),
                original_period: 1,
                flow_mw: 150.0,
                limit_mw: 200.0,
                violated: false,
            },
            LineFlowResultDto {
                branch_name: "L2".to_string(),
                from_bus_name: "B2".to_string(),
                to_bus_name: "B3".to_string(),
                original_period: 2,
                flow_mw: 250.0,
                limit_mw: 200.0,
                violated: true,
            },
        ];

        write_network_csv(&flows, temp_dir.path()).expect("write network csv");

        let lines = read_file_lines(&temp_dir.path().join("resultado_rede.csv"));
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "Linha;BarraDe;BarraPara;Periodo;FluxoMW;LimiteMW;Violacao"
        );
        assert_eq!(lines[1], "L1;B1;B2;1;150.0000;200.0000;0");
        assert_eq!(lines[2], "L2;B2;B3;2;250.0000;200.0000;1");
    }

    #[test]
    fn write_added_flow_cut_lines_csv_produces_correct_format() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");

        let added_lines = vec![
            AddedFlowCutLineDto {
                branch_name: "L1".to_string(),
                branch_id: 0,
                from_bus_id: 0,
                to_bus_id: 1,
                flow_mw: 150.0,
                limit_mw: 200.0,
            },
            AddedFlowCutLineDto {
                branch_name: "L2".to_string(),
                branch_id: 1,
                from_bus_id: 1,
                to_bus_id: 2,
                flow_mw: 250.0,
                limit_mw: 200.0,
            },
        ];

        write_added_flow_cut_lines_csv(&added_lines, temp_dir.path())
            .expect("write added flow cut lines csv");

        let lines = read_file_lines(&temp_dir.path().join("resultado_linhas_adicionadas.csv"));
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "NomeLinha;CodigoLinha;BarraDe;BarraPara;FluxoMW;CapacidadeMW"
        );
        assert_eq!(lines[1], "L1;0;0;1;150.0000;200.0000");
        assert_eq!(lines[2], "L2;1;1;2;250.0000;200.0000");
    }

    fn cmb_dto(period: usize, bus_id: usize, cmb: f64) -> CmbRecordDto {
        CmbRecordDto {
            period,
            bus_id,
            bus_name: format!("BUS-{bus_id}"),
            submarket_name: "SBM-1".to_string(),
            cmb,
        }
    }

    #[test]
    fn write_cmb_csv_produces_correct_format() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let system = two_bus_congested_system(true);

        let cmb_records = vec![
            CmbRecordDto {
                period: 0,
                bus_id: 1,
                bus_name: "BUS1".to_string(),
                submarket_name: "SE".to_string(),
                cmb: 61.725,
            },
            CmbRecordDto {
                period: 1,
                bus_id: 1,
                bus_name: "BUS1".to_string(),
                submarket_name: "SE".to_string(),
                cmb: 61.725,
            },
            CmbRecordDto {
                period: 0,
                bus_id: 2,
                bus_name: "BUS2".to_string(),
                submarket_name: "S".to_string(),
                cmb: 117.28,
            },
            CmbRecordDto {
                period: 1,
                bus_id: 2,
                bus_name: "BUS2".to_string(),
                submarket_name: "S".to_string(),
                cmb: 117.28,
            },
        ];

        write_cmb_csv(&system, &cmb_records, temp_dir.path()).expect("write cmb csv");

        let lines = read_file_lines(&temp_dir.path().join("resultado_cmobar.csv"));
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "Periodo;CodigoBarra;NomeBarra;Submercado;CMB");
        assert_eq!(lines[1], "1;1;BUS1;SE;123.4500");
        assert_eq!(lines[2], "1;2;BUS2;S;234.5600");
    }

    #[test]
    fn write_cmb_csv_reports_rs_per_mwh_per_original_period() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let system = two_bus_congested_system(true);
        let cmb_records = vec![cmb_dto(0, 2, 100.0), cmb_dto(1, 2, 110.0)];

        write_cmb_csv(&system, &cmb_records, temp_dir.path()).expect("write cmb csv");

        let lines = read_file_lines(&temp_dir.path().join("resultado_cmobar.csv"));
        assert_eq!(
            lines,
            [
                "Periodo;CodigoBarra;NomeBarra;Submercado;CMB",
                "1;2;BUS-2;SBM-1;210.0000"
            ]
        );
    }

    #[test]
    fn write_cmb_csv_orders_rows_by_original_period_then_bus() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let system = System {
            horizon: StudyHorizon {
                periods: 4,
                period_duration_hours: 0.5,
                original_periods: 2,
                original_period_durations_hours: vec![1.0, 1.0],
                internal_to_original_period: vec![1, 1, 2, 2],
                internal_subperiod_index: vec![1, 2, 1, 2],
            },
            buses: vec![
                minimal_bus(2, 1, 150.0, 4),
                minimal_bus(1, 1, 50.0, 4),
                minimal_bus(3, 1, 0.0, 4),
            ],
            ..two_bus_congested_system(true)
        };
        let cmb_records = vec![
            cmb_dto(3, 1, 3.5),
            cmb_dto(0, 2, 1.0),
            cmb_dto(2, 2, 5.0),
            cmb_dto(1, 1, 1.5),
            cmb_dto(3, 2, 7.0),
            cmb_dto(0, 1, 0.5),
            cmb_dto(1, 2, 3.0),
            cmb_dto(2, 1, 2.5),
        ];

        write_cmb_csv(&system, &cmb_records, temp_dir.path()).expect("write cmb csv");

        let lines = read_file_lines(&temp_dir.path().join("resultado_cmobar.csv"));
        assert_eq!(
            lines,
            [
                "Periodo;CodigoBarra;NomeBarra;Submercado;CMB",
                "1;2;BUS-2;SBM-1;4.0000",
                "1;1;BUS-1;SBM-1;2.0000",
                "2;2;BUS-2;SBM-1;12.0000",
                "2;1;BUS-1;SBM-1;6.0000"
            ]
        );
    }

    #[test]
    fn write_cmb_csv_rejects_records_outside_the_system() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let system = two_bus_congested_system(true);

        let unknown_bus = write_cmb_csv(&system, &[cmb_dto(0, 9, 1.0)], temp_dir.path())
            .expect_err("bus outside the system");
        let unknown_period = write_cmb_csv(&system, &[cmb_dto(2, 1, 1.0)], temp_dir.path())
            .expect_err("period outside the horizon");

        assert!(matches!(unknown_bus, IoError::InvalidData(_)));
        assert!(unknown_bus.to_string().contains("bus 9"));
        assert!(matches!(unknown_period, IoError::InvalidData(_)));
        assert!(unknown_period.to_string().contains("internal period 2"));
        assert!(!temp_dir.path().join("resultado_cmobar.csv").exists());
    }

    #[test]
    fn write_cmb_csv_rejects_a_bus_missing_an_internal_period() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let system = two_bus_congested_system(true);

        let error = write_cmb_csv(&system, &[cmb_dto(0, 1, 1.0)], temp_dir.path())
            .expect_err("bus 1 has no record for internal period 1");

        assert!(matches!(error, IoError::InvalidData(_)));
        assert!(error.to_string().contains("bus 1"));
        assert!(error.to_string().contains("internal period 1"));
        assert!(!temp_dir.path().join("resultado_cmobar.csv").exists());
    }

    #[test]
    fn write_network_csv_with_empty_data_produces_header_only() {
        let temp_dir = tempfile::tempdir().expect("create temp dir");
        let flows: Vec<LineFlowResultDto> = vec![];

        write_network_csv(&flows, temp_dir.path()).expect("write network csv");

        let lines = read_file_lines(&temp_dir.path().join("resultado_rede.csv"));
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0],
            "Linha;BarraDe;BarraPara;Periodo;FluxoMW;LimiteMW;Violacao"
        );
    }
}
