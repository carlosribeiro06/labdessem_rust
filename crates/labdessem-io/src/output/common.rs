//! Common utilities for CSV output generation.

use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

use crate::error::IoError;

/// Generate a CSV header with ONS branding and column descriptions.
pub fn csv_with_header(columns: &str, column_descriptions: &[(&str, &str)]) -> String {
    let mut header = String::from(
        "ONS - Operador Nacional do Sistema Eletrico\nLabDessem\n\nDescricao das colunas:\n",
    );
    for (column, description) in column_descriptions {
        header.push_str(&format!("{column}: {description}\n"));
    }
    header.push('\n');
    header.push_str(columns);
    header.push('\n');
    header
}

/// Write the same CSV header as [`csv_with_header`] to `writer`.
pub(crate) fn write_csv_header<W: Write>(
    writer: &mut W,
    columns: &str,
    column_descriptions: &[(&str, &str)],
) -> io::Result<()> {
    writer.write_all(
        b"ONS - Operador Nacional do Sistema Eletrico\nLabDessem\n\nDescricao das colunas:\n",
    )?;
    for (column, description) in column_descriptions {
        writeln!(writer, "{column}: {description}")?;
    }
    writeln!(writer)?;
    writeln!(writer, "{columns}")
}

/// Write CSV contents to a file through [`write_atomic`].
///
/// # Errors
/// Returns [`IoError::WriteFailed`] when the file cannot be created, written, synced or renamed.
#[allow(clippy::needless_pass_by_value)] // every caller hands over an owned `String`
pub fn write_csv_file(path: impl AsRef<Path>, contents: String) -> Result<(), IoError> {
    write_atomic(path.as_ref(), |writer| {
        writer.write_all(contents.as_bytes())
    })
}

/// The scratch path `write_atomic` writes to: `path` with `.tmp` appended to the whole name.
pub(crate) fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Write the file at `path` atomically: `write` fills `<path>.tmp` in the same directory, which
/// is flushed, synced and renamed over `path`. A reader never sees a half-written `path`, and a
/// failure leaves the previous file untouched and no `.tmp` behind.
///
/// `write` must only do I/O: a validation that returns another error runs before this call. The
/// directory of `path` must exist. The directory itself is not synced.
///
/// Two properties of the rename:
/// - On Windows it fails when another process holds `path` open (a CSV open in Excel, for
///   example), and the failure only shows up after the solve.
/// - A symbolic link named `path` is replaced by the new file, not followed.
///
/// # Errors
/// Returns [`IoError::WriteFailed`] with `path` (never the `.tmp` path) when the scratch file
/// cannot be created, written, synced or renamed.
pub(crate) fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), IoError> {
    let tmp = tmp_path(path);
    File::create(&tmp)
        .and_then(|file| {
            let mut writer = BufWriter::new(file);
            write(&mut writer)?;
            writer
                .into_inner()
                .map_err(io::IntoInnerError::into_error)?
                .sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|source| {
            // The write error is the one to report: a failed cleanup would only hide it.
            let _ = fs::remove_file(&tmp);
            IoError::WriteFailed {
                path: path.to_path_buf(),
                source,
            }
        })
}

/// Convert volume in hm3 to flow in m3/s given the period duration in hours.
pub fn volume_hm3_to_flow_m3s(volume_hm3: f64, duration_hours: f64) -> f64 {
    if duration_hours.abs() < 1e-12 {
        return 0.0;
    }
    volume_hm3 * 1_000_000.0 / (duration_hours * 3600.0)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::io::{self, Write};
    use std::path::Path;

    use tempfile::TempDir;

    use super::{tmp_path, write_atomic, write_csv_header};
    use crate::error::IoError;

    fn assert_write_failed(error: &IoError, expected: &Path) {
        assert!(
            matches!(error, IoError::WriteFailed { path, .. } if path == expected),
            "{error:?}"
        );
    }

    #[test]
    fn csv_header_has_correct_columns() {
        let mut header = Vec::new();

        write_csv_header(
            &mut header,
            "Usina;Periodo",
            &[
                ("Usina", "nome da usina"),
                ("Periodo", "periodo do horizonte de estudo"),
            ],
        )
        .expect("write header");

        assert_eq!(
            String::from_utf8(header).expect("header is utf-8"),
            "ONS - Operador Nacional do Sistema Eletrico\nLabDessem\n\nDescricao das colunas:\n\
             Usina: nome da usina\nPeriodo: periodo do horizonte de estudo\n\nUsina;Periodo\n"
        );
    }

    #[test]
    fn tmp_path_appends_to_the_whole_file_name() {
        assert_eq!(
            tmp_path(Path::new("out/resultado_rede.csv")),
            Path::new("out/resultado_rede.csv.tmp")
        );
    }

    #[test]
    fn write_atomic_replaces_the_previous_file() {
        let dir = TempDir::new().expect("create temp dir");
        let target = dir.path().join("out.csv");
        fs::write(&target, "previous").expect("seed the previous file");

        write_atomic(&target, |writer| writer.write_all(b"new")).expect("write atomically");

        assert_eq!(fs::read_to_string(&target).expect("read target"), "new");
        assert!(!tmp_path(&target).exists());
    }

    #[test]
    fn write_atomic_keeps_the_previous_file_when_the_writer_fails() {
        let dir = TempDir::new().expect("create temp dir");
        let target = dir.path().join("out.csv");
        fs::write(&target, "previous").expect("seed the previous file");

        let error = write_atomic(&target, |writer| {
            writer.write_all(b"partial")?;
            Err(io::Error::other("disk full"))
        })
        .expect_err("the writer fails");

        assert_write_failed(&error, &target);
        assert_eq!(
            error.to_string(),
            format!("failed to write {}: disk full", target.display())
        );
        assert!(error.source().is_some());
        assert_eq!(
            fs::read_to_string(&target).expect("read target"),
            "previous"
        );
        assert!(!tmp_path(&target).exists());
    }

    #[test]
    fn write_atomic_fails_when_the_target_is_a_directory() {
        let dir = TempDir::new().expect("create temp dir");
        let target = dir.path().join("out.csv");
        fs::create_dir(&target).expect("create the directory");
        fs::write(target.join("keep.txt"), "kept").expect("fill the directory");

        let error = write_atomic(&target, |writer| writer.write_all(b"new"))
            .expect_err("a non-empty directory cannot be replaced");

        assert_write_failed(&error, &target);
        assert!(target.is_dir());
        assert_eq!(
            fs::read_to_string(target.join("keep.txt")).expect("read kept file"),
            "kept"
        );
        assert!(!tmp_path(&target).exists());
    }

    #[test]
    fn write_atomic_fails_when_the_directory_is_missing() {
        let dir = TempDir::new().expect("create temp dir");
        let target = dir.path().join("missing").join("out.csv");

        let error = write_atomic(&target, |writer| writer.write_all(b"new"))
            .expect_err("the directory does not exist");

        assert_write_failed(&error, &target);
        assert!(!dir.path().join("missing").exists());
    }
}
