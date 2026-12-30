//! Per-monitor Windows desktop wallpapers via `IDesktopWallpaper`, driven by exported sRGB JPEG
//! frames and local-time schedules.

#[cfg(windows)]
mod watch;
#[cfg(windows)]
mod win;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use effects_core::wallpaper::change::DIFFERENT;
use effects_core::wallpaper::schedule::{NextChange, Schedule, TimeOfDay, earliest_change};
use effects_core::wallpaper::{self, Previous, Variant};
use effects_core::{Settings, tr, tr_with, word};

use crate::displays::ResolvedMonitors;
use crate::geometry::PixelRect;
use crate::login::strip_verbatim_prefix;

/// Win32 `DWPOS_FILL` value from `DESKTOP_WALLPAPER_POSITION` (`shobjidl_core.h`).
pub const DWPOS_FILL_VAL: u32 = 4;

const WALLPAPER_TIME_FILE_LIMIT: u64 = 4096;
static WALLPAPER_TIME_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// User-selected Windows desktop wallpaper time-of-day mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum WallpaperTime {
    #[default]
    Auto = 0,
    Day = 1,
    Night = 2,
}

impl WallpaperTime {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Day => "day",
            Self::Night => "night",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "auto" => Some(Self::Auto),
            "day" => Some(Self::Day),
            "night" => Some(Self::Night),
            _ => None,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Day,
            2 => Self::Night,
            _ => Self::Auto,
        }
    }

    pub fn effective_time(self, now: TimeOfDay) -> TimeOfDay {
        match self {
            Self::Auto => now,
            Self::Day => TimeOfDay::from_hm(12, 0).expect("12:00 is a valid TimeOfDay"),
            Self::Night => TimeOfDay::from_hm(22, 0).expect("22:00 is a valid TimeOfDay"),
        }
    }

    pub const fn schedules_next(self) -> bool {
        matches!(self, Self::Auto)
    }

    pub const fn effective_motion_minute(self, local_minute: u16) -> u16 {
        match self {
            Self::Auto => local_minute,
            Self::Day => 12 * 60,
            Self::Night => 22 * 60,
        }
    }
}

/// Companion persistence file beside `settings.json`.
pub fn wallpaper_time_path(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("wallpaper-time.json")
}

fn skip_json_ws(bytes: &[u8], i: &mut usize) {
    while let Some(&b) = bytes.get(*i) {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            *i += 1;
        } else {
            break;
        }
    }
}

fn parse_wallpaper_time_json(text: &str) -> Option<WallpaperTime> {
    let bytes = text.as_bytes();
    let mut i = 0;
    skip_json_ws(bytes, &mut i);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    skip_json_ws(bytes, &mut i);
    if !bytes.get(i..)?.starts_with(b"\"mode\"") {
        return None;
    }
    i += b"\"mode\"".len();
    skip_json_ws(bytes, &mut i);
    if bytes.get(i) != Some(&b':') {
        return None;
    }
    i += 1;
    skip_json_ws(bytes, &mut i);
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    let start = i;
    while let Some(&b) = bytes.get(i) {
        if b == b'"' {
            break;
        }
        if b == b'\\' || b < 0x20 {
            return None;
        }
        i += 1;
    }
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    let mode = WallpaperTime::parse(&text[start..i])?;
    i += 1;
    skip_json_ws(bytes, &mut i);
    if bytes.get(i) != Some(&b'}') {
        return None;
    }
    i += 1;
    skip_json_ws(bytes, &mut i);
    (i == bytes.len()).then_some(mode)
}

/// Loads the persisted wallpaper time mode from `path`, defaulting to `WallpaperTime::Auto` on
/// missing, non-regular, oversized, unreadable, or corrupt files.
pub fn load_wallpaper_time(path: &Path) -> WallpaperTime {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return WallpaperTime::Auto;
    };
    if !meta.is_file() {
        return WallpaperTime::Auto;
    }
    let Ok(file) = File::open(path) else {
        return WallpaperTime::Auto;
    };
    let mut bytes = Vec::new();
    if file
        .take(WALLPAPER_TIME_FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return WallpaperTime::Auto;
    }
    if bytes.len() as u64 > WALLPAPER_TIME_FILE_LIMIT {
        return WallpaperTime::Auto;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return WallpaperTime::Auto;
    };
    parse_wallpaper_time_json(text).unwrap_or_default()
}

