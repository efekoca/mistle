//! Where a Linux desktop keeps the user's Mistle: the settings, with the agent's socket beside them.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder in the user's configuration folder.
pub fn folder() -> PathBuf {
    config().join("mistle")
}

/// The configuration folder of all programs.
pub fn config() -> PathBuf {
    chosen("XDG_CONFIG_HOME", ".config")
}

/// The folder for what Mistle makes and other programs read.
pub fn data() -> PathBuf {
    chosen("XDG_DATA_HOME", ".local/share").join("mistle")
}

fn chosen(variable: &str, usual: &str) -> PathBuf {
    folder_in(std::env::var_os(variable), usual, std::env::var_os("HOME"))
}

fn folder_in(chosen: Option<OsString>, usual: &str, home: Option<OsString>) -> PathBuf {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|d| d.is_absolute());
    absolute(chosen)
        .or_else(|| absolute(home).map(|home| home.join(usual)))
        .unwrap_or_else(|| Path::new(".").into())
}

// Windows takes no path without a drive for a whole one.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_folder_counts_when_it_is_a_whole_path() {
        let dir = |s: &str| Some(OsString::from(s));
        for (config, home, expected) in [
            (dir("/c"), dir("/h"), "/c"),
            (None, dir("/h"), "/h/.config"),
            (dir("relative"), dir("/h"), "/h/.config"),
            (None, None, "."),
        ] {
            assert_eq!(folder_in(config, ".config", home), Path::new(expected));
        }
    }
}
