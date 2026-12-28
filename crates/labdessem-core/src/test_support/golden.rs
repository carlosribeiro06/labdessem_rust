//! Golden-snapshot codec for the bit-exact result contract (ADR-004).
//!
//! A variant is a directory `testdata/golden/<variant>/` with two files: `bits.golden`, the
//! numeric keys with every `f64` held and compared as `f64::to_bits` (no tolerance), and
//! `csv.golden`, the `RESULTADOS` CSV files compared byte for byte. Files are written only
//! when [`BLESS_ENV`] is `1`, and only when three captures agree. The v2 header records the
//! lock versions the capture was built with; see `testdata/golden/README.md`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Environment variable that switches [`check_or_bless_capture`] from comparing to writing.
pub const BLESS_ENV: &str = "LABDESSEM_BLESS_GOLDEN";

const HEADER: &str = "# labdessem golden v2";
const LOCK_PREFIX: &str = "# lock=";
const PROFILE_PREFIX: &str = "# profile=";
const THREADS_PREFIX: &str = "# threads=";
const PROFILE: &str = if cfg!(debug_assertions) {
    "debug"
} else {
    "release"
};
const FIRST_ENTRY_LINE: usize = 5;
const BITS_FILE: &str = "bits.golden";
const CSV_FILE: &str = "csv.golden";
const BUNDLE_MARK: &str = "=== ";
const BUNDLE_SIZE: &str = " bytes=";
const UNSTABLE: &str = "CLARIFICATION REQUIRED: UNSTABLE golden capture";
const BLESS_RUNS: usize = 3;
const SIGN_BIT: u64 = 1 << 63;

#[derive(Debug)]
enum GoldenValue {
    F64(u64),
    Text(String),
}

/// An ordered set of named captures; `f64` values are held as their bit patterns.
#[derive(Debug, Default)]
pub struct GoldenRecord {
    entries: BTreeMap<String, GoldenValue>,
}

impl GoldenRecord {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn f64(&mut self, key: impl Into<String>, value: f64) {
        self.insert(key.into(), GoldenValue::F64(value.to_bits()));
    }

    pub fn text(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let (key, value) = (key.into(), value.into());
        assert!(
            !value.contains(['\t', '\r', '\n']),
            "golden text value for key {key:?} contains a tab, CR or LF"
        );
        self.insert(key, GoldenValue::Text(value));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn insert(&mut self, key: String, value: GoldenValue) {
        assert!(
            !key.contains(['\t', '\r', '\n']),
            "golden key {key:?} contains a tab, CR or LF"
        );
        assert!(
            !self.entries.contains_key(&key),
            "duplicate golden key {key:?}"
        );
        self.entries.insert(key, value);
    }
}

/// The caller-supplied header lines of `bits.golden`. Only `lock` takes part in the check;
/// `threads` is informational, and `profile` is written from the build and never compared.
#[derive(Debug)]
pub struct GoldenHeader {
    pub lock: String,
    pub threads: String,
}

/// An ordered set of named CSV files, held as their exact bytes.
#[derive(Debug, Default)]
pub struct CsvBundle {
    files: BTreeMap<String, Vec<u8>>,
}

impl CsvBundle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: impl Into<String>, bytes: Vec<u8>) {
        let name = name.into();
        assert!(
            !name.contains(['/', '\t', '\r', '\n']),
            "golden file name {name:?} contains a slash, tab, CR or LF"
        );
        assert!(
            !self.files.contains_key(&name),
            "duplicate golden file {name:?}"
        );
        self.files.insert(name, bytes);
    }
}

/// What one run of a variant produces: the numeric keys and the CSV files.
#[derive(Debug)]
pub struct GoldenCapture {
    pub record: GoldenRecord,
    pub csv: CsvBundle,
}

/// A golden check or bless failure; the string is the full human-readable report.
pub struct GoldenFailure(pub String);

impl fmt::Display for GoldenFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for GoldenFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GoldenFailure {}

pub fn render(record: &GoldenRecord, header: &GoldenHeader) -> String {
    assert!(
        !header.lock.contains(['\r', '\n']) && !header.threads.contains(['\r', '\n']),
        "golden header text contains CR or LF"
    );
    let mut out = format!(
        "{HEADER}\n{LOCK_PREFIX}{}\n{PROFILE_PREFIX}{PROFILE}\n{THREADS_PREFIX}{}\n",
        header.lock, header.threads
    );
    for (key, value) in &record.entries {
        match value {
            GoldenValue::F64(bits) => out.push_str(&format!(
                "{key}\tf64\t0x{bits:016x}\t{:?}\n",
                f64::from_bits(*bits)
            )),
            GoldenValue::Text(text) => out.push_str(&format!("{key}\ttext\t{text}\n")),
        }
    }
    out
}

