use std::fs::File;
use std::path::Path;

use arrow::array::{Array, Date32Array, Float64Array, Int32Array};
use arrow::record_batch::RecordBatch;
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::{ParquetRecordBatchReader, ParquetRecordBatchReaderBuilder};

use crate::IoError;

pub(crate) fn open_record_batch_reader(
    path: &Path,
    columns: &[&str],
) -> Result<(ParquetRecordBatchReader, usize), IoError> {
    let file = File::open(path).map_err(|source| IoError::ReadFailed {
        path: path.to_path_buf(),
        source,
    })?;

    let builder = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| {
        IoError::invalid_data(format!("failed to read parquet {}: {e}", path.display()))
    })?;

    let file_rows = builder.metadata().file_metadata().num_rows();
    let num_rows = usize::try_from(file_rows).map_err(|_| {
        IoError::invalid_data(format!("{}: invalid row count {file_rows}", path.display()))
    })?;

    let mask = ProjectionMask::columns(builder.parquet_schema(), columns.iter().copied());
    let reader = builder.with_projection(mask).build().map_err(|e| {
        IoError::invalid_data(format!(
            "failed to build parquet reader for {}: {e}",
            path.display()
        ))
    })?;

    Ok((reader, num_rows))
}

pub(crate) fn extract_required_int32<'a>(
    batch: &'a RecordBatch,
    name: &str,
    path: &Path,
) -> Result<&'a Int32Array, IoError> {
    let col = batch.column_by_name(name).ok_or_else(|| {
        IoError::invalid_data(format!("{}: missing column {name}", path.display()))
    })?;
    col.as_any()
        .downcast_ref::<Int32Array>()
        .ok_or_else(|| IoError::invalid_data(format!("{}: {name} is not Int32", path.display())))
}

pub(crate) fn extract_required_float64<'a>(
    batch: &'a RecordBatch,
    name: &str,
    path: &Path,
) -> Result<&'a Float64Array, IoError> {
    let col = batch.column_by_name(name).ok_or_else(|| {
        IoError::invalid_data(format!("{}: missing column {name}", path.display()))
    })?;
    col.as_any()
        .downcast_ref::<Float64Array>()
        .ok_or_else(|| IoError::invalid_data(format!("{}: {name} is not Float64", path.display())))
}

pub(crate) fn extract_required_date32<'a>(
    batch: &'a RecordBatch,
    name: &str,
    path: &Path,
) -> Result<&'a Date32Array, IoError> {
    let col = batch.column_by_name(name).ok_or_else(|| {
        IoError::invalid_data(format!("{}: missing column {name}", path.display()))
    })?;
    col.as_any()
        .downcast_ref::<Date32Array>()
        .ok_or_else(|| IoError::invalid_data(format!("{}: {name} is not Date32", path.display())))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
pub(crate) mod test_support {
    use std::fs::File;
    use std::path::Path;

    use arrow::array::ArrayRef;
    use arrow::record_batch::RecordBatch;
    use parquet::arrow::ArrowWriter;

    pub(crate) fn write_test_parquet(path: &Path, columns: Vec<(&str, ArrayRef)>) {
        let batch = RecordBatch::try_from_iter(columns).expect("columns have the same length");
        let file = File::create(path).expect("create parquet file");
        let mut writer =
            ArrowWriter::try_new(file, batch.schema(), None).expect("create parquet writer");
        writer.write(&batch).expect("write batch");
        writer.close().expect("close parquet file");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::Arc;

    use arrow::array::{ArrayRef, Int32Array, StringArray};

    use super::open_record_batch_reader;
    use super::test_support::write_test_parquet;

    #[test]
    fn projection_decodes_only_the_requested_columns() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("file.parquet");
        let ints = |values: [i32; 5]| -> ArrayRef { Arc::new(Int32Array::from(values.to_vec())) };
        write_test_parquet(
            &path,
            vec![
                ("extra_text", Arc::new(StringArray::from(vec!["x"; 5]))),
                ("d", ints([1, 2, 3, 4, 5])),
                ("b", ints([6, 7, 8, 9, 10])),
                ("extra_int", ints([0; 5])),
                ("a", ints([11, 12, 13, 14, 15])),
                ("c", ints([16, 17, 18, 19, 20])),
            ],
        );

        let (reader, num_rows) =
            open_record_batch_reader(&path, &["a", "b", "c", "d"]).expect("open reader");
        let first = reader
            .into_iter()
            .next()
            .expect("file has a batch")
            .expect("decode batch");

        assert_eq!(num_rows, 5);
        assert_eq!(first.num_columns(), 4);
        assert_eq!(first.num_rows(), 5);
        assert!(first.column_by_name("extra_text").is_none());
        assert!(first.column_by_name("extra_int").is_none());
    }
}
