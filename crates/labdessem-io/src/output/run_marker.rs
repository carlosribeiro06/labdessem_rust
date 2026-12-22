//! The run markers of `RESULTADOS`: what a run does to the directory before the solve and after the
//! last result file (ADR-013).
//!
//! ## Lifecycle of the markers
//!
//! [`prepare_output_dir`] writes [`RUN_PARTIAL_MARKER`] with status `em_andamento` before the case
//! is read. After the last result file, [`write_complete_marker`] writes [`RUN_COMPLETE_MARKER`] and
//! then [`remove_partial_marker`] deletes `execucao.partial`, in that order, so a crash in between
//! never leaves the directory without a marker. A `labdessem run` that fails leaves
//! `execucao.partial` behind, and [`record_failure`] rewrites it with status `falhou` and the chain
//! of the error.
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
//! ## Format of `execucao_completa.json`, version 1
//!
//! ```json
//! {
//!   "versao_formato": 1,
//!   "status": "completa",
//!   "arquivos": [
//!     {
//!       "nome": "resultado_hidreletricas.csv",
//!       "bytes": 270336
//!     }
//!   ]
//! }
//! ```
//!
//! Serialized like `execucao.partial`. It holds no date, host, duration or hash.
//!
//! | Field | Type | Value |
//! |-------|------|-------|
//! | `versao_formato` | unsigned integer | `1` |
//! | `status` | text | always `completa` |
//! | `arquivos` | list of objects | one per result file of this run, in the order of [`OutputFile::ALL`] (8 to 14 items) |
//! | `arquivos[].nome` | text | file name inside `RESULTADOS`, without a path |
//! | `arquivos[].bytes` | unsigned 64-bit integer | size of the file in bytes |
//!
//! ## Rule for the reader of `RESULTADOS`
//!
//! - With [`RUN_COMPLETE_MARKER`] present a run finished and wrote every file of `arquivos`, even
//!   if `execucao.partial` is there too. Both are there when that run did not get to delete
//!   `execucao.partial` at the end (it was killed, or the deletion failed), or when a later run
//!   stopped before it deleted anything: the files are then still those of the run that finished.
//! - With only `execucao.partial` the run started and did not finish.
//! - Read `versao_formato` first. With a value other than 1, do not interpret the other fields; the
//!   two presence rules above still hold.
//! - Ignore unknown fields: a new field does not change the version. Removing a field or changing
//!   its meaning does. An unknown `status` of `execucao.partial` counts as not finished.
//! - A file in `RESULTADOS` that is not in `arquivos` is not from this run.
//! - `em_andamento` also covers a killed process, a panic and a power loss. It does not mean the
//!   process is alive.
//! - On Windows the directory is not synced before the success marker is written, so after a power
//!   loss `execucao_completa.json` can be present while the rename of a CSV is not. Elsewhere the
//!   directory is synced first.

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
        OutputFile, OutputPlan, RUN_COMPLETE_MARKER, RUN_PARTIAL_MARKER,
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

#[derive(Serialize)]
struct CompleteMarker<'a> {
    versao_formato: u32,
    status: &'a str,
    arquivos: &'a [MarkerFile<'a>],
}

#[derive(Serialize)]
struct MarkerFile<'a> {
    nome: &'a str,
    bytes: u64,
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
    write_marker(
        &results_dir.join(RUN_PARTIAL_MARKER),
        &PartialMarker {
            versao_formato: FORMAT_VERSION,
            status: "em_andamento",
            cadeia_erro: &[],
        },
    )?;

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
    write_marker(
        &results_dir.join(RUN_PARTIAL_MARKER),
        &PartialMarker {
            versao_formato: FORMAT_VERSION,
            status: "falhou",
            cadeia_erro: &chain,
        },
    )
}

/// Write `execucao_completa.json` at the end of a run, once every result file of `plan` exists.
///
/// In this order:
/// 1. reads the size of each file of [`OutputPlan::expected`] with `fs::metadata`; the directory is
///    never listed, so a foreign file cannot enter the marker and a missing one cannot go unnoticed;
/// 2. on Unix, syncs `results_dir`, so the renames of the CSV files reach the disk before the
///    marker does. It is not done on Windows;
/// 3. writes the marker through the atomic writer.
///
/// `plan` must come from the same `StudyConfig` as the run.
///
/// # Errors
/// - [`IoError::InvalidData`] with the path of a planned file whose size cannot be read, a missing
///   file above all. The marker is not written.
/// - [`IoError::WriteFailed`] with the path of `results_dir` when the sync fails, or of the marker
///   when it cannot be written.
pub fn write_complete_marker(results_dir: &Path, plan: &OutputPlan) -> Result<(), IoError> {
    let files = plan
        .expected()
        .iter()
        .map(|file| {
            let nome = file.file_name();
            let path = results_dir.join(nome);
            fs::metadata(&path)
                .map(|metadata| MarkerFile {
                    nome,
                    bytes: metadata.len(),
                })
                .map_err(|error| {
                    IoError::invalid_data(format!(
                        "cannot read the size of {}: {error}",
                        path.display()
                    ))
                })
        })
        .collect::<Result<Vec<_>, _>>()?;

    #[cfg(unix)]
    fs::File::open(results_dir)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| IoError::WriteFailed {
            path: results_dir.to_path_buf(),
            source,
        })?;

    write_marker(
        &results_dir.join(RUN_COMPLETE_MARKER),
        &CompleteMarker {
            versao_formato: FORMAT_VERSION,
            status: "completa",
            arquivos: &files,
        },
    )
}

