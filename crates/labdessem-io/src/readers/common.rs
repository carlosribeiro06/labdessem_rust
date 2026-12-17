//! Common utilities for CSV readers.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::str::FromStr;

use csv::{ErrorKind, Position, ReaderBuilder, StringRecord};
use labdessem_core::entities::Submarket;
use labdessem_core::ids::SubmarketId;
use serde::de::DeserializeOwned;

use crate::error::IoError;

/// Open a semicolon-delimited CSV file and read its header row, logging the file name first.
///
/// The header is read here because `deserialize` ignores one that is not UTF-8 and then fills the
/// fields by position. The errors name `path`, which the `csv` crate's own `from_path` does not.
pub(crate) fn open_csv(
    path: &Path,
    flexible: bool,
) -> Result<(csv::Reader<File>, StringRecord), IoError> {
    log_read_file(path);
    let file = File::open(path).map_err(|source| IoError::ReadFailed {
        path: path.to_path_buf(),
        source,
    })?;
    let mut reader = ReaderBuilder::new()
        .delimiter(b';')
        .has_headers(true)
        .flexible(flexible)
        .from_reader(file);
    let headers = reader
        .headers()
        .map_err(|error| csv_error(path, None, error))?
        .clone();
    Ok((reader, headers))
}

/// Read a CSV file with semicolon delimiter into a vector of deserialized rows.
pub fn read_csv<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, IoError> {
    let (mut reader, headers) = open_csv(path, false)?;

    let mut rows = Vec::new();
    for record in reader.deserialize() {
        rows.push(record.map_err(|error| csv_error(path, Some(&headers), error))?);
    }

    Ok(rows)
}

/// Turn an error of the `csv` crate into an `IoError` that names the file, the line and, when
/// `headers` has it, the column. The line is counted from the byte offset of the error.
pub(crate) fn csv_error(path: &Path, headers: Option<&StringRecord>, error: csv::Error) -> IoError {
    let byte = error.position().map(Position::byte);
    let display = error.to_string();
    let (column, cause) = match error.into_kind() {
        ErrorKind::Io(source) => {
            return IoError::ReadFailed {
                path: path.to_path_buf(),
                source,
            };
        }
        ErrorKind::Deserialize { err, .. } => (
            err.field().map(|field| field as usize),
            err.kind().to_string(),
        ),
        ErrorKind::Utf8 { err, .. } => (Some(err.field()), err.to_string()),
        ErrorKind::UnequalLengths {
            len, expected_len, ..
        } => (None, format!("{len} fields, the header has {expected_len}")),
        _ => (None, display),
    };

    let line = byte
        .and_then(|byte| line_at(path, byte))
        .map_or_else(String::new, |line| format!("line {line}: "));
    let column = column
        .zip(headers)
        .and_then(|(index, headers)| headers.get(index))
        .map_or_else(String::new, |name| format!("column '{}': ", name.trim()));
    IoError::InvalidData(format!(
        "failed to parse {}: {line}{column}{cause}",
        path.display()
    ))
}

/// Trim and parse the field at `index`; the error names the file, the line and the column.
pub(crate) fn parse_record_field<T: FromStr>(
    record: &StringRecord,
    headers: &StringRecord,
    index: usize,
    path: &Path,
) -> Result<T, IoError> {
    let value = record.get(index).unwrap_or_default().trim();
    value.parse().map_err(|_| {
        let line = record
            .position()
            .and_then(|position| line_at(path, position.byte()))
            .map_or_else(String::new, |line| format!("line {line}: "));
        let column = headers
            .get(index)
            .map_or_else(String::new, |name| format!("column '{}': ", name.trim()));
        IoError::InvalidData(format!(
            "failed to parse {}: {line}{column}invalid value '{value}'",
            path.display()
        ))
    })
}