/// Reads a rendered record and its header; the hex column is authoritative and the decimal
/// column is ignored. The `profile` line must be present but its value is not returned.
pub fn parse(text: &str) -> Result<(GoldenRecord, GoldenHeader), GoldenFailure> {
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return Err(GoldenFailure(format!("line 1: expected {HEADER:?}")));
    }
    let lock = header_value(lines.next(), LOCK_PREFIX, 2)?;
    header_value(lines.next(), PROFILE_PREFIX, 3)?;
    let threads = header_value(lines.next(), THREADS_PREFIX, 4)?;
    let mut record = GoldenRecord::new();
    for (index, line) in lines.enumerate() {
        let number = index + FIRST_ENTRY_LINE;
        let (key, value) = parse_entry(line)
            .ok_or_else(|| GoldenFailure(format!("line {number}: malformed entry {line:?}")))?;
        if record.entries.contains_key(&key) {
            return Err(GoldenFailure(format!(
                "line {number}: duplicate key {key:?}"
            )));
        }
        record.entries.insert(key, value);
    }
    Ok((record, GoldenHeader { lock, threads }))
}

fn header_value(line: Option<&str>, prefix: &str, number: usize) -> Result<String, GoldenFailure> {
    line.and_then(|line| line.strip_prefix(prefix))
        .map(str::to_owned)
        .ok_or_else(|| GoldenFailure(format!("line {number}: expected `{prefix}<text>`")))
}

fn parse_entry(line: &str) -> Option<(String, GoldenValue)> {
    let mut parts = line.splitn(4, '\t');
    let key = parts.next()?.to_owned();
    let value = match parts.next()? {
        "f64" => {
            let bits = u64::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok()?;
            parts.next()?;
            GoldenValue::F64(bits)
        }
        "text" => {
            let text = parts.next()?.to_owned();
            if parts.next().is_some() {
                return None;
            }
            GoldenValue::Text(text)
        }
        _ => return None,
    };
    Some((key, value))
}

/// Compares by key. Text compares by equality and `f64` by bits.
pub fn compare(expected: &GoldenRecord, actual: &GoldenRecord) -> Result<(), GoldenFailure> {
    let lines = mismatches(expected, actual);
    if lines.is_empty() {
        Ok(())
    } else {
        Err(GoldenFailure(format!(
            "{} golden key(s) differ:\n{}",
            lines.len(),
            lines.join("\n")
        )))
    }
}

fn mismatches(expected: &GoldenRecord, actual: &GoldenRecord) -> Vec<String> {
    let mut lines = Vec::new();
    for (key, want) in &expected.entries {
        match (want, actual.entries.get(key)) {
            (_, None) => lines.push(format!("{key}: missing from actual")),
            (GoldenValue::F64(exp_bits), Some(GoldenValue::F64(act_bits))) => {
                if exp_bits != act_bits {
                    let exp = f64::from_bits(*exp_bits);
                    let act = f64::from_bits(*act_bits);
                    lines.push(format!(
                        "{key}: expected 0x{exp_bits:016x} ({exp:?}), actual 0x{act_bits:016x} ({act:?}), {} ulp apart",
                        ulp_distance(exp, act)
                    ));
                }
            }
            (GoldenValue::Text(exp), Some(GoldenValue::Text(act))) => {
                if exp != act {
                    lines.push(format!("{key}: expected text {exp:?}, actual {act:?}"));
                }
            }
            (_, Some(_)) => lines.push(format!("{key}: value kind differs")),
        }
    }
    lines.extend(
        actual
            .entries
            .keys()
            .filter(|key| !expected.entries.contains_key(*key))
            .map(|key| format!("{key}: extra key in actual")),
    );
    lines
}

/// Writes each file, in name order, as `=== <name> bytes=<N>\n`, the `N` exact bytes and `\n`.
pub fn render_bundle(bundle: &CsvBundle) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, bytes) in &bundle.files {
        out.extend_from_slice(
            format!("{BUNDLE_MARK}{name}{BUNDLE_SIZE}{}\n", bytes.len()).as_bytes(),
        );
        out.extend_from_slice(bytes);
        out.push(b'\n');
    }
    out
}

