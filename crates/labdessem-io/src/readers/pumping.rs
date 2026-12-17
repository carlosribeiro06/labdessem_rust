//! Pumping plant CSV reader.

use std::path::Path;

use csv::StringRecord;
use labdessem_core::entities::{HydroPlant, Submarket};
use labdessem_core::ids::{BusId, PumpingPlantId};
use labdessem_core::system::PumpingPlant;

use crate::error::IoError;
use crate::readers::common::{
    bus_id_or_dummy, csv_error, flow_m3s_to_hm3, open_csv, parse_record_field, submarket_id_by_name,
};

/// Read pumping plants from CAD_USIE.csv.
pub fn read_pumping_plants(
    cad_path: &Path,
    hydro_plants: &[HydroPlant],
    submarkets: &[Submarket],
    period_duration_hours: f64,
    network_enabled: bool,
) -> Result<Vec<PumpingPlant>, IoError> {
    let rows = read_pumping_table(cad_path.join("CAD_USIE.csv"))?;

    build_pumping_plants(
        &rows,
        hydro_plants,
        submarkets,
        period_duration_hours,
        network_enabled,
    )
}

fn build_pumping_plants(
    rows: &[PumpingPlantRow],
    hydro_plants: &[HydroPlant],
    submarkets: &[Submarket],
    period_duration_hours: f64,
    network_enabled: bool,
) -> Result<Vec<PumpingPlant>, IoError> {
    rows.iter()
        .map(|row| {
            let name = row.nome.trim().to_string();
            let submarket_id = submarket_id_by_name(submarkets, &row.submercado)?;
            let downstream_hydro_id = hydro_plants
                .iter()
                .find(|plant| plant.id.0 == row.jusante)
                .map(|plant| plant.id)
                .ok_or_else(|| {
                    IoError::invalid_data(format!(
                        "pumping plant {} references unknown downstream hydro plant {}",
                        name, row.jusante
                    ))
                })?;
            let upstream_hydro_id = hydro_plants
                .iter()
                .find(|plant| plant.id.0 == row.montante)
                .map(|plant| plant.id)
                .ok_or_else(|| {
                    IoError::invalid_data(format!(
                        "pumping plant {} references unknown upstream hydro plant {}",
                        name, row.montante
                    ))
                })?;

            Ok(PumpingPlant {
                id: PumpingPlantId(row.codigo),
                name: name.clone(),
                submarket_id,
                bus_id: BusId(bus_id_or_dummy(
                    row.barra,
                    network_enabled,
                    name.as_str(),
                    submarket_id,
                )?),
                downstream_hydro_id,
                upstream_hydro_id,
                min_pumping_hm3: flow_m3s_to_hm3(row.qbomb_min, period_duration_hours),
                max_pumping_hm3: flow_m3s_to_hm3(row.qbomb_max, period_duration_hours),
                specific_consumption_mw_per_m3s: row.consumo_especifico,
            })
        })
        .collect()
}

