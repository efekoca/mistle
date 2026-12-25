//! Where a Linux desktop keeps the user's Mistle: the settings, with the agent's socket beside them.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder in the user's configuration folder.
pub fn folder() -> PathBuf {
    chosen("XDG_CONFIG_HOME", ".config")
}

/// The folder for what Mistle makes and other programs read.
pub fn data() -> PathBuf {
    chosen("XDG_DATA_HOME", ".local/share")
}

fn chosen(variable: &str, usual: &str) -> PathBuf {
    folder_in(std::env::var_os(variable), usual, std::env::var_os("HOME"))
}

fn folder_in(chosen: Option<OsString>, usual: &str, home: Option<OsString>) -> PathBuf {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|d| d.is_absolute());
    absolute(chosen)
        .or_else(|| absolute(home).map(|home| home.join(usual)))
        .unwrap_or_else(|| Path::new(".").into())
        .join("mistle")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_in_the_configuration_folder() {
        let dir = |s: &str| Some(OsString::from(s));
        for (config, home, expected) in [
            (dir("/c"), dir("/h"), "/c/mistle"),
            (None, dir("/h"), "/h/.config/mistle"),
            (dir("relative"), dir("/h"), "/h/.config/mistle"),
            (None, None, "./mistle"),
        ] {
            assert_eq!(folder_in(config, ".config", home), Path::new(expected));
        }
    }
}
