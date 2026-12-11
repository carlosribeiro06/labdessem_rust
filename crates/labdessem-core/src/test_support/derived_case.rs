//! Shared derived-case builder for golden and end-to-end tests (ADR-005).
//!
//! A derived case is a copy of `examples/<example>` (`CAD`, `OPER`, `study_config.json`) inside a
//! temporary directory, edited through row-level operations that keep a leading BOM, the line
//! terminators and every cell they do not target. The source example is only ever read, and
//! `RESULTADOS` is never copied.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use tempfile::TempDir;

const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
const CONFIG_FILE: &str = "study_config.json";
const BOM: char = '\u{feff}';

fn invalid_input(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn invalid_data(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Prefixes an I/O error with the path it concerns, keeping its kind.
fn at(path: &str) -> impl FnOnce(io::Error) -> io::Error {
    move |error| io::Error::new(error.kind(), format!("{path}: {error}"))
}

fn copy_dir_recursive(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Splits a line into its content and its trailing `\r\n` / `\n`, so edits preserve line endings.
fn split_terminator(line: &str) -> (&str, &str) {
    let content = line.trim_end_matches(['\r', '\n']);
    (content, &line[content.len()..])
}

/// One non-blank data line of a `;` CSV together with the header that names its fields.
pub struct CsvRow<'a> {
    header: &'a [&'a str],
    fields: &'a [&'a str],
}

impl CsvRow<'_> {
    /// Trimmed field under the header column `column`, or `None` if the column is unknown.
    pub fn get(&self, column: &str) -> Option<&str> {
        let index = self.header.iter().position(|name| *name == column)?;
        self.fields.get(index).copied().map(str::trim)
    }

    /// First field, trimmed, as the entity code; `None` if it is not a `u32`.
    pub fn code(&self) -> Option<u32> {
        self.fields.first()?.trim().parse().ok()
    }
}

struct Line<'a> {
    content: &'a str,
    terminator: &'a str,
    /// Raw `;` fields; empty for a blank line.
    fields: Vec<&'a str>,
}

impl Line<'_> {
    fn push_to(&self, out: &mut String) {
        out.push_str(self.content);
        out.push_str(self.terminator);
    }
}

/// A parsed CSV file: its BOM, its header names (BOM removed, trimmed) and every line, the header
/// being line 0.
struct Csv<'a> {
    relative: &'a str,
    bom: &'a str,
    header: Vec<&'a str>,
    lines: Vec<Line<'a>>,
}

impl<'a> Csv<'a> {
    fn parse(relative: &'a str, text: &'a str) -> io::Result<Self> {
        let body = text.strip_prefix(BOM).unwrap_or(text);
        let bom = &text[..text.len() - body.len()];
        let lines: Vec<Line<'a>> = body
            .split_inclusive('\n')
            .map(|raw| {
                let (content, terminator) = split_terminator(raw);
                let fields = if content.trim().is_empty() {
                    Vec::new()
                } else {
                    content.split(';').collect()
                };
                Line {
                    content,
                    terminator,
                    fields,
                }
            })
            .collect();
        let header_line = lines
            .first()
            .ok_or_else(|| invalid_data(format!("{relative}: file is empty")))?;
        let header: Vec<&str> = header_line.fields.iter().copied().map(str::trim).collect();
        if let Some(line) = lines
            .iter()
            .skip(1)
            .find(|line| !line.fields.is_empty() && line.fields.len() != header.len())
        {
            return Err(invalid_data(format!(
                "{relative}: line has {} fields, the header has {}",
                line.fields.len(),
                header.len()
            )));
        }
        Ok(Self {
            relative,
            bom,
            header,
            lines,
        })
    }

    fn column(&self, name: &str) -> io::Result<usize> {
        self.header
            .iter()
            .position(|field| *field == name)
            .ok_or_else(|| {
                invalid_input(format!(
                    "{}: column {name} not found in the header",
                    self.relative
                ))
            })
    }

