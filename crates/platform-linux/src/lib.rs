//! The agent's Linux system layer. Modules that only shape data build on every host, so their
//! tests run on the Mac too; modules that call the system are `cfg(target_os = "linux")`.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod cat;
#[cfg(unix)]
mod child;
pub mod control;
pub mod crash;
pub mod desktop;
pub mod games;
pub mod gnome;
pub mod hesper;
pub mod hide;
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
pub mod pace;
#[cfg(target_os = "linux")]
pub mod plasma;
pub mod purr;
#[cfg(target_os = "linux")]
pub mod scene;
pub mod screens;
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
    // An AppImage starts it under another name, and lists of programs would show that.
    // SAFETY: a plain call with a string that ends in a zero.
    unsafe { libc::prctl(libc::PR_SET_NAME, c"mistle".as_ptr()) };
    if system::has_no_pci_card(std::path::Path::new("/sys/class/drm")) {
        // Mesa's layer that sorts the cards takes the compositor's to be on PCI, and crashes where
        // it isn't. With no such card there is nothing to sort.
        // SAFETY: no other thread runs yet.
        unsafe { std::env::set_var("NODEVICE_SELECT", "1") };
    }
    if let Err(e) = app::run(options) {
        eprintln!("Mistle stopped: {e}");
        std::process::exit(1);
    }
}
