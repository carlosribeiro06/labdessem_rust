//! Arguments of `labdessem run`.

use std::fmt;
use std::num::NonZeroU32;
use std::path::PathBuf;

/// Largest accepted `--threads`: both solvers take the count as a C `int` (`good_lp` hands it to
/// `HiGHS` as an `i32`; CPLEX's `CPXPARAM_Threads` is an `int`).
const MAX_THREADS: u32 = i32::MAX.unsigned_abs();

/// What `labdessem run` was asked to do.
#[derive(Debug, PartialEq, Eq)]
pub enum RunArgs {
    /// `-h` or `--help` appeared in any position.
    Help,
    /// Run the case in `case_dir` (the current directory when `None`) with
    /// `threads` solver threads (the solver's automatic default when `None`).
    Run {
        case_dir: Option<PathBuf>,
        threads: Option<NonZeroU32>,
    },
}

/// An argument of `labdessem run` that cannot be accepted.
#[derive(Debug, PartialEq, Eq)]
pub enum RunArgsError {
    MissingThreadsValue,
    InvalidThreads(String),
    DuplicateThreads,
    UnknownOption(String),
    ExtraCaseDir(String),
}

impl fmt::Display for RunArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingThreadsValue => write!(
                f,
                "--threads requires a value: a whole number from 1 to {MAX_THREADS}"
            ),
            Self::InvalidThreads(value) => write!(
                f,
                "invalid value '{value}' for --threads: expected a whole number from 1 to {MAX_THREADS}"
            ),
            Self::DuplicateThreads => write!(f, "--threads was given more than once"),
            Self::UnknownOption(option) => write!(f, "unknown option '{option}'"),
            Self::ExtraCaseDir(argument) => write!(
                f,
                "unexpected argument '{argument}': only one CASE_DIR is accepted"
            ),
        }
    }
}

/// Parses the arguments that follow `run`: an optional `CASE_DIR` and an
/// optional `--threads N` (or `--threads=N`), in any order.
pub fn parse_run_args(args: &[String]) -> Result<RunArgs, RunArgsError> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(RunArgs::Help);
    }

    let mut case_dir = None;
    let mut threads = None;
    let mut remaining = args.iter();
    while let Some(arg) = remaining.next() {
        let inline_value = arg.strip_prefix("--threads=");
        if arg == "--threads" || inline_value.is_some() {
            if threads.is_some() {
                return Err(RunArgsError::DuplicateThreads);
            }
            let value = inline_value
                .or_else(|| remaining.next().map(String::as_str))
                .filter(|value| !value.is_empty())
                .ok_or(RunArgsError::MissingThreadsValue)?;
            threads = Some(parse_threads(value)?);
        } else if arg.starts_with('-') {
            return Err(RunArgsError::UnknownOption(arg.clone()));
        } else if case_dir.is_some() {
            return Err(RunArgsError::ExtraCaseDir(arg.clone()));
        } else {
            case_dir = Some(PathBuf::from(arg));
        }
    }
    Ok(RunArgs::Run { case_dir, threads })
}