fn read_pumping_table(path: impl AsRef<Path>) -> Result<Vec<PumpingPlantRow>, IoError> {
    let path = path.as_ref();
    let mut reader = open_csv(path, false)?;

    let header_record = reader
        .headers()
        .map_err(|error| csv_error(path, None, error))?
        .clone();
    let headers = header_record
        .iter()
        .map(normalize_column_name)
        .collect::<Vec<_>>();

    let column = |names: &[&str]| -> Result<usize, IoError> {
        headers
            .iter()
            .position(|header| names.iter().any(|name| header == name))
            .ok_or_else(|| {
                IoError::invalid_data(format!(
                    "missing column '{}' in CAD_USIE.csv",
                    names.join("' or '")
                ))
            })
    };

    let codigo_idx = column(&["CODIGO", "USIE"])?;
    let nome_idx = column(&["NOME", "NOMEUSIE"])?;
    let submarket_idx = column(&["SUBMERCADO", "NOMESIST"])?;
    let downstream_idx = column(&["JUSANTE", "USIHJUS"])?;
    let upstream_idx = column(&["MONTANTE", "MONTATE", "USIHMON"])?;
    let min_idx = column(&["QBOMBMIN.M3/S"])?;
    let max_idx = column(&["QBOMBMAX.M3/S"])?;
    let consumption_idx = column(&["CONSUMO.MW/M3S"])?;
    let bus_idx = headers.iter().position(|header| header == "BARRA");

    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|error| csv_error(path, Some(&header_record), error))?;
        let first_field = record.get(codigo_idx).unwrap_or_default().trim();
        if first_field.is_empty() || first_field.starts_with('-') {
            continue;
        }

        rows.push(PumpingPlantRow {
            codigo: parse_record_field(&record, &header_record, codigo_idx, path)?,
            nome: record.get(nome_idx).unwrap_or_default().trim().to_string(),
            submercado: record
                .get(submarket_idx)
                .unwrap_or_default()
                .trim()
                .to_string(),
            jusante: parse_record_field(&record, &header_record, downstream_idx, path)?,
            montante: parse_record_field(&record, &header_record, upstream_idx, path)?,
            qbomb_min: parse_record_field(&record, &header_record, min_idx, path)?,
            qbomb_max: parse_record_field(&record, &header_record, max_idx, path)?,
            consumo_especifico: parse_record_field(&record, &header_record, consumption_idx, path)?,
            barra: match bus_idx {
                Some(idx) => parse_optional_record_usize(&record, &header_record, idx, path)?,
                None => None,
            },
        });
    }

    Ok(rows)
}

fn normalize_column_name(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase()
}

fn parse_optional_record_usize(
    record: &StringRecord,
    headers: &StringRecord,
    index: usize,
    path: &Path,
) -> Result<Option<usize>, IoError> {
    let value = record.get(index).unwrap_or_default().trim();
    if value.is_empty() || value == "-" {
        return Ok(None);
    }

    parse_record_field(record, headers, index, path).map(Some)
}

#[derive(Debug)]
struct PumpingPlantRow {
    codigo: usize,
    nome: String,
    submercado: String,
    jusante: usize,
    montante: usize,
    qbomb_min: f64,
    qbomb_max: f64,
    consumo_especifico: f64,
    barra: Option<usize>,
}

#[cfg(test)]
// Rationale: Tests use expect() for cleaner failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::read_pumping_table;
    use crate::error::IoError;

    const HEADER: &str =
        "Codigo ;Nome;Submercado;Jusante;Montante;QbombMin.m3/s;QbombMax.m3/s;Consumo.mw/m3s;Barra";

    fn read(contents: &str) -> (String, Result<usize, IoError>) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("CAD_USIE.csv");
        std::fs::write(&path, contents).expect("write the csv");
        let rows = read_pumping_table(&path).map(|rows| rows.len());
        (path.display().to_string(), rows)
    }

    #[test]
    fn invalid_field_error_names_file_line_and_column() {
        let contents = format!("{HEADER}\r\nabc;Bomb;SE;1;2;0;10;0.5;-\r\n");

        let (path, rows) = read(&contents);

        let error = rows.expect_err("the code is not a number");
        assert!(matches!(&error, IoError::InvalidData(_)));
        assert_eq!(
            error.to_string(),
            format!("failed to parse {path}: line 2: column 'Codigo': invalid value 'abc'")
        );
    }

    #[test]
    fn empty_or_dash_bus_is_absent_and_other_text_names_the_column() {
        let valid = format!("{HEADER}\r\n1;Bomb;SE;1;2;0;10;0.5;-\r\n2;Bomb;SE;1;2;0;10;0.5;\r\n");
        let (_, rows) = read(&valid);
        assert_eq!(rows.expect("empty and '-' are absent"), 2);

        let invalid =
            format!("{HEADER}\r\n1;Bomb;SE;1;2;0;10;0.5;-\r\n2;Bomb;SE;1;2;0;10;0.5;x\r\n");
        let (path, rows) = read(&invalid);
        assert_eq!(
            rows.expect_err("'x' is not a bus").to_string(),
            format!("failed to parse {path}: line 3: column 'Barra': invalid value 'x'")
        );
    }
}