/// The 1-based line of the record that starts at `byte`, or `None` when `path` cannot be read
/// again or `byte` is past its end.
///
/// The `csv` crate's own line is not used: in a CRLF file it is one line short, and a blank line
/// adds to the gap, because the offset of a record that follows `\r\n` points before the `\n`.
/// Skipping the `\r` and `\n` that follow `byte` lands on the first byte of the record.
// Rationale: this runs once, on the error path; the bytecount crate would be a new dependency for it
#[allow(clippy::naive_bytecount)]
fn line_at(path: &Path, byte: u64) -> Option<usize> {
    let contents = fs::read(path).ok()?;
    let start = byte as usize;
    let skipped = contents
        .get(start..)?
        .iter()
        .take_while(|byte| matches!(byte, b'\r' | b'\n'))
        .count();
    Some(
        1 + contents[..start + skipped]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count(),
    )
}

/// Log the file being read to stdout.
pub fn log_read_file(path: &Path) {
    println!("Lendo arquivo: {}", file_label(path));
    io::stdout().flush().ok();
}

/// Extract the file name from a path for display purposes.
pub fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Convert a duration in hours to a number of periods, rounding up.
pub fn hours_to_periods(
    hours: f64,
    period_duration_hours: f64,
    field_name: &str,
    asset_name: &str,
) -> Result<usize, IoError> {
    if hours < 0.0 {
        return Err(IoError::invalid_data(format!(
            "{field_name} for {asset_name} cannot be negative"
        )));
    }

    let periods = (hours / period_duration_hours).ceil();
    if !periods.is_finite() {
        return Err(IoError::invalid_data(format!(
            "failed to convert {field_name} for {asset_name} from hours to periods"
        )));
    }

    Ok(periods as usize)
}

/// Find a submarket by name and return its ID.
pub fn submarket_id_by_name(submarkets: &[Submarket], value: &str) -> Result<SubmarketId, IoError> {
    let submarket_name = value.trim();
    submarkets
        .iter()
        .find(|submarket| submarket.name == submarket_name)
        .map(|submarket| submarket.id)
        .ok_or_else(|| IoError::invalid_data(format!("unknown submarket '{submarket_name}'")))
}

/// Validate that min <= max with tolerance, returning the effective max.
pub fn normalize_max_bound(
    min_value: f64,
    max_value: f64,
    field_name: &str,
    asset_name: &str,
) -> Result<f64, IoError> {
    if min_value <= max_value {
        return Ok(max_value);
    }

    if (min_value - max_value).abs() <= 1e-2 {
        return Ok(min_value);
    }

    Err(IoError::invalid_data(format!(
        "{field_name} for {asset_name} is below the minimum value"
    )))
}

/// Get a trajectory from the map, returning an error if not found.
pub fn trajectory_for(
    trajectories: &HashMap<String, Vec<f64>>,
    asset_name: &str,
) -> Result<Vec<f64>, IoError> {
    trajectories
        .get(asset_name)
        .cloned()
        .ok_or_else(|| IoError::invalid_data(format!("missing trajectory for '{asset_name}'")))
}

/// Get bus ID or a dummy value based on network mode.
pub fn bus_id_or_dummy(
    bus_id: Option<usize>,
    network_enabled: bool,
    asset_name: &str,
    dummy_submarket_id: SubmarketId,
) -> Result<usize, IoError> {
    if network_enabled {
        bus_id.ok_or_else(|| {
            IoError::invalid_data(format!(
                "missing Barra for {asset_name}; Barra is required when rede = 1"
            ))
        })
    } else {
        Ok(dummy_submarket_id.0)
    }
}

/// Convert flow from m3/s to hm3 over a period.
pub fn flow_m3s_to_hm3(flow_m3s: f64, period_duration_hours: f64) -> f64 {
    flow_m3s * period_duration_hours * 0.0036
}

