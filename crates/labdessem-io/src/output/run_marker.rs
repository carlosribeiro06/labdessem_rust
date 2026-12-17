//! The run markers of `RESULTADOS`: what a run does to the directory before the solve and after the
//! last result file (ADR-013).
//!
//! ## Lifecycle of `execucao.partial`
//!
//! [`prepare_output_dir`] writes [`RUN_PARTIAL_MARKER`] with status `em_andamento` before the case
//! is read, and [`remove_partial_marker`] deletes it once every result file is written. A
//! `labdessem run` that fails leaves it behind, and [`record_failure`] rewrites it with status
//! `falhou` and the chain of the error.
//!
//! ## Format of `execucao.partial`, version 1
//!
//! ```json
//! {
//!   "versao_formato": 1,
//!   "status": "em_andamento",
//!   "cadeia_erro": []
//! }
//! ```
//!
//! UTF-8 without BOM, the fields in this order, indented by 2 spaces, one line break at the end.
//! Strings are escaped as RFC 8259 says (`"`, `\` and control characters); accented letters stay
//! UTF-8 and `/` is not escaped.
//!
//! | Field | Type | Value |
//! |-------|------|-------|
//! | `versao_formato` | unsigned integer | `1` |
//! | `status` | text | `em_andamento` or `falhou` |
//! | `cadeia_erro` | list of texts | empty for `em_andamento`; one or more items for `falhou`, from the outer error to the root cause |
//!
//! ## Rule for the reader of `RESULTADOS`
//!
//! - With [`RUN_COMPLETE_MARKER`] present the run finished, even if `execucao.partial` is there too.
//! - With only `execucao.partial` the run started and did not finish.
//! - Read `versao_formato` first. With a value other than 1, do not interpret the other fields; the
//!   two presence rules above still hold.
//! - Ignore unknown fields: a new field does not change the version. An unknown `status` counts as
//!   not finished.
//! - `em_andamento` also covers a killed process, a panic and a power loss. It does not mean the
//!   process is alive.

use std::{
    error::Error,
    fs,
    io::{self, Write},
    path::Path,
};

use serde::Serialize;

use crate::{
    error::IoError,
    output::{
        OutputFile, RUN_COMPLETE_MARKER, RUN_PARTIAL_MARKER,
        common::{tmp_path, write_atomic},
    },
};

const FORMAT_VERSION: u32 = 1;

#[derive(Serialize)]
struct PartialMarker<'a> {
    versao_formato: u32,
    status: &'a str,
    cadeia_erro: &'a [String],
}

/// Make `results_dir` ready for a run: create it, prove it accepts writes and delete the results
/// of the previous run.
///
/// In this order:
/// 1. creates the directory;
/// 2. writes `execucao.partial` with status `em_andamento` through the atomic writer, which is the
///    proof of write: it creates, syncs and renames a real file. When it fails nothing is deleted;
/// 3. deletes `execucao_completa.json`, so a crash in the middle never leaves the success marker
///    over deleted CSVs;
/// 4. deletes the 14 CSV files of [`OutputFile::ALL`];
/// 5. deletes the `<name>.tmp` of each of those 15 names.
///
/// Exactly these 30 names are deleted, with `fs::remove_file`, never by name pattern and never a
/// directory. A name that is not there is skipped. Every other file in the directory is kept.
///
/// # Errors
/// Returns [`IoError::WriteFailed`] with the path of the directory, of `execucao.partial` or of the
/// file that could not be deleted (a directory named like a result file, for example).
pub fn prepare_output_dir(results_dir: &Path) -> Result<(), IoError> {
    fs::create_dir_all(results_dir).map_err(|source| IoError::WriteFailed {
        path: results_dir.to_path_buf(),
        source,
    })?;
    write_atomic(&results_dir.join(RUN_PARTIAL_MARKER), |writer| {
        let marker = PartialMarker {
            versao_formato: FORMAT_VERSION,
            status: "em_andamento",
            cadeia_erro: &[],
        };
        serde_json::to_writer_pretty(&mut *writer, &marker)?;
        writer.write_all(b"\n")
    })?;

    let paths: Vec<_> = std::iter::once(RUN_COMPLETE_MARKER)
        .chain(OutputFile::ALL.map(OutputFile::file_name))
        .map(|name| results_dir.join(name))
        .collect();
    for path in &paths {
        remove_if_present(path)?;
    }
    for path in &paths {
        remove_if_present(&tmp_path(path))?;
    }
    Ok(())
}