/// Reads a rendered bundle; the `bytes=<N>` count delimits each file's content.
pub fn parse_bundle(bytes: &[u8]) -> Result<CsvBundle, GoldenFailure> {
    let mut bundle = CsvBundle::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let offset = bytes.len() - rest.len();
        let number = bytes[..offset].split(|&byte| byte == b'\n').count();
        let header_end = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or_else(|| GoldenFailure(format!("line {number}: unterminated entry header")))?;
        let (name, size) = parse_bundle_header(&rest[..header_end]).ok_or_else(|| {
            GoldenFailure(format!(
                "line {number}: malformed entry header {:?}",
                String::from_utf8_lossy(&rest[..header_end])
            ))
        })?;
        let body = &rest[header_end + 1..];
        if body.get(size) != Some(&b'\n') {
            return Err(GoldenFailure(format!(
                "line {number}: `bytes={size}` does not match the content of {name:?}"
            )));
        }
        if bundle.files.contains_key(name) {
            return Err(GoldenFailure(format!(
                "line {number}: duplicate file {name:?}"
            )));
        }
        bundle.files.insert(name.to_owned(), body[..size].to_vec());
        rest = &body[size + 1..];
    }
    Ok(bundle)
}

fn parse_bundle_header(line: &[u8]) -> Option<(&str, usize)> {
    let (name, size) = std::str::from_utf8(line)
        .ok()?
        .strip_prefix(BUNDLE_MARK)?
        .rsplit_once(BUNDLE_SIZE)?;
    Some((name, size.parse().ok()?))
}

/// Compares by file name and then byte for byte; a differing file is reported at its first
/// differing line.
pub fn compare_bundle(expected: &CsvBundle, actual: &CsvBundle) -> Result<(), GoldenFailure> {
    let lines = bundle_mismatches(expected, actual);
    if lines.is_empty() {
        Ok(())
    } else {
        Err(GoldenFailure(format!(
            "{} golden file(s) differ:\n{}",
            lines.len(),
            lines.join("\n")
        )))
    }
}

fn bundle_mismatches(expected: &CsvBundle, actual: &CsvBundle) -> Vec<String> {
    let mut lines = Vec::new();
    for (name, want) in &expected.files {
        match actual.files.get(name) {
            None => lines.push(format!("{name}: missing from actual")),
            Some(got) if got != want => lines.push(first_differing_line(name, want, got)),
            Some(_) => {}
        }
    }
    lines.extend(
        actual
            .files
            .keys()
            .filter(|name| !expected.files.contains_key(*name))
            .map(|name| format!("{name}: extra file in actual")),
    );
    lines
}

fn first_differing_line(name: &str, expected: &[u8], actual: &[u8]) -> String {
    let exp: Vec<&[u8]> = expected.split(|&byte| byte == b'\n').collect();
    let act: Vec<&[u8]> = actual.split(|&byte| byte == b'\n').collect();
    let index = exp
        .iter()
        .zip(&act)
        .position(|(e, a)| e != a)
        .unwrap_or(exp.len().min(act.len()));
    let show = |line: Option<&&[u8]>| {
        line.map_or("<end of file>".to_owned(), |line| {
            format!("{:?}", String::from_utf8_lossy(line))
        })
    };
    format!(
        "{name}: line {} differs\n  expected: {}\n  actual:   {}",
        index + 1,
        show(exp.get(index)),
        show(act.get(index))
    )
}

fn ordered(value: f64) -> i128 {
    let bits = value.to_bits();
    let magnitude = i128::from(bits & !SIGN_BIT);
    if bits & SIGN_BIT == 0 {
        magnitude
    } else {
        -magnitude
    }
}

/// Distance in representable floats between `a` and `b`; `+0.0` and `-0.0` are 0 apart.
/// A diagnostic for failure reports only, never a pass criterion.
pub fn ulp_distance(a: f64, b: f64) -> u64 {
    (ordered(a) - ordered(b)).unsigned_abs() as u64
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

pub fn bless_requested() -> bool {
    std::env::var(BLESS_ENV).is_ok_and(|value| value == "1")
}

pub fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/golden")
        .join(name)
}

