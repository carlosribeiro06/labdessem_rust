use std::path::Path;

use arrow::temporal_conversions::date32_to_datetime;
use chrono::NaiveDate;
use labdessem_core::entities::InflowHistoryRow;

use super::parquet_helpers::{
    extract_required_date32, extract_required_float64, extract_required_int32,
    open_record_batch_reader,
};
use crate::IoError;

const COLUMNS: [&str; 4] = ["hydro_id", "start_date", "end_date", "value_m3s"];

pub fn read_inflow_history(oper_path: &Path) -> Result<Vec<InflowHistoryRow>, IoError> {
    let file_path = oper_path.join("inflow_history.parquet");

    if !file_path.exists() {
        return Ok(Vec::new());
    }

    let (reader, num_rows) = open_record_batch_reader(&file_path, &COLUMNS)?;
    let mut rows: Vec<InflowHistoryRow> = Vec::new();
    rows.try_reserve_exact(num_rows).map_err(|e| {
        IoError::invalid_data(format!(
            "{}: cannot reserve {num_rows} rows: {e}",
            file_path.display()
        ))
    })?;

    for batch_result in reader {
        let batch = batch_result.map_err(|e| {
            IoError::invalid_data(format!("failed to read {}: {e}", file_path.display()))
        })?;

        let hydro_ids = extract_required_int32(&batch, "hydro_id", &file_path)?;
        let start_dates = extract_required_date32(&batch, "start_date", &file_path)?;
        let end_dates = extract_required_date32(&batch, "end_date", &file_path)?;
        let values = extract_required_float64(&batch, "value_m3s", &file_path)?;

        for i in 0..batch.num_rows() {
            let value_m3s = values.value(i);

            if !value_m3s.is_finite() {
                return Err(IoError::invalid_data(format!(
                    "{}: row {i} has non-finite value_m3s",
                    file_path.display()
                )));
            }

            rows.push(InflowHistoryRow {
                hydro_id: hydro_ids.value(i),
                start_date: parse_date32(start_dates.value(i))?,
                end_date: parse_date32(end_dates.value(i))?,
                value_m3s,
            });
        }
    }

    rows.sort_by(|a, b| {
        a.hydro_id
            .cmp(&b.hydro_id)
            .then_with(|| a.start_date.cmp(&b.start_date))
    });

    Ok(rows)
}

fn parse_date32(raw: i32) -> Result<NaiveDate, IoError> {
    date32_to_datetime(raw)
        .map(|dt| dt.date())
        .ok_or_else(|| IoError::invalid_data(format!("invalid date32 value {raw}")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    use arrow::array::{ArrayRef, Date32Array, Float64Array, Int32Array, StringArray};

    use crate::readers::parquet_helpers::test_support::write_test_parquet;

    fn inflow_column(name: &str) -> ArrayRef {
        match name {
            "hydro_id" => Arc::new(Int32Array::from(vec![2, 1, 1, 2, 1])),
            "start_date" => Arc::new(Date32Array::from(vec![
                20_000, 20_010, 20_000, 20_005, 20_010,
            ])),
            "end_date" => Arc::new(Date32Array::from(vec![
                20_001, 20_011, 20_001, 20_006, 20_011,
            ])),
            "value_m3s" => Arc::new(Float64Array::from(vec![1.5, 2.5, 3.5, 4.5, 5.5])),
            "extra_text" => Arc::new(StringArray::from(vec!["x"; 5])),
            "extra_int" => Arc::new(Int32Array::from(vec![0; 5])),
            other => unreachable!("no fixture column {other}"),
        }
    }

    fn write_inflow_dir(names: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("create temp dir");
        let columns = names
            .iter()
            .map(|&name| (name, inflow_column(name)))
            .collect();
        write_test_parquet(&dir.path().join("inflow_history.parquet"), columns);
        dir
    }

    #[test]
    fn returns_empty_when_file_absent() {
        let result = read_inflow_history(Path::new("/nonexistent/path"));
        assert!(result.is_ok());
        assert_eq!(
            result.unwrap(),
            [] as [labdessem_core::entities::InflowHistoryRow; 0]
        );
    }

    #[test]
    fn parses_example_file() {
        let oper_path = PathBuf::from("../../examples/24Barras/OPER");
        if !oper_path.join("inflow_history.parquet").exists() {
            return; // skip if example file not available
        }

        let result = read_inflow_history(&oper_path);
        assert!(result.is_ok());

        let rows = result.unwrap();
        assert_ne!(rows, [] as [labdessem_core::entities::InflowHistoryRow; 0]);

        // Verify sorting: each subsequent row has >= hydro_id, and within same hydro_id, >= start_date
        for window in rows.windows(2) {
            let a = &window[0];
            let b = &window[1];
            assert!(
                (a.hydro_id < b.hydro_id)
                    || (a.hydro_id == b.hydro_id && a.start_date <= b.start_date)
            );
        }
    }

    #[test]
    fn extra_columns_do_not_change_the_rows() {
        let plain = write_inflow_dir(&["hydro_id", "start_date", "end_date", "value_m3s"]);
        let extra = write_inflow_dir(&[
            "extra_text",
            "value_m3s",
            "end_date",
            "extra_int",
            "hydro_id",
            "start_date",
        ]);

        let plain_rows = read_inflow_history(plain.path()).unwrap();
        let extra_rows = read_inflow_history(extra.path()).unwrap();

        assert_eq!(plain_rows.len(), 5);
        assert_eq!(plain_rows, extra_rows);
    }

    #[test]
    fn missing_column_error_names_the_file() {
        let dir = write_inflow_dir(&["hydro_id", "start_date", "end_date", "extra_int"]);

        let error = read_inflow_history(dir.path()).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!(
                "{}: missing column value_m3s",
                dir.path().join("inflow_history.parquet").display()
            )
        );
    }
}
