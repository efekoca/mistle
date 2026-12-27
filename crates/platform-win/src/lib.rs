//! The agent's Windows system layer: Win32, DXGI, Direct3D and DirectComposition through the
//! `windows` crate. Modules that only shape data build on every host, so their tests run
//! on the Mac too; modules that call the system are `cfg(windows)`.

pub(crate) mod ambient;
mod app;
pub mod crash;
pub mod displays;
pub mod geometry;
pub mod gpu;
#[cfg(any(windows, test))]
mod hide;
pub mod instance;
pub mod ipc;
pub mod login;
pub(crate) mod objects;
pub mod overlay;
#[cfg(any(windows, test))]
mod purr;
pub mod scene;
pub mod shaders;
pub mod stats;
pub mod system;
pub mod tracking;
pub mod tray;
pub mod wallpaper;

use std::path::{Path, PathBuf};

use effects_core::Settings;

pub struct Options {
    /// What to start with; command-line choices may differ from the saved file.
    pub settings: Settings,
    /// Where changes are saved; `None` saves nothing and listens nowhere.
    pub path: Option<PathBuf>,
}

/// The settings file in the user's local application data folder. Settings hold per-display keys,
/// so they stay on this machine rather than roam.
pub fn settings_path() -> PathBuf {
    let known = known_local_app_data();
    let env = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    settings_in(known.as_deref(), env.as_deref())
}

fn settings_in(known_folder: Option<&Path>, env_local_app_data: Option<&Path>) -> PathBuf {
    known_folder
        .filter(|path| path.is_absolute())
        .or_else(|| env_local_app_data.filter(|path| path.is_absolute()))
        .unwrap_or(Path::new("."))
        .join("Mistle")
        .join("settings.json")
}

#[cfg(windows)]
fn known_local_app_data() -> Option<PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_LocalAppData)
}

#[cfg(windows)]
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    struct CoTaskMem(*mut std::ffi::c_void);
    impl Drop for CoTaskMem {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` via `CoTaskMemAlloc`.
                unsafe { CoTaskMemFree(Some(self.0)) };
            }
        }
    }

    // SAFETY: `id` is a valid known-folder GUID; the returned buffer is freed by `CoTaskMem` via
    // `CoTaskMemFree`.
    let raw = match unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) } {
        Ok(ptr) => ptr,
        Err(e) => {
            eprintln!("SHGetKnownFolderPath({id:?}): {e}");
            return None;
        }
    };
    let _free = CoTaskMem(raw.0.cast());
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is a non-null NUL-terminated UTF-16 string returned by `SHGetKnownFolderPath`.
    let wide = unsafe { raw.as_wide() };
    (!wide.is_empty()).then(|| PathBuf::from(OsString::from_wide(wide)))
}

#[cfg(not(windows))]
fn known_local_app_data() -> Option<PathBuf> {
    None
}

/// Attaches to the parent process's console when running `--measure` in a Windows release build.
#[cfg(windows)]
pub fn attach_parent_console() {
    app::attach_parent_console();
}

/// Runs the agent until it quits.
#[cfg(windows)]
pub fn run(options: Options) {
    app::run(options);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_live_under_local_app_data() {
        let base = std::env::temp_dir();
        let fallback = base.join("env-local-app-data");
        assert_eq!(
            settings_in(Some(&base), Some(&fallback)),
            base.join("Mistle").join("settings.json")
        );
        assert_eq!(
            settings_in(None, Some(&fallback)),
            fallback.join("Mistle").join("settings.json")
        );
        assert_eq!(
            settings_in(Some(Path::new("relative")), Some(&fallback)),
            fallback.join("Mistle").join("settings.json")
        );
        assert_eq!(
            settings_in(Some(Path::new("relative")), None),
            Path::new(".").join("Mistle").join("settings.json")
        );
        assert_eq!(
            settings_in(None, Some(Path::new("relative"))),
            Path::new(".").join("Mistle").join("settings.json")
        );
        assert_eq!(
            settings_in(None, None),
            Path::new(".").join("Mistle").join("settings.json")
        );
    }
}