/// Compares `capture()` with `testdata/golden/<variant>/{bits.golden,csv.golden}`, or writes
/// both files when blessing.
///
/// A check runs one capture and reports the failures of both files in one message. A `lock`
/// that differs from the header of `bits.golden` fails before any key is compared. Blessing
/// runs three captures and writes only when they are identical; otherwise it returns a
/// `CLARIFICATION REQUIRED: UNSTABLE golden capture` failure and writes nothing.
pub fn check_or_bless_capture(
    variant: &str,
    header: &GoldenHeader,
    capture: impl Fn() -> GoldenCapture,
) -> Result<(), GoldenFailure> {
    check_or_bless_at(&golden_path(variant), bless_requested(), header, capture)
}

fn check_or_bless_at(
    dir: &Path,
    bless: bool,
    header: &GoldenHeader,
    capture: impl Fn() -> GoldenCapture,
) -> Result<(), GoldenFailure> {
    if bless {
        return bless_at(dir, header, capture);
    }
    let actual = capture();
    let bits = check_bits(&dir.join(BITS_FILE), header, &actual.record);
    let csv = check_csv(&dir.join(CSV_FILE), &actual.csv);
    let failures: Vec<String> = [bits, csv]
        .into_iter()
        .filter_map(Result::err)
        .map(|failure| failure.0)
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(GoldenFailure(failures.join("\n")))
    }
}

fn check_bits(
    path: &Path,
    header: &GoldenHeader,
    actual: &GoldenRecord,
) -> Result<(), GoldenFailure> {
    let text = fs::read_to_string(path).map_err(|error| read_failure(path, &error))?;
    let (expected, golden) = parse(&text).map_err(|failure| with_path(path, &failure))?;
    if golden.lock != header.lock {
        return Err(with_path(
            path,
            &GoldenFailure(format!(
                "lock versions differ: golden {}, build {}; a solver or toolchain change is a result change (ARCHITECTURE.md, Result contract)",
                golden.lock, header.lock
            )),
        ));
    }
    compare(&expected, actual).map_err(|failure| with_path(path, &failure))
}

fn check_csv(path: &Path, actual: &CsvBundle) -> Result<(), GoldenFailure> {
    let bytes = fs::read(path).map_err(|error| read_failure(path, &error))?;
    let expected = parse_bundle(&bytes).map_err(|failure| with_path(path, &failure))?;
    compare_bundle(&expected, actual).map_err(|failure| with_path(path, &failure))
}

fn bless_at(
    dir: &Path,
    header: &GoldenHeader,
    capture: impl Fn() -> GoldenCapture,
) -> Result<(), GoldenFailure> {
    let first = capture();
    for _ in 1..BLESS_RUNS {
        let run = capture();
        let mut unstable = mismatches(&first.record, &run.record);
        unstable.extend(bundle_mismatches(&first.csv, &run.csv));
        if !unstable.is_empty() {
            return Err(GoldenFailure(format!(
                "{UNSTABLE} for {}:\n{}",
                dir.display(),
                unstable.join("\n")
            )));
        }
    }
    write_golden(
        &dir.join(BITS_FILE),
        render(&first.record, header).as_bytes(),
    )?;
    write_golden(&dir.join(CSV_FILE), &render_bundle(&first.csv))
}

fn write_golden(path: &Path, bytes: &[u8]) -> Result<(), GoldenFailure> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|error| io_failure("create directory", dir, &error))?;
    }
    fs::write(path, bytes).map_err(|error| io_failure("write", path, &error))
}

fn read_failure(path: &Path, error: &io::Error) -> GoldenFailure {
    if error.kind() == io::ErrorKind::NotFound {
        GoldenFailure(format!(
            "golden file {} is missing; create it with `{BLESS_ENV}=1 cargo test`",
            path.display()
        ))
    } else {
        io_failure("read", path, error)
    }
}

fn io_failure(action: &str, path: &Path, error: &io::Error) -> GoldenFailure {
    GoldenFailure(format!("cannot {action} {}: {error}", path.display()))
}

