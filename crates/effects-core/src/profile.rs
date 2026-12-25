//! Where a Linux desktop keeps the user's Mistle: the settings, with the agent's socket beside them.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder in the user's configuration folder.
pub fn folder() -> PathBuf {
    folder_in(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

fn folder_in(config: Option<OsString>, home: Option<OsString>) -> PathBuf {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|d| d.is_absolute());
    absolute(config)
        .or_else(|| absolute(home).map(|home| home.join(".config")))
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
            assert_eq!(folder_in(config, home), Path::new(expected));
        }
    }
}
