//! The agent's Linux system layer. Modules that only shape data build on every host, so their
//! tests run on the Mac too; modules that call the system are `cfg(target_os = "linux")`.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod cat;
pub mod control;
pub mod crash;
pub mod desktop;
pub mod games;
pub mod hesper;
#[cfg(unix)]
pub mod home;
#[cfg(unix)]
pub mod ipc;
pub mod kwin;
pub mod login;
#[cfg(target_os = "linux")]
pub mod motion;
#[cfg(target_os = "linux")]
pub mod overlay;
#[cfg(target_os = "linux")]
pub mod scene;
pub mod shaders;
pub mod system;
pub mod tray;
pub mod update;
#[cfg(target_os = "linux")]
pub mod vulkan;
pub mod wallpaper;

use std::path::PathBuf;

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
    effects_core::profile::folder().join("settings.json")
}

/// Runs the agent until it quits.
#[cfg(target_os = "linux")]
pub fn run(options: Options) {
    if let Err(e) = app::run(options) {
        eprintln!("Mistle stopped: {e}");
        std::process::exit(1);
    }
}