fn with_path(path: &Path, failure: &GoldenFailure) -> GoldenFailure {
    GoldenFailure(format!("{}: {}", path.display(), failure.0))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{
        BLESS_ENV, CsvBundle, GoldenCapture, GoldenHeader, GoldenRecord, PROFILE,
        check_or_bless_at, compare, compare_bundle, fnv1a64, golden_path, parse, parse_bundle,
        render, render_bundle, ulp_distance,
    };
    use std::cell::Cell;
    use std::fs;
    use std::path::{Path, PathBuf};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("labdessem-golden-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn dir(&self) -> PathBuf {
            self.0.join("nested")
        }

        fn bits(&self) -> PathBuf {
            self.dir().join("bits.golden")
        }

        fn csv(&self) -> PathBuf {
            self.dir().join("csv.golden")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn header() -> GoldenHeader {
        GoldenHeader {
            lock: "lock-a".to_owned(),
            threads: "1".to_owned(),
        }
    }

    fn capture_of(value: f64, csv: &[u8]) -> GoldenCapture {
        let mut record = GoldenRecord::new();
        record.f64("k", value);
        let mut bundle = CsvBundle::new();
        bundle.insert("a.csv", csv.to_vec());
        GoldenCapture {
            record,
            csv: bundle,
        }
    }

    fn alternating(other_value: f64, other_csv: &'static [u8]) -> impl Fn() -> GoldenCapture {
        let calls = Cell::new(0u32);
        move || {
            let n = calls.get();
            calls.set(n + 1);
            if n.is_multiple_of(2) {
                capture_of(1.0, b"a\n1\n")
            } else {
                capture_of(other_value, other_csv)
            }
        }
    }

    fn single(key: &str, value: f64) -> GoldenRecord {
        let mut record = GoldenRecord::new();
        record.f64(key, value);
        record
    }

    fn rendered_head() -> String {
        format!("# labdessem golden v2\n# lock=l\n# profile={PROFILE}\n# threads=1\n")
    }

    #[test]
    fn render_parse_round_trip_preserves_bits() {
        let nan = f64::from_bits(0x7ff8_dead_beef_0001);
        let mut record = GoldenRecord::new();
        record.f64("a/normal", 0.1 + 0.2);
        record.f64("a/subnormal", f64::from_bits(1));
        record.f64("a/neg_zero", -0.0);
        record.f64("a/max", f64::MAX);
        record.f64("a/nan", nan);
        record.text("b/text", "two words, no tab");
        record.text("b/empty", "");
        let rendered = render(&record, &header());

        let (parsed, golden) = parse(&rendered).unwrap();

        assert_eq!(golden.lock, "lock-a");
        assert_eq!(golden.threads, "1");
        assert_eq!(parsed.len(), 7);
        compare(&record, &parsed).unwrap();
        assert_eq!(render(&parsed, &golden), rendered);
        assert!(rendered.contains("a/nan\tf64\t0x7ff8deadbeef0001\t"));
        assert!(rendered.contains("a/neg_zero\tf64\t0x8000000000000000\t-0.0\n"));
    }

    #[test]
    fn render_writes_header_then_keys_in_order() {
        let mut record = GoldenRecord::new();
        record.text("z", "last");
        record.f64("a", 1.0);
        let profile = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };

        assert_eq!(
            render(&record, &header()),
            format!(
                "# labdessem golden v2\n# lock=lock-a\n# profile={profile}\n# threads=1\na\tf64\t0x3ff0000000000000\t1.0\nz\ttext\tlast\n"
            )
        );
    }

    #[test]
    fn parse_reads_hex_column_and_ignores_decimal_column() {
        let text = format!(
            "{}x\tf64\t0x3ff0000000000000\tnot-a-number\n",
            rendered_head()
        );

        let (record, _) = parse(&text).unwrap();

        compare(&single("x", 1.0), &record).unwrap();
    }

    #[test]
    fn parse_rejects_malformed_files() {
        let head = rendered_head();
        for text in [
            String::new(),
            "# other header\n# lock=l\n# profile=debug\n# threads=1\n".to_owned(),
            "# labdessem golden v1\n# solve_keys=exact\n".to_owned(),
            "# labdessem golden v2\n# profile=debug\n# lock=l\n# threads=1\n".to_owned(),
            "# labdessem golden v2\n# lock=l\n# threads=1\n".to_owned(),
            "# labdessem golden v2\n# lock=l\n# profile=debug\n".to_owned(),
            format!("{head}x\tf64\t3ff0000000000000\t1.0\n"),
            format!("{head}x\tf64\t0x3ff0000000000000\n"),
            format!("{head}x\tint\t1\n"),
            format!("{head}x\ttext\ta\tb\n"),
            format!("{head}\n"),
            format!("{head}x\ttext\ta\nx\ttext\tb\n"),
        ] {
            assert!(parse(&text).is_err(), "accepted {text:?}");
        }
    }

    #[test]
    fn parse_reports_the_line_of_a_malformed_entry() {
        let text = format!("{}x\ttext\ta\nbroken\n", rendered_head());

        let error = parse(&text).err().unwrap().0;

        assert!(error.starts_with("line 6:"), "{error}");
    }

    #[test]
    fn fnv1a64_matches_reference_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn ulp_distance_counts_adjacent_floats() {
        let next = f64::from_bits(1.0f64.to_bits() + 1);
        let tiny = f64::from_bits(1);

        assert_eq!(ulp_distance(1.0, 1.0), 0);
        assert_eq!(ulp_distance(1.0, next), 1);
        assert_eq!(ulp_distance(next, 1.0), 1);
        assert_eq!(ulp_distance(0.0, -0.0), 0);
        assert_eq!(ulp_distance(-0.0, tiny), 1);
        assert_eq!(ulp_distance(-tiny, tiny), 2);
    }

    #[test]
    fn compare_reports_missing_extra_and_text_mismatch() {
        let mut expected = GoldenRecord::new();
        expected.f64("gone", 1.0);
        expected.text("label", "old");
        let mut actual = GoldenRecord::new();
        actual.text("label", "new");
        actual.f64("added", 2.0);

        let report = compare(&expected, &actual).unwrap_err().0;

        assert!(report.starts_with("3 golden key(s) differ"), "{report}");
        assert!(report.contains("gone: missing from actual"), "{report}");
        assert!(report.contains("added: extra key in actual"), "{report}");
        assert!(
            report.contains("label: expected text \"old\", actual \"new\""),
            "{report}"
        );
    }

    #[test]
    fn compare_exact_mismatch_reports_both_patterns_and_ulp_distance() {
        let report = compare(
            &single("v", 1.0),
            &single("v", f64::from_bits(1.0f64.to_bits() + 3)),
        )
        .unwrap_err()
        .0;

        assert!(report.contains("0x3ff0000000000000 (1.0)"), "{report}");
        assert!(report.contains("0x3ff0000000000003"), "{report}");
        assert!(report.contains("3 ulp apart"), "{report}");
    }

    #[test]
    fn compare_has_no_tolerance_for_any_key() {
        for key in ["solve/objective", "calc/value"] {
            let result = compare(&single(key, 1.0), &single(key, 1.0 + 1e-15));
            assert!(result.is_err(), "{key} accepted a one-ulp difference");
        }
    }

    #[test]
    fn bless_writes_both_files_for_stable_capture() {
        let scratch = Scratch::new("stable");

        check_or_bless_at(&scratch.dir(), true, &header(), || {
            capture_of(2.5, b"a\r\n1")
        })
        .unwrap();

        let bits = fs::read_to_string(scratch.bits()).unwrap();
        assert!(
            bits.ends_with("# threads=1\nk\tf64\t0x4004000000000000\t2.5\n"),
            "{bits}"
        );
        assert_eq!(
            fs::read(scratch.csv()).unwrap(),
            b"=== a.csv bytes=4\na\r\n1\n"
        );
        check_or_bless_at(&scratch.dir(), false, &header(), || {
            capture_of(2.5, b"a\r\n1")
        })
        .unwrap();
        assert!(
            check_or_bless_at(&scratch.dir(), false, &header(), || capture_of(
                2.5 + 1e-15,
                b"a\r\n1"
            ))
            .is_err()
        );
        assert!(
            check_or_bless_at(&scratch.dir(), false, &header(), || capture_of(
                2.5, b"a\r\n2"
            ))
            .is_err()
        );
    }

    #[test]
    fn bless_rejects_unstable_capture_without_writing() {
        let numeric = Scratch::new("unstable-numeric");
        let error = check_or_bless_at(
            &numeric.dir(),
            true,
            &header(),
            alternating(1.0 + 1e-15, b"a\n1\n"),
        )
        .unwrap_err()
        .0;

        assert!(
            error.starts_with("CLARIFICATION REQUIRED: UNSTABLE golden capture for "),
            "{error}"
        );
        assert!(error.contains("k: expected 0x3ff0000000000000"), "{error}");
        assert!(!numeric.dir().exists());

        let csv = Scratch::new("unstable-csv");
        let error = check_or_bless_at(&csv.dir(), true, &header(), alternating(1.0, b"a\n2\n"))
            .unwrap_err()
            .0;

        assert!(
            error.starts_with("CLARIFICATION REQUIRED: UNSTABLE golden capture for "),
            "{error}"
        );
        assert!(error.contains("a.csv: line 2 differs"), "{error}");
        assert!(!csv.dir().exists());
    }

    #[test]
    fn check_fails_when_lock_versions_differ() {
        let scratch = Scratch::new("lock");
        check_or_bless_at(&scratch.dir(), true, &header(), || {
            capture_of(1.0, b"a\n1\n")
        })
        .unwrap();
        let other = GoldenHeader {
            lock: "lock-b".to_owned(),
            threads: "1".to_owned(),
        };

        let error = check_or_bless_at(&scratch.dir(), false, &other, || capture_of(1.0, b"a\n1\n"))
            .unwrap_err()
            .0;

        assert!(
            error.contains(
                "lock versions differ: golden lock-a, build lock-b; a solver or toolchain change is a result change (ARCHITECTURE.md, Result contract)"
            ),
            "{error}"
        );
    }

    #[test]
    fn check_ignores_profile_and_threads_lines() {
        let scratch = Scratch::new("informational");
        check_or_bless_at(&scratch.dir(), true, &header(), || {
            capture_of(1.0, b"a\n1\n")
        })
        .unwrap();
        let other_profile = if PROFILE == "debug" {
            "release"
        } else {
            "debug"
        };
        let edited = fs::read_to_string(scratch.bits())
            .unwrap()
            .replace(
                &format!("# profile={PROFILE}"),
                &format!("# profile={other_profile}"),
            )
            .replace("# threads=1", "# threads=64");
        assert!(edited.contains(&format!("# profile={other_profile}\n# threads=64\n")));
        fs::write(scratch.bits(), edited).unwrap();
        let other = GoldenHeader {
            lock: "lock-a".to_owned(),
            threads: "8".to_owned(),
        };

        check_or_bless_at(&scratch.dir(), false, &other, || capture_of(1.0, b"a\n1\n")).unwrap();
    }

    #[test]
    fn check_reports_bits_and_csv_failures_in_one_message() {
        let scratch = Scratch::new("both");
        check_or_bless_at(&scratch.dir(), true, &header(), || {
            capture_of(1.0, b"a\n1\n")
        })
        .unwrap();

        let error = check_or_bless_at(&scratch.dir(), false, &header(), || {
            capture_of(2.0, b"a\n2\n")
        })
        .unwrap_err()
        .0;

        assert!(error.contains("bits.golden"), "{error}");
        assert!(error.contains("k: expected 0x3ff0000000000000"), "{error}");
        assert!(error.contains("csv.golden"), "{error}");
        assert!(error.contains("a.csv: line 2 differs"), "{error}");
    }

    #[test]
    fn check_missing_files_name_paths_and_bless_command() {
        let scratch = Scratch::new("missing");

        let error = check_or_bless_at(&scratch.dir(), false, &header(), || capture_of(1.0, b""))
            .unwrap_err()
            .0;

        assert!(error.contains("bits.golden"), "{error}");
        assert!(error.contains("csv.golden"), "{error}");
        assert!(error.contains(&format!("{BLESS_ENV}=1")), "{error}");
    }

    #[test]
    fn bundle_round_trip_preserves_bytes_without_trailing_newline() {
        let mut bundle = CsvBundle::new();
        bundle.insert("b.csv", b"x;y\r\n1;2".to_vec());
        bundle.insert("a.csv", Vec::new());
        bundle.insert("c.csv", b"\n\n".to_vec());

        let rendered = render_bundle(&bundle);

        assert_eq!(
            rendered,
            b"=== a.csv bytes=0\n\n=== b.csv bytes=8\nx;y\r\n1;2\n=== c.csv bytes=2\n\n\n\n"
        );
        let parsed = parse_bundle(&rendered).unwrap();
        compare_bundle(&bundle, &parsed).unwrap();
        assert_eq!(render_bundle(&parsed), rendered);
    }

    #[test]
    fn bundle_compare_reports_missing_and_extra_files() {
        let mut expected = CsvBundle::new();
        expected.insert("gone.csv", b"1\n".to_vec());
        expected.insert("kept.csv", b"1\n".to_vec());
        let mut actual = CsvBundle::new();
        actual.insert("kept.csv", b"1\n".to_vec());
        actual.insert("added.csv", b"1\n".to_vec());

        let report = compare_bundle(&expected, &actual).unwrap_err().0;

        assert!(report.starts_with("2 golden file(s) differ"), "{report}");
        assert!(report.contains("gone.csv: missing from actual"), "{report}");
        assert!(
            report.contains("added.csv: extra file in actual"),
            "{report}"
        );
    }

    #[test]
    fn bundle_compare_reports_first_differing_line() {
        let mut expected = CsvBundle::new();
        expected.insert("t.csv", b"h\n1\n2\n3\n".to_vec());
        let mut actual = CsvBundle::new();
        actual.insert("t.csv", b"h\n1\nX\nY\n".to_vec());

        let report = compare_bundle(&expected, &actual).unwrap_err().0;

        assert!(report.contains("t.csv: line 3 differs"), "{report}");
        assert!(report.contains("expected: \"2\""), "{report}");
        assert!(report.contains("actual:   \"X\""), "{report}");
    }

    #[test]
    fn bundle_compare_reports_a_truncated_file_at_its_end() {
        let mut expected = CsvBundle::new();
        expected.insert("t.csv", b"h\n1\n".to_vec());
        let mut actual = CsvBundle::new();
        actual.insert("t.csv", b"h\n1".to_vec());

        let report = compare_bundle(&expected, &actual).unwrap_err().0;

        assert!(report.contains("t.csv: line 3 differs"), "{report}");
        assert!(report.contains("expected: \"\""), "{report}");
        assert!(report.contains("actual:   <end of file>"), "{report}");
    }

    #[test]
    fn parse_bundle_rejects_malformed_files_with_the_line_number() {
        for (bytes, line) in [
            (&b"garbage\n"[..], "line 1:"),
            (b"=== a.csv bytes=1", "line 1:"),
            (b"=== a.csv bytes=x\nq\n", "line 1:"),
            (b"=== a.csv bytes=3\nab\n", "line 1:"),
            (b"=== a.csv bytes=2\nabX", "line 1:"),
            (b"=== a.csv bytes=1\na\njunk", "line 3:"),
            (b"=== a.csv bytes=1\na\n=== a.csv bytes=1\nb\n", "line 3:"),
        ] {
            let error = parse_bundle(bytes).unwrap_err().0;
            assert!(error.starts_with(line), "{bytes:?}: {error}");
        }
    }

    #[test]
    fn golden_path_resolves_to_repository_testdata() {
        let path = golden_path("case");

        assert!(path.starts_with(env!("CARGO_MANIFEST_DIR")));
        assert!(path.ends_with("../../testdata/golden/case"));
        assert!(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../Cargo.toml")
                .exists()
        );
    }

    #[test]
    #[should_panic(expected = "duplicate golden key")]
    fn duplicate_key_is_rejected() {
        let mut record = GoldenRecord::new();
        record.f64("k", 1.0);
        record.text("k", "again");
    }

    #[test]
    #[should_panic(expected = "contains a tab, CR or LF")]
    fn tab_in_text_value_is_rejected() {
        GoldenRecord::new().text("k", "a\tb");
    }

    #[test]
    #[should_panic(expected = "contains a tab, CR or LF")]
    fn newline_in_key_is_rejected() {
        GoldenRecord::new().f64("a\nb", 1.0);
    }

    #[test]
    #[should_panic(expected = "duplicate golden file")]
    fn duplicate_file_name_is_rejected() {
        let mut bundle = CsvBundle::new();
        bundle.insert("a.csv", Vec::new());
        bundle.insert("a.csv", Vec::new());
    }

    #[test]
    fn file_names_with_separators_are_rejected() {
        for name in ["a/b", "a\tb", "a\rb", "a\nb"] {
            let result = std::panic::catch_unwind(|| CsvBundle::new().insert(name, Vec::new()));
            assert!(result.is_err(), "accepted {name:?}");
        }
    }

    #[test]
    #[should_panic(expected = "golden header text contains CR or LF")]
    fn newline_in_header_text_is_rejected() {
        let header = GoldenHeader {
            lock: "a\nb".to_owned(),
            threads: "1".to_owned(),
        };
        render(&GoldenRecord::new(), &header);
    }
}
