//! Command-line flag parsing for Windows Home.

use std::ffi::OsStr;

/// Parsed launch flags for `Home.exe`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    /// Open with the inline first-run tour visible regardless of saved completion state.
    pub tour: bool,
}

impl LaunchArgs {
    /// Parses flags from the current process's command line (`argv[1..]`).
    pub fn from_env() -> Self {
        parse_args(std::env::args_os())
    }
}

/// Parses process arguments (skipping `argv[0]`). Unknown flags are ignored cleanly so Windows
/// Shell / MSIX activation arguments never stop Home from starting.
pub fn parse_args<I, S>(args: I) -> LaunchArgs
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    parse_flags(args.into_iter().skip(1))
}

/// Parses launch flags without a leading executable name.
pub fn parse_flags<I, S>(flags: I) -> LaunchArgs
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut parsed = LaunchArgs::default();
    for flag in flags {
        if flag.as_ref() == OsStr::new("--tour") {
            parsed.tour = true;
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tour_flag_and_ignores_unknown_arguments() {
        assert_eq!(parse_args(["Home.exe"]), LaunchArgs { tour: false });
        assert_eq!(
            parse_args(["Home.exe", "--tour"]),
            LaunchArgs { tour: true }
        );
        assert_eq!(
            parse_args(["Home.exe", "--unknown", "-x", "positional", "--tour"]),
            LaunchArgs { tour: true }
        );
        assert_eq!(
            parse_args(["--tour"]),
            LaunchArgs { tour: false },
            "argv[0] is the executable name, not a flag"
        );
        assert_eq!(
            parse_args(["Home.exe", "--tour=1", "--Tour", "tour"]),
            LaunchArgs { tour: false }
        );
        assert_eq!(parse_flags(["--tour"]), LaunchArgs { tour: true });
        assert_eq!(parse_flags(["--other"]), LaunchArgs { tour: false });
    }
}