fn parse_threads(value: &str) -> Result<NonZeroU32, RunArgsError> {
    let invalid = || RunArgsError::InvalidThreads(value.to_owned());
    let threads: NonZeroU32 = value.parse().map_err(|_| invalid())?;
    if threads.get() > MAX_THREADS {
        return Err(invalid());
    }
    Ok(threads)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::path::PathBuf;

    use super::{RunArgs, RunArgsError, parse_run_args};

    fn parse(args: &[&str]) -> Result<RunArgs, RunArgsError> {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        parse_run_args(&args)
    }

    fn run(case_dir: Option<&str>, threads: Option<u32>) -> RunArgs {
        RunArgs::Run {
            case_dir: case_dir.map(PathBuf::from),
            threads: threads.and_then(NonZeroU32::new),
        }
    }

    #[test]
    fn no_arguments_run_the_current_directory_with_automatic_threads() {
        assert_eq!(parse(&[]), Ok(run(None, None)));
    }

    #[test]
    fn a_positional_argument_is_the_case_dir() {
        assert_eq!(parse(&["case"]), Ok(run(Some("case"), None)));
    }

    #[test]
    fn threads_are_accepted_in_any_position_and_spelling() {
        for args in [
            &["--threads", "4", "case"][..],
            &["case", "--threads", "4"],
            &["--threads=4", "case"],
            &["case", "--threads=4"],
        ] {
            assert_eq!(parse(args), Ok(run(Some("case"), Some(4))), "{args:?}");
        }
    }

    #[test]
    fn threads_without_case_dir_run_the_current_directory() {
        assert_eq!(parse(&["--threads", "2"]), Ok(run(None, Some(2))));
    }

    #[test]
    fn the_largest_accepted_thread_count_is_i32_max() {
        assert_eq!(
            parse(&["--threads", "2147483647"]),
            Ok(run(None, Some(2_147_483_647)))
        );
    }

    #[test]
    fn help_in_any_position_wins_over_everything_else() {
        for args in [
            &["-h"][..],
            &["--help"],
            &["case", "--threads", "2", "--help"],
            &["--threads", "-h"],
            &["--bogus", "a", "b", "--help"],
        ] {
            assert_eq!(parse(args), Ok(RunArgs::Help), "{args:?}");
        }
    }

    #[test]
    fn threads_without_a_value_are_rejected() {
        for args in [
            &["--threads"][..],
            &["case", "--threads"],
            &["--threads="],
            &["--threads", ""],
        ] {
            assert_eq!(
                parse(args),
                Err(RunArgsError::MissingThreadsValue),
                "{args:?}"
            );
        }
    }

    #[test]
    fn non_positive_non_numeric_and_too_large_thread_counts_are_rejected() {
        for value in [
            "0",
            "abc",
            "-1",
            "1.5",
            "2147483648",
            "4294967295",
            "4294967296",
        ] {
            let expected = Err(RunArgsError::InvalidThreads(value.to_owned()));
            assert_eq!(parse(&["--threads", value]), expected, "--threads {value}");
            let joined = format!("--threads={value}");
            assert_eq!(parse(&[&joined]), expected, "{joined}");
        }
    }

    #[test]
    fn repeated_threads_are_rejected() {
        for args in [
            &["--threads", "2", "--threads", "2"][..],
            &["--threads=2", "case", "--threads", "3"],
            &["--threads", "2", "--threads"],
        ] {
            assert_eq!(parse(args), Err(RunArgsError::DuplicateThreads), "{args:?}");
        }
    }

    #[test]
    fn unknown_options_are_rejected() {
        for (args, option) in [
            (&["--bogus"][..], "--bogus"),
            (&["-j", "4"], "-j"),
            (&["case", "--threadsx"], "--threadsx"),
            (&["-"], "-"),
        ] {
            assert_eq!(
                parse(args),
                Err(RunArgsError::UnknownOption(option.to_owned())),
                "{args:?}"
            );
        }
    }

    #[test]
    fn a_second_case_dir_is_rejected() {
        assert_eq!(
            parse(&["a", "--threads", "2", "b"]),
            Err(RunArgsError::ExtraCaseDir("b".to_owned()))
        );
    }

    #[test]
    fn error_messages_cite_the_offending_argument() {
        for (error, cited) in [
            (RunArgsError::InvalidThreads("abc".to_owned()), "'abc'"),
            (
                RunArgsError::UnknownOption("--bogus".to_owned()),
                "'--bogus'",
            ),
            (RunArgsError::ExtraCaseDir("b".to_owned()), "'b'"),
            (RunArgsError::MissingThreadsValue, "--threads"),
            (RunArgsError::DuplicateThreads, "--threads"),
        ] {
            let message = error.to_string();
            assert!(message.contains(cited), "{message:?} lacks {cited}");
        }
    }
}