/// Atomically persists `mode` to `path` as `{"mode":"<str>"}\n` via a sibling temporary file.
pub fn save_wallpaper_time(path: &Path, mode: WallpaperTime) -> Result<(), String> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| tr("Invalid wallpaper time path.").to_owned())?;
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir)
            .map_err(|e| tr_with("Couldn't create wallpaper time directory. {0}", &[&e]))?;
    }
    let pid = std::process::id();
    let mut attempts = 0usize;
    let (temp_path, file) = loop {
        let seq = WALLPAPER_TIME_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = path.with_file_name(format!(".{file_name}.{pid}.{seq}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && attempts < 64 => {
                attempts += 1;
            }
            Err(e) => {
                return Err(tr_with(
                    "Couldn't create wallpaper time temp file. {0}",
                    &[&e],
                ));
            }
        }
    };

    let payload = format!("{{\"mode\":\"{}\"}}\n", mode.as_str());
    let write_result = {
        let mut file = file;
        file.write_all(payload.as_bytes())
            .and_then(|()| file.sync_all())
    };
    let result = write_result.and_then(|()| fs::rename(&temp_path, path));
    if let Err(err) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(tr_with("Couldn't save wallpaper time. {0}", &[&err]));
    }
    Ok(())
}

/// Converts verbatim drive and UNC paths to ordinary paths and normalizes separators.
pub(crate) fn clean_win_path(path: &str) -> String {
    const VERBATIM_UNC: &str = r"\\?\UNC\";
    let s = strip_verbatim_prefix(path);
    let unc = s.starts_with(r"\\") || s.starts_with("//");
    let mut out = String::with_capacity(s.len());
    let body = if unc {
        out.push_str(r"\\");
        s.trim_start_matches(['\\', '/'])
    } else {
        s
    };
    for ch in body.chars() {
        let c = if ch == '/' { '\\' } else { ch };
        if c != '\\' || !out.ends_with('\\') {
            out.push(c);
        }
    }
    if out
        .get(..VERBATIM_UNC.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(VERBATIM_UNC))
    {
        out.replace_range(..VERBATIM_UNC.len(), r"\\");
    }
    let min_len = match out.as_bytes() {
        _ if unc => 2,
        [b'A'..=b'Z' | b'a'..=b'z', b':', _, ..] => 3,
        _ => 1,
    };
    while out.len() > min_len && out.ends_with('\\') {
        out.pop();
    }
    out
}

fn norm_win_path(path: &str) -> String {
    clean_win_path(path).to_lowercase()
}

fn is_our_wallpaper(wallpaper_path: &str, library_folder: &str) -> bool {
    if wallpaper_path.is_empty() || library_folder.is_empty() {
        return false;
    }
    let file = norm_win_path(wallpaper_path);
    let dir = norm_win_path(library_folder);
    let Some((parent, name)) = file.rsplit_once('\\') else {
        return false;
    };
    if name.is_empty() {
        return false;
    }
    match parent.as_bytes() {
        [b'a'..=b'z', b':'] => dir == format!("{parent}\\"),
        [] => dir == "\\",
        _ => dir == parent || same_folder_of_other_version(parent, &dir),
    }
}

/// A Store update moves the package to a new folder, `<name>_<version>_<arch>_<resource>_<publisher>`,
/// while the desktop still names the old one.
fn same_folder_of_other_version(a: &str, b: &str) -> bool {
    fn family(folder: &str) -> Option<(&str, &str)> {
        let mut parts = folder.split('_');
        let name = parts.next()?;
        let publisher = parts.nth(3)?;
        (parts.next().is_none() && !name.is_empty() && !publisher.is_empty())
            .then_some((name, publisher))
    }
    fn packaged(path: &str) -> Option<(&str, &str, &str)> {
        let (_, inside) = path.split_once("\\windowsapps\\")?;
        let (package, rest) = inside.split_once('\\')?;
        let (name, publisher) = family(package)?;
        Some((name, publisher, rest))
    }
    packaged(a).is_some_and(|package| packaged(b) == Some(package))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    Here,
    Away,
    Lost,
}