#[cfg(test)]
// Rationale: Tests use expect() for cleaner failure messages
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{csv_error, line_at, open_csv, read_csv};
    use crate::error::IoError;
    use serde::Deserialize;
    use std::error::Error;
    use std::io;
    use std::path::{Path, PathBuf};

    #[derive(Debug, Deserialize)]
    struct Row {
        #[serde(rename = "Codigo")]
        _codigo: usize,
        #[serde(rename = "Valor")]
        _valor: f64,
    }

    fn write_case(file_name: &str, contents: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(file_name);
        std::fs::write(&path, contents).expect("write the csv");
        (dir, path)
    }

    fn message(result: Result<Vec<Row>, IoError>) -> String {
        let error = result.expect_err("the file must not parse");
        assert!(matches!(error, IoError::InvalidData(_)), "{error:?}");
        error.to_string()
    }

    #[test]
    fn open_csv_error_names_the_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("OPER_DURACAO.csv");

        let error = open_csv(&path, false).expect_err("a missing file must fail");

        assert!(matches!(&error, IoError::ReadFailed { path: p, .. } if *p == path));
        let cause = error
            .source()
            .and_then(|source| source.downcast_ref::<io::Error>())
            .expect("the cause is an io::Error");
        assert_eq!(cause.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn read_csv_error_names_file_line_and_column() {
        let cases: [(&str, &[u8], usize); 3] = [
            ("LF", b"Codigo;Valor\n1;1.5\nabc;2.5\n", 3),
            ("CRLF", b"Codigo;Valor\r\n1;1.5\r\nabc;2.5\r\n", 3),
            (
                "CRLF with blank lines",
                b"Codigo;Valor\r\n1;1.5\r\n\r\n\r\nabc;2.5\r\n",
                5,
            ),
        ];
        for (name, contents, line) in cases {
            let (_dir, path) = write_case("OPER_X.csv", contents);

            let text = message(read_csv::<Row>(&path));

            assert_eq!(
                text,
                format!(
                    "failed to parse {}: line {line}: column 'Codigo': invalid digit found in string",
                    path.display()
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn read_csv_error_for_a_record_with_missing_fields_gives_the_counts() {
        let (_dir, path) = write_case("OPER_X.csv", b"Codigo;Valor\r\n1;1.5\r\n2\r\n");

        let text = message(read_csv::<Row>(&path));

        assert_eq!(
            text,
            format!(
                "failed to parse {}: line 3: 1 fields, the header has 2",
                path.display()
            )
        );
    }

    #[test]
    fn csv_error_without_headers_names_no_column() {
        let (_dir, path) = write_case("OPER_X.csv", b"Codigo;Descri\xE7\xE3o\r\n1;x\r\n");

        let text = message(read_csv::<Row>(&path));

        assert_eq!(
            text,
            format!(
                "failed to parse {}: line 1: invalid utf-8: invalid UTF-8 in field 1 near byte index 6",
                path.display()
            )
        );
        assert!(!text.contains("column"));
    }

    #[test]
    fn csv_error_names_the_column_of_a_record_that_is_not_utf8() {
        let (_dir, path) = write_case("OPER_X.csv", b"Codigo;Valor\r\n1;1.5\r\n2;\xE3\r\n");

        let text = message(read_csv::<Row>(&path));

        assert_eq!(
            text,
            format!(
                "failed to parse {}: line 3: column 'Valor': invalid utf-8: invalid UTF-8 in field 1 near byte index 0",
                path.display()
            )
        );
    }

    #[test]
    fn csv_error_keeps_the_io_cause_and_the_path() {
        let path = Path::new("OPER_X.csv");
        let cause = io::Error::from(io::ErrorKind::PermissionDenied);

        let error = csv_error(path, None, csv::Error::from(cause));

        assert!(matches!(&error, IoError::ReadFailed { path: p, .. } if p == path));
        let cause = error
            .source()
            .and_then(|source| source.downcast_ref::<io::Error>())
            .expect("the cause is an io::Error");
        assert_eq!(cause.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn line_at_gives_none_when_the_file_cannot_tell() {
        let (dir, path) = write_case("OPER_X.csv", b"a;b\r\n1;2\r\n");

        assert_eq!(line_at(&path, 5), Some(2));
        assert_eq!(line_at(&path, 11), None);
        assert_eq!(line_at(&dir.path().join("missing.csv"), 0), None);
    }
}