fn write_marker(path: &Path, marker: &impl Serialize) -> Result<(), IoError> {
    write_atomic(path, |writer| {
        serde_json::to_writer_pretty(&mut *writer, marker)?;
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

    use super::{prepare_output_dir, record_failure, remove_partial_marker, write_complete_marker};
    use crate::{
        error::IoError,
        output::{
            OutputFile, OutputPlan, RUN_COMPLETE_MARKER, RUN_PARTIAL_MARKER, common::tmp_path,
        },
        study::{FphaOption, StudyConfig},
    };

    const FOREIGN_NOTE: &str = "anotacoes.txt";
    const FOREIGN_BACKUP: &str = "resultado_hidreletricas.csv.bak";

    const COMPLETE_V1: &str = r#"{
  "versao_formato": 1,
  "status": "completa",
  "arquivos": [
    {
      "nome": "resultado_hidreletricas.csv",
      "bytes": 1
    },
    {
      "nome": "resultado_termicas.csv",
      "bytes": 2
    },
    {
      "nome": "resultado_elevatorias.csv",
      "bytes": 3
    },
    {
      "nome": "resultado_renovaveis.csv",
      "bytes": 4
    },
    {
      "nome": "resultado_cmosist.csv",
      "bytes": 5
    },
    {
      "nome": "resultado_processo_iter.csv",
      "bytes": 6
    },
    {
      "nome": "resultado_rest_lim.csv",
      "bytes": 7
    },
    {
      "nome": "resultado_inviabilidade_lim.csv",
      "bytes": 8
    },
    {
      "nome": "resultado_fcf_eco.csv",
      "bytes": 9
    },
    {
      "nome": "resultado_fpha_computed.csv",
      "bytes": 10
    }
  ]
}
"#;

    fn plan_with_fcf_and_computed_fpha() -> OutputPlan {
        OutputPlan::from_config(&StudyConfig {
            opcao_execucao: 2,
            rede: 0,
            uct: 0,
            uch: 0,
            fpha: FphaOption::Computed,
            fcf: 1,
            ton_residual: 0,
            max_swallowing: 0,
        })
    }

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

    #[test]
    fn complete_marker_v1_is_pinned() {
        let dir = TempDir::new().expect("create temp dir");
        let plan = plan_with_fcf_and_computed_fpha();
        for (index, file) in plan.expected().iter().enumerate() {
            fs::write(dir.path().join(file.file_name()), vec![b'x'; index + 1])
                .expect("write a result");
        }
        fs::write(dir.path().join(FOREIGN_NOTE), "not in the plan").expect("seed a note");

        write_complete_marker(dir.path(), &plan).expect("write the marker");

        assert_eq!(
            fs::read(dir.path().join(RUN_COMPLETE_MARKER)).unwrap(),
            COMPLETE_V1.as_bytes()
        );
        assert!(!tmp_path(&dir.path().join(RUN_COMPLETE_MARKER)).exists());
    }

    #[test]
    fn complete_marker_requires_every_planned_file() {
        let dir = TempDir::new().expect("create temp dir");
        let plan = plan_with_fcf_and_computed_fpha();
        let missing = dir.path().join(OutputFile::FutureCostEco.file_name());
        for file in plan.expected() {
            if *file != OutputFile::FutureCostEco {
                fs::write(dir.path().join(file.file_name()), "rows").expect("write a result");
            }
        }

        let error =
            write_complete_marker(dir.path(), &plan).expect_err("a planned file is missing");

        assert!(matches!(&error, IoError::InvalidData(_)), "{error:?}");
        assert!(
            error.to_string().contains(&missing.display().to_string()),
            "{error}"
        );
        assert_eq!(names_in(dir.path()).len(), plan.expected().len() - 1);
        assert!(!dir.path().join(RUN_COMPLETE_MARKER).exists());
    }
}