#[cfg(any(windows, test))]
fn file_state(path: &str, themes: Option<&Path>) -> FileState {
    let file = Path::new(path);
    if path.is_empty()
        || (!themes.is_some_and(|dir| is_windows_copy(path, dir))
            && file.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
    {
        FileState::Here
    } else if file.ancestors().last().is_some_and(Path::is_dir) {
        FileState::Lost
    } else {
        FileState::Away
    }
}

#[cfg(any(windows, test))]
fn is_windows_copy(path: &str, themes: &Path) -> bool {
    let (path, themes) = (
        norm_win_path(path),
        norm_win_path(&themes.to_string_lossy()),
    );
    let file = path
        .strip_prefix(&themes)
        .and_then(|rest| rest.strip_prefix('\\'));
    file.is_some_and(|file| file.starts_with(r"cachedfiles\") || file.starts_with("transcoded"))
}

/// Where Windows keeps its copies of the pictures.
#[cfg(windows)]
fn themes_folder() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::FOLDERID_RoamingAppData;

    let roaming = (std::env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| crate::known_folder(&FOLDERID_RoamingAppData))?;
    Some(roaming.join(r"Microsoft\Windows\Themes"))
}

fn path_to_win_string(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    (!text.is_empty() && !text.contains('\0')).then(|| clean_win_path(text))
}

#[derive(Clone, Debug)]
struct Entry {
    variant: Variant,
    schedule: Option<Schedule>,
}

fn variant_key(v: &Variant) -> (&str, u32, u32) {
    (
        v.file.rsplit_once('-').map_or("", |(s, _)| s),
        v.width,
        v.height,
    )
}

/// Loaded Windows wallpaper folder with `<scene>-<w>x<h>.json` schedules and/or `.jpg` variants.
#[derive(Clone, Debug, Default)]
pub struct Library {
    folder: PathBuf,
    entries: Vec<Entry>,
    scenes: Vec<String>,
}

impl Library {
    pub fn default_folder() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()?
            .parent()
            .map(|dir| dir.join("Wallpapers"))
    }

    pub fn load(folder: PathBuf) -> Self {
        let mut schedule_files = Vec::new();
        let mut jpg_files = Vec::new();
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            if !entry.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if let Some(variant) = Variant::parse_schedule(&name) {
                schedule_files.push(variant);
            } else if name.ends_with(".jpg")
                && let Some(variant) = Variant::parse(&name)
            {
                jpg_files.push(variant);
            }
        }
        schedule_files.sort_by(|a, b| a.file.cmp(&b.file));

        let mut entries = Vec::new();
        for variant in schedule_files {
            let path = folder.join(&variant.file);
            let schedule = match std::fs::read_to_string(&path)
                .map_err(|e| format!("read: {e}"))
                .and_then(|text| Schedule::parse(&text))
            {
                Ok(s) if !s.is_empty() => s,
                Ok(_) => {
                    eprintln!("wallpaper schedule {}: empty frame list", path.display());
                    continue;
                }
                Err(err) => {
                    eprintln!("wallpaper schedule {}: {err}", path.display());
                    continue;
                }
            };
            let complete = schedule.frames().iter().all(|f| {
                folder
                    .join(&f.file)
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() > 0)
            });
            if !complete {
                eprintln!(
                    "wallpaper schedule {}: one or more frame JPEGs are missing",
                    path.display()
                );
                continue;
            }
            entries.push(Entry {
                variant,
                schedule: Some(schedule),
            });
        }

        for variant in jpg_files {
            let key = variant_key(&variant);
            if !entries.iter().any(|e| variant_key(&e.variant) == key) {
                entries.push(Entry {
                    variant,
                    schedule: None,
                });
            }
        }

        entries.sort_by(|a, b| a.variant.file.cmp(&b.variant.file));
        let variants: Vec<Variant> = entries.iter().map(|e| e.variant.clone()).collect();
        let scenes = wallpaper::scenes(&variants);
        Self {
            folder,
            entries,
            scenes,
        }
    }

    pub fn scenes(&self) -> &[String] {
        &self.scenes
    }

    fn pick_entry(&self, scene: &str, width: u32, height: u32) -> Option<&Entry> {
        let scene_variants: Vec<Variant> = self
            .entries
            .iter()
            .filter(|e| e.variant.belongs_to(scene))
            .map(|e| e.variant.clone())
            .collect();
        let chosen = wallpaper::pick(width, height, &scene_variants)?;
        self.entries.iter().find(|e| e.variant.file == chosen.file)
    }

    pub fn variant_size(&self, scene: &str, width: u32, height: u32) -> Option<[u32; 2]> {
        let entry = self.pick_entry(scene, width, height)?;
        Some([entry.variant.width, entry.variant.height])
    }

    /// Whether `path` names a frame of the picture that `scene` has for this size.
    fn is_frame(&self, path: &str, scene: &str, width: u32, height: u32) -> bool {
        let path = clean_win_path(path);
        let name = path.rsplit('\\').next().unwrap_or_default();
        self.pick_entry(scene, width, height)
            .is_some_and(|entry| match &entry.schedule {
                Some(schedule) => {
                    (schedule.frames().iter()).any(|f| f.file.eq_ignore_ascii_case(name))
                }
                None => entry.variant.file.eq_ignore_ascii_case(name),
            })
    }

    fn pick(
        &self,
        scene: &str,
        width: u32,
        height: u32,
        now: TimeOfDay,
    ) -> Option<(PathBuf, Option<NextChange>)> {
        let entry = self.pick_entry(scene, width, height)?;
        match &entry.schedule {
            Some(schedule) => {
                let active = schedule.at(now)?;
                Some((self.folder.join(active.file), active.next))
            }
            None => Some((self.folder.join(&entry.variant.file), None)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorTarget {
    pub key: String,
    pub frame: PixelRect,
}

impl MonitorTarget {
    pub fn new(key: impl Into<String>, frame: PixelRect) -> Self {
        Self {
            key: key.into(),
            frame,
        }
    }

    pub fn from_resolved(resolved: &ResolvedMonitors) -> Vec<Self> {
        resolved
            .monitors
            .iter()
            .map(|m| Self::new(&m.key, m.monitor.frame))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopMonitor {
    pub id: String,
    pub rect: Option<PixelRect>,
    /// None where Windows did not say. An empty name is the solid colour, which it has for the whole
    /// desktop or not at all.
    pub wallpaper: Option<String>,
}

impl DesktopMonitor {
    /// Windows also lists monitors that are no longer connected, often without a picture.
    fn is_unnamed(&self) -> bool {
        self.rect.is_some() && self.wallpaper.as_deref() == Some("")
    }
}

// Reserve exact matches first. DPI scaling can leave only an overlap, or none at all.
fn match_monitors(targets: &[MonitorTarget], here: &[(String, PixelRect)]) -> Vec<(usize, usize)> {
    if targets.len() == 1 && here.len() == 1 {
        return vec![(0, 0)];
    }
    let mut available: Vec<_> = (0..here.len()).collect();
    let mut matches = BTreeMap::new();
    for exact in [true, false] {
        for (i, t) in targets.iter().enumerate() {
            if matches.contains_key(&i)
                || targets.iter().filter(|other| other.key == t.key).count() > 1
            {
                continue;
            }
            let mut candidates: Vec<_> = available
                .iter()
                .filter_map(|&j| {
                    let rect = here[j].1;
                    if exact && rect != t.frame {
                        return None;
                    }
                    let overlap = t.frame.intersect(rect)?;
                    Some((overlap.width() as u64 * overlap.height() as u64, j))
                })
                .collect();
            candidates.sort_by_key(|(area, _)| std::cmp::Reverse(*area));
            if let Some(&(area, j)) = candidates.first()
                && (exact || candidates.get(1).is_none_or(|other| other.0 != area))
            {
                matches.insert(i, j);
                available.retain(|&k| k != j);
            }
        }
    }
    matches.into_iter().collect()
}

pub const RETRY: Duration = Duration::from_secs(60);
const CONFIRM: Duration = Duration::from_millis(500);
const SETTLE: Duration = Duration::from_secs(1);
const LATE: Duration = Duration::from_secs(10);
const LOOKS_FAILED: u32 = 5;
const CHANGED: &str = word("The desktop changed. Please try again.");
const NO_ORIGINAL: &str = word(
    "Mistle can’t reopen your current wallpaper. Choose a picture saved on this PC in Windows Settings, then return here.",
);
const NOT_RESTORED: &str =
    word("Mistle can’t bring back your previous wallpaper. Choose a picture in Windows Settings.");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    On,
    Off,
    Quit,
    Look,
}

pub trait Backend {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn desktops(&self) -> Result<(String, Vec<String>), String>;
    fn monitors(&self, pictures: bool) -> Result<Vec<DesktopMonitor>, String>;
    /// Bit 0 is off over a solid colour, bit 1 stands for a slideshow.
    fn status(&self) -> Result<u32, String>;
    fn whole_desktop(&self) -> Result<String, String>;
    /// The name Windows keeps on record, also for a picture that it doesn't name.
    fn recorded(&self) -> String;
    /// The same for displays that have a picture of their own.
    fn own_recorded(&self) -> Vec<String>;
    /// Whether every display shows the picture on record.
    fn shows_recorded(&self) -> bool;
    fn windows_picture(&self) -> String;
    fn position(&self) -> Result<u32, String>;
    fn file(&self, path: &str) -> FileState;
    fn set_wallpaper(&self, monitor_id: &str, path: &str) -> Result<(), String>;
    fn set_whole_desktop(&self, path: &str) -> Result<(), String>;
    fn show_no_picture(&self) -> Result<(), String>;
    fn set_position(&self, position: u32) -> Result<(), String>;
    fn wait(&self, time: Duration) {
        thread::sleep(time);
    }
}

/// How often to ask again for the name of a picture.
#[cfg(any(windows, test))]
const LOOKS_ANEW: usize = 3;

/// What `look` finds, over a new connection while it is `unnamed`. Once the file of a picture is
/// gone, Windows tells its name to every second connection only. It also names nothing for a moment
/// while it changes a picture.
#[cfg(any(windows, test))]
fn named<T>(
    mut look: impl FnMut(bool) -> Result<T, String>,
    unnamed: impl Fn(&T) -> bool,
) -> Result<T, String> {
    let mut found = look(false)?;
    for _ in 0..LOOKS_ANEW {
        if !unnamed(&found) {
            break;
        }
        found = look(true)?;
    }
    Ok(found)
}

/// The monitors as `look` reads them. An empty name is the solid colour only without `pictures`.
#[cfg(any(windows, test))]
fn named_monitors(
    look: impl FnMut(bool) -> Result<Vec<DesktopMonitor>, String>,
    pictures: bool,
) -> Result<Vec<DesktopMonitor>, String> {
    let unnamed = |m: &DesktopMonitor| pictures && m.is_unnamed();
    let mut desktop = named(look, |desktop| desktop.iter().any(unnamed))?;
    for m in desktop.iter_mut().filter(|m| unnamed(m)) {
        m.wallpaper = None;
    }
    Ok(desktop)
}

fn same(a: &str, b: &str) -> bool {
    a == b || norm_win_path(a) == norm_win_path(b)
}

mod plan;
use plan::{Desk, History, Plan, Records, Write, plan};

pub(crate) fn restore_keys(previous: &Previous, first: Option<&str>) -> Vec<String> {
    first
        .filter(|_| Records::read(previous).kept.values().any(|k| !k.hidden))
        .map(str::to_owned)
        .into_iter()
        .collect()
}

pub struct Manager<B> {
    library: Library,
    backend: B,
    started: Instant,
    last: Option<Desk>,
    wrote: Option<(Instant, Desk)>,
    left: Option<(Instant, Desk)>,
    seen: Option<(Instant, Desk)>,
    /// The last writes and the desk they were for, or those that still wait.
    attempted: Option<(Instant, Desk, Vec<Write>)>,
    /// Looks in a row that failed, as without any monitor.
    failed: u32,
    pub(crate) retry: Option<Duration>,
}

impl<B: Backend> Manager<B> {
    pub fn new(library: Library, backend: B) -> Self {
        Self {
            library,
            started: backend.now(),
            backend,
            last: None,
            wrote: None,
            left: None,
            seen: None,
            attempted: None,
            failed: 0,
            retry: None,
        }
    }

    pub fn library(&self) -> &Library {
        &self.library
    }
    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn active_ownership(&self, targets: &[MonitorTarget]) -> Vec<bool> {
        self.ownership(targets, None).0
    }

    pub fn shows_scene(&self, targets: &[MonitorTarget], scene: &str) -> (Vec<bool>, bool) {
        self.ownership(targets, Some(scene))
    }

    fn ownership(&self, targets: &[MonitorTarget], scene: Option<&str>) -> (Vec<bool>, bool) {
        let mut owned = vec![false; targets.len()];
        let Some(d) = &self.last else {
            return (owned, false);
        };
        let folder = self.library.folder.to_string_lossy();
        let pairs = match_monitors(targets, &d.here);
        for &(i, j) in &pairs {
            let path = d.shows(&d.here[j].0);
            let rect = targets[i].frame;
            owned[i] = is_our_wallpaper(path, &folder)
                && scene.is_none_or(|name| {
                    d.fit == DWPOS_FILL_VAL
                        && self.library.is_frame(
                            path,
                            name,
                            rect.width() as u32,
                            rect.height() as u32,
                        )
                });
        }
        (owned, pairs.len() == targets.len())
    }

    fn look(&self) -> Result<Desk, String> {
        let b = &self.backend;
        for _ in 0..2 {
            let (desktop, all) = b.desktops()?;
            let last = self.settling(&desktop);
            let status = b.status()?;
            let colour = status & 1 == 0;
            // For about 0.3 s Windows still speaks of the colour that our picture covered.
            let covered = last.filter(|last| colour && !last.plain);
            let plain = colour && covered.is_none();
            let mut whole = if let Some(last) = covered {
                last.whole.clone()
            } else if colour {
                String::new()
            } else {
                b.whole_desktop()?
            };
            let settling = last.is_some_and(|last| same(&whole, &last.whole));
            let monitors = b.monitors(!settling && !whole.is_empty())?;
            if whole.is_empty() {
                // Once Explorer starts again, Windows 11 names no picture whose file is gone. When
                // the file is back, it takes a moment.
                let path = b.recorded();
                let unnamed = monitors.iter().any(DesktopMonitor::is_unnamed);
                if plain || unnamed || b.file(&path) != FileState::Here {
                    whole = path;
                }
            }
            let fit = b.position()?;
            if b.desktops()? != (desktop.clone(), all.clone()) {
                continue;
            }
            let mut d = Desk {
                desktop,
                all,
                plain,
                slides: status & 2 != 0,
                whole,
                fit,
                ..Desk::default()
            };
            for m in monitors {
                if let Some(rect) = m.rect {
                    if m.wallpaper.is_none() {
                        return Err(tr(CHANGED).into());
                    }
                    d.here.push((m.id.clone(), rect));
                }
                if !plain
                    && let Some(p) = m.wallpaper
                    && !p.is_empty()
                    && !same(&p, &d.whole)
                {
                    d.own.insert(m.id, p);
                }
            }
            if d.here.is_empty() {
                return Err(tr(CHANGED).into());
            }
            d.here
                .sort_by_key(|(_, r)| (r.left != 0 || r.top != 0, r.left, r.top));
            self.late_names(&mut d);
            return Ok(d);
        }
        Err(tr(CHANGED).into())
    }

    /// The desk as our writes left it, until Windows has caught up with them.
    fn settling(&self, desktop: &str) -> Option<&Desk> {
        let (at, _) = self.wrote.as_ref()?;
        self.last
            .as_ref()
            .filter(|last| last.desktop == desktop && self.backend.now() - *at < SETTLE)
    }

    fn late_names(&self, d: &mut Desk) {
        let (Some((at, before)), Some(last)) = (&self.wrote, &self.last) else {
            return;
        };
        let age = self.backend.now() - *at;
        if age >= LATE
            || d.plain
            || last.plain
            || d.desktop != last.desktop
            || d.desktop != before.desktop
            || !same(&d.whole, &last.whole)
        {
            return;
        }
        if age < SETTLE {
            d.own.clone_from(&last.own);
        } else {
            for id in before
                .own
                .keys()
                .chain(last.own.keys())
                .chain(d.own.keys())
                .cloned()
                .collect::<BTreeSet<_>>()
            {
                if same(d.shows(&id), before.shows(&id)) {
                    d.apply(&Write::Own(id.clone(), last.shows(&id).into()));
                }
            }
        }
    }

    fn later(&mut self, wait: Duration) {
        self.retry = Some(self.retry.map_or(wait, |old| old.min(wait)));
    }

    fn follow_up(&mut self) {
        self.retry = None;
        if let Some((when, _)) = &self.wrote {
            let elapsed = self.backend.now() - *when;
            if let Some(next) = [SETTLE, LATE].into_iter().find(|&t| t > elapsed) {
                self.later(next - elapsed);
            }
        }
    }

    fn observed(&mut self, command: bool, idle: bool) -> Result<Option<Desk>, String> {
        let d = match self.look() {
            Ok(d) => d,
            Err(err) => {
                self.seen = None;
                // With nothing on record the next change is soon enough.
                if !idle || self.failed < LOOKS_FAILED {
                    self.later((CONFIRM * 2u32.pow(self.failed)).min(LATE));
                }
                self.failed = (self.failed + 1).min(LOOKS_FAILED);
                return if command { Err(err) } else { Ok(None) };
            }
        };
        self.failed = 0;
        let at = self.backend.now();
        if !command && !self.confirm(&d, at) {
            return Ok(None);
        }
        self.seen = None;
        Ok(Some(d))
    }

    fn confirm(&mut self, d: &Desk, now: Instant) -> bool {
        if self.last.as_ref() == Some(d) {
            return true;
        }
        let since = match &self.seen {
            Some((at, old)) if old == d => *at,
            _ => {
                self.seen = Some((now, d.clone()));
                now
            }
        };
        if now - since >= CONFIRM {
            return true;
        }
        self.later(CONFIRM - (now - since));
        false
    }

    fn frames(
        &self,
        d: &Desk,
        scene: &str,
        now: TimeOfDay,
        mode: WallpaperTime,
    ) -> Result<(Vec<String>, Option<NextChange>), String> {
        let mut frames = Vec::new();
        let mut next = Vec::new();
        for (_, r) in &d.here {
            let (path, due) = self
                .library
                .pick(
                    scene,
                    r.width() as u32,
                    r.height() as u32,
                    mode.effective_time(now),
                )
                .ok_or(tr(CHANGED))?;
            frames.push(path_to_win_string(&path).ok_or(tr(CHANGED))?);
            if mode.schedules_next() {
                next.extend(due);
            }
        }
        Ok((frames, earliest_change(next)))
    }

    fn check_files(
        &self,
        d: &Desk,
        h: &History,
        p: &mut Plan,
        cause: Cause,
        files: &mut BTreeMap<String, FileState>,
    ) {
        let mut check = |path: &str| {
            if !path.is_empty() && !h.ours(path) {
                files
                    .entry(norm_win_path(path))
                    .or_insert_with(|| self.backend.file(path));
            }
        };
        for w in &p.writes {
            match w {
                Write::All(path) if h.ours(path) => {
                    d.here.iter().for_each(|(id, _)| check(d.shows(id)));
                }
                Write::Own(id, path) if h.ours(path) => check(d.shows(id)),
                Write::All(path) | Write::Own(_, path) => check(path),
                _ => {}
            }
        }
        p.check(d, h, cause, files);
    }

    fn settle(&mut self, p: &mut Plan, cause: Cause) {
        let Some((when, _)) = &self.wrote else { return };
        let elapsed = self.backend.now() - *when;
        if elapsed >= SETTLE || p.writes.first() != Some(&Write::Plain) {
            return;
        }
        if cause == Cause::Quit {
            self.backend.wait(SETTLE - elapsed);
        } else if let Some(before) = p.before.take() {
            p.records = before;
            p.writes.clear();
            self.later(SETTLE - elapsed);
        }
    }

    pub(crate) fn update(
        &mut self,
        settings: &Settings,
        cause: Cause,
        scene: bool,
        now: TimeOfDay,
        mode: WallpaperTime,
        mut save: impl FnMut(Option<Previous>) -> Result<(), String>,
    ) -> Result<Option<NextChange>, String> {
        self.follow_up();
        let mut files = BTreeMap::new();
        let folder = path_to_win_string(&self.library.folder).ok_or(tr(CHANGED))?;
        let ours = |path: &str| is_our_wallpaper(path, &folder);
        let old = Records::read(&settings.wallpaper_before);
        let windows = self.backend.windows_picture();
        let command = cause != Cause::Look || scene;
        let idle = !settings.wallpaper && old == Records::default();
        // Windows 11 can drop a picture whose file is gone just for being asked its name.
        let unasked = match cause {
            Cause::On => old == Records::default() && self.backend.shows_recorded(),
            // One display can still show winter without any record of ours.
            Cause::Off => idle && !self.backend.own_recorded().iter().any(|path| ours(path)),
            Cause::Look | Cause::Quit => idle,
        };
        if unasked {
            let path = self.backend.recorded();
            let look = || self.backend.file(&path);
            if !ours(&path)
                && *files.entry(norm_win_path(&path)).or_insert_with(look) != FileState::Here
            {
                return match cause {
                    Cause::On => Err(tr(NO_ORIGINAL).into()),
                    Cause::Off => save(Some(old.save())).map(|()| None),
                    _ => Ok(None),
                };
            }
        }
        for _ in 0..3 {
            let Some(mut d) = self.observed(command, idle)? else {
                return Ok(None);
            };
            let at = self.backend.now();
            if scene && !d.here.iter().any(|(id, _)| ours(d.shows(id))) {
                return Err(tr(DIFFERENT).into());
            }
            let (frames, due) = if settings.wallpaper && cause != Cause::Quit {
                self.frames(&d, settings.scene(), now, mode)?
            } else {
                Default::default()
            };
            let h = History {
                last: self.last.as_ref(),
                left: self
                    .left
                    .as_ref()
                    .filter(|(when, _)| at - *when < LATE)
                    .map(|(_, old)| old),
                starting: at - self.started < LATE,
                folder: &folder,
                windows: &windows,
            };
            let mut p = plan(
                &d,
                &h,
                old.clone(),
                settings.wallpaper.then_some(&frames),
                cause,
            );
            self.attempted.take_if(|(_, desk, _)| *desk != d);
            if !command
                && let Some((when, _, writes)) = &self.attempted
                && p.writes == *writes
                && at - *when < RETRY
            {
                self.later(RETRY - (at - *when));
                return Ok(due);
            }
            self.check_files(&d, &h, &mut p, cause, &mut files);
            if (scene || cause == Cause::On) && p.missing {
                return Err(tr(NO_ORIGINAL).into());
            }
            self.settle(&mut p, cause);
            let checkpoint = p.before.as_ref().unwrap_or(&p.records);
            let saved = command || *checkpoint != old;
            if saved {
                save(Some(checkpoint.save()))?;
            }
            if !p.writes.is_empty() && self.look().ok().as_ref() != Some(&d) {
                if saved {
                    save(None)?;
                }
                if command {
                    continue;
                }
                self.later(CONFIRM);
                return Ok(None);
            }
            if !cfg!(test) && (!p.writes.is_empty() || p.records != old) {
                log(cause, &d, &p);
            }
            // A command can catch old frame names while the user's new default is already up.
            if command
                && p.writes.is_empty()
                && !ours(&d.whole)
                && !p.records.kept.contains_key(&d.desktop)
            {
                let count = d.own.len();
                d.own.retain(|_, path| !ours(path));
                if d.own.len() != count {
                    self.later(CONFIRM);
                }
            }
            self.commit(d, p, command, &mut save)?;
            return Ok(due);
        }
        self.later(CONFIRM);
        Err(tr(CHANGED).into())
    }

    fn commit(
        &mut self,
        d: Desk,
        mut p: Plan,
        command: bool,
        save: &mut impl FnMut(Option<Previous>) -> Result<(), String>,
    ) -> Result<(), String> {
        let at = self.backend.now();
        if let Some(last) = &self.last
            && d.moved(last)
        {
            self.left = Some((at, last.clone()));
        }
        self.last = Some(d.clone());
        if !p.writes.is_empty() {
            self.attempted = Some((at, d.clone(), p.writes.clone()));
            if let Err(err) = self.write(&d, &mut p) {
                self.later(RETRY);
                save(None)?;
                return Err(err);
            }
            self.wrote = Some((self.backend.now(), d));
            self.follow_up();
        }
        if !p.pending.is_empty() {
            self.attempted = Some((self.backend.now(), self.last.clone().unwrap(), p.pending));
            self.later(RETRY);
        }
        if p.before.as_ref().is_some_and(|r| r != &p.records) {
            save(Some(p.records.save()))?;
        }
        if command && p.missing {
            return Err(tr(NOT_RESTORED).into());
        }
        Ok(())
    }

    fn write(&mut self, d: &Desk, p: &mut Plan) -> Result<(), String> {
        for w in std::mem::take(&mut p.writes) {
            match &w {
                Write::All(path) => self.backend.set_whole_desktop(path)?,
                Write::Plain => self.backend.show_no_picture()?,
                Write::Fit(n) => {
                    if let Err(err) = self.backend.set_position(*n) {
                        eprintln!("{err}");
                        p.pending.push(w);
                        p.records.fit = p.before.as_ref().and_then(|r| r.fit).or(p.records.fit);
                        continue;
                    }
                }
                Write::Own(id, path) => {
                    if let Err(err) = self.backend.set_wallpaper(id, path) {
                        eprintln!("{err}");
                        if d.has(id) {
                            p.owe(d, id, path);
                            p.pending.push(w);
                            p.missing |= p.before.is_some();
                        }
                        continue;
                    }
                }
            }
            self.last.as_mut().unwrap().apply(&w);
        }
        Ok(())
    }
}

fn log(cause: Cause, d: &Desk, p: &Plan) {
    let file = |path: &str| {
        path.rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    let mut desk = d.clone();
    desk.whole = file(&d.whole);
    for path in desk.own.values_mut() {
        *path = file(path);
    }
    let mut records = p.records.save();
    for (_, path) in &mut records.0 {
        *path = file(path);
    }
    let mut writes = p.writes.clone();
    for w in &mut writes {
        if let Write::All(path) | Write::Own(_, path) = w {
            *path = file(path);
        }
    }
    eprintln!("Wallpaper {cause:?} {desk:?} {records:?} {writes:?}");
}

#[cfg(windows)]
pub use watch::Watch;
#[cfg(windows)]
pub(crate) use win::ComApartment;
#[cfg(windows)]
pub use win::{DesktopWallpaperBackend, WinManager, local_time_now};

#[cfg(test)]
pub(crate) mod mock;
#[cfg(test)]
mod tests;
