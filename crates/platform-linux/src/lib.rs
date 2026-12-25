//! The agent's Linux system layer. Modules that only shape data build on every host, so their
//! tests run on the Mac too; modules that call the system are `cfg(target_os = "linux")`.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod cat;
pub mod control;
pub mod desktop;
pub mod games;
pub mod hesper;
#[cfg(unix)]
pub mod ipc;
pub mod kwin;
#[cfg(target_os = "linux")]
pub mod overlay;
#[cfg(target_os = "linux")]
pub mod scene;
pub mod shaders;
pub mod system;
pub mod tray;
#[cfg(target_os = "linux")]
pub mod vulkan;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use effects_core::Settings;

pub struct Options {
    /// What to start with; command-line choices may differ from the saved file.
    pub settings: Settings,
    /// Where changes are saved, with the agent's socket beside it; `None` saves nothing and
    /// listens nowhere.
    pub path: Option<PathBuf>,
}

/// The settings file in the user's configuration folder.
pub fn settings_path() -> PathBuf {
    settings_in(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

fn settings_in(config: Option<OsString>, home: Option<OsString>) -> PathBuf {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|d| d.is_absolute());
    absolute(config)
        .or_else(|| absolute(home).map(|home| home.join(".config")))
        .unwrap_or_else(|| Path::new(".").into())
        .join("mistle")
        .join("settings.json")
}

/// Runs the agent until it quits.
#[cfg(target_os = "linux")]
pub fn run(options: Options) {
    if let Err(e) = app::run(options) {
        eprintln!("Mistle stopped: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_live_in_the_configuration_folder() {
        let dir = |s: &str| Some(OsString::from(s));
        for (config, home, expected) in [
            (dir("/c"), dir("/h"), "/c/mistle/settings.json"),
            (None, dir("/h"), "/h/.config/mistle/settings.json"),
            (
                dir("relative"),
                dir("/h"),
                "/h/.config/mistle/settings.json",
            ),
            (None, None, "./mistle/settings.json"),
        ] {
            assert_eq!(settings_in(config, home), Path::new(expected));
        }
    }
}