/// Delete `execucao.partial` at the end of a successful run. A marker that is not there is not an
/// error.
///
/// # Errors
/// Returns [`IoError::WriteFailed`] with the path of `execucao.partial` when it cannot be deleted.
pub fn remove_partial_marker(results_dir: &Path) -> Result<(), IoError> {
    remove_if_present(&results_dir.join(RUN_PARTIAL_MARKER))
}

/// Rewrite `execucao.partial` with status `falhou` and the chain of `error`, through the atomic
/// writer.
///
/// `cadeia_erro` holds the `Display` of `error` and then of each `source()` below it, from the outer
/// error to the root cause. Nothing is joined or deduplicated: an outer `Display` that embeds its
/// cause repeats that text in the next item, and an error without a `source()` gives one item.
///
/// # Errors
/// Returns [`IoError::WriteFailed`] with the path of `execucao.partial`.
pub fn record_failure(results_dir: &Path, error: &(dyn Error + 'static)) -> Result<(), IoError> {
    let chain: Vec<String> = std::iter::successors(Some(error), |&error| error.source())
        .map(ToString::to_string)
        .collect();
    write_atomic(&results_dir.join(RUN_PARTIAL_MARKER), |writer| {
        let marker = PartialMarker {
            versao_formato: FORMAT_VERSION,
            status: "falhou",
            cadeia_erro: &chain,
        };
        serde_json::to_writer_pretty(&mut *writer, &marker)?;
        writer.write_all(b"\n")
    })
}

fn remove_if_present(path: &Path) -> Result<(), IoError> {
    match fs::remove_file(path) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => Err(IoError::WriteFailed {
            path: path.to_path_buf(),
            source,
        }),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use std::{
        fs, io,
        path::{Path, PathBuf},
    };

    use tempfile::TempDir;

    use super::{prepare_output_dir, record_failure, remove_partial_marker};
    use crate::{
        error::IoError,
        output::{OutputFile, RUN_COMPLETE_MARKER, RUN_PARTIAL_MARKER, common::tmp_path},
    };

    const FOREIGN_NOTE: &str = "anotacoes.txt";
    const FOREIGN_BACKUP: &str = "resultado_hidreletricas.csv.bak";

    fn catalogue_names() -> Vec<&'static str> {
        [RUN_COMPLETE_MARKER, RUN_PARTIAL_MARKER]
            .into_iter()
            .chain(OutputFile::ALL.map(OutputFile::file_name))
            .collect()
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .expect("read the directory")
            .map(|entry| {
                entry
                    .expect("directory entry")
                    .file_name()
                    .into_string()
                    .expect("UTF-8 file name")
            })
            .collect();
        names.sort();
        names
    }

    #[test]
    fn prepare_removes_only_the_catalogue() {
        let dir = TempDir::new().expect("create temp dir");
        let names = catalogue_names();
        assert_eq!(names.len(), 16);
        for name in &names {
            let path = dir.path().join(name);
            fs::write(&path, "previous").expect("seed a catalogue file");
            fs::write(tmp_path(&path), "scratch").expect("seed a scratch file");
        }
        fs::write(dir.path().join(FOREIGN_NOTE), "my notes").expect("seed a note");
        fs::write(dir.path().join(FOREIGN_BACKUP), "backup").expect("seed a backup");
        fs::create_dir(dir.path().join("graficos")).expect("create a subdirectory");
        fs::write(dir.path().join("graficos/resultado_rede.csv"), "plot").expect("seed a plot");

        prepare_output_dir(dir.path()).expect("prepare the directory");

        assert_eq!(
            names_in(dir.path()),
            [FOREIGN_NOTE, RUN_PARTIAL_MARKER, "graficos", FOREIGN_BACKUP]
        );
        assert_eq!(
            fs::read(dir.path().join(FOREIGN_NOTE)).unwrap(),
            b"my notes"
        );
        assert_eq!(
            fs::read(dir.path().join(FOREIGN_BACKUP)).unwrap(),
            b"backup"
        );
        assert_eq!(
            fs::read(dir.path().join("graficos/resultado_rede.csv")).unwrap(),
            b"plot"
        );
    }

    #[test]
    fn prepare_rejects_a_directory_named_like_an_output() {
        let dir = TempDir::new().expect("create temp dir");
        let target = dir.path().join(OutputFile::Network.file_name());
        fs::create_dir(&target).expect("create the directory");
        fs::write(target.join("keep.txt"), "kept").expect("fill the directory");

        let error = prepare_output_dir(dir.path()).expect_err("a directory cannot be deleted");

        assert!(
            matches!(&error, IoError::WriteFailed { path, .. } if *path == target),
            "{error:?}"
        );
        assert_eq!(fs::read(target.join("keep.txt")).unwrap(), b"kept");
    }

    #[test]
    fn prepare_deletes_nothing_when_the_marker_cannot_be_written() {
        let dir = TempDir::new().expect("create temp dir");
        let marker = dir.path().join(RUN_PARTIAL_MARKER);
        fs::create_dir(&marker).expect("create a directory named like the marker");
        fs::write(marker.join("keep.txt"), "kept").expect("fill the directory");
        let csv = dir.path().join(OutputFile::Network.file_name());
        fs::write(&csv, "previous").expect("seed a previous result");

        let error = prepare_output_dir(dir.path()).expect_err("the marker cannot be written");

        assert!(
            matches!(&error, IoError::WriteFailed { path, .. } if *path == marker),
            "{error:?}"
        );
        assert_eq!(fs::read(&csv).unwrap(), b"previous");
    }

    #[test]
    fn partial_marker_v1_is_pinned() {
        let dir = TempDir::new().expect("create temp dir");

        prepare_output_dir(dir.path()).expect("prepare the directory");

        assert_eq!(
            fs::read(dir.path().join(RUN_PARTIAL_MARKER)).unwrap(),
            b"{\n  \"versao_formato\": 1,\n  \"status\": \"em_andamento\",\n  \"cadeia_erro\": []\n}\n"
        );
    }

    #[test]
    fn prepare_creates_a_missing_directory() {
        let dir = TempDir::new().expect("create temp dir");
        let results = dir.path().join("case").join("RESULTADOS");

        prepare_output_dir(&results).expect("prepare the directory");

        assert_eq!(names_in(&results), [RUN_PARTIAL_MARKER]);
    }

    #[test]
    fn remove_partial_marker_keeps_the_results() {
        let dir = TempDir::new().expect("create temp dir");
        prepare_output_dir(dir.path()).expect("prepare the directory");
        let csv = dir.path().join(OutputFile::Hydro.file_name());
        fs::write(&csv, "rows").expect("write a result");

        remove_partial_marker(dir.path()).expect("remove the marker");
        remove_partial_marker(dir.path()).expect("a missing marker is not an error");

        assert_eq!(names_in(dir.path()), [OutputFile::Hydro.file_name()]);
        assert_eq!(fs::read(&csv).unwrap(), b"rows");
    }

    #[test]
    fn failed_marker_v1_is_pinned() {
        let dir = TempDir::new().expect("create temp dir");
        let error = IoError::WriteFailed {
            path: PathBuf::from("out"),
            source: io::Error::other("bad \"name\" in C:\\dir\nline 2 \u{e9}"),
        };

        record_failure(dir.path(), &error).expect("record the failure");

        assert_eq!(
            fs::read(dir.path().join(RUN_PARTIAL_MARKER)).unwrap(),
            "{\n  \"versao_formato\": 1,\n  \"status\": \"falhou\",\n  \"cadeia_erro\": [\n    \
             \"failed to write out: bad \\\"name\\\" in C:\\\\dir\\nline 2 \u{e9}\",\n    \
             \"bad \\\"name\\\" in C:\\\\dir\\nline 2 \u{e9}\"\n  ]\n}\n"
                .as_bytes()
        );
    }

    #[test]
    fn record_failure_replaces_the_running_marker() {
        let dir = TempDir::new().expect("create temp dir");
        prepare_output_dir(dir.path()).expect("prepare the directory");

        record_failure(dir.path(), &IoError::invalid_data("no cause")).expect("record the failure");

        let marker = fs::read_to_string(dir.path().join(RUN_PARTIAL_MARKER)).unwrap();
        assert!(marker.contains("\"status\": \"falhou\""), "{marker}");
        assert!(!marker.contains("em_andamento"), "{marker}");
        assert!(marker.contains("\"no cause\""), "{marker}");
        assert_eq!(names_in(dir.path()), [RUN_PARTIAL_MARKER]);
    }
}