    /// Whether line `index` is a data line (not the header, not blank) that `select` picks.
    fn selects(
        &self,
        index: usize,
        line: &Line<'_>,
        select: &impl Fn(&CsvRow<'_>) -> bool,
    ) -> bool {
        index > 0
            && !line.fields.is_empty()
            && select(&CsvRow {
                header: &self.header,
                fields: &line.fields,
            })
    }
}

/// Temporary, editable copy of one `examples/<example>` case; dropping it deletes the copy.
///
/// Every edit resolves its `relative` path below the copy and rejects absolute paths and `..`, so
/// nothing can reach the source example.
#[derive(Debug)]
pub struct DerivedCase {
    dir: TempDir,
}

impl DerivedCase {
    /// Copies `CAD`, `OPER` and `study_config.json` of `examples/<example>` into a fresh directory.
    pub fn from_example(example: &str) -> io::Result<Self> {
        let source = Path::new(EXAMPLES).join(example);
        let dir = TempDir::new()?;
        for subdir in ["CAD", "OPER"] {
            copy_dir_recursive(&source.join(subdir), &dir.path().join(subdir))
                .map_err(at(example))?;
        }
        fs::copy(source.join(CONFIG_FILE), dir.path().join(CONFIG_FILE)).map_err(at(example))?;
        Ok(Self { dir })
    }

    /// Root of the copy.
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    fn resolve(&self, relative: &str) -> io::Result<PathBuf> {
        let relative_path = Path::new(relative);
        if relative_path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(invalid_input(format!(
                "{relative}: derived-case paths must be relative and free of `..`"
            )));
        }
        Ok(self.dir.path().join(relative_path))
    }

    fn edit_csv<T>(
        &self,
        relative: &str,
        edit: impl FnOnce(&Csv<'_>) -> io::Result<(String, T)>,
    ) -> io::Result<T> {
        let path = self.resolve(relative)?;
        let text = fs::read_to_string(&path).map_err(at(relative))?;
        let csv = Csv::parse(relative, &text)?;
        let (body, outcome) = edit(&csv)?;
        fs::write(&path, [csv.bom, body.as_str()].concat()).map_err(at(relative))?;
        Ok(outcome)
    }

    /// Replaces the whole `study_config.json` of the copy.
    pub fn write_config(&self, json: &str) -> io::Result<()> {
        fs::write(self.dir.path().join(CONFIG_FILE), json).map_err(at(CONFIG_FILE))
    }

    /// Sets the value of `key` in `study_config.json`, keeping its indentation and trailing comma.
    ///
    /// `key` must start exactly one line, as `"<key>":`; `value_json` is written unvalidated.
    pub fn set_config(&self, key: &str, value_json: &str) -> io::Result<()> {
        let path = self.dir.path().join(CONFIG_FILE);
        let text = fs::read_to_string(&path).map_err(at(CONFIG_FILE))?;
        let prefix = format!("\"{key}\":");
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let matching: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.trim_start().starts_with(&prefix))
            .map(|(index, _)| index)
            .collect();
        let index = match matching.as_slice() {
            [index] => *index,
            [] => {
                return Err(invalid_input(format!("{CONFIG_FILE}: key {key} not found")));
            }
            many => {
                return Err(invalid_data(format!(
                    "{CONFIG_FILE}: key {key} starts {} lines",
                    many.len()
                )));
            }
        };
        let (content, terminator) = split_terminator(lines[index]);
        let indent = &content[..content.len() - content.trim_start().len()];
        let comma = if content.trim_end().ends_with(',') {
            ","
        } else {
            ""
        };
        let replaced = format!("{indent}\"{key}\": {value_json}{comma}{terminator}");
        let rewritten: String = lines
            .iter()
            .enumerate()
            .map(|(i, line)| if i == index { replaced.as_str() } else { line })
            .collect();
        fs::write(path, rewritten).map_err(at(CONFIG_FILE))
    }

