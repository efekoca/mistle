//! MSIX-safe paths, tour state persistence, asset discovery, and wallpaper preview indexing.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use effects_core::wallpaper::schedule::{Schedule, TimeOfDay};
use effects_core::wallpaper::{self, Variant};
use serde::{Deserialize, Serialize};

use crate::protocol::WallpaperPreviewInfo;

const MAX_TOUR_FILE_BYTES: u64 = 4096;
const DEV_ANCESTOR_DEPTH: usize = 6;
/// 16:9 target covering 2560×1440 postcard rendering and gallery previews cleanly.
const PREVIEW_TARGET_WIDTH: u32 = 2560;
const PREVIEW_TARGET_HEIGHT: u32 = 1440;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Writable WebView2 user-data folder under `%LOCALAPPDATA%\Mistle\HomeWebView2` (never inside
/// read-only `WindowsApps`).
pub fn user_data_folder(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Mistle").join("HomeWebView2")
}

/// Persisted first-run tour state file under `%LOCALAPPDATA%\Mistle\home-tour.json`.
pub fn tour_flag_path(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Mistle").join("home-tour.json")
}

/// Local crash report written by the agent (`%LOCALAPPDATA%\Mistle\Crashes\mistle-<ms>.txt`).
/// Taking `u64` prevents any path traversal by construction.
pub fn crash_report_path(local_app_data: &Path, report_ms: u64) -> PathBuf {
    local_app_data
        .join("Mistle")
        .join("Crashes")
        .join(format!("mistle-{report_ms}.txt"))
}

/// Resolves the local application data base folder (`FOLDERID_LocalAppData` on Windows, falling
/// back to `LOCALAPPDATA` and then `.`).
pub fn resolve_local_app_data() -> PathBuf {
    let known = known_local_app_data();
    let env = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    local_app_data_from(known.as_deref(), env.as_deref())
}

pub fn local_app_data_from(
    known_folder: Option<&Path>,
    env_local_app_data: Option<&Path>,
) -> PathBuf {
    known_folder
        .filter(|p| p.is_absolute())
        .or_else(|| env_local_app_data.filter(|p| p.is_absolute()))
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

#[cfg(windows)]
fn known_local_app_data() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    struct CoTaskMem(*mut std::ffi::c_void);
    impl Drop for CoTaskMem {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` via `CoTaskMemAlloc`.
                unsafe { CoTaskMemFree(Some(self.0)) };
            }
        }
    }

    // SAFETY: `FOLDERID_LocalAppData` is a static known-folder GUID; returned pointer is freed.
    let raw =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }.ok()?;
    let _free = CoTaskMem(raw.0.cast());
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is a non-null NUL-terminated UTF-16 string from `SHGetKnownFolderPath`.
    let wide = unsafe { raw.as_wide() };
    (!wide.is_empty()).then(|| PathBuf::from(OsString::from_wide(wide)))
}

#[cfg(not(windows))]
fn known_local_app_data() -> Option<PathBuf> {
    None
}

/// Persisted JSON payload in `home-tour.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourState {
    pub completed: bool,
}

/// Returns whether the first-run tour has been completed or skipped. Missing or malformed files
/// default safely to `false`.
pub fn load_tour_completed(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() || meta.len() > MAX_TOUR_FILE_BYTES {
        return false;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    serde_json::from_str::<TourState>(&text)
        .map(|state| state.completed)
        .unwrap_or(false)
}

/// Atomically persists the first-run tour completion flag to `path`.
pub fn save_tour_completed(path: &Path, completed: bool) -> io::Result<()> {
    let payload = serde_json::to_vec(&TourState { completed })
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    atomic_write(path, &payload)
}

/// Whether the tour should be shown on startup (`--tour` always shows it).
pub fn should_show_tour(tour_arg: bool, completed: bool) -> bool {
    tour_arg || !completed
}

/// Writes `bytes` to a sibling temp file in `path`'s parent directory, flushes it, and atomically
/// replaces `path`. Cleans up the temp file on failure.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("mistle");
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(".{stem}.{}.{seq}.tmp", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}

/// Bundled or development directories resolved relative to the Home executable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetDirs {
    pub ui_dir: Option<PathBuf>,
    pub art_dir: Option<PathBuf>,
    pub wallpapers_dir: Option<PathBuf>,
    pub agent_exe: Option<PathBuf>,
}

/// Locates `ui/`, `art/`, `Wallpapers\`, and sibling `Mistle.exe` relative to `exe_dir`.
pub fn resolve_asset_dirs(exe_dir: &Path) -> AssetDirs {
    AssetDirs {
        ui_dir: find_ui_dir(exe_dir),
        art_dir: find_art_dir(exe_dir),
        wallpapers_dir: find_wallpapers_dir(exe_dir),
        agent_exe: find_agent_exe(exe_dir),
    }
}

fn find_ui_dir(exe_dir: &Path) -> Option<PathBuf> {
    let direct = [
        exe_dir.join("ui"),
        exe_dir.join("Home").join("ui"),
        exe_dir.join("Helpers").join("Home").join("ui"),
    ];
    for candidate in direct {
        if candidate.join("index.html").is_file() {
            return Some(candidate);
        }
    }
    for ancestor in exe_dir.ancestors().take(DEV_ANCESTOR_DEPTH) {
        let candidate = ancestor.join("crates").join("home-win").join("ui");
        if candidate.join("index.html").is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_art_dir(exe_dir: &Path) -> Option<PathBuf> {
    let direct = [
        exe_dir.join("Home").join("art"),
        exe_dir.join("art"),
        exe_dir.join("Helpers").join("Home").join("art"),
    ];
    for candidate in direct {
        if candidate.join("tokens.json").is_file() {
            return Some(candidate);
        }
    }
    for ancestor in exe_dir.ancestors().take(DEV_ANCESTOR_DEPTH) {
        let candidate = ancestor.join("assets").join("art");
        if candidate.join("tokens.json").is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_wallpapers_dir(exe_dir: &Path) -> Option<PathBuf> {
    let mut candidates = vec![exe_dir.join("Wallpapers")];
    if let Some(parent) = exe_dir.parent() {
        candidates.push(parent.join("Wallpapers"));
        if let Some(grandparent) = parent.parent() {
            candidates.push(grandparent.join("Wallpapers"));
        }
    }
    for candidate in candidates {
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    for ancestor in exe_dir.ancestors().take(DEV_ANCESTOR_DEPTH) {
        let candidate = ancestor.join("target").join("windows-wallpapers");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn find_agent_exe(exe_dir: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::with_capacity(4);
    if let Some(parent) = exe_dir.parent() {
        candidates.push(parent.join("Mistle.exe"));
    }
    candidates.push(exe_dir.join("Mistle.exe"));
    if let Some(grandparent) = exe_dir.parent().and_then(Path::parent) {
        candidates.push(grandparent.join("Mistle.exe"));
    }
    candidates.push(exe_dir.join("agent.exe"));
    candidates.into_iter().find(|p| p.is_file())
}

struct DiscoveredVariant {
    variant: Variant,
    schedule: Option<Schedule>,
}

/// Scans `wallpapers_dir` for `<scene>-<w>x<h>.json` schedules (and standalone `.jpg` fallbacks)
/// and returns day/night preview filenames for each recognized scene in gallery order.
pub fn discover_wallpaper_previews(wallpapers_dir: &Path) -> Vec<WallpaperPreviewInfo> {
    let Ok(read_dir) = fs::read_dir(wallpapers_dir) else {
        return Vec::new();
    };

    let mut schedule_variants = Vec::new();
    let mut jpg_variants = Vec::new();
    for entry in read_dir.flatten() {
        if !entry.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Some(variant) = Variant::parse_schedule(&name) {
            schedule_variants.push(variant);
        } else if name.ends_with(".jpg")
            && let Some(variant) = Variant::parse(&name)
        {
            jpg_variants.push(variant);
        }
    }
    schedule_variants.sort_by(|a, b| a.file.cmp(&b.file));
    jpg_variants.sort_by(|a, b| a.file.cmp(&b.file));

    let mut entries: Vec<DiscoveredVariant> = Vec::new();
    for variant in schedule_variants {
        let Ok(text) = fs::read_to_string(wallpapers_dir.join(&variant.file)) else {
            continue;
        };
        let Ok(schedule) = Schedule::parse(&text) else {
            continue;
        };
        if schedule.is_empty() {
            continue;
        }
        let complete = schedule.frames().iter().all(|f| {
            wallpapers_dir
                .join(&f.file)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
        });
        if !complete {
            continue;
        }
        entries.push(DiscoveredVariant {
            variant,
            schedule: Some(schedule),
        });
    }

    for variant in jpg_variants {
        let stem = variant.file.rsplit_once('-').map_or("", |(s, _)| s);
        let duplicate = entries.iter().any(|e| {
            e.variant.file.rsplit_once('-').map_or("", |(s, _)| s) == stem
                && e.variant.width == variant.width
                && e.variant.height == variant.height
        });
        if !duplicate {
            entries.push(DiscoveredVariant {
                variant,
                schedule: None,
            });
        }
    }

    let noon = TimeOfDay::from_hm(12, 0).expect("valid noon time");
    let night = TimeOfDay::from_hm(23, 0).expect("valid night time");

    let mut previews = Vec::new();
    for scene in wallpaper::SCENES {
        let scene_variants: Vec<Variant> = entries
            .iter()
            .filter(|e| e.variant.belongs_to(scene))
            .map(|e| e.variant.clone())
            .collect();
        let Some(chosen) =
            wallpaper::pick(PREVIEW_TARGET_WIDTH, PREVIEW_TARGET_HEIGHT, &scene_variants)
        else {
            continue;
        };
        let Some(entry) = entries.iter().find(|e| e.variant.file == chosen.file) else {
            continue;
        };
        let (day_file, night_file) = match &entry.schedule {
            Some(schedule) => {
                let Some(day) = schedule.at(noon) else {
                    continue;
                };
                let Some(dark) = schedule.at(night) else {
                    continue;
                };
                (day.file.to_owned(), dark.file.to_owned())
            }
            None => (entry.variant.file.clone(), entry.variant.file.clone()),
        };
        previews.push(WallpaperPreviewInfo {
            scene: scene.to_owned(),
            day_file,
            night_file,
            width: entry.variant.width,
            height: entry.variant.height,
        });
    }
    previews
}

/// Formats `app_version` for `HostInfo`, matching `platform-win/src/crash.rs`.
pub fn format_app_version(
    cargo_version: &str,
    package_version: Option<(u16, u16, u16, u16)>,
) -> String {
    match package_version {
        Some((major, minor, build, revision)) => {
            format!("{cargo_version} ({major}.{minor}.{build}.{revision})")
        }
        None => format!("{cargo_version} (dev)"),
    }
}

/// Current app version string (using MSIX package version when packaged, `"dev"` otherwise).
pub fn current_app_version() -> String {
    format_app_version(env!("CARGO_PKG_VERSION"), package_version())
}

#[cfg(windows)]
fn package_version() -> Option<(u16, u16, u16, u16)> {
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::{GetCurrentPackageId, PACKAGE_ID};

    let mut len = 0u32;
    // SAFETY: Querying required buffer size with a null buffer pointer.
    let status = unsafe { GetCurrentPackageId(&mut len, None) };
    if status != ERROR_INSUFFICIENT_BUFFER || (len as usize) < size_of::<PACKAGE_ID>() {
        return None;
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buf` is writable for at least `len` bytes.
    let status = unsafe { GetCurrentPackageId(&mut len, Some(buf.as_mut_ptr().cast())) };
    if status != ERROR_SUCCESS || (len as usize) < size_of::<PACKAGE_ID>() {
        return None;
    }
    // SAFETY: `GetCurrentPackageId` succeeded and wrote `PACKAGE_ID` at the start of `buf`.
    let id = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<PACKAGE_ID>()) };
    // SAFETY: `PACKAGE_VERSION` is a POD union.
    let v = unsafe { id.version.Anonymous.Anonymous };
    Some((v.Major, v.Minor, v.Build, v.Revision))
}

#[cfg(not(windows))]
fn package_version() -> Option<(u16, u16, u16, u16)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mistle-home-win-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writable_paths_stay_under_local_app_data_mistle() {
        let base = Path::new(r"C:\Users\Alice\AppData\Local");
        assert_eq!(
            user_data_folder(base),
            base.join("Mistle").join("HomeWebView2")
        );
        assert_eq!(
            tour_flag_path(base),
            base.join("Mistle").join("home-tour.json")
        );
        assert_eq!(
            crash_report_path(base, 1_797_345_000_000),
            base.join("Mistle")
                .join("Crashes")
                .join("mistle-1797345000000.txt")
        );
        assert_eq!(
            format_app_version("0.1.0", Some((1, 2, 3, 4))),
            "0.1.0 (1.2.3.4)"
        );
        assert_eq!(format_app_version("0.1.0", None), "0.1.0 (dev)");
    }

    #[test]
    fn local_app_data_prefers_known_folder_then_env_then_dot() {
        let base = std::env::temp_dir();
        let fallback = base.join("env");
        assert_eq!(local_app_data_from(Some(&base), Some(&fallback)), base);
        assert_eq!(local_app_data_from(None, Some(&fallback)), fallback);
        assert_eq!(
            local_app_data_from(Some(Path::new("relative")), Some(&fallback)),
            fallback
        );
        assert_eq!(local_app_data_from(None, None), PathBuf::from("."));
    }

    #[test]
    fn tour_persistence_loads_saves_and_replaces_atomically() {
        let dir = temp_dir("tour");
        let path = tour_flag_path(&dir);

        assert!(!load_tour_completed(&path));
        assert!(should_show_tour(false, false));
        assert!(should_show_tour(true, true));
        assert!(!should_show_tour(false, true));

        save_tour_completed(&path, true).unwrap();
        assert!(load_tour_completed(&path));

        save_tour_completed(&path, false).unwrap();
        assert!(!load_tour_completed(&path));

        // Corrupt JSON defaults cleanly to false.
        fs::write(&path, "{not-json").unwrap();
        assert!(!load_tour_completed(&path));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resolve_asset_dirs_supports_msix_helpers_and_dev_layouts() {
        // Packaged layout: <pkg>\Mistle.exe, <pkg>\Wallpapers, <pkg>\Helpers\Home.exe,
        // <pkg>\Helpers\Home\ui, <pkg>\Helpers\Home\art
        let pkg = temp_dir("pkg");
        let helpers = pkg.join("Helpers");
        let ui = helpers.join("Home").join("ui");
        let art = helpers.join("Home").join("art");
        let wallpapers = pkg.join("Wallpapers");
        fs::create_dir_all(&ui).unwrap();
        fs::create_dir_all(&art).unwrap();
        fs::create_dir_all(&wallpapers).unwrap();
        fs::write(ui.join("index.html"), "<!doctype html>").unwrap();
        fs::write(art.join("tokens.json"), "{}").unwrap();
        fs::write(pkg.join("Mistle.exe"), b"exe").unwrap();

        let resolved = resolve_asset_dirs(&helpers);
        assert_eq!(resolved.ui_dir.as_deref(), Some(ui.as_path()));
        assert_eq!(resolved.art_dir.as_deref(), Some(art.as_path()));
        assert_eq!(
            resolved.wallpapers_dir.as_deref(),
            Some(wallpapers.as_path())
        );
        assert_eq!(
            resolved.agent_exe.as_deref(),
            Some(pkg.join("Mistle.exe").as_path())
        );

        // Nested layout: <pkg>\Helpers\Home\Home.exe with sibling ui/ + art/ and grandparent Wallpapers/ + Mistle.exe.
        let home_dir = helpers.join("Home");
        let nested = resolve_asset_dirs(&home_dir);
        assert_eq!(nested.ui_dir.as_deref(), Some(ui.as_path()));
        assert_eq!(nested.art_dir.as_deref(), Some(art.as_path()));
        assert_eq!(nested.wallpapers_dir.as_deref(), Some(wallpapers.as_path()));
        assert_eq!(
            nested.agent_exe.as_deref(),
            Some(pkg.join("Mistle.exe").as_path())
        );

        // Package root layout: <pkg>\Home.exe -> <pkg>\Helpers\Home\ui + <pkg>\Helpers\Home\art.
        let root_resolved = resolve_asset_dirs(&pkg);
        assert_eq!(root_resolved.ui_dir.as_deref(), Some(ui.as_path()));
        assert_eq!(root_resolved.art_dir.as_deref(), Some(art.as_path()));

        // Dev layout: <repo>\target\x86_64-pc-windows-msvc\debug with crates/home-win/ui +
        // assets/art + target/windows-wallpapers + agent.exe.
        let repo = temp_dir("dev");
        let dev_exe_dir = repo
            .join("target")
            .join("x86_64-pc-windows-msvc")
            .join("debug");
        let dev_ui = repo.join("crates").join("home-win").join("ui");
        let dev_art = repo.join("assets").join("art");
        let dev_wallpapers = repo.join("target").join("windows-wallpapers");
        fs::create_dir_all(&dev_exe_dir).unwrap();
        fs::create_dir_all(&dev_ui).unwrap();
        fs::create_dir_all(&dev_art).unwrap();
        fs::create_dir_all(&dev_wallpapers).unwrap();
        fs::write(dev_ui.join("index.html"), "<!doctype html>").unwrap();
        fs::write(dev_art.join("tokens.json"), "{}").unwrap();
        fs::write(dev_exe_dir.join("agent.exe"), b"exe").unwrap();

        let dev = resolve_asset_dirs(&dev_exe_dir);
        assert_eq!(dev.ui_dir.as_deref(), Some(dev_ui.as_path()));
        assert_eq!(dev.art_dir.as_deref(), Some(dev_art.as_path()));
        assert_eq!(
            dev.wallpapers_dir.as_deref(),
            Some(dev_wallpapers.as_path())
        );
        assert_eq!(
            dev.agent_exe.as_deref(),
            Some(dev_exe_dir.join("agent.exe").as_path())
        );

        // An empty `art/` directory without `tokens.json` must be ignored in favor of the dev fallback.
        let bogus_art = dev_exe_dir.join("art");
        fs::create_dir_all(&bogus_art).unwrap();
        let dev_with_empty_art = resolve_asset_dirs(&dev_exe_dir);
        assert_eq!(
            dev_with_empty_art.art_dir.as_deref(),
            Some(dev_art.as_path())
        );

        fs::remove_dir_all(&pkg).unwrap();
        fs::remove_dir_all(&repo).unwrap();
    }

    #[test]
    fn discovers_16x9_day_and_night_wallpaper_previews_from_schedules() {
        let dir = temp_dir("wallpapers");

        // Aurora Fjord has 16:9 (3840x2160), 16:10 (3840x2400), and 21:9 (5120x2160) schedules.
        for (size, w, h) in [
            ("3840x2160", 3840u32, 2160u32),
            ("3840x2400", 3840, 2400),
            ("5120x2160", 5120, 2160),
        ] {
            for idx in 0..4 {
                fs::write(dir.join(format!("aurora-fjord-{size}-{idx}.jpg")), b"jpg").unwrap();
            }
            let schedule = format!(
                r#"{{
                    "scene": "aurora-fjord",
                    "width": {w},
                    "height": {h},
                    "frames": [
                        {{ "file": "aurora-fjord-{size}-0.jpg", "from": "06:30" }},
                        {{ "file": "aurora-fjord-{size}-1.jpg", "from": "12:00" }},
                        {{ "file": "aurora-fjord-{size}-2.jpg", "from": "17:30" }},
                        {{ "file": "aurora-fjord-{size}-3.jpg", "from": "22:00" }}
                    ]
                }}"#
            );
            fs::write(dir.join(format!("aurora-fjord-{size}.json")), schedule).unwrap();
        }

        // Alpine Village has only a standalone 16:9 JPG.
        fs::write(dir.join("alpine-village-3840x2160.jpg"), b"jpg").unwrap();

        // Pine Valley has a broken schedule referencing a missing JPEG -> skipped.
        fs::write(
            dir.join("pine-valley-3840x2160.json"),
            r#"{"frames":[{"file":"missing.jpg","from":"06:30"}]}"#,
        )
        .unwrap();

        let previews = discover_wallpaper_previews(&dir);
        assert_eq!(
            previews,
            vec![
                WallpaperPreviewInfo {
                    scene: "alpine-village".into(),
                    day_file: "alpine-village-3840x2160.jpg".into(),
                    night_file: "alpine-village-3840x2160.jpg".into(),
                    width: 3840,
                    height: 2160,
                },
                WallpaperPreviewInfo {
                    scene: "aurora-fjord".into(),
                    day_file: "aurora-fjord-3840x2160-1.jpg".into(),
                    night_file: "aurora-fjord-3840x2160-3.jpg".into(),
                    width: 3840,
                    height: 2160,
                },
            ]
        );

        fs::remove_dir_all(&dir).unwrap();
    }
}