    /// Sets `column` to `value` on every data row `select` picks; returns the number of rows set.
    pub fn set_cells(
        &self,
        relative: &str,
        column: &str,
        value: &str,
        select: impl Fn(&CsvRow<'_>) -> bool,
    ) -> io::Result<usize> {
        self.edit_csv(relative, |csv| {
            let column_index = csv.column(column)?;
            let mut rewritten = String::new();
            let mut changed = 0;
            for (index, line) in csv.lines.iter().enumerate() {
                if csv.selects(index, line, &select) {
                    let fields: Vec<&str> = line
                        .fields
                        .iter()
                        .enumerate()
                        .map(|(i, field)| if i == column_index { value } else { field })
                        .collect();
                    rewritten.push_str(&fields.join(";"));
                    rewritten.push_str(line.terminator);
                    changed += 1;
                } else {
                    line.push_to(&mut rewritten);
                }
            }
            Ok((rewritten, changed))
        })
    }

    /// Drops every data row `select` picks and keeps the header; returns the number dropped.
    pub fn remove_rows(
        &self,
        relative: &str,
        select: impl Fn(&CsvRow<'_>) -> bool,
    ) -> io::Result<usize> {
        self.edit_csv(relative, |csv| {
            let mut kept = String::new();
            let mut removed = 0;
            for (index, line) in csv.lines.iter().enumerate() {
                if csv.selects(index, line, &select) {
                    removed += 1;
                } else {
                    line.push_to(&mut kept);
                }
            }
            Ok((kept, removed))
        })
    }

    /// Inserts a copy of the first data row `select` picks right below it; returns the 1-based file
    /// line of the copy. Fails with `InvalidInput` if no row is selected.
    pub fn duplicate_row(
        &self,
        relative: &str,
        select: impl Fn(&CsvRow<'_>) -> bool,
    ) -> io::Result<usize> {
        self.edit_csv(relative, |csv| {
            let mut rewritten = String::new();
            let mut copy_line = None;
            for (index, line) in csv.lines.iter().enumerate() {
                line.push_to(&mut rewritten);
                if copy_line.is_none() && csv.selects(index, line, &select) {
                    if line.terminator.is_empty() {
                        rewritten.push('\n');
                    }
                    line.push_to(&mut rewritten);
                    copy_line = Some(index + 2);
                }
            }
            let copy_line = copy_line.ok_or_else(|| {
                invalid_input(format!("{relative}: no row selected to duplicate"))
            })?;
            Ok((rewritten, copy_line))
        })
    }

    /// Removes the named columns (matched against the trimmed header names) from every line.
    pub fn drop_columns(&self, relative: &str, columns: &[&str]) -> io::Result<()> {
        self.edit_csv(relative, |csv| {
            let dropped = columns
                .iter()
                .map(|column| csv.column(column))
                .collect::<io::Result<Vec<_>>>()?;
            let mut rewritten = String::new();
            for line in &csv.lines {
                if line.fields.is_empty() {
                    line.push_to(&mut rewritten);
                    continue;
                }
                let remaining: Vec<&str> = line
                    .fields
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !dropped.contains(index))
                    .map(|(_, field)| *field)
                    .collect();
                rewritten.push_str(&remaining.join(";"));
                rewritten.push_str(line.terminator);
            }
            Ok((rewritten, ()))
        })
    }

    /// Appends `rows` at the end, each closed by the header's terminator (`\n` if the header has
    /// none), after closing a last line that lacks one. A row must have the header's field count.
    pub fn append_rows(&self, relative: &str, rows: &[&str]) -> io::Result<()> {
        self.edit_csv(relative, |csv| {
            if let Some(row) = rows
                .iter()
                .find(|row| row.split(';').count() != csv.header.len())
            {
                return Err(invalid_data(format!(
                    "{relative}: appended row `{row}` does not have the header's {} fields",
                    csv.header.len()
                )));
            }
            let terminator = match csv.lines[0].terminator {
                "" => "\n",
                header_terminator => header_terminator,
            };
            let mut rewritten = String::new();
            for line in &csv.lines {
                line.push_to(&mut rewritten);
            }
            if !rewritten.ends_with('\n') {
                rewritten.push_str(terminator);
            }
            for row in rows {
                rewritten.push_str(row);
                rewritten.push_str(terminator);
            }
            Ok((rewritten, ()))
        })
    }

    /// Deletes a file of the copy.
    pub fn remove_file(&self, relative: &str) -> io::Result<()> {
        fs::remove_file(self.resolve(relative)?).map_err(at(relative))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::error::Error;
    use std::fmt::Debug;

    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use super::{DerivedCase, EXAMPLES, split_terminator};

    const EXAMPLE: &str = "24Barras";
    const BOM_TEXT: &str = "\u{feff}";

    fn source(relative: &str) -> PathBuf {
        Path::new(EXAMPLES).join(EXAMPLE).join(relative)
    }

    fn files_below(root: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).expect("list directory") {
                let entry = entry.expect("read entry");
                if entry.file_type().expect("file type").is_dir() {
                    pending.push(entry.path());
                } else {
                    files.push(
                        entry
                            .path()
                            .strip_prefix(root)
                            .expect("below root")
                            .to_path_buf(),
                    );
                }
            }
        }
        files.sort();
        files
    }

    fn assert_rejected<T: Debug>(result: io::Result<T>, kind: io::ErrorKind, relative: &str) {
        let error = result.expect_err("the edit must fail");
        assert_eq!(error.kind(), kind, "{relative}: {error}");
        assert!(
            error.to_string().contains(relative),
            "the message must name `{relative}`: {error}"
        );
    }

    /// `(line, cell, text)` of every cell that differs; asserts that terminators, line counts and
    /// field counts are unchanged.
    fn changed_cells(before: &str, after: &str) -> Vec<(usize, usize, String)> {
        let before_lines: Vec<&str> = before.split_inclusive('\n').collect();
        let after_lines: Vec<&str> = after.split_inclusive('\n').collect();
        assert_eq!(after_lines.len(), before_lines.len(), "line count changed");
        let mut cells = Vec::new();
        for (index, (before_line, after_line)) in before_lines.iter().zip(&after_lines).enumerate()
        {
            let (before_content, before_terminator) = split_terminator(before_line);
            let (after_content, after_terminator) = split_terminator(after_line);
            assert_eq!(
                after_terminator, before_terminator,
                "line {index}: terminator changed"
            );
            let before_fields: Vec<&str> = before_content.split(';').collect();
            let after_fields: Vec<&str> = after_content.split(';').collect();
            assert_eq!(
                after_fields.len(),
                before_fields.len(),
                "line {index}: field count changed"
            );
            for (cell, (before_field, after_field)) in
                before_fields.iter().zip(&after_fields).enumerate()
            {
                if before_field != after_field {
                    cells.push((index, cell, (*after_field).to_owned()));
                }
            }
        }
        cells
    }

    #[test]
    fn from_example_copies_cad_oper_and_config() -> Result<(), Box<dyn Error>> {
        // Act
        let case = DerivedCase::from_example(EXAMPLE)?;

        // Assert
        for subdir in ["CAD", "OPER"] {
            let source_dir = source(subdir);
            let copy_dir = case.path().join(subdir);
            let source_files = files_below(&source_dir);
            assert!(
                !source_files.is_empty(),
                "examples/{EXAMPLE}/{subdir} has no files"
            );
            assert_eq!(
                files_below(&copy_dir),
                source_files,
                "{subdir}: copied file list differs"
            );
            for relative in &source_files {
                assert!(
                    fs::read(source_dir.join(relative))? == fs::read(copy_dir.join(relative))?,
                    "{subdir}/{}: copied bytes differ from the source",
                    relative.display()
                );
            }
        }
        let config = fs::read_to_string(case.path().join("study_config.json"))?;
        assert_eq!(config, fs::read_to_string(source("study_config.json"))?);
        assert!(
            config.contains("\"rede\": 1,"),
            "unexpected config: {config}"
        );
        assert!(
            !case.path().join("RESULTADOS").exists(),
            "RESULTADOS must not be copied"
        );
        assert_rejected(
            DerivedCase::from_example("NoSuchExample"),
            io::ErrorKind::NotFound,
            "NoSuchExample",
        );
        Ok(())
    }

    #[test]
    fn row_edits_stay_local() -> Result<(), Box<dyn Error>> {
        // Arrange
        let geometry = "CAD/CAD_GEOMETRIA_UHE.csv";
        let plants = "CAD/CAD_UHE.csv";
        let fpha_table = "OPER/OPER_FPHA.csv";
        let mut snapshots = Vec::new();
        for relative in [geometry, plants, fpha_table] {
            snapshots.push((relative, fs::read(source(relative))?));
        }
        let source_geometry = fs::read_to_string(source(geometry))?;
        let source_plants = fs::read_to_string(source(plants))?;
        let case = DerivedCase::from_example(EXAMPLE)?;

        // Act
        let removed = case.remove_rows(geometry, |row| row.code() == Some(2))?;
        case.drop_columns(plants, &["Perda.m", "Eficiencia"])?;
        case.remove_file(fpha_table)?;

        // Assert
        assert!(removed > 0, "plant 2 has rows in CAD_GEOMETRIA_UHE.csv");
        let edited_geometry = fs::read_to_string(case.path().join(geometry))?;
        assert_eq!(
            edited_geometry.lines().next(),
            source_geometry.lines().next(),
            "the header must be kept"
        );
        assert_eq!(
            edited_geometry.lines().count(),
            source_geometry.lines().count() - removed,
            "only the plant 2 rows may be dropped"
        );
        for line in edited_geometry.lines().skip(1) {
            let first_field = line.split(';').next().unwrap_or_default().trim();
            assert_ne!(first_field, "2", "a plant 2 row survived: {line}");
        }

        let edited_plants = fs::read_to_string(case.path().join(plants))?;
        let header: Vec<&str> = edited_plants
            .lines()
            .next()
            .ok_or("edited CAD_UHE.csv lost its header")?
            .split(';')
            .collect();
        let source_header_width = source_plants
            .lines()
            .next()
            .ok_or("source CAD_UHE.csv has no header")?
            .split(';')
            .count();
        assert!(
            !header.contains(&"Perda.m") && !header.contains(&"Eficiencia"),
            "dropped columns still in the header: {header:?}"
        );
        assert_eq!(header.len(), source_header_width - 2);
        for line in edited_plants.lines() {
            assert_eq!(line.split(';').count(), header.len(), "ragged line: {line}");
        }

        assert!(
            !case.path().join(fpha_table).exists(),
            "OPER_FPHA.csv must be gone from the copy"
        );
        for (relative, bytes) in &snapshots {
            assert!(
                fs::read(source(relative))? == *bytes,
                "examples/{EXAMPLE}/{relative} changed while editing the derived case"
            );
        }
        Ok(())
    }

    #[test]
    fn set_cells_keeps_bom_terminators_and_other_cells() -> Result<(), Box<dyn Error>> {
        // Arrange
        let plants = "CAD/CAD_UHE.csv";
        let lines = "OPER/OPER_LINHA.csv";
        let plants_before = fs::read_to_string(source(plants))?;
        let plants_lines: Vec<&str> = plants_before.split_inclusive('\n').collect();
        let column = plants_lines
            .first()
            .ok_or("CAD_UHE.csv is empty")?
            .split(';')
            .position(|field| field.trim() == "Perda.m")
            .ok_or("Perda.m is not in the header of CAD_UHE.csv")?;
        let plant_line = plants_lines
            .iter()
            .skip(1)
            .position(|line| line.split(';').next().map(str::trim) == Some("0"))
            .ok_or("CAD_UHE.csv has no row for plant 0")?
            + 1;
        let lines_before = fs::read_to_string(source(lines))?;
        assert!(
            lines_before.starts_with(BOM_TEXT),
            "OPER_LINHA.csv is expected to start with a BOM"
        );
        let case = DerivedCase::from_example(EXAMPLE)?;
        fs::write(case.path().join("CAD/ragged.csv"), "Codigo;Valor\n0;1;2\n")?;

        // Act
        let changed = case.set_cells(plants, "Perda.m", "0", |row| row.code() == Some(0))?;
        let unknown_column =
            case.set_cells(plants, "NoSuchColumn", "0", |row| row.code() == Some(0));
        let ragged_line =
            case.set_cells("CAD/ragged.csv", "Valor", "9", |row| row.code() == Some(0));
        let line_changed = case.set_cells(lines, "Capacidade.mw", "380", |row| {
            row.get("De") == Some("6") && row.get("CodigoLinha") == Some("10")
        })?;

        // Assert
        assert_eq!(changed, 1, "plant 0 has exactly one row in CAD_UHE.csv");
        assert_rejected(unknown_column, io::ErrorKind::InvalidInput, plants);
        assert_rejected(ragged_line, io::ErrorKind::InvalidData, "CAD/ragged.csv");
        let plants_after = fs::read_to_string(case.path().join(plants))?;
        assert_eq!(
            changed_cells(&plants_before, &plants_after),
            [(plant_line, column, "0".to_owned())]
        );

        assert_eq!(line_changed, 1, "LINHA 10 is the only row 6;10");
        let lines_after = fs::read_to_string(case.path().join(lines))?;
        assert!(
            lines_after.starts_with(BOM_TEXT),
            "the BOM must be kept on write"
        );
        assert_eq!(
            changed_cells(&lines_before, &lines_after),
            [(10, 2, "380".to_owned())]
        );

        case.drop_columns(lines, &["De"])?;
        let lines_dropped = fs::read_to_string(case.path().join(lines))?;
        assert!(
            lines_dropped.starts_with("\u{feff}Para;Capacidade.mw;"),
            "dropping the BOM column must keep the BOM at the start: {lines_dropped:?}"
        );

        assert!(
            fs::read_to_string(source(plants))? == plants_before
                && fs::read_to_string(source(lines))? == lines_before,
            "examples/{EXAMPLE} changed while editing the derived case"
        );
        Ok(())
    }

    #[test]
    fn duplicate_row_keeps_line_terminators() -> Result<(), Box<dyn Error>> {
        // Arrange
        let tailrace = "CAD/CAD_TAILRACE.csv";
        let source_path = source(tailrace);
        let source_bytes = fs::read(&source_path)?;
        let source_text = String::from_utf8(source_bytes.clone())?;
        let source_lines: Vec<&str> = source_text.split_inclusive('\n').collect();
        let plant_index = source_lines
            .iter()
            .skip(1)
            .position(|line| line.split(';').next().map(str::trim) == Some("1"))
            .ok_or("CAD_TAILRACE.csv has no row for plant 1")?
            + 1;
        let case = DerivedCase::from_example(EXAMPLE)?;
        fs::write(
            case.path().join("CAD/no_final_newline.csv"),
            "Codigo;Valor\n0;1\n5;2",
        )?;
        fs::write(case.path().join("CAD/crlf.csv"), "Codigo;Valor\r\n0;1\r\n")?;

        // Act
        let copy_line = case.duplicate_row(tailrace, |row| row.code() == Some(1))?;
        let missing_plant = case.duplicate_row(tailrace, |row| row.code() == Some(99));
        let unterminated =
            case.duplicate_row("CAD/no_final_newline.csv", |row| row.code() == Some(5))?;
        let crlf = case.duplicate_row("CAD/crlf.csv", |row| row.code() == Some(0))?;

        // Assert
        assert_eq!(copy_line, plant_index + 2, "the copy follows the plant row");
        assert_rejected(missing_plant, io::ErrorKind::InvalidInput, tailrace);
        let edited_text = fs::read_to_string(case.path().join(tailrace))?;
        let edited_lines: Vec<&str> = edited_text.split_inclusive('\n').collect();
        assert_eq!(edited_lines.len(), source_lines.len() + 1);
        assert_eq!(edited_lines[plant_index], source_lines[plant_index]);
        assert_eq!(edited_lines[plant_index + 1], source_lines[plant_index]);
        let mut without_copy = edited_lines.clone();
        without_copy.remove(plant_index + 1);
        assert_eq!(without_copy, source_lines, "only one line may be added");
        assert_eq!(unterminated, 4);
        assert_eq!(
            fs::read_to_string(case.path().join("CAD/no_final_newline.csv"))?,
            "Codigo;Valor\n0;1\n5;2\n5;2"
        );
        assert_eq!(crlf, 3);
        assert_eq!(
            fs::read_to_string(case.path().join("CAD/crlf.csv"))?,
            "Codigo;Valor\r\n0;1\r\n0;1\r\n"
        );
        assert!(
            fs::read(&source_path)? == source_bytes,
            "examples/{EXAMPLE}/{tailrace} changed while editing the derived case"
        );
        Ok(())
    }

    #[test]
    fn set_config_replaces_one_value() -> Result<(), Box<dyn Error>> {
        // Arrange
        let case = DerivedCase::from_example(EXAMPLE)?;
        let before = fs::read_to_string(source("study_config.json"))?;
        let config = case.path().join("study_config.json");

        // Act
        case.set_config("opcao_execucao", "1")?;
        case.set_config("FPHA", "\"computed\"")?;
        case.set_config("EngMax", "0")?;

        // Assert
        let expected = before
            .replace("\"opcao_execucao\": 2,", "\"opcao_execucao\": 1,")
            .replace(
                "\"FPHA\": \"constant_productivity\",",
                "\"FPHA\": \"computed\",",
            )
            .replace("\"EngMax\": 1\n", "\"EngMax\": 0\n");
        assert_ne!(expected, before);
        assert_eq!(fs::read_to_string(&config)?, expected);

        case.write_config("{\r\n  \"alpha\": 1,\r\n  \"beta\": 2\r\n}\r\n")?;
        case.set_config("beta", "3")?;
        case.set_config("alpha", "[1, 2]")?;
        assert_eq!(
            fs::read_to_string(&config)?,
            "{\r\n  \"alpha\": [1, 2],\r\n  \"beta\": 3\r\n}\r\n"
        );

        assert_rejected(
            case.set_config("gamma", "0"),
            io::ErrorKind::InvalidInput,
            "study_config.json",
        );
        case.write_config("{\n  \"a\": 1,\n  \"a\": 2\n}\n")?;
        assert_rejected(
            case.set_config("a", "0"),
            io::ErrorKind::InvalidData,
            "study_config.json",
        );
        assert_eq!(
            fs::read_to_string(&config)?,
            "{\n  \"a\": 1,\n  \"a\": 2\n}\n"
        );
        assert!(
            fs::read_to_string(source("study_config.json"))? == before,
            "examples/{EXAMPLE}/study_config.json changed while editing the derived case"
        );
        Ok(())
    }

    #[test]
    fn append_rows_after_header_only_file() -> Result<(), Box<dyn Error>> {
        // Arrange
        let case = DerivedCase::from_example(EXAMPLE)?;
        let write = |name: &str, text: &str| fs::write(case.path().join("CAD").join(name), text);
        let read = |name: &str| fs::read_to_string(case.path().join("CAD").join(name));
        write("header_crlf.csv", "Codigo;Valor\r\n")?;
        write("header_bom.csv", "\u{feff}Codigo;Valor")?;
        write("unterminated.csv", "Codigo;Valor\r\n0;1")?;

        // Act
        case.append_rows("CAD/header_crlf.csv", &["1;2", "3;4"])?;
        case.append_rows("CAD/header_bom.csv", &["1;2"])?;
        case.append_rows("CAD/unterminated.csv", &["5;6"])?;
        let ragged = case.append_rows("CAD/header_crlf.csv", &["7;8", "9"]);

        // Assert
        assert_eq!(read("header_crlf.csv")?, "Codigo;Valor\r\n1;2\r\n3;4\r\n");
        assert_eq!(read("header_bom.csv")?, "\u{feff}Codigo;Valor\n1;2\n");
        assert_eq!(read("unterminated.csv")?, "Codigo;Valor\r\n0;1\r\n5;6\r\n");
        assert_rejected(ragged, io::ErrorKind::InvalidData, "CAD/header_crlf.csv");
        assert_eq!(
            read("header_crlf.csv")?,
            "Codigo;Valor\r\n1;2\r\n3;4\r\n",
            "a rejected append must not write"
        );
        Ok(())
    }

    #[test]
    fn paths_outside_the_copy_are_rejected() -> Result<(), Box<dyn Error>> {
        // Arrange
        let case = DerivedCase::from_example(EXAMPLE)?;
        let outside = TempDir::new()?;
        let victim = outside.path().join("victim.csv");
        fs::write(&victim, "Codigo;Valor\n0;1\n")?;
        let absolute = victim.to_str().ok_or("temp path is not UTF-8")?.to_owned();
        let outside_name = outside
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("temp dir name is not UTF-8")?;
        let sibling = format!("../{outside_name}/victim.csv");

        for relative in [absolute.as_str(), sibling.as_str(), "CAD/../../x.csv"] {
            // Act
            let results = [
                case.remove_rows(relative, |_| true).map(|_| ()),
                case.duplicate_row(relative, |_| true).map(|_| ()),
                case.set_cells(relative, "Valor", "9", |_| true).map(|_| ()),
                case.drop_columns(relative, &["Valor"]),
                case.append_rows(relative, &["9;9"]),
                case.remove_file(relative),
            ];

            // Assert
            for result in results {
                assert_rejected(result, io::ErrorKind::InvalidInput, relative);
            }
        }
        assert_eq!(fs::read_to_string(&victim)?, "Codigo;Valor\n0;1\n");
        Ok(())
    }
}
