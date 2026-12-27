//! Per-monitor Windows desktop wallpapers via `IDesktopWallpaper`, driven by exported sRGB JPEG
//! frames and local-time schedules.

#[cfg(windows)]
mod watch;
#[cfg(windows)]
mod win;

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use effects_core::wallpaper::schedule::{NextChange, Schedule, TimeOfDay, earliest_change};
use effects_core::wallpaper::{self, Previous, Variant};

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
        .ok_or_else(|| "Invalid wallpaper time path.".to_owned())?;
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir)
            .map_err(|e| format!("Couldn't create wallpaper time directory. {e}"))?;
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
            Err(e) => return Err(format!("Couldn't create wallpaper time temp file. {e}")),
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
        return Err(format!("Couldn't save wallpaper time. {err}"));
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

/// Whether `path` can be put up again: the solid colour, or a file that is still there. Windows
/// writes over the copies in its own `themes` folder with every picture.
#[cfg(any(windows, test))]
fn can_show(path: &str, themes: Option<&Path>) -> bool {
    let there = |m: std::fs::Metadata| m.is_file() && m.len() > 0;
    path.is_empty()
        || !themes.is_some_and(|themes| is_windows_copy(path, themes))
            && Path::new(path).metadata().is_ok_and(there)
}

/// Whether the drive or share of `path` is there without the picture.
#[cfg(any(windows, test))]
fn is_lost(path: &str, themes: Option<&Path>) -> bool {
    let root = Path::new(path).ancestors().last();
    root.is_some_and(Path::is_dir) && !can_show(path, themes)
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

/// Pairs caller monitors with active `IDesktopWallpaper` monitors by exact rect, unambiguous
/// largest overlap, then 1-to-1 single-monitor fallback. Excludes duplicate caller keys so two
/// monitors can never alias the same `Previous` record.
pub(crate) fn match_monitors(
    targets: &[MonitorTarget],
    desktop: &[DesktopMonitor],
) -> (Vec<(usize, usize)>, bool) {
    let is_dup = |key: &str| targets.iter().filter(|t| t.key == key).count() > 1;
    let has_duplicates = targets.iter().any(|t| is_dup(&t.key));

    let active: Vec<(usize, PixelRect)> = desktop
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let rect = m.rect?;
            (!m.id.is_empty() && !rect.is_empty()).then_some((i, rect))
        })
        .collect();

    let mut used = vec![false; desktop.len()];
    let mut assigned = vec![None; targets.len()];

    // Pass 1: exact virtual-screen PixelRect match.
    for (ti, target) in targets.iter().enumerate() {
        if is_dup(&target.key) || target.frame.is_empty() {
            continue;
        }
        if let Some(&(di, _)) = active
            .iter()
            .find(|&&(di, rect)| !used[di] && rect == target.frame)
        {
            used[di] = true;
            assigned[ti] = Some(di);
        }
    }

    // Pass 2: unambiguous largest positive overlap.
    for (ti, target) in targets.iter().enumerate() {
        if assigned[ti].is_some() || is_dup(&target.key) || target.frame.is_empty() {
            continue;
        }
        let mut best: Option<(usize, u64)> = None;
        let mut tied = false;
        for &(di, rect) in &active {
            if used[di] {
                continue;
            }
            let Some(overlap) = target.frame.intersect(rect) else {
                continue;
            };
            let area = (overlap.width() as u64) * (overlap.height() as u64);
            match best {
                Some((_, b)) if area == b => tied = true,
                Some((_, b)) if area < b => {}
                _ => {
                    best = Some((di, area));
                    tied = false;
                }
            }
        }
        if let Some((di, _)) = best
            && !tied
        {
            used[di] = true;
            assigned[ti] = Some(di);
        }
    }

    // Pass 3: single-monitor fallback (e.g. if `GetMonitorRECT` differs by DPI scaling).
    if targets.len() == 1 && assigned[0].is_none() && active.len() == 1 {
        assigned[0] = Some(active[0].0);
    }

    let matched = assigned
        .into_iter()
        .enumerate()
        .filter_map(|(ti, di)| Some((ti, di?)))
        .collect();
    (matched, has_duplicates)
}

/// How long until another try where Windows did not name a picture, or refused one.
pub const RETRY: Duration = Duration::from_secs(60);

/// Goes among the records while the desktop's own solid colour is under our pictures. Windows has one
/// for every monitor or for none, so it also holds for those that join or are away.
pub(crate) const COLOUR: &str = "colour";

/// The displays or the picture changed between two looks at the desktop.
const CHANGED: &str = "The desktop changed. Please try again.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub restored_keys: Vec<String>,
    /// Monitors that are not connected.
    pub deferred_keys: Vec<String>,
    /// Monitors that Windows did not name a picture for, or that wait for `settling`.
    pub unread_keys: Vec<String>,
    pub untouched_keys: Vec<String>,
    pub missing_originals: Vec<String>,
    pub failed_keys: Vec<String>,
    /// How long until the last picture is up, if the solid colour has to wait for it.
    pub settling: Option<Duration>,
}

impl RestoreOutcome {
    /// How long until another try may bring more pictures back.
    pub fn retry(&self) -> Option<Duration> {
        let owed = !self.unread_keys.is_empty() || !self.failed_keys.is_empty();
        owed.then(|| self.settling.unwrap_or(RETRY))
    }
}

pub trait Backend {
    fn monitors(&self) -> Result<Vec<DesktopMonitor>, String>;
    /// Windows has no solid colour for a single monitor. Without a `path` it gets the picture that
    /// comes with Windows.
    fn set_wallpaper(&self, monitor_id: &str, path: &str) -> Result<(), String>;
    /// The picture of every monitor without one of its own, and of every monitor to come.
    fn whole_desktop(&self) -> Option<String>;
    /// Sets that picture. No monitor has one of its own then, not even one that is away.
    fn set_whole_desktop(&self, path: &str) -> Result<(), String>;
    /// Takes every picture down. Once it returns, the solid colour is up.
    fn show_no_picture(&self) -> Result<(), String>;
    /// How long until the last picture is up. A solid colour asked for sooner loses to it.
    fn settling(&self) -> Option<Duration>;
    fn position(&self) -> Result<u32, String>;
    fn set_position(&self, position: u32) -> Result<(), String>;
    fn can_show(&self, path: &str) -> bool;
    /// Whether nothing is left of a picture but the copy that Windows shows. A drive that is away
    /// may still have it.
    fn is_lost(&self, path: &str) -> bool;

    fn settle(&self) {
        if let Some(rest) = self.settling() {
            thread::sleep(rest);
        }
    }
}

/// How often to ask again for the name of a picture.
#[cfg(any(windows, test))]
const LOOKS_ANEW: usize = 3;

/// The monitors as `look` reads them, over a new connection if told so. Once the file of a picture
/// is gone, Windows 11 tells its name to every second connection only. It also names nothing for a
/// moment while it changes a picture. Only without any picture that is the solid colour.
#[cfg(any(windows, test))]
fn named(
    mut look: impl FnMut(bool) -> Result<Vec<DesktopMonitor>, String>,
    shows_pictures: impl Fn() -> bool,
) -> Result<Vec<DesktopMonitor>, String> {
    let mut desktop = look(false)?;
    if !desktop.iter().any(DesktopMonitor::is_unnamed) || !shows_pictures() {
        return Ok(desktop);
    }
    for _ in 0..LOOKS_ANEW {
        desktop = look(true)?;
        if !desktop.iter().any(DesktopMonitor::is_unnamed) {
            break;
        }
    }
    for m in desktop.iter_mut().filter(|m| m.is_unnamed()) {
        m.wallpaper = None;
    }
    Ok(desktop)
}

struct Matches {
    folder: String,
    desktop: Vec<DesktopMonitor>,
    pairs: Vec<(usize, usize)>,
    has_duplicates: bool,
}

impl Matches {
    /// What the monitor at this place in the caller's list shows.
    fn shown(&self, target: usize) -> Option<&str> {
        let &(_, di) = self.pairs.iter().find(|&&(ti, _)| ti == target)?;
        self.desktop[di].wallpaper.as_deref()
    }

    /// The monitors whose picture Windows did not name.
    fn unread<'a>(&self, monitors: &'a [MonitorTarget]) -> impl Iterator<Item = &'a str> {
        (monitors.iter().enumerate())
            .filter(|&(i, _)| self.shown(i).is_none())
            .map(|(_, target)| target.key.as_str())
    }

    fn is_ours(&self, picture: &str) -> bool {
        is_our_wallpaper(picture, &self.folder)
    }

    /// Windows gives the picture of the only monitor to the one that replaces it, and from then on
    /// to every other. Where that is ours, what it covered last is under it there too.
    fn note_handed_on(&self, monitors: &[MonitorTarget], records: &mut Previous) {
        let Some((_, own)) = records.0.last().cloned() else {
            return;
        };
        for (i, MonitorTarget { key, .. }) in monitors.iter().enumerate() {
            if records.get(key).is_none() && self.shown(i).is_some_and(|now| self.is_ours(now)) {
                records.push(key, &own);
            }
        }
    }

    /// What every connected monitor shows without ours, by its id. `None` if that is not known for
    /// one of them, or not a picture.
    fn without_ours(
        &self,
        monitors: &[MonitorTarget],
        previous: &Previous,
    ) -> Option<Vec<(String, String)>> {
        let own = |(place, desk): (usize, &DesktopMonitor)| {
            let shown = desk.wallpaper.as_deref()?;
            let own = if self.is_ours(shown) {
                let &(target, _) = self.pairs.iter().find(|&&(_, di)| di == place)?;
                previous.get(&monitors[target].key)?
            } else {
                shown
            };
            (!own.is_empty()).then(|| (desk.id.clone(), own.to_owned()))
        };
        (self.desktop.iter().enumerate())
            .filter(|(_, desk)| desk.rect.is_some())
            .map(own)
            .collect()
    }

    fn is_solid(&self) -> bool {
        self.desktop.iter().any(DesktopMonitor::is_unnamed)
    }

    /// Whether the desktop would have its solid colour without ours, which nobody has picked a
    /// picture over since. `None` while Windows does not name one that could tell.
    fn covers_solid(&self, monitors: &[MonitorTarget], previous: &Previous) -> Option<bool> {
        if previous.get(COLOUR).is_none() {
            return Some(false);
        }
        let mut read = true;
        for (i, target) in monitors.iter().enumerate() {
            let Some(original) = previous.get(&target.key) else {
                continue;
            };
            match self.shown(i) {
                Some(now) if self.is_picked(now, original) => return Some(false),
                Some(_) => {}
                None => read = false,
            }
        }
        read.then_some(true)
    }

    /// Whether someone chose `now` where `original` was.
    fn is_picked(&self, now: &str, original: &str) -> bool {
        !self.is_ours(now) && norm_win_path(now) != norm_win_path(original)
    }

    /// The records still to restore, and the keys already showing their latest one: Mistle put it
    /// back when it quit, or before its settings write failed.
    fn pending(&self, monitors: &[MonitorTarget], previous: &Previous) -> (Previous, Vec<String>) {
        let mut pending = previous.clone();
        // A damaged fit outside DWPOS_CENTER..=DWPOS_SPAN must not strand the originals.
        pending.1 = pending.1.filter(|&position| position <= 5);
        let mut put_back = Vec::new();
        for (i, MonitorTarget { key, .. }) in monitors.iter().enumerate() {
            if let Some(original) = previous.get(key)
                && let Some(current) = self.shown(i)
                && !self.is_ours(current)
                && norm_win_path(current) == norm_win_path(original)
            {
                pending.take(key);
                put_back.push(key.clone());
            }
        }
        (pending, put_back)
    }
}

/// What to know about a picture of someone else's before ours covers it.
#[derive(Clone, Copy)]
struct Capture<'a> {
    /// The monitors where it was chosen over ours.
    by_hand: &'a [&'a str],
    /// Where Mistle itself brought the original back, which has covered it before.
    put_back: &'a [String],
    /// Whether it is the solid colour that ours hides, whatever a monitor shows, if that is known.
    solid: Option<bool>,
}

struct Write {
    key: String,
    monitor_id: String,
    target: String,
    previous: String,
    remember: Option<String>,
}

pub struct Manager<B> {
    library: Library,
    backend: B,
    /// How long until the sync that is still owed.
    pub(crate) retry: Option<Duration>,
}

impl<B: Backend> Manager<B> {
    pub fn new(library: Library, backend: B) -> Self {
        Self {
            library,
            backend,
            retry: None,
        }
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Queries the desktop backend for each target monitor and returns `true` only where that
    /// monitor currently displays a wallpaper file inside this manager's library folder.
    ///
    /// Unmatched monitors, duplicate keys, missing wallpaper readings, and backend errors return
    /// `false` rather than panicking.
    pub fn active_ownership(&self, targets: &[MonitorTarget]) -> Vec<bool> {
        self.check_shown(targets, |_, _| true).0
    }

    /// Where `scene` is up the way Mistle places it, and whether Windows said so for every monitor.
    /// On any other picture or fit the moving light would fall beside its source.
    pub fn shows_scene(&self, targets: &[MonitorTarget], scene: &str) -> (Vec<bool>, bool) {
        let fit = self.current_position();
        if targets.is_empty() || fit != Some(DWPOS_FILL_VAL) {
            return (vec![false; targets.len()], fit.is_some());
        }
        self.check_shown(targets, |target, path| {
            let size = |side: i32| u32::try_from(side).unwrap_or_default();
            let (w, h) = (size(target.frame.width()), size(target.frame.height()));
            self.library.is_frame(path, scene, w, h)
        })
    }

    /// Whether each monitor shows a picture of ours that passes `check`, and whether Windows named
    /// the picture of every one.
    fn check_shown(
        &self,
        targets: &[MonitorTarget],
        check: impl Fn(&MonitorTarget, &str) -> bool,
    ) -> (Vec<bool>, bool) {
        let mut owned = vec![false; targets.len()];
        if targets.is_empty() {
            return (owned, true);
        }
        let m = match self.query_matches(targets) {
            Ok(matches) => matches,
            Err(err) => {
                eprintln!("Wallpaper ownership query failed: {err}");
                return (owned, false);
            }
        };
        for &(ti, di) in &m.pairs {
            if let Some(current) = m.desktop[di].wallpaper.as_deref() {
                owned[ti] = m.is_ours(current) && check(&targets[ti], current);
            }
        }
        let read = m.unread(targets).next().is_none();
        (owned, read)
    }

    fn query_matches(&self, monitors: &[MonitorTarget]) -> Result<Matches, String> {
        let folder = path_to_win_string(&self.library.folder)
            .ok_or_else(|| "Wallpaper library folder path is invalid.".to_owned())?;
        let desktop = self.backend.monitors()?;
        let (pairs, has_duplicates) = match_monitors(monitors, &desktop);
        Ok(Matches {
            folder,
            desktop,
            pairs,
            has_duplicates,
        })
    }

    fn plan_writes(
        &self,
        m: &Matches,
        monitors: &[MonitorTarget],
        scene: &str,
        now: TimeOfDay,
        mode: WallpaperTime,
        capture: Option<Capture<'_>>,
    ) -> Result<(Vec<Write>, Option<NextChange>), String> {
        let mut writes = Vec::new();
        let mut changes = Vec::new();
        let mut unreadable = false;
        let mut readable = false;
        let effective_now = mode.effective_time(now);

        for &(ti, di) in &m.pairs {
            let (target, desk) = (&monitors[ti], &m.desktop[di]);
            let (Ok(w), Ok(h)) = (
                u32::try_from(target.frame.width()),
                u32::try_from(target.frame.height()),
            ) else {
                continue;
            };
            if w == 0 || h == 0 {
                continue;
            }
            let Some(current) = desk.wallpaper.as_deref() else {
                unreadable = true;
                continue;
            };
            let ours = m.is_ours(current);
            readable |= ours || capture.is_some();
            let remember = match (ours, capture) {
                (true, _) => None,
                (false, None) => continue,
                (false, Some(c)) => {
                    let Some(solid) = c.solid else { continue };
                    if c.by_hand.contains(&target.key.as_str()) {
                        continue;
                    }
                    // Windows goes on showing a picture whose file is gone, until another covers
                    // it. A share can take long to answer, so this comes last.
                    let last_copy = if c.put_back.contains(&target.key) {
                        self.backend.is_lost(current)
                    } else {
                        !self.backend.can_show(current)
                    };
                    if last_copy {
                        continue;
                    }
                    Some(if solid { "" } else { current }.to_owned())
                }
            };

            let Some((path, next)) = self
                .library
                .pick(scene, w, h, effective_now)
                .and_then(|(p, n)| Some((path_to_win_string(&p)?, n)))
            else {
                continue;
            };
            if mode.schedules_next()
                && let Some(change) = next
            {
                changes.push(change);
            }
            if norm_win_path(current) != norm_win_path(&path) {
                writes.push(Write {
                    key: target.key.clone(),
                    monitor_id: desk.id.clone(),
                    target: path,
                    previous: current.to_owned(),
                    remember,
                });
            }
        }

        // An unreadable picture may still be ours. Keep the retry timer in that case.
        if m.pairs.is_empty() || (unreadable && !readable) {
            return Err(CHANGED.into());
        }
        Ok((writes, earliest_change(changes)))
    }

    fn shown_on(&self, monitor_id: &str) -> Result<String, String> {
        let monitors = self.backend.monitors()?;
        (monitors.into_iter().find(|m| m.id == monitor_id))
            .and_then(|m| m.wallpaper)
            .ok_or_else(|| "Windows did not name the picture to change.".to_owned())
    }

    /// What came up on a monitor after `known` was read there. A slow change of another monitor
    /// leaves time for it.
    fn newer_pick(
        &self,
        monitor_id: &str,
        folder: &str,
        known: &str,
    ) -> Result<Option<String>, String> {
        let now = self.shown_on(monitor_id)?;
        let same = norm_win_path(&now) == norm_win_path(known);
        Ok((!same && !is_our_wallpaper(&now, folder)).then_some(now))
    }

    /// Puts up a planned picture and returns the one it replaced. A newer pick stays where ours
    /// was. Anywhere else it becomes the one to bring back.
    fn put_up(
        &self,
        w: &Write,
        folder: &str,
        first: bool,
        previous: &mut Previous,
        persist: impl FnMut(&Previous) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        let solid = w.previous.is_empty();
        // The first picture over a solid colour brings one of Windows' own to every other monitor.
        let pick = if solid && !first {
            None
        } else {
            self.newer_pick(&w.monitor_id, folder, &w.previous)?
        };
        if let Some(pick) = &pick {
            if solid {
                return Err(CHANGED.into());
            }
            if w.remember.is_none() {
                return Ok(None);
            }
            let covers = self.backend.can_show(pick);
            let mut next = previous.clone();
            next.take(&w.key);
            if covers {
                next.push(&w.key, pick);
            }
            self.save_previous(previous, next, persist)?;
            if !covers {
                return Ok(None);
            }
        }
        self.backend
            .set_wallpaper(&w.monitor_id, &w.target)
            .inspect_err(|err| {
                eprintln!(
                    "IDesktopWallpaper::SetWallpaper failed for {}: {err}",
                    w.key
                );
            })?;
        Ok(Some(pick.unwrap_or_else(|| w.previous.clone())))
    }

    /// Takes ours down again where it replaced something. A newer pick stays.
    fn take_back(&self, folder: &str, applied: &[(&Write, String)]) -> Vec<String> {
        let mut failed = Vec::new();
        for (w, replaced) in applied.iter().rev() {
            let undone = match self.newer_pick(&w.monitor_id, folder, replaced) {
                Ok(Some(_)) => Ok(()),
                Ok(None) => self.backend.set_wallpaper(&w.monitor_id, replaced),
                Err(err) => Err(err),
            };
            if let Err(err) = undone {
                eprintln!("IDesktopWallpaper rollback failed for {}: {err}", w.key);
                failed.push(w.key.clone());
            }
        }
        failed
    }

    /// The same over the solid colour, which is there for all of them or for none.
    fn take_back_all(&self, folder: &str, applied: &[(&Write, String)]) -> Result<(), String> {
        self.backend.settle();
        for (w, _) in applied {
            if self.newer_pick(&w.monitor_id, folder, "")?.is_some() {
                return Err(CHANGED.into());
            }
        }
        self.backend.show_no_picture()
    }

    /// With winter off, no monitor to come may get ours from Windows. Another picture for the whole
    /// desktop takes every monitor its own, so each gets that again right away.
    fn free_whole_desktop(&self, m: &Matches, monitors: &[MonitorTarget], previous: &Previous) {
        if !(self.backend.whole_desktop()).is_some_and(|picture| m.is_ours(&picture)) {
            return;
        }
        let own = m.without_ours(monitors, previous).unwrap_or_default();
        let Some((_, first)) = own.first() else {
            return;
        };
        if !(own.iter()).all(|(_, picture)| self.backend.can_show(picture)) {
            return;
        }
        // A share can take long to answer, and someone may have picked a picture meanwhile.
        if self.backend.monitors().as_ref() != Ok(&m.desktop) {
            return;
        }
        let mut done = self.backend.set_whole_desktop(first);
        for (id, picture) in &own {
            done = done.and_then(|()| self.backend.set_wallpaper(id, picture));
        }
        if let Err(err) = done {
            eprintln!("The picture of the whole desktop did not come back: {err}");
        }
    }

    fn fill(&self, previous: &Previous) {
        if previous.1.is_some()
            && let Err(err) = self.backend.set_position(DWPOS_FILL_VAL)
        {
            eprintln!("IDesktopWallpaper::SetPosition(DWPOS_FILL) failed: {err}");
        }
    }

    fn current_position(&self) -> Option<u32> {
        self.backend
            .position()
            .inspect_err(|err| eprintln!("IDesktopWallpaper::GetPosition failed: {err}"))
            .ok()
    }

    fn save_previous(
        &self,
        previous: &mut Previous,
        mut next: Previous,
        mut persist: impl FnMut(&Previous) -> Result<(), String>,
    ) -> Result<(), String> {
        if next == *previous {
            return Ok(());
        }
        // Once any monitor is pending, GetPosition may already report our Fill.
        if previous.0.is_empty() {
            next.1 = self.current_position();
        } else if next.0.is_empty()
            && let Some(pos) = next.1.take()
            && self.current_position() != Some(pos)
        {
            self.backend.set_position(pos)?;
        }
        persist(&next)?;
        *previous = next;
        Ok(())
    }

    /// Applies `scene` for `now` in `Auto` mode across `monitors`, persisting any newly captured
    /// originals in `previous` before calling `SetWallpaper` and rolling back on partial failure.
    pub fn apply(
        &mut self,
        scene: &str,
        monitors: &[MonitorTarget],
        now: TimeOfDay,
        previous: &mut Previous,
        persist: impl FnMut(&Previous) -> Result<(), String>,
    ) -> Result<Option<NextChange>, String> {
        let mode = WallpaperTime::Auto;
        self.apply_for_mode(scene, monitors, now, mode, false, previous, persist)
    }

    /// Applies `scene` for `now` under `mode` across `monitors`, persisting any newly captured
    /// originals in `previous` before calling `SetWallpaper` and rolling back on partial failure.
    ///
    /// `turning_on` replaces a picture chosen by hand too; otherwise such a monitor is left alone.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_for_mode(
        &mut self,
        scene: &str,
        monitors: &[MonitorTarget],
        now: TimeOfDay,
        mode: WallpaperTime,
        turning_on: bool,
        previous: &mut Previous,
        mut persist: impl FnMut(&Previous) -> Result<(), String>,
    ) -> Result<Option<NextChange>, String> {
        self.apply_with_commit(
            scene,
            monitors,
            now,
            mode,
            turning_on,
            previous,
            |prev, commit| if commit { Ok(()) } else { persist(prev) },
        )
    }

    /// Whether every picture that ours would cover can be put up again.
    pub fn can_bring_back(&self, monitors: &[MonitorTarget]) -> Result<bool, String> {
        let m = self.query_matches(monitors)?;
        let mut shown = (m.pairs.iter()).filter_map(|&(_, di)| m.desktop[di].wallpaper.as_deref());
        Ok(shown.all(|picture| m.is_ours(picture) || self.backend.can_show(picture)))
    }

    /// The final settings write must succeed while the old pictures can still be rolled back.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_with_commit(
        &mut self,
        scene: &str,
        monitors: &[MonitorTarget],
        now: TimeOfDay,
        mode: WallpaperTime,
        turning_on: bool,
        previous: &mut Previous,
        mut persist: impl FnMut(&Previous, bool) -> Result<(), String>,
    ) -> Result<Option<NextChange>, String> {
        if !self.library.scenes().iter().any(|id| id == scene) {
            return Err("The selected scene is missing from this build.".into());
        }
        if monitors.is_empty() {
            return Err("No connected monitor.".into());
        }
        let m = self.query_matches(monitors)?;
        if m.has_duplicates {
            return Err(
                "Cannot distinguish two monitors with the same key to restore their wallpapers."
                    .into(),
            );
        }
        let solid = m.is_solid();
        // The first picture would bring one of Windows' own to a monitor that is left out.
        if solid && m.unread(monitors).next().is_some() {
            return Err(CHANGED.into());
        }
        let (mut checkpoint, put_back) = m.pending(monitors, previous);
        let covers_solid = if solid {
            Some(true)
        } else {
            m.covers_solid(monitors, previous)
        };
        if solid || covers_solid == Some(false) {
            checkpoint.take(COLOUR);
        }
        let cleared_all = !previous.0.is_empty() && checkpoint.0.is_empty();
        let keys = monitors.iter().map(|target| target.key.as_str());
        // A record where ours is not up belongs to a picture chosen over ours or another desktop.
        let chosen = |key: &&str| {
            !turning_on && checkpoint.get(key).is_some() && !put_back.iter().any(|k| k == key)
        };
        let mut by_hand: Vec<&str> = keys.clone().filter(chosen).collect();
        if solid && !by_hand.is_empty() {
            by_hand = keys.collect();
        }
        let capture = Capture {
            by_hand: &by_hand,
            put_back: &put_back,
            solid: covers_solid,
        };
        let (writes, next_due) = self.plan_writes(&m, monitors, scene, now, mode, Some(capture))?;
        for w in &writes {
            if let Some(orig) = &w.remember {
                checkpoint.push(&w.key, orig);
            }
        }
        if solid && !writes.is_empty() {
            checkpoint.push(COLOUR, "");
        }
        m.note_handed_on(monitors, &mut checkpoint);
        // Any fit but our Fill was chosen by the user since the last record.
        if (turning_on || !put_back.is_empty())
            && let Some(fit) = self.current_position().filter(|&p| p != DWPOS_FILL_VAL)
        {
            checkpoint.1 = Some(fit);
        }
        // If every prior entry was already restored on the desktop, re-capturing a legacy
        // position-less record can safely record the user's current desktop position.
        if cleared_all && !checkpoint.0.is_empty() && checkpoint.1.is_none() {
            checkpoint.1 = self.current_position();
        }
        self.save_previous(previous, checkpoint, |prev| persist(prev, false))?;

        let mut applied = Vec::new();
        let mut first_err = None;
        for w in &writes {
            let first = applied.is_empty();
            match self.put_up(w, &m.folder, first, previous, |prev| persist(prev, false)) {
                Ok(Some(replaced)) => applied.push((w, replaced)),
                Ok(None) => {}
                Err(err) => {
                    first_err = Some(err);
                    break;
                }
            }
        }

        if first_err.is_none() {
            first_err = persist(previous, true).err();
        }
        if let Some(err) = first_err {
            let failed = if !solid {
                self.take_back(&m.folder, &applied)
            } else if !applied.is_empty()
                && let Err(err) = self.take_back_all(&m.folder, &applied)
            {
                eprintln!("The solid colour did not come back: {err}");
                writes.iter().map(|w| w.key.clone()).collect()
            } else {
                Vec::new()
            };
            if !failed.is_empty() {
                self.fill(previous);
                self.retry = Some(RETRY);
            }
            let mut rollback = previous.clone();
            if solid && failed.is_empty() {
                rollback.take(COLOUR);
            }
            for w in &writes {
                if w.remember.is_some() && !failed.contains(&w.key) {
                    rollback.take(&w.key);
                }
            }
            if let Err(save_err) =
                self.save_previous(previous, rollback, |prev| persist(prev, false))
            {
                eprintln!("Failed to persist wallpaper rollback cleanup: {save_err}");
            }
            return Err(err);
        }

        // Fill affects the whole desktop, even if the first picture failed to change.
        if !writes.is_empty() {
            self.fill(previous);
        }
        self.retry = m.unread(monitors).next().map(|_| RETRY);
        Ok(next_due)
    }

    /// Whether someone has picked a picture over ours since it covered the solid colour.
    pub fn colour_is_over(&self, monitors: &[MonitorTarget], previous: &Previous) -> bool {
        previous.get(COLOUR).is_some()
            && (self.query_matches(monitors))
                .is_ok_and(|m| m.covers_solid(monitors, previous) == Some(false))
    }

    /// Updates only monitors currently showing our wallpaper when a scheduled frame switch is due.
    pub fn advance_due(
        &mut self,
        scene: &str,
        monitors: &[MonitorTarget],
        now: TimeOfDay,
        previous: &Previous,
    ) -> Result<Option<NextChange>, String> {
        self.advance_due_for_mode(scene, monitors, now, WallpaperTime::Auto, previous)
    }

    /// Updates only monitors currently showing our wallpaper under `mode`.
    pub fn advance_due_for_mode(
        &mut self,
        scene: &str,
        monitors: &[MonitorTarget],
        now: TimeOfDay,
        mode: WallpaperTime,
        previous: &Previous,
    ) -> Result<Option<NextChange>, String> {
        if monitors.is_empty() {
            return Ok(None);
        }
        let m = self.query_matches(monitors)?;
        let (writes, next_due) = self.plan_writes(&m, monitors, scene, now, mode, None)?;

        // Advance the healthy displays, but retry any known picture we could not read.
        let mut failure = m
            .unread(monitors)
            .any(|key| previous.get(key).is_some())
            .then(|| "Could not read a scheduled wallpaper.".to_owned());
        let mut changed = false;
        for w in &writes {
            let put_up = match self.newer_pick(&w.monitor_id, &m.folder, &w.previous) {
                Ok(Some(_)) => continue,
                Ok(None) => self.backend.set_wallpaper(&w.monitor_id, &w.target),
                Err(err) => Err(err),
            };
            match put_up {
                Ok(()) => changed = true,
                Err(err) => failure = Some(err),
            }
        }
        if changed {
            self.fill(previous);
        }
        failure.map_or(Ok(next_due), Err)
    }

    /// Restores recorded originals for connected monitors still showing our wallpaper.
    pub fn restore(
        &mut self,
        monitors: &[MonitorTarget],
        previous: &mut Previous,
        persist: impl FnMut(&Previous) -> Result<(), String>,
    ) -> Result<RestoreOutcome, String> {
        if previous.0.is_empty() {
            return Ok(RestoreOutcome::default());
        }
        let m = self.query_matches(monitors)?;
        self.free_whole_desktop(&m, monitors, previous);
        let mut outcome = RestoreOutcome::default();
        let mut left = previous.clone();
        // A damaged fit outside DWPOS_CENTER..=DWPOS_SPAN must not strand the originals.
        left.1 = left.1.filter(|&position| position <= 5);
        let mut solid = Vec::new();
        for key in previous.keys() {
            let Some(original) = previous.get(&key) else {
                continue;
            };
            if key == COLOUR {
                solid.push((key, String::new()));
                continue;
            }
            let Some(target) = monitors.iter().position(|target| target.key == key) else {
                outcome.deferred_keys.push(key);
                continue;
            };
            let desk = m.pairs.iter().find(|&&(ti, _)| ti == target);
            let id = desk.map_or("", |&(_, di)| m.desktop[di].id.as_str());
            let Ok(now) = self.shown_on(id) else {
                outcome.unread_keys.push(key);
                continue;
            };
            if !m.is_ours(&now) {
                // Perhaps it came back before the settings could be written.
                if norm_win_path(&now) == norm_win_path(original) {
                    left.take(&key);
                    outcome.restored_keys.push(key);
                } else {
                    outcome.untouched_keys.push(key);
                }
            } else if original.is_empty() {
                solid.push((key, id.to_owned()));
            } else if !self.backend.can_show(original) {
                outcome.missing_originals.push(key);
            } else if let Err(err) = self.backend.set_wallpaper(id, original) {
                eprintln!("IDesktopWallpaper::SetWallpaper restore failed for {key}: {err}");
                outcome.failed_keys.push(key);
            } else {
                left.take(&key);
                outcome.restored_keys.push(key);
            }
        }
        if !solid.is_empty() {
            self.restore_solid(monitors, previous, solid, &mut left, &mut outcome);
        }
        // An unplugged monitor or another virtual desktop may keep a record for long. The pictures
        // that are back need their own fit now.
        if !outcome.restored_keys.is_empty()
            && outcome.missing_originals.is_empty()
            && outcome.failed_keys.is_empty()
            && !left.0.is_empty()
            && let Some(fit) = left.1
            && self.current_position() == Some(DWPOS_FILL_VAL)
            && let Err(err) = self.backend.set_position(fit)
        {
            eprintln!("IDesktopWallpaper::SetPosition restore failed: {err}");
        }

        self.save_previous(previous, left, persist)?;
        Ok(outcome)
    }

    /// Brings the solid colour back. That takes every picture down, so it has to know them all, and
    /// beside one that is not ours it leaves the place to Windows.
    fn restore_solid(
        &self,
        monitors: &[MonitorTarget],
        previous: &Previous,
        waiting: Vec<(String, String)>,
        left: &mut Previous,
        outcome: &mut RestoreOutcome,
    ) {
        outcome.settling = self.backend.settling();
        let desktop = (outcome.settling.is_none())
            .then(|| self.query_matches(monitors).ok())
            .flatten()
            .filter(|m| m.unread(monitors).next().is_none())
            .filter(|m| (m.desktop.iter()).all(|d| d.rect.is_none() || d.wallpaper.is_some()));
        let Some(m) = desktop else {
            outcome.unread_keys.extend(waiting.into_iter().map(|w| w.0));
            return;
        };
        // Over the solid colour, a monitor that ours never reached has its picture from Windows.
        let joined = |di: usize| {
            previous.get(COLOUR).is_some()
                && (m.pairs.iter())
                    .any(|&(ti, d)| d == di && previous.get(&monitors[ti].key).is_none())
        };
        let shows_ours = |d: &DesktopMonitor| d.wallpaper.as_deref().is_some_and(|w| m.is_ours(w));
        let theirs = m.desktop.iter().enumerate().any(|(di, d)| {
            let picture = d.rect.is_some() && d.wallpaper.as_deref() != Some("");
            picture && !shows_ours(d) && !joined(di)
        });
        let everywhere = (!theirs).then(|| self.backend.show_no_picture());
        for (key, id) in waiting {
            let done = match &everywhere {
                Some(done) => done.clone(),
                None if key == COLOUR => Ok(()),
                None if m.desktop.iter().any(|d| d.id == id && shows_ours(d)) => {
                    self.backend.set_wallpaper(&id, "")
                }
                None => {
                    outcome.untouched_keys.push(key);
                    continue;
                }
            };
            if let Err(err) = done {
                eprintln!("The solid colour did not come back on {key}: {err}");
                outcome.failed_keys.push(key);
            } else {
                left.take(&key);
                outcome.restored_keys.push(key);
            }
        }
    }
}

#[cfg(windows)]
pub use watch::Watch;
#[cfg(windows)]
pub(crate) use win::ComApartment;
#[cfg(windows)]
pub use win::{DesktopWallpaperBackend, WinManager, local_time_now};

#[cfg(test)]
pub(crate) mod mock {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// What Windows puts on a monitor that is left without a picture.
    pub const WINDOWS_OWN: &str = r"C:\Windows\img0.jpg";
    /// Stands for the monitor in `pick` while Windows tells the fit, and while a picture settles.
    pub const FIT: &str = "fit";
    pub const SETTLE: &str = "settle";
    /// The same just before the solid colour comes back.
    pub const LAST_LOOK: &str = "last look";

    pub struct MockBackend {
        pub desktop: RefCell<Vec<DesktopMonitor>>,
        pub position: RefCell<u32>,
        pub fail_rules: RefCell<Vec<(String, Option<String>)>>,
        pub writes: RefCell<Vec<(String, String)>>,
        pub whole: RefCell<String>,
        pub positions_set: RefCell<Vec<u32>>,
        pub picks: RefCell<Vec<(String, String, Option<String>)>>,
        /// Pictures whose file is no longer there.
        pub gone: RefCell<Vec<String>>,
        /// Those whose drive is not there either.
        pub away: RefCell<Vec<String>>,
        /// Every picture whose file was looked for.
        pub looked_for: RefCell<Vec<String>>,
        pub settling: Cell<Option<Duration>>,
        /// How long every picture takes to come up.
        pub settles: Cell<Option<Duration>>,
        pub unreachable: Cell<bool>,
    }

    impl MockBackend {
        pub fn new(monitors: Vec<DesktopMonitor>, position: u32) -> Self {
            Self {
                desktop: RefCell::new(monitors),
                position: RefCell::new(position),
                fail_rules: RefCell::new(Vec::new()),
                writes: RefCell::new(Vec::new()),
                whole: RefCell::new(WINDOWS_OWN.into()),
                positions_set: RefCell::new(Vec::new()),
                picks: RefCell::new(Vec::new()),
                gone: RefCell::new(Vec::new()),
                away: RefCell::new(Vec::new()),
                looked_for: RefCell::new(Vec::new()),
                settling: Cell::new(None),
                settles: Cell::new(None),
                unreachable: Cell::new(false),
            }
        }

        pub fn show(&self, id: &str, path: &str) {
            self.name(id, Some(path));
        }

        pub fn name(&self, id: &str, path: Option<&str>) {
            let mut desktop = self.desktop.borrow_mut();
            for m in desktop.iter_mut().filter(|m| m.id == id) {
                m.wallpaper = path.map(str::to_owned);
            }
        }

        /// While Windows changes `during` or looks for that file, `path` comes up on `id`, or it no
        /// longer names one.
        pub fn pick(&self, during: &str, id: &str, path: Option<&str>) {
            let pick = (during.to_owned(), id.to_owned(), path.map(str::to_owned));
            self.picks.borrow_mut().push(pick);
        }

        fn come_up(&self, during: &str) {
            self.picks.borrow_mut().retain(|(when, id, path)| {
                let now = when == during;
                if now {
                    self.name(id, path.as_deref());
                }
                !now
            });
        }

        fn has_pictures(desktop: &[DesktopMonitor]) -> bool {
            (desktop.iter()).any(|m| m.wallpaper.as_deref().is_some_and(|name| !name.is_empty()))
        }

        pub fn wp(&self, id: &str) -> Option<String> {
            self.desktop
                .borrow()
                .iter()
                .find(|m| m.id == id)
                .and_then(|m| m.wallpaper.clone())
        }

        pub fn fail(&self, id: &str, path: Option<&str>) {
            self.fail_rules
                .borrow_mut()
                .push((id.to_owned(), path.map(str::to_owned)));
        }
    }

    impl Backend for MockBackend {
        fn monitors(&self) -> Result<Vec<DesktopMonitor>, String> {
            if self.unreachable.get() {
                return Err("COM unavailable".into());
            }
            let desktop = || self.desktop.borrow().clone();
            named(|_| Ok(desktop()), || Self::has_pictures(&desktop()))
        }

        fn set_wallpaper(&self, monitor_id: &str, path: &str) -> Result<(), String> {
            self.writes
                .borrow_mut()
                .push((monitor_id.to_owned(), path.to_owned()));
            let solid = !Self::has_pictures(&self.desktop.borrow());
            self.come_up(monitor_id);
            if self
                .fail_rules
                .borrow()
                .iter()
                .any(|(id, p)| id == monitor_id && p.as_deref().is_none_or(|want| want == path))
            {
                return Err(format!("mock failure on {monitor_id}"));
            }
            // The first picture over the solid colour brings one to every other monitor.
            if solid {
                for m in self.desktop.borrow_mut().iter_mut() {
                    let own = m.wallpaper.take().filter(|name| !name.is_empty());
                    m.wallpaper = own.or_else(|| self.whole_desktop());
                }
            }
            let shown = if path.is_empty() { WINDOWS_OWN } else { path };
            self.show(monitor_id, shown);
            self.settling.set(self.settles.get());
            Ok(())
        }

        fn whole_desktop(&self) -> Option<String> {
            Some(self.whole.borrow().clone())
        }

        fn set_whole_desktop(&self, path: &str) -> Result<(), String> {
            path.clone_into(&mut self.whole.borrow_mut());
            for m in self.desktop.borrow_mut().iter_mut() {
                m.wallpaper = Some(path.into());
            }
            Ok(())
        }

        fn show_no_picture(&self) -> Result<(), String> {
            self.writes.borrow_mut().push(Default::default());
            for m in self.desktop.borrow_mut().iter_mut() {
                m.wallpaper = Some(String::new());
            }
            Ok(())
        }

        fn settling(&self) -> Option<Duration> {
            self.come_up(LAST_LOOK);
            self.settling.get()
        }

        fn settle(&self) {
            self.settling.set(None);
            self.come_up(SETTLE);
        }

        fn position(&self) -> Result<u32, String> {
            self.come_up(FIT);
            Ok(*self.position.borrow())
        }

        fn set_position(&self, position: u32) -> Result<(), String> {
            *self.position.borrow_mut() = position;
            self.positions_set.borrow_mut().push(position);
            Ok(())
        }

        fn can_show(&self, path: &str) -> bool {
            !self.is_lost(path) && !self.away.borrow().iter().any(|away| away == path)
        }

        fn is_lost(&self, path: &str) -> bool {
            self.come_up(path);
            self.looked_for.borrow_mut().push(path.to_owned());
            self.gone.borrow().iter().any(|gone| gone == path)
        }
    }

    pub fn desk(id: &str, r: Option<PixelRect>, wp: Option<&str>) -> DesktopMonitor {
        DesktopMonitor {
            id: id.into(),
            rect: r,
            wallpaper: wp.map(str::to_owned),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use effects_core::Settings;

    use super::mock::{FIT, LAST_LOOK, MockBackend, SETTLE, WINDOWS_OWN, desk};
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("mistle-win-wp-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn rect(x: i32, w: i32, h: i32) -> PixelRect {
        PixelRect::from_xywh(x, 0, w, h)
    }

    fn hm(h: u8, m: u8) -> TimeOfDay {
        TimeOfDay::from_hm(h, m).unwrap()
    }

    fn due(h: u8, m: u8, secs: u64) -> Option<NextChange> {
        Some(NextChange {
            at: hm(h, m),
            after: Duration::from_secs(secs),
        })
    }

    fn write_scheduled(dir: &Path, scene: &str, w: u32, h: u32, times: &[&str]) {
        let stem = format!("{scene}-{w}x{h}");
        let frames: Vec<String> = times
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let file = format!("{stem}-{i}.jpg");
                std::fs::write(dir.join(&file), b"jpeg").unwrap();
                format!(r#"{{"file":"{file}","from":"{t}"}}"#)
            })
            .collect();
        let json = format!(
            r#"{{"scene":"{scene}","width":{w},"height":{h},"frames":[{}]}}"#,
            frames.join(",")
        );
        std::fs::write(dir.join(format!("{stem}.json")), json).unwrap();
    }

    #[test]
    fn windows_path_cleaning_and_ownership_handle_case_slashes_and_verbatim_prefix() {
        assert_eq!(
            clean_win_path(r"\\?\C:\Program Files/Mistle//Wallpapers\"),
            r"C:\Program Files\Mistle\Wallpapers"
        );
        assert_eq!(clean_win_path(r"C:\"), r"C:\");
        assert_eq!(
            clean_win_path(r"\\server\share\dir\"),
            r"\\server\share\dir"
        );
        assert_eq!(
            norm_win_path(r"\\?\c:/App/Wallpapers/aurora-fjord-3840x2160-0.jpg"),
            norm_win_path(r"C:\App\Wallpapers\aurora-fjord-3840x2160-0.jpg")
        );

        let lib = r"C:\Program Files\Mistle\Wallpapers";
        assert!(is_our_wallpaper(
            r"c:\program files\mistle\wallpapers\aurora-fjord-3840x2160-1.jpg",
            lib
        ));
        assert!(is_our_wallpaper(
            r"\\?\C:/Program Files/Mistle/Wallpapers/aurora-fjord-3840x2160-1.jpg",
            r"C:\Program Files\Mistle\Wallpapers\"
        ));
        assert!(is_our_wallpaper(r"C:\frame.jpg", r"C:\"));
        for other in [
            r"C:\Program Files\Mistle\Wallpapers\nested\a.jpg",
            r"C:\Program Files\Mistle\Wallpapers2\a.jpg",
            "",
        ] {
            assert!(!is_our_wallpaper(other, lib), "{other}");
        }
    }

    #[test]
    fn verbatim_unc_paths_match_the_share_and_preserve_ownership_boundaries() {
        let folder = r"\\Server\Share\Wallpapers";
        let verbatim = r"\\?\uNc\Server\Share/Wallpapers\\";
        assert_eq!(clean_win_path(verbatim), folder);
        assert_eq!(
            norm_win_path(r"\\?\UNC\SERVER\Share\Wallpapers\Photo.JPG"),
            norm_win_path(r"\\server\share\wallpapers\photo.jpg\")
        );
        assert!(is_our_wallpaper(
            r"\\server\share\wallpapers\a.jpg",
            verbatim
        ));
        assert!(is_our_wallpaper(
            r"\\?\UNC\server\share\Wallpapers\a.jpg",
            folder
        ));
        assert!(!is_our_wallpaper(
            r"\\server\other\Wallpapers\a.jpg",
            verbatim
        ));
        assert!(!is_our_wallpaper(
            r"\\server\share\Wallpapers\sub\a.jpg",
            verbatim
        ));
    }

    #[test]
    fn only_another_version_of_the_same_package_counts_as_our_folder() {
        let package = |folder: &str| format!(r"C:\Program Files\WindowsApps\{folder}\Wallpapers");
        let lib = package("EfeKoca.Mistle_1.0.1.0_x64__a1b2c3");
        for (folder, ours) in [
            ("EfeKoca.Mistle_1.0.0.0_x64__a1b2c3", true),
            ("EfeKoca.Mistle_1.0.0.0_arm64__a1b2c3", true),
            ("EfeKoca.Mistle_1.0.0.0_x64__other", false),
            ("Someone.Mistle_1.0.0.0_x64__a1b2c3", false),
            ("EfeKoca.Mistle", false),
        ] {
            let picture = format!(r"{}\aurora-fjord-3840x2160-0.jpg", package(folder));
            assert_eq!(is_our_wallpaper(&picture, &lib), ours, "{folder}");
        }
        let nested = package(r"EfeKoca.Mistle_1.0.0.0_x64__a1b2c3\Assets");
        assert!(!is_our_wallpaper(&format!(r"{nested}\a.jpg"), &lib));
    }

    #[test]
    fn a_store_update_keeps_the_wallpaper_and_the_way_back() {
        let dir = TempDir::new("store-update");
        let version = |v: &str| {
            let package = format!("EfeKoca.Mistle_{v}_x64__a1b2c3");
            let folder = dir.0.join("WindowsApps").join(package).join("Wallpapers");
            std::fs::create_dir_all(&folder).unwrap();
            let times = ["06:30", "12:00", "17:30", "22:00"];
            write_scheduled(&folder, "aurora-fjord", 3840, 2160, &times);
            folder
        };
        let main_r = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("main", main_r)];
        let desktop = vec![desk("mon-main", Some(main_r), Some(r"C:\lake.jpg"))];
        let mut prev = Previous::default();

        let old = version("1.0.0.0");
        let mut mgr = Manager::new(Library::load(old.clone()), MockBackend::new(desktop, 3));
        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        std::fs::remove_dir_all(old).unwrap();

        let new = version("1.0.1.0");
        let mut mgr = Manager::new(Library::load(new.clone()), mgr.backend);
        assert_eq!(mgr.active_ownership(&targets), [true]);
        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        let shown = mgr.backend().wp("mon-main").unwrap();
        assert!(is_our_wallpaper(&shown, new.to_str().unwrap()));
        assert!(shown.contains("1.0.1.0"));

        mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(mgr.backend().wp("mon-main").unwrap(), r"C:\lake.jpg");
        assert!(prev.0.is_empty());
    }

    #[test]
    fn match_monitors_handles_exact_overlap_ties_clones_duplicates_and_single_fallback() {
        let primary = rect(0, 2560, 1440);
        let left = rect(-3440, 3440, 1440);
        let targets = [
            MonitorTarget::new("primary", primary),
            MonitorTarget::new("left", left),
            MonitorTarget::new("missing", rect(2560, 1920, 1080)),
        ];
        let desktop = [
            desk("old", None, Some(r"C:\old.jpg")),
            desk("wide", Some(left), Some(r"C:\wide.jpg")),
            desk("main", Some(primary), Some(r"C:\main.jpg")),
            // Clone-mode second output sharing `primary` must not steal another target.
            desk("clone", Some(primary), Some(r"C:\clone.jpg")),
        ];
        assert_eq!(
            match_monitors(&targets, &desktop),
            (vec![(0, 2), (1, 1)], false)
        );

        // Duplicate caller keys are excluded rather than aliased.
        let dup_targets = [
            MonitorTarget::new("same", primary),
            MonitorTarget::new("same", left),
        ];
        assert_eq!(match_monitors(&dup_targets, &desktop), (vec![], true));

        // Single-monitor fallback handles a DPI-scaled rect difference.
        let only = [MonitorTarget::new("only", rect(0, 3840, 2160))];
        assert_eq!(
            match_monitors(&only, &[desk("id", Some(rect(0, 1920, 1080)), None)]).0,
            [(0, 0)]
        );

        // Unambiguous largest overlap wins; equal-overlap ties stay unmatched.
        let shifted = [MonitorTarget::new("shifted", rect(10, 1920, 1080))];
        let overlap_desk = [
            desk("far", Some(rect(1900, 1920, 1080)), None),
            desk("near", Some(rect(0, 1920, 1080)), None),
        ];
        assert_eq!(match_monitors(&shifted, &overlap_desk).0, [(0, 1)]);

        let split = [MonitorTarget::new("split", rect(500, 1000, 1000))];
        let tie_desk = [
            desk("left", Some(rect(0, 1000, 1000)), None),
            desk("right", Some(rect(1000, 1000, 1000)), None),
        ];
        assert!(match_monitors(&split, &tie_desk).0.is_empty());
    }

    #[test]
    fn library_loads_scheduled_and_static_jpgs_and_picks_via_shared_rules() {
        let dir = TempDir::new("load");
        let times = ["06:30", "12:00", "17:30", "22:00"];
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &times);
        write_scheduled(&dir.0, "aurora-fjord", 5120, 2160, &times);
        std::fs::write(dir.0.join("pine-valley-3840x2400.jpg"), b"jpeg").unwrap();
        // Same-size static .jpg must not shadow the scheduled variant.
        std::fs::write(dir.0.join("aurora-fjord-3840x2160.jpg"), b"shadowed").unwrap();
        // Broken schedule with missing frame is skipped.
        std::fs::write(
            dir.0.join("lantern-bridge-3840x2160.json"),
            r#"{"frames":[{"file":"missing.jpg","from":"06:30"}]}"#,
        )
        .unwrap();

        let library = Library::load(dir.0.clone());
        assert_eq!(library.scenes(), &["pine-valley", "aurora-fjord"]);

        for (scene, w, h, at, want_file, want_next) in [
            (
                "aurora-fjord",
                1920,
                1080,
                hm(9, 0),
                "aurora-fjord-3840x2160-0.jpg",
                due(12, 0, 3 * 3600),
            ),
            (
                "aurora-fjord",
                3440,
                1440,
                hm(23, 0),
                "aurora-fjord-5120x2160-3.jpg",
                due(6, 30, 7 * 3600 + 30 * 60),
            ),
            (
                "pine-valley",
                2880,
                1800,
                hm(12, 0),
                "pine-valley-3840x2400.jpg",
                None,
            ),
        ] {
            let (path, next) = library.pick(scene, w, h, at).unwrap();
            assert_eq!(path.file_name().unwrap(), want_file);
            assert_eq!(next, want_next);
        }
    }

    #[test]
    fn manager_restores_position_after_restart_and_deferred_restore() {
        let dir = TempDir::new("lifecycle");
        let path = dir.0.join("settings.json");
        let save = |p: &Previous| {
            let mut settings = Settings::load(&path);
            settings.wallpaper_before.clone_from(p);
            settings.save(&path).map_err(|e| e.to_string())
        };
        let times = ["06:30", "12:00", "17:30", "22:00"];
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &times);
        write_scheduled(&dir.0, "aurora-fjord", 5120, 2160, &times);
        let (main_r, wide_r) = (rect(0, 1920, 1080), rect(1920, 3440, 1440));
        let targets = [
            MonitorTarget::new("main", main_r),
            MonitorTarget::new("wide", wide_r),
        ];
        let backend = MockBackend::new(
            vec![
                desk("mon-main", Some(main_r), Some(r"C:\lake.jpg")),
                desk("mon-wide", Some(wide_r), Some(r"C:\forest.jpg")),
            ],
            3, // DWPOS_FIT
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        let mut saves = 0usize;

        // 1. Enable at 09:00: dawn frames, Previous persisted before SetWallpaper, DWPOS_FILL set.
        let next = mgr
            .apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |p| {
                saves += 1;
                save(p)
            })
            .unwrap();
        assert_eq!(next, due(12, 0, 3 * 3600));
        assert_eq!(saves, 1);
        assert_eq!(prev.get("main"), Some(r"C:\lake.jpg"));
        assert_eq!(prev.get("wide"), Some(r"C:\forest.jpg"));
        assert_eq!(*mgr.backend().positions_set.borrow(), [DWPOS_FILL_VAL]);
        assert!(
            mgr.backend()
                .wp("mon-main")
                .unwrap()
                .ends_with("3840x2160-0.jpg")
        );
        assert!(
            mgr.backend()
                .wp("mon-wide")
                .unwrap()
                .ends_with("5120x2160-0.jpg")
        );

        // Restart with only the desktop and saved settings surviving the crash.
        let mut mgr = Manager::new(Library::load(dir.0.clone()), mgr.backend);
        let mut prev = Settings::try_load(&path).unwrap().wallpaper_before;
        assert_eq!(prev.1, Some(3));

        // 2. A missing reading at noon must not leave the wide display at dawn until 17:30.
        let wide = mgr.backend().desktop.borrow_mut()[1].wallpaper.take();
        let tick = mgr.advance_due("aurora-fjord", &targets, hm(12, 0), &prev);
        assert!(
            mgr.backend()
                .wp("mon-main")
                .unwrap()
                .ends_with("3840x2160-1.jpg")
        );
        assert!(tick.is_err(), "{tick:?}");
        mgr.backend().desktop.borrow_mut()[1].wallpaper = wide;
        // A failed monitor lookup omits the same connected screen entirely.
        let omitted = mgr.backend().desktop.borrow_mut().pop().unwrap();
        assert!(
            mgr.advance_due("aurora-fjord", &targets, hm(12, 0), &prev)
                .is_err()
        );
        mgr.backend().desktop.borrow_mut().push(omitted);
        let next = mgr
            .advance_due("aurora-fjord", &targets, hm(12, 1), &prev)
            .unwrap();
        assert_eq!(next, due(17, 30, 5 * 3600 + 29 * 60));
        assert!(
            mgr.backend()
                .wp("mon-main")
                .unwrap()
                .ends_with("3840x2160-1.jpg")
        );
        assert!(
            mgr.backend()
                .wp("mon-wide")
                .unwrap()
                .ends_with("5120x2160-1.jpg")
        );

        // 3. Ultrawide disconnects before quit -> restore main, defer wide in Previous.
        let wide_pic = mgr.backend().wp("mon-wide").unwrap();
        let main_pic = mgr.backend().wp("mon-main").unwrap();
        *mgr.backend().desktop.borrow_mut() = vec![desk("mon-main", Some(main_r), Some(&main_pic))];
        let out = mgr.restore(&targets[..1], &mut prev, save).unwrap();
        assert_eq!(*mgr.backend().position.borrow(), 3);
        assert_eq!(out.restored_keys, ["main"]);
        assert_eq!(out.deferred_keys, ["wide"]);
        assert_eq!(
            mgr.backend().wp("mon-main").as_deref(),
            Some(r"C:\lake.jpg")
        );
        assert_eq!(
            (prev.get("main"), prev.get("wide")),
            (None, Some(r"C:\forest.jpg"))
        );

        // 4. Ultrawide reconnects after another restart.
        let mut mgr = Manager::new(Library::load(dir.0.clone()), mgr.backend);
        let mut prev = Settings::try_load(&path).unwrap().wallpaper_before;
        *mgr.backend().desktop.borrow_mut() = vec![
            desk("mon-main", Some(main_r), Some(r"C:\lake.jpg")),
            desk("mon-wide", Some(wide_r), Some(&wide_pic)),
        ];
        let out = mgr.restore(&targets, &mut prev, save).unwrap();
        assert_eq!(out.restored_keys, ["wide"]);
        assert_eq!(
            Settings::try_load(&path).unwrap().wallpaper_before,
            Previous::default()
        );
        assert_eq!(
            mgr.backend().wp("mon-wide").as_deref(),
            Some(r"C:\forest.jpg")
        );
        assert_eq!(*mgr.backend().position.borrow(), 3);
    }

    #[test]
    fn legacy_settings_restore_the_picture_without_changing_position() {
        let dir = TempDir::new("legacy");
        write_scheduled(&dir.0, "aurora-fjord", 1920, 1080, &["06:30", "12:00"]);
        let path = dir.0.join("settings.json");
        std::fs::write(&path, r#"{"wallpaper_before":[["a","C:\\orig.jpg"]]}"#).unwrap();
        let settings = Settings::try_load(&path).unwrap();
        settings.save(&path).unwrap();
        let mut prev = Settings::try_load(&path).unwrap().wallpaper_before;
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let ours = path_to_win_string(&dir.0.join("old.jpg")).unwrap();
        let backend = MockBackend::new(vec![desk("a", Some(frame), Some(&ours))], 2);
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        mgr.apply(
            "aurora-fjord",
            &targets,
            hm(9, 0),
            &mut prev,
            |_| unreachable!(),
        )
        .unwrap();
        mgr.advance_due("aurora-fjord", &targets, hm(12, 0), &prev)
            .unwrap();
        mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(mgr.backend().wp("a").as_deref(), Some(r"C:\orig.jpg"));
        assert!(mgr.backend().positions_set.borrow().is_empty());
        assert_eq!(prev, Previous::default());
    }

    #[test]
    fn manager_rolls_back_wallpapers_previous_and_position_on_apply_failure() {
        let dir = TempDir::new("rollback");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "12:00"]);
        let (r1, r2) = (rect(0, 1920, 1080), rect(1920, 1920, 1080));
        let targets = [MonitorTarget::new("a", r1), MonitorTarget::new("b", r2)];
        let backend = MockBackend::new(
            vec![
                desk("id-a", Some(r1), Some(r"C:\a.jpg")),
                desk("id-b", Some(r2), Some(r"C:\b.jpg")),
            ],
            3, // DWPOS_FIT before Mistle ran
        );
        backend.fail("id-b", None);

        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let (mut prev, mut disk) = (Previous::default(), Previous::default());
        let err = mgr
            .apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |p| {
                disk = p.clone();
                Ok(())
            })
            .unwrap_err();
        assert!(err.contains("id-b"));
        assert_eq!(mgr.backend().wp("id-a").as_deref(), Some(r"C:\a.jpg"));
        assert_eq!(*mgr.backend().position.borrow(), 3);
        assert!(prev.0.is_empty() && disk.0.is_empty());

        // If rollback on monitor A also fails, keep A's backup and restore position later.
        mgr.backend().fail("id-a", Some(r"C:\a.jpg"));
        let err = mgr
            .apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |p| {
                disk = p.clone();
                Ok(())
            })
            .unwrap_err();
        assert!(err.contains("id-b"));
        assert_eq!((prev.get("a"), prev.get("b")), (Some(r"C:\a.jpg"), None));
        assert_eq!(disk, prev);
        assert_eq!(*mgr.backend().position.borrow(), DWPOS_FILL_VAL);

        mgr.backend().fail_rules.borrow_mut().clear();
        mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert!(prev.0.is_empty() && *mgr.backend().position.borrow() == 3);

        // Persist failure before touching any monitor leaves the desktop untouched.
        mgr.backend().writes.borrow_mut().clear();
        mgr.backend().positions_set.borrow_mut().clear();
        prev.remember("offline", r"C:\offline.jpg", false);
        prev.1 = Some(0);
        let before = prev.clone();
        let err = mgr
            .apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |p| {
                assert_eq!(p.1, Some(0));
                assert_eq!(p.get("a"), Some(r"C:\a.jpg"));
                assert_eq!(p.get("b"), Some(r"C:\b.jpg"));
                Err("disk full".into())
            })
            .unwrap_err();
        assert_eq!(err, "disk full");
        assert_eq!(prev, before);
        assert!(mgr.backend().writes.borrow().is_empty());
        assert!(mgr.backend().positions_set.borrow().is_empty());

        // Empty library returns a clear error without touching the desktop.
        let empty_dir = TempDir::new("empty");
        let mut empty_mgr = Manager::new(
            Library::load(empty_dir.0.clone()),
            MockBackend::new(
                vec![desk("id-a", Some(r1), Some(r"C:\a.jpg"))],
                DWPOS_FILL_VAL,
            ),
        );
        let err = empty_mgr
            .apply(
                "aurora-fjord",
                &[targets[0].clone()],
                hm(9, 0),
                &mut prev,
                |_| Ok(()),
            )
            .unwrap_err();
        assert!(err.contains("missing") && empty_mgr.backend().writes.borrow().is_empty());
    }

    #[test]
    fn apply_rejects_a_missing_scene_even_when_all_monitors_are_skipped() {
        let dir = TempDir::new("missing-scene");
        std::fs::write(dir.0.join("pine-valley-1920x1080.jpg"), b"jpeg").unwrap();
        let (a, b) = (rect(0, 1920, 1080), rect(1920, 1920, 1080));
        let targets = [MonitorTarget::new("a", a), MonitorTarget::new("b", b)];
        let backend = MockBackend::new(
            vec![
                desk("a", Some(a), None),
                desk("b", Some(b), Some(r"C:\custom.jpg")),
            ],
            3,
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        prev.remember("b", r"C:\original.jpg", false);
        let mut apply = |scene: &str, monitors: &[MonitorTarget]| {
            mgr.apply(scene, monitors, hm(9, 0), &mut prev, |_| unreachable!())
        };
        assert_eq!(apply("pine-valley", &targets), Ok(None));
        for monitors in [&targets[..], &[]] {
            assert_eq!(
                apply("aurora-fjord", monitors),
                Err("The selected scene is missing from this build.".into())
            );
        }
        assert!(mgr.backend().writes.borrow().is_empty());
        assert!(mgr.backend().positions_set.borrow().is_empty());
    }

    #[test]
    fn an_invalid_saved_fit_cannot_prevent_restoring_the_picture() {
        let dir = TempDir::new("invalid-fit");
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let backend = MockBackend::new(vec![desk("a", Some(frame), Some("original"))], 2);
        write_scheduled(&dir.0, "aurora-fjord", 1920, 1080, &["06:30", "12:00"]);
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        prev.1 = Some(u32::MAX);
        mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(mgr.backend().wp("a").as_deref(), Some("original"));
        assert_eq!(*mgr.backend().positions_set.borrow(), [DWPOS_FILL_VAL]);
        assert_eq!(prev, Previous::default());
    }

    #[test]
    fn a_missed_scheduled_picture_retries_without_changing_fit() {
        let dir = TempDir::new("retry-picture");
        let scene = "aurora-fjord";
        write_scheduled(&dir.0, scene, 1920, 1080, &["06:30", "12:00"]);
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let backend = MockBackend::new(vec![desk("a", Some(frame), Some("original"))], 2);
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        mgr.apply(scene, &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        mgr.backend().set_position(2).unwrap();
        mgr.backend().fail("a", None);
        assert!(mgr.advance_due(scene, &targets, hm(12, 0), &prev).is_err());
        assert_eq!(mgr.current_position(), Some(2));
        mgr.backend().fail_rules.borrow_mut().clear();
        mgr.advance_due(scene, &targets, hm(12, 1), &prev).unwrap();
        assert!(mgr.backend().wp("a").unwrap().ends_with("1920x1080-1.jpg"));
        assert_eq!(mgr.current_position(), Some(DWPOS_FILL_VAL));
    }

    #[test]
    fn a_picture_that_comes_up_during_a_change_is_never_lost() {
        let dir = TempDir::new("newer-pick");
        let scene = "aurora-fjord";
        write_scheduled(&dir.0, scene, 1920, 1080, &["06:30", "12:00"]);
        let (a, b) = (rect(0, 1920, 1080), rect(1920, 1920, 1080));
        let targets = [MonitorTarget::new("a", a), MonitorTarget::new("b", b)];
        let originals = [
            desk("a", Some(a), Some(r"C:\a.jpg")),
            desk("b", Some(b), Some(r"C:\b.jpg")),
        ];
        let start = || {
            let backend = MockBackend::new(originals.to_vec(), DWPOS_FILL_VAL);
            Manager::new(Library::load(dir.0.clone()), backend)
        };
        let ours = |mgr: &Manager<MockBackend>| mgr.active_ownership(&targets);
        let turn_on = |mgr: &mut Manager<MockBackend>, prev: &mut Previous, saves: bool| {
            let (now, auto) = (hm(9, 0), WallpaperTime::Auto);
            mgr.apply_with_commit(scene, &targets, now, auto, true, prev, |_, commit| {
                (saves || !commit).then_some(()).ok_or("disk full".into())
            })
        };

        // Turning on covers it, and turning off brings it back. The last copy of one stays up.
        for lost in [false, true] {
            let (mut mgr, mut prev) = (start(), Previous::default());
            let picked = r"C:\new.jpg";
            mgr.backend().pick("a", "b", Some(picked));
            mgr.backend()
                .gone
                .borrow_mut()
                .extend(lost.then(|| picked.to_owned()));
            turn_on(&mut mgr, &mut prev, true).unwrap();
            let record = (!lost).then_some(picked);
            assert_eq!((ours(&mgr), prev.get("b")), (vec![true, !lost], record));
            mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
            assert_eq!(mgr.backend().wp("b").as_deref(), Some(picked));
            assert_eq!(prev, Previous::default());
        }

        // Once ours is up, the user's choice stays through every later change. What Windows does
        // not name may be one too.
        for pick in [Some(r"C:\new.jpg"), None] {
            let on = || {
                let (mut mgr, mut prev) = (start(), Previous::default());
                turn_on(&mut mgr, &mut prev, true).unwrap();
                mgr.backend().pick("a", "b", pick);
                (mgr, prev)
            };
            let kept = |mgr: &Manager<MockBackend>| mgr.backend().wp("b").as_deref() == pick;
            let (mut mgr, prev) = on();
            let next = mgr.advance_due(scene, &targets, hm(12, 0), &prev);
            assert_eq!(next.is_err(), pick.is_none());
            assert!(kept(&mgr) && ours(&mgr) == [true, false]);
            let (mut mgr, mut prev) = on();
            let next = mgr.apply(scene, &targets, hm(12, 0), &mut prev, |_| Ok(()));
            assert_eq!(next.is_err(), pick.is_none());
            assert!(kept(&mgr) && prev.get("b") == Some(r"C:\b.jpg"));
            let (mut mgr, mut prev) = on();
            let out = mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
            assert_eq!(out.retry(), pick.is_none().then_some(RETRY));
            assert!(kept(&mgr) && [out.untouched_keys, out.unread_keys].concat() == ["b"]);
        }

        // It also stays when a change that failed is taken back.
        let (mut mgr, mut prev) = (start(), Previous::default());
        mgr.backend().pick("b", "a", Some(r"C:\new.jpg"));
        assert!(turn_on(&mut mgr, &mut prev, false).is_err());
        let shown = ["a", "b"].map(|id| mgr.backend().wp(id).unwrap());
        assert_eq!(shown, [r"C:\new.jpg", r"C:\b.jpg"]);
        assert_eq!(prev, Previous::default());
    }

    const SCENE: &str = "aurora-fjord";

    /// Two monitors side by side, "a" and "b", and the record of what they showed.
    struct Pair {
        mgr: Manager<MockBackend>,
        prev: Previous,
        targets: Vec<MonitorTarget>,
        _dir: TempDir,
    }

    impl Pair {
        fn new(name: &str, shown: [&str; 2]) -> Self {
            let dir = TempDir::new(name);
            write_scheduled(&dir.0, SCENE, 1920, 1080, &["06:30", "12:00"]);
            let frames = [rect(0, 1920, 1080), rect(1920, 1920, 1080)];
            let desktop = vec![
                desk("a", Some(frames[0]), Some(shown[0])),
                desk("b", Some(frames[1]), Some(shown[1])),
            ];
            Self {
                mgr: Manager::new(
                    Library::load(dir.0.clone()),
                    MockBackend::new(desktop, DWPOS_FILL_VAL),
                ),
                prev: Previous::default(),
                targets: vec![
                    MonitorTarget::new("a", frames[0]),
                    MonitorTarget::new("b", frames[1]),
                ],
                _dir: dir,
            }
        }

        fn unplug(&mut self, id: &str) -> (DesktopMonitor, MonitorTarget) {
            let desktop = &mut self.mgr.backend.desktop.borrow_mut();
            let monitor = desktop.iter().position(|m| m.id == id).unwrap();
            let target = self.targets.iter().position(|t| t.key == id).unwrap();
            (desktop.remove(monitor), self.targets.remove(target))
        }

        fn plug_in(&mut self, unplugged: (DesktopMonitor, MonitorTarget), shows: Option<&str>) {
            let (mut monitor, target) = unplugged;
            monitor.wallpaper = shows.map(str::to_owned);
            self.windows().desktop.borrow_mut().push(monitor);
            self.targets.push(target);
        }

        /// Windows hands the picture of the only monitor on to the one that comes for it, and to
        /// every other from then on.
        fn exchange(
            &mut self,
            comes: (DesktopMonitor, MonitorTarget),
        ) -> (DesktopMonitor, MonitorTarget) {
            let only = self.targets[0].key.clone();
            let gone = self.unplug(&only);
            let shown = gone.0.wallpaper.clone().unwrap();
            self.windows().whole.replace(shown.clone());
            self.plug_in(comes, Some(&shown));
            gone
        }

        fn apply(&mut self, turning_on: bool, saves: bool) -> Result<(), String> {
            let (now, auto) = (hm(9, 0), WallpaperTime::Auto);
            let save = |_: &Previous, commit| (saves || !commit).then_some(()).ok_or("full".into());
            let (targets, prev) = (&self.targets, &mut self.prev);
            let mgr = &mut self.mgr;
            mgr.apply_with_commit(SCENE, targets, now, auto, turning_on, prev, save)?;
            Ok(())
        }

        fn turn_on(&mut self) {
            self.apply(true, true).unwrap();
            assert_eq!(self.ours(), [true, true]);
        }

        fn turn_off(&mut self) -> RestoreOutcome {
            let done = |_: &Previous| Ok(());
            self.mgr
                .restore(&self.targets, &mut self.prev, done)
                .unwrap()
        }

        fn windows(&self) -> &MockBackend {
            self.mgr.backend()
        }

        fn shown(&self) -> [Option<String>; 2] {
            ["a", "b"].map(|id| self.windows().wp(id))
        }

        fn shows(&self, a: &str, b: &str) -> bool {
            self.shown() == [a, b].map(|picture| Some(picture.to_owned()))
        }

        fn ours(&self) -> [bool; 2] {
            self.mgr.active_ownership(&self.targets).try_into().unwrap()
        }
    }

    #[test]
    fn a_solid_colour_comes_back_on_the_whole_desktop() {
        let mut two = Pair::new("solid", ["", ""]);
        two.turn_on();
        assert_eq!(two.prev.keys(), ["a", "b", COLOUR]);
        assert_eq!(two.turn_off().restored_keys, ["a", "b", COLOUR]);
        assert!(two.shows("", ""));
        assert_eq!(two.prev, Previous::default());

        // Also after the next launch, which finds the colour that quitting brought back.
        for key in ["a", COLOUR] {
            two.prev.push(key, "");
        }
        two.apply(false, true).unwrap();
        assert_eq!(two.ours(), [true, true]);
        two.turn_off();
        assert!(two.shows("", ""));
        assert_eq!(two.prev, Previous::default());

        // Without the mark, a monitor that has no record shows a picture of its own.
        two.turn_on();
        two.prev.take(COLOUR);
        two.prev.take("b");
        two.windows().show("b", r"C:\mine.jpg");
        two.turn_off();
        assert!(two.shows(WINDOWS_OWN, r"C:\mine.jpg"));
        two.windows().show("a", "");
        two.windows().show("b", "");

        // A picture chosen by hand stays, and Windows fills the place beside it.
        two.turn_on();
        two.windows().show("b", r"C:\mine.jpg");
        two.turn_off();
        assert!(two.shows(WINDOWS_OWN, r"C:\mine.jpg"));

        // So does one that comes up at the last moment.
        let mut two = Pair::new("solid-late-pick", ["", ""]);
        two.turn_on();
        two.windows().pick(LAST_LOOK, "a", Some(r"C:\new.jpg"));
        assert_eq!(two.turn_off().untouched_keys, ["a"]);
        assert!(two.shows(r"C:\new.jpg", WINDOWS_OWN));
        assert_eq!(two.prev.keys(), ["a"]);
    }

    #[test]
    fn a_monitor_that_was_unplugged_does_not_make_the_desktop_plain() {
        let mut two = Pair::new("unplugged", [r"C:\mine.jpg", ""]);
        two.targets.pop();
        two.windows().desktop.borrow_mut()[1].rect = None;
        two.apply(true, true).unwrap();
        assert_eq!(two.prev.keys(), ["a"]);
        two.turn_off();
        assert_eq!(two.windows().wp("a").as_deref(), Some(r"C:\mine.jpg"));
    }

    #[test]
    fn nobody_waits_for_the_file_of_a_picture_that_stays() {
        let mut two = Pair::new("picked", ["", ""]);
        two.turn_on();
        two.windows().show("b", r"\\nas\photos\new.jpg");
        two.windows().looked_for.borrow_mut().clear();
        two.apply(false, true).unwrap();
        assert_eq!(two.ours(), [true, false]);
        assert!(two.windows().looked_for.borrow().is_empty());
    }

    #[test]
    fn a_solid_colour_chosen_over_ours_stays_on_every_monitor() {
        let mut two = Pair::new("solid-by-hand", [r"C:\a.jpg", r"C:\b.jpg"]);
        let (a, b) = (two.targets[0].clone(), two.targets[1].clone());
        // The second monitor joins after the colour was chosen, so it has no record.
        two.targets[1].key = "away".into();
        two.turn_on();
        two.targets = vec![a, b];
        two.windows().show("a", "");
        two.windows().show("b", "");
        two.apply(false, true).unwrap();
        assert!(two.shows("", ""));
    }

    #[test]
    fn a_change_that_failed_leaves_the_solid_colour() {
        for fails_at in ["save", "a", "b"] {
            let mut two = Pair::new("solid-failure", ["", ""]);
            two.windows().fail(fails_at, None);
            assert!(two.apply(true, fails_at != "save").is_err());
            assert!(two.shows("", ""), "{fails_at}: {:?}", two.shown());
            assert_eq!((&two.prev, two.mgr.retry), (&Previous::default(), None));
        }

        // A picture chosen meanwhile stays, and the records with it.
        let mut two = Pair::new("solid-failure-pick", ["", ""]);
        two.windows().pick(SETTLE, "a", Some(r"C:\mine.jpg"));
        assert!(two.apply(true, false).is_err());
        assert_eq!(two.mgr.retry, Some(RETRY));
        assert_eq!(two.prev.keys(), ["a", "b", COLOUR]);
        two.turn_off();
        assert!(two.shows(r"C:\mine.jpg", WINDOWS_OWN));

        // So does one that was there before ours went up.
        let mut two = Pair::new("solid-pick", ["", ""]);
        two.windows().pick(FIT, "a", Some(r"C:\mine.jpg"));
        assert_eq!(two.apply(true, true), Err(CHANGED.into()));
        assert_eq!(two.windows().wp("a").as_deref(), Some(r"C:\mine.jpg"));
        assert_eq!(two.prev, Previous::default());
    }

    #[test]
    fn winter_waits_until_a_solid_desktop_is_read_on_every_monitor() {
        let mut two = Pair::new("solid-unread", ["", ""]);
        two.windows().desktop.borrow_mut()[1].wallpaper = None;
        for turning_on in [true, false] {
            assert_eq!(two.apply(turning_on, true), Err(CHANGED.into()));
        }
        assert!(two.windows().writes.borrow().is_empty() && two.prev.0.is_empty());
        two.windows().show("b", "");
        two.turn_on();
        two.turn_off();
        assert!(two.shows("", ""));
    }

    #[test]
    fn a_solid_colour_comes_back_only_once_every_monitor_is_read() {
        let hide: [fn(&mut DesktopMonitor); 2] = [|m| m.wallpaper = None, |m| m.rect = None];
        for hide in hide {
            let mut two = Pair::new("solid-restore-unread", ["", ""]);
            two.turn_on();
            let before = two.windows().desktop.borrow()[1].clone();
            hide(&mut two.windows().desktop.borrow_mut()[1]);
            let hidden = two.windows().desktop.borrow().clone();
            let out = two.turn_off();
            assert_eq!((out.retry(), out.unread_keys.len()), (Some(RETRY), 3));
            assert_eq!(*two.windows().desktop.borrow(), hidden);
            assert_eq!(two.prev.keys(), ["a", "b", COLOUR]);
            two.windows().desktop.borrow_mut()[1] = before;
            assert_eq!(two.turn_off().retry(), None);
            assert!(two.shows("", ""));
        }
    }

    #[test]
    fn a_solid_colour_waits_for_the_picture_before_it() {
        let mut two = Pair::new("solid-settling", ["", ""]);
        two.turn_on();
        let rest = Duration::from_millis(400);
        two.windows().settling.set(Some(rest));
        let out = two.turn_off();
        assert_eq!((out.retry(), two.ours()), (Some(rest), [true, true]));

        // Turned on again before that, winter just stays.
        two.turn_on();
        assert_eq!(two.prev.keys(), ["a", "b", COLOUR]);
        two.windows().settling.set(None);
        assert_eq!(two.turn_off().retry(), None);
        assert!(two.shows("", ""));
    }

    #[test]
    fn a_monitor_that_joins_over_a_solid_colour_turns_solid_too() {
        // Windows shows an old picture on it, because ours turned pictures on.
        let mut two = Pair::new("solid-joined", ["", ""]);
        let joined = two.windows().desktop.borrow_mut().pop().unwrap();
        two.targets[1].key = "away".into();
        assert!(two.apply(true, true).is_err(), "a monitor nobody named");
        two.targets[1].key = "b".into();
        let alone = [two.targets[0].clone()];
        let done = |_: &Previous| Ok(());
        (two.mgr.apply(SCENE, &alone, hm(9, 0), &mut two.prev, done)).unwrap();
        two.windows().desktop.borrow_mut().push(joined);
        two.windows().show("b", r"C:\old.jpg");
        two.apply(false, true).unwrap();
        assert_eq!((two.ours(), two.prev.get("b")), ([true, true], Some("")));
        two.turn_off();
        assert!(two.shows("", ""));

        // An older version recorded that picture. Once it is back, the colour no longer takes it.
        two.turn_on();
        two.prev.take("b");
        two.prev.push("b", r"C:\old.jpg");
        two.turn_off();
        assert!(two.shows(WINDOWS_OWN, r"C:\old.jpg"));

        // Beside a picture that was chosen over ours, it goes back to its own.
        let mut two = Pair::new("solid-beside-theirs", ["", ""]);
        let joined = two.windows().desktop.borrow_mut().pop().unwrap();
        (two.mgr.apply(SCENE, &alone, hm(9, 0), &mut two.prev, done)).unwrap();
        two.windows().show("a", r"C:\mine.jpg");
        two.windows().desktop.borrow_mut().push(joined);
        two.windows().show("b", r"C:\old.jpg");
        two.apply(false, true).unwrap();
        assert_eq!(two.ours(), [false, true]);
        two.turn_off();
        assert!(two.shows(r"C:\mine.jpg", r"C:\old.jpg"));
    }

    #[test]
    fn a_solid_colour_outlives_a_change_of_every_monitor() {
        // A closed laptop leaves its dock: the only monitor goes, and the panel comes for it.
        let mut two = Pair::new("solid-undocked", ["", ""]);
        let panel = two.unplug("b");
        two.apply(true, true).unwrap();
        let docked = two.unplug("a");
        two.plug_in(panel, Some(WINDOWS_OWN));
        two.apply(false, true).unwrap();
        assert_eq!(two.mgr.active_ownership(&two.targets), [true]);
        two.turn_off();
        assert_eq!(two.windows().wp("b").as_deref(), Some(""));

        // With the colour back, a picture on the panel was chosen there.
        two.windows().show("b", r"C:\mine.jpg");
        two.apply(false, true).unwrap();
        assert_eq!(two.mgr.active_ownership(&two.targets), [true]);
        two.turn_off();
        assert_eq!(two.windows().wp("b").as_deref(), Some(r"C:\mine.jpg"));

        // On a solid desktop the first monitor returns in the colour, and its record is used up.
        two.windows().show("b", "");
        two.plug_in(docked, Some(""));
        two.turn_off();
        assert_eq!(two.prev, Previous::default());
    }

    #[test]
    fn a_monitor_that_replaces_the_only_one_gets_what_ours_covered_last() {
        for own in [r"C:\mine.jpg", ""] {
            let mut two = Pair::new("replaced", [r"C:\old.jpg", ""]);
            let screen = two.unplug("b");
            two.apply(true, true).unwrap();
            // Picked over ours, which then covers it as well.
            two.windows().show("a", own);
            assert_eq!(two.turn_off().untouched_keys, ["a"]);
            two.apply(true, true).unwrap();
            two.exchange(screen);
            two.apply(false, true).unwrap();
            assert_eq!(two.mgr.active_ownership(&two.targets), [true]);
            assert_eq!(two.prev.get("b"), Some(own));
            two.turn_off();
            assert_eq!(two.windows().wp("b").as_deref(), Some(own));
        }

        // Beside another monitor only the record is missing.
        let mut two = Pair::new("handed-on", [r"C:\mine.jpg", r"C:\old.jpg"]);
        let joins = two.unplug("b");
        two.apply(true, true).unwrap();
        let ours = two.windows().wp("a");
        two.plug_in(joins, ours.as_deref());
        two.apply(false, true).unwrap();
        assert_eq!(two.ours(), [true, true]);
        two.turn_off();
        assert!(two.shows(r"C:\mine.jpg", r"C:\mine.jpg"));
    }

    #[test]
    fn no_monitor_to_come_gets_ours_once_winter_is_off() {
        // A closed laptop goes to its dock and leaves it again.
        let own = r"C:\mine.jpg";
        let mut two = Pair::new("docked", [own, own]);
        let screen = two.unplug("b");
        two.apply(true, true).unwrap();
        let laptop = two.exchange(screen);
        two.apply(false, true).unwrap();
        let screen = two.exchange(laptop);
        two.apply(false, true).unwrap();
        two.turn_off();
        assert_eq!(two.windows().whole.take(), own);
        two.plug_in(screen, Some(own));
        two.turn_off();
        assert!(two.shows(own, own));
        assert_eq!(two.prev, Previous::default());

        // Every monitor keeps its own, also one that was picked over ours.
        let start = |name| {
            let mut two = Pair::new(name, [r"C:\a.jpg", r"C:\b.jpg"]);
            two.turn_on();
            let ours = two.windows().wp("a").unwrap();
            two.windows().whole.replace(ours.clone());
            // Windows goes on listing one that left.
            two.windows()
                .desktop
                .borrow_mut()
                .push(desk("c", None, Some("")));
            (two, ours)
        };
        let (mut two, _) = start("docked-two");
        two.turn_off();
        assert!(two.shows(r"C:\a.jpg", r"C:\b.jpg"));
        assert_eq!(two.windows().whole.take(), r"C:\a.jpg");
        assert_eq!(two.prev, Previous::default());
        let (mut two, _) = start("docked-picked");
        two.windows().show("b", r"C:\picked.jpg");
        two.turn_off();
        assert!(two.shows(r"C:\a.jpg", r"C:\picked.jpg"));
        assert_eq!(two.windows().whole.take(), r"C:\a.jpg");

        // Without all of them at hand it changes nothing else.
        let (mut two, ours) = start("docked-lost");
        two.windows().gone.borrow_mut().push(r"C:\a.jpg".into());
        assert_eq!(two.turn_off().missing_originals, ["a"]);
        assert!(two.shows(&ours, r"C:\b.jpg"));
        assert_eq!(two.windows().whole.take(), ours);
        let (mut two, ours) = start("docked-unread");
        two.windows().name("b", None);
        assert_eq!(two.turn_off().unread_keys, ["b"]);
        assert_eq!(two.windows().whole.take(), ours);
        let (mut two, ours) = start("docked-late");
        two.windows().pick(r"C:\b.jpg", "b", Some(r"C:\late.jpg"));
        assert_eq!(two.turn_off().untouched_keys, ["b"]);
        assert!(two.shows(r"C:\a.jpg", r"C:\late.jpg"));
        assert_eq!(two.windows().whole.take(), ours);
    }

    #[test]
    fn a_joined_monitor_waits_while_the_colour_under_ours_is_in_doubt() {
        let start = |name| {
            let mut two = Pair::new(name, ["", ""]);
            let joins = two.unplug("b");
            two.apply(true, true).unwrap();
            (two, joins)
        };
        // Someone picked a picture on the first monitor, but Windows does not name it now.
        let (mut two, joins) = start("solid-doubt");
        two.plug_in(joins, Some(r"C:\old.jpg"));
        two.windows().name("a", None);
        two.apply(false, true).unwrap();
        assert_eq!(two.windows().wp("b").as_deref(), Some(r"C:\old.jpg"));
        assert_eq!(two.mgr.retry, Some(RETRY));
        assert!(!two.mgr.colour_is_over(&two.targets, &two.prev));
        two.windows().show("a", r"C:\mine.jpg");
        assert!(two.mgr.colour_is_over(&two.targets, &two.prev));
        two.apply(false, true).unwrap();
        assert_eq!(two.ours(), [false, true]);
        assert!(!two.mgr.colour_is_over(&two.targets, &two.prev));
        two.turn_off();
        assert!(two.shows(r"C:\mine.jpg", r"C:\old.jpg"));

        // The joined monitor itself is named only once winter is off again.
        let (mut two, joins) = start("solid-late-name");
        two.plug_in(joins, None);
        two.apply(false, true).unwrap();
        assert_eq!(two.turn_off().retry(), Some(RETRY));
        two.windows().show("b", WINDOWS_OWN);
        two.turn_off();
        assert!(two.shows("", ""));

        // Nor is anything taken down before the list of monitors is up to date.
        let (mut two, joins) = start("solid-old-list");
        two.plug_in(joins, None);
        two.targets.pop();
        let before = two.windows().desktop.borrow().clone();
        assert_eq!(two.turn_off().retry(), Some(RETRY));
        assert_eq!(*two.windows().desktop.borrow(), before);
    }

    #[test]
    fn a_record_is_used_up_once_and_only_when_its_picture_is_back() {
        // The first reading had the original there, but another desktop shows ours again.
        let mut two = Pair::new("record-kept", [r"C:\a.jpg", r"C:\b.jpg"]);
        two.turn_on();
        let ours = two.windows().wp("b");
        two.windows().show("b", r"C:\b.jpg");
        two.windows().pick("a", "b", ours.as_deref());
        two.windows().fail("b", Some(r"C:\b.jpg"));
        let out = two.turn_off();
        assert_eq!((out.failed_keys.len(), out.retry()), (1, Some(RETRY)));
        assert_eq!(two.prev.keys(), ["b"]);
        two.windows().fail_rules.borrow_mut().clear();
        two.turn_off();
        assert!(two.shows(r"C:\a.jpg", r"C:\b.jpg"));

        // A try after a failed save finds the colour there and leaves the older record alone.
        two.turn_on();
        two.windows().show("a", "");
        two.windows().show("b", "");
        two.turn_off();
        assert_eq!(two.prev.keys(), ["a", "b"]);
        two.turn_on();
        let full = |_: &Previous| Err("full".into());
        assert!(two.mgr.restore(&two.targets, &mut two.prev, full).is_err());
        assert!(two.shows("", "") && two.prev.0.len() == 5);
        two.turn_off();
        assert_eq!(two.prev.get("a"), Some(r"C:\a.jpg"));
        assert_eq!(two.prev.get("b"), Some(r"C:\b.jpg"));
    }

    #[test]
    fn a_connected_monitor_that_windows_misses_is_tried_again() {
        let mut two = Pair::new("missed", [r"C:\a.jpg", r"C:\b.jpg"]);
        two.turn_on();
        let frame = two.windows().desktop.borrow_mut()[1].rect.take();
        let out = two.turn_off();
        assert_eq!(
            (out.retry(), &out.unread_keys[..]),
            (Some(RETRY), &["b".into()][..])
        );
        two.windows().desktop.borrow_mut()[1].rect = frame;
        assert_eq!(two.turn_off().retry(), None);
        assert!(two.shows(r"C:\a.jpg", r"C:\b.jpg"));
    }

    #[test]
    fn an_empty_name_is_the_solid_colour_only_without_any_picture() {
        let frame = Some(rect(0, 1920, 1080));
        let shown = [
            desk("a", frame, Some("")),
            desk("b", frame, Some(r"C:\b.jpg")),
        ];
        for (pictures, first) in [(false, Some("")), (true, None)] {
            let desktop = named(|_| Ok(shown.to_vec()), || pictures).unwrap();
            assert_eq!(desktop[0].wallpaper.as_deref(), first);
            assert_eq!(desktop[1], shown[1]);
        }
        // A monitor that is not connected has no name either.
        let connected = [desk("away", None, Some("")), shown[1].clone()];
        let desktop = named(|_| Ok(connected.to_vec()), || unreachable!());
        assert_eq!(desktop.unwrap(), connected);
    }

    #[test]
    fn a_picture_whose_file_is_gone_is_named_over_another_connection() {
        let frame = Some(rect(0, 1920, 1080));
        let (nothing, picture) = (desk("a", frame, Some("")), desk("a", frame, Some("gone")));
        // Another app may take the turn that would have told the name.
        for (knows, looks) in [(1, 2), (2, 3), (9, 1 + LOOKS_ANEW)] {
            let connections = Cell::new(0);
            let asked = Cell::new(0);
            let desktop = named(
                |anew| {
                    connections.set(connections.get() + usize::from(anew));
                    asked.set(asked.get() + 1);
                    let named = connections.get() >= knows;
                    Ok(vec![if named { &picture } else { &nothing }.clone()])
                },
                || true,
            );
            let name = desktop.unwrap().remove(0).wallpaper;
            assert_eq!((name.is_some(), asked.get()), (knows < 9, looks));
        }
    }

    #[test]
    fn only_a_file_that_stays_can_be_put_up_again() {
        let dir = TempDir::new("can-show");
        let themes = dir.0.join("Themes");
        let backup = dir.0.join("Backup").join("Themes");
        for folder in [&themes, &backup] {
            std::fs::create_dir_all(folder.join("CachedFiles")).unwrap();
            for file in ["TranscodedWallpaper", "Transcoded_000", "mine.jpg"] {
                std::fs::write(folder.join(file), "jpeg").unwrap();
            }
            std::fs::write(folder.join("CachedFiles").join("a.jpg"), "jpeg").unwrap();
        }
        std::fs::write(themes.join("empty.jpg"), "").unwrap();
        let shows = |file: PathBuf| can_show(file.to_str().unwrap(), Some(&themes));
        // Windows writes over these with every picture.
        for file in ["TranscodedWallpaper", "Transcoded_000", "CachedFiles/a.jpg"] {
            assert!(!shows(themes.join(file)), "{file}");
            assert!(shows(backup.join(file)), "{file}");
        }
        assert!(shows(themes.join("mine.jpg")));
        assert!(!shows(themes.join("empty.jpg")) && !shows(themes.join("gone.jpg")));
        assert!(
            can_show("", None) && can_show(dir.0.join("Themes/mine.jpg").to_str().unwrap(), None)
        );
    }

    #[test]
    fn a_picture_is_lost_only_where_its_drive_is_there_without_it() {
        let dir = TempDir::new("is-lost");
        let mine = dir.0.join("mine.jpg");
        let lost = |file: &Path| is_lost(file.to_str().unwrap(), None);
        assert!(lost(&mine) && !lost(Path::new(r"Q:\mine.jpg")));
        std::fs::write(&mine, "jpeg").unwrap();
        assert!(!lost(&mine));
    }

    #[test]
    fn turning_on_tries_a_monitor_without_a_picture_again() {
        let dir = TempDir::new("unread-monitor");
        let scene = "aurora-fjord";
        write_scheduled(&dir.0, scene, 1920, 1080, &["06:30", "12:00"]);
        let (a, b) = (rect(0, 1920, 1080), rect(1920, 1920, 1080));
        let targets = [MonitorTarget::new("a", a), MonitorTarget::new("b", b)];
        for second in [vec![desk("b", Some(b), None)], vec![]] {
            let mut desktop = vec![desk("a", Some(a), Some(r"C:\a.jpg"))];
            desktop.extend(second);
            let backend = MockBackend::new(desktop, DWPOS_FILL_VAL);
            let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
            let mut prev = Previous::default();
            let mut apply = |mgr: &mut Manager<MockBackend>, turning_on| {
                let (now, night) = (hm(9, 0), WallpaperTime::Night);
                let done = |_: &Previous| Ok(());
                mgr.apply_for_mode(scene, &targets, now, night, turning_on, &mut prev, done)
            };
            assert_eq!(apply(&mut mgr, true), Ok(None));
            assert_eq!(mgr.retry, Some(RETRY));

            // Windows goes on showing a picture whose file is gone. Under ours it would be lost.
            let gone = r"C:\gone.jpg";
            mgr.backend().gone.borrow_mut().push(gone.to_owned());
            for (found, ours) in [(gone, false), (r"C:\b.jpg", true)] {
                mgr.backend().desktop.borrow_mut().truncate(1);
                let found = desk("b", Some(b), Some(found));
                mgr.backend().desktop.borrow_mut().push(found);
                apply(&mut mgr, false).unwrap();
                assert_eq!(mgr.retry, None);
                assert_eq!(mgr.active_ownership(&targets), [true, ours]);
            }
            assert_eq!(prev.get("b"), Some(r"C:\b.jpg"));
        }
    }

    #[test]
    fn an_unreadable_monitor_cannot_confirm_enable_or_disarm_the_schedule() {
        let dir = TempDir::new("unreadable");
        write_scheduled(&dir.0, "aurora-fjord", 1920, 1080, &["06:30", "12:00"]);
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let backend = MockBackend::new(vec![desk("a", Some(frame), None)], 2);
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        let scene = "aurora-fjord";
        let now = hm(9, 0);
        let enable = mgr.apply_for_mode(
            scene,
            &targets,
            now,
            WallpaperTime::Auto,
            true,
            &mut prev,
            |_| Ok(()),
        );
        let tick = mgr.advance_due(scene, &targets, now, &prev);
        assert!(enable.is_err() && tick.is_err(), "{enable:?}, {tick:?}");
        assert_eq!(prev, Previous::default());
        assert!(mgr.backend().writes.borrow().is_empty());
        assert!(mgr.backend().positions_set.borrow().is_empty());

        mgr.backend().desktop.borrow_mut()[0].wallpaper = Some(r"C:\manual.jpg".into());
        assert_eq!(mgr.advance_due(scene, &targets, now, &prev), Ok(None));
        assert!(mgr.backend().writes.borrow().is_empty());

        mgr.backend().desktop.borrow_mut().clear();
        assert!(mgr.advance_due(scene, &targets, now, &prev).is_err());
    }

    #[test]
    fn manager_protects_manual_overrides_unreadable_monitors_and_missing_originals() {
        let dir = TempDir::new("manual");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "12:00"]);
        let rects = [0, 1920, 3840, 5760].map(|x| rect(x, 1920, 1080));
        let targets = [
            MonitorTarget::new("plain", rects[0]),
            MonitorTarget::new("manual", rects[1]),
            MonitorTarget::new("unreadable", rects[2]),
            MonitorTarget::new("deleted", rects[3]),
        ];
        let backend = MockBackend::new(
            vec![
                desk("id-plain", Some(rects[0]), Some(r"C:\plain.jpg")),
                desk("id-manual", Some(rects[1]), Some(r"C:\orig-manual.jpg")),
                desk("id-unreadable", Some(rects[2]), None),
                desk("id-deleted", Some(rects[3]), Some(r"C:\deleted.jpg")),
            ],
            DWPOS_FILL_VAL,
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();

        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        assert_eq!(prev.get("plain"), Some(r"C:\plain.jpg"));
        assert_eq!(prev.get("manual"), Some(r"C:\orig-manual.jpg"));
        assert_eq!(prev.get("unreadable"), None);
        assert_eq!(prev.get("deleted"), Some(r"C:\deleted.jpg"));

        // User switches "manual" to their own photo; both scheduled tick and explicit apply skip it.
        mgr.backend().desktop.borrow_mut()[1].wallpaper = Some(r"C:\custom.jpg".into());
        let next = mgr
            .advance_due("aurora-fjord", &targets, hm(12, 0), &prev)
            .unwrap();
        assert_eq!(next, due(6, 30, 18 * 3600 + 30 * 60));
        assert!(
            mgr.backend()
                .wp("id-plain")
                .unwrap()
                .ends_with("3840x2160-1.jpg")
        );
        assert_eq!(
            mgr.backend().wp("id-manual").as_deref(),
            Some(r"C:\custom.jpg")
        );

        mgr.apply("aurora-fjord", &targets, hm(12, 0), &mut prev, |_| Ok(()))
            .unwrap();
        assert_eq!(
            mgr.backend().wp("id-manual").as_deref(),
            Some(r"C:\custom.jpg")
        );
        assert_eq!(prev.get("manual"), Some(r"C:\orig-manual.jpg"));

        // Unreadable and disconnected monitors stay deferred; missing originals stay recorded.
        let deleted = r"C:\deleted.jpg".to_owned();
        mgr.backend().gone.borrow_mut().push(deleted);
        prev.remember("unreadable", r"C:\unread.jpg", false);
        prev.remember("gone", r"C:\gone.jpg", false);
        let out = mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(out.restored_keys, ["plain"]);
        assert_eq!(out.untouched_keys, ["manual"]);
        assert_eq!(out.missing_originals, ["deleted"]);
        assert_eq!(
            (out.unread_keys, out.deferred_keys),
            (vec!["unreadable".into()], vec!["gone".into()])
        );
        assert_eq!(
            mgr.backend().wp("id-plain").as_deref(),
            Some(r"C:\plain.jpg")
        );
        assert_eq!(
            mgr.backend().wp("id-manual").as_deref(),
            Some(r"C:\custom.jpg")
        );
        assert_eq!(
            (prev.get("plain"), prev.get("manual")),
            (None, Some(r"C:\orig-manual.jpg"))
        );
    }

    #[test]
    fn turning_on_again_replaces_a_picture_chosen_by_hand_and_brings_it_back() {
        let dir = TempDir::new("turn-on-again");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "12:00"]);
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let backend = MockBackend::new(vec![desk("a", Some(frame), Some(r"C:\old.jpg"))], 3);
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        let turn_on = |mgr: &mut Manager<MockBackend>, prev: &mut Previous| {
            let auto = WallpaperTime::Auto;
            mgr.apply_for_mode("aurora-fjord", &targets, hm(9, 0), auto, true, prev, |_| {
                Ok(())
            })
        };
        turn_on(&mut mgr, &mut prev).unwrap();

        // The user picks a picture and a fit in Windows Settings, then turns the wallpaper off.
        mgr.backend().desktop.borrow_mut()[0].wallpaper = Some(r"C:\new.jpg".into());
        *mgr.backend().position.borrow_mut() = 2;
        let out = mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(out.untouched_keys, ["a"]);
        assert_eq!(mgr.backend().wp("a").as_deref(), Some(r"C:\new.jpg"));

        // A failed attempt leaves only the older record, for the desktop that may still need it.
        let fail = [("a".to_owned(), None)];
        mgr.backend().fail_rules.borrow_mut().extend(fail);
        assert!(turn_on(&mut mgr, &mut prev).is_err());
        assert_eq!(prev.0, [("a".to_owned(), r"C:\old.jpg".to_owned())]);
        mgr.backend().fail_rules.borrow_mut().clear();
        assert_eq!(*mgr.backend().position.borrow(), 2);

        turn_on(&mut mgr, &mut prev).unwrap();
        assert_eq!(mgr.active_ownership(&targets), [true]);
        assert_eq!(*mgr.backend().position.borrow(), DWPOS_FILL_VAL);
        assert_eq!(prev.get("a"), Some(r"C:\new.jpg"));

        let out = mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(out.restored_keys, ["a"]);
        assert_eq!(mgr.backend().wp("a").as_deref(), Some(r"C:\new.jpg"));
        assert_eq!(*mgr.backend().position.borrow(), 2);
        assert_eq!(prev.get("a"), Some(r"C:\old.jpg"));
    }

    #[test]
    fn failed_restore_save_retries_without_rewriting_the_picture() {
        let dir = TempDir::new("restore-save");
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let ours = path_to_win_string(&dir.0.join("scene.jpg")).unwrap();
        let backend = MockBackend::new(vec![desk("a", Some(frame), Some(&ours))], DWPOS_FILL_VAL);
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        prev.remember("a", r"\\?\UNC\Server\Share\Photo.jpg", false);
        prev.1 = Some(3);
        let mut disk = prev.clone();
        let err = mgr.restore(&targets, &mut prev, |_| Err("disk full".into()));
        assert_eq!(err, Err("disk full".into()));
        assert_eq!(mgr.backend().wp("a").as_deref(), disk.get("a"));
        assert_eq!(*mgr.backend().position.borrow(), 3);
        assert_eq!(prev, disk);

        mgr.backend().desktop.borrow_mut()[0].wallpaper = Some(r"\\server\share\photo.jpg".into());
        *mgr.backend().gone.borrow_mut() = disk.0.iter().map(|(_, path)| path.clone()).collect();
        mgr.restore(&targets, &mut prev, |p| {
            disk = p.clone();
            Ok(())
        })
        .unwrap();
        assert_eq!(disk, Previous::default());
        assert_eq!(prev, disk);
        assert_eq!(mgr.backend().writes.borrow().len(), 1);
        assert_eq!(*mgr.backend().positions_set.borrow(), [3]);
    }

    #[test]
    fn startup_apply_reapplies_confirmed_originals_and_keeps_manual_overrides() {
        let dir = TempDir::new("startup-reapply");
        write_scheduled(&dir.0, "pine-valley", 1920, 1080, &["06:30", "12:00"]);
        let (a, b) = (rect(0, 1920, 1080), rect(1920, 1920, 1080));
        let targets = [MonitorTarget::new("a", a), MonitorTarget::new("b", b)];
        let backend = MockBackend::new(
            vec![
                desk("a", Some(a), Some(r"C:\a.jpg")),
                desk("b", Some(b), Some(r"C:\manual.jpg")),
            ],
            DWPOS_FILL_VAL,
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        prev.remember("a", r"C:\a.jpg", false);
        prev.remember("b", r"C:\before.jpg", false);
        prev.remember("offline", r"C:\other.jpg", false);
        prev.1 = Some(3);
        let mut disk = prev.clone();
        let next = mgr
            .apply("pine-valley", &targets, hm(9, 0), &mut prev, |p| {
                disk = p.clone();
                Ok(())
            })
            .unwrap();
        assert_eq!(next, due(12, 0, 3 * 3600));
        assert!(
            mgr.backend()
                .wp("a")
                .unwrap()
                .ends_with("pine-valley-1920x1080-0.jpg")
        );
        assert_eq!(mgr.backend().wp("b").as_deref(), Some(r"C:\manual.jpg"));
        assert_eq!(mgr.backend().writes.borrow().len(), 1);
        assert_eq!(*mgr.backend().positions_set.borrow(), [DWPOS_FILL_VAL]);
        assert_eq!(disk.keys(), ["b", "offline", "a"]);
        assert_eq!(disk.get("a"), Some(r"C:\a.jpg"));
        assert_eq!(disk.get("b"), Some(r"C:\before.jpg"));
        assert_eq!(disk.get("offline"), Some(r"C:\other.jpg"));
        assert_eq!(disk.1, Some(3));
        assert_eq!(prev, disk);
    }

    #[test]
    fn failed_quit_restore_save_then_startup_apply_reapplies_and_preserves_position() {
        let dir = TempDir::new("quit-restore-startup-apply");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "12:00"]);
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let backend = MockBackend::new(vec![desk("id-a", Some(frame), Some(r"C:\orig.jpg"))], 3);
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();

        // Enable wallpaper, then simulate a quit-restore whose desktop writes succeed but persist fails.
        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        let err = mgr
            .restore(&targets, &mut prev, |_| Err("disk full".into()))
            .unwrap_err();
        assert_eq!(err, "disk full");
        assert_eq!(mgr.backend().wp("id-a").as_deref(), Some(r"C:\orig.jpg"));
        assert_eq!(*mgr.backend().position.borrow(), 3);
        assert_eq!(prev.get("a"), Some(r"C:\orig.jpg"));
        assert_eq!(prev.1, Some(3));

        // Startup apply with settings.wallpaper still true re-applies Mistle, returns next_due,
        // keeps original position 3, and sets DWPOS_FILL without a redundant set_position(3).
        // An original that was deleted in between is only left on the desktop, and stays there.
        let kept = prev.clone();
        mgr.backend().gone.borrow_mut().push(r"C:\orig.jpg".into());
        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        assert_eq!(mgr.backend().wp("id-a").as_deref(), Some(r"C:\orig.jpg"));
        prev = kept;

        // One on a network drive that is not there yet does not hold winter up.
        let gone = mgr.backend().gone.take();
        mgr.backend().away.replace(gone);
        mgr.backend().writes.borrow_mut().clear();
        mgr.backend().positions_set.borrow_mut().clear();
        let mut saves = 0usize;
        let next = mgr
            .apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| {
                saves += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(next, due(12, 0, 3 * 3600));
        assert_eq!(saves, 0);
        assert!(
            mgr.backend()
                .wp("id-a")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-0.jpg")
        );
        assert_eq!(prev.get("a"), Some(r"C:\orig.jpg"));
        assert_eq!(prev.1, Some(3));
        assert_eq!(*mgr.backend().positions_set.borrow(), [DWPOS_FILL_VAL]);

        mgr.backend().away.borrow_mut().clear();

        // Even if position was still DWPOS_FILL and path casing differed on disk, keep previous.1.
        mgr.backend().desktop.borrow_mut()[0].wallpaper = Some(r"C:\orig.jpg".into());
        *mgr.backend().position.borrow_mut() = DWPOS_FILL_VAL;
        mgr.backend().positions_set.borrow_mut().clear();
        let mut verbatim_prev = Previous(vec![("a".into(), r"\\?\C:\Orig.jpg".into())], Some(3));
        let mut disk = verbatim_prev.clone();
        let next = mgr
            .apply(
                "aurora-fjord",
                &targets,
                hm(9, 0),
                &mut verbatim_prev,
                |p| {
                    disk = p.clone();
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(next, due(12, 0, 3 * 3600));
        assert_eq!(disk.get("a"), Some(r"C:\orig.jpg"));
        assert_eq!(disk.1, Some(3));
        assert_eq!(verbatim_prev, disk);
        assert_eq!(*mgr.backend().positions_set.borrow(), [DWPOS_FILL_VAL]);

        // Legacy record with no saved position captures current_position() when all entries were restored.
        mgr.backend().desktop.borrow_mut()[0].wallpaper = Some(r"C:\orig.jpg".into());
        *mgr.backend().position.borrow_mut() = 2; // DWPOS_STRETCH
        mgr.backend().positions_set.borrow_mut().clear();
        let mut legacy_prev = Previous(vec![("a".into(), r"C:\orig.jpg".into())], None);
        let mut legacy_disk = legacy_prev.clone();
        let next = mgr
            .apply("aurora-fjord", &targets, hm(9, 0), &mut legacy_prev, |p| {
                legacy_disk = p.clone();
                Ok(())
            })
            .unwrap();
        assert_eq!(next, due(12, 0, 3 * 3600));
        assert_eq!(legacy_disk.get("a"), Some(r"C:\orig.jpg"));
        assert_eq!(legacy_disk.1, Some(2));
        assert_eq!(legacy_prev, legacy_disk);
        assert_eq!(*mgr.backend().positions_set.borrow(), [DWPOS_FILL_VAL]);

        // Subsequent restore recovers both picture and captured position.
        mgr.restore(&targets, &mut legacy_prev, |_| Ok(())).unwrap();
        assert_eq!(mgr.backend().wp("id-a").as_deref(), Some(r"C:\orig.jpg"));
        assert_eq!(*mgr.backend().position.borrow(), 2);
        assert_eq!(legacy_prev, Previous::default());
    }

    #[test]
    fn scene_switch_preserves_previous_and_partial_restore_failure_keeps_failed_record() {
        let dir = TempDir::new("scene-and-partial-restore");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30"]);
        write_scheduled(&dir.0, "pine-valley", 3840, 2160, &["06:30", "12:00"]);
        let (r1, r2) = (rect(0, 1920, 1080), rect(1920, 1920, 1080));
        let targets = [MonitorTarget::new("a", r1), MonitorTarget::new("b", r2)];
        let backend = MockBackend::new(
            vec![
                desk("id-a", Some(r1), Some(r"C:\orig-a.jpg")),
                desk("id-b", Some(r2), Some(r"C:\orig-b.jpg")),
            ],
            DWPOS_FILL_VAL,
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();

        // Single-frame schedule returns `None` for next_due.
        assert_eq!(
            mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
                .unwrap(),
            None
        );
        let before_switch = prev.clone();

        // Switching scene keeps Previous intact without re-persisting.
        let mut persist_calls = 0usize;
        let next = mgr
            .apply("pine-valley", &targets, hm(9, 0), &mut prev, |_| {
                persist_calls += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(persist_calls, 0);
        assert_eq!(prev, before_switch);
        assert_eq!(next, due(12, 0, 3 * 3600));

        // Partial restore failure on id-b restores id-a and keeps id-b in Previous.
        mgr.backend().fail("id-b", None);
        let out = mgr.restore(&targets, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(out.restored_keys, ["a"]);
        assert_eq!(out.failed_keys, ["b"]);
        assert_eq!(
            (prev.get("a"), prev.get("b")),
            (None, Some(r"C:\orig-b.jpg"))
        );
        assert_eq!(mgr.backend().wp("id-a").as_deref(), Some(r"C:\orig-a.jpg"));
    }

    #[test]
    fn monitor_targets_from_resolved_displays_preserve_twin_wallpaper_backups_across_unplug() {
        use effects_core::screens::{Display, DisplayKeys};

        use crate::displays::resolve_monitor_keys;
        use crate::geometry::Monitor;

        let dir = TempDir::new("resolved-twins");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "12:00"]);
        let (r_left, r_right) = (rect(0, 2560, 1440), rect(2560, 2560, 1440));
        let twin = |handle, frame, unit, id| Monitor {
            handle,
            frame,
            work_area: frame,
            scale: 1.0,
            dpi_confirmed: true,
            primary: handle == 1,
            display: Display {
                vendor: 0x10ac,
                model: 0xd0e4,
                serial: 0,
                unit,
                id,
            },
        };
        let twin_left = twin(1, r_left, 0x40100, 0x1111_2222);
        let twin_right = twin(2, r_right, 0x40200, 0x3333_4444);

        let resolved = resolve_monitor_keys(&DisplayKeys::default(), &[], &[twin_left, twin_right]);
        let targets = MonitorTarget::from_resolved(&resolved);
        assert_eq!(
            targets,
            [
                MonitorTarget::new("10ac-d0e4-0", r_left),
                MonitorTarget::new("10ac-d0e4-0-u40200", r_right),
            ]
        );

        let backend = MockBackend::new(
            vec![
                desk("mon-left", Some(r_left), Some(r"C:\left.jpg")),
                desk("mon-right", Some(r_right), Some(r"C:\right.jpg")),
            ],
            DWPOS_FILL_VAL,
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();
        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        assert_eq!(prev.get("10ac-d0e4-0"), Some(r"C:\left.jpg"));
        assert_eq!(prev.get("10ac-d0e4-0-u40200"), Some(r"C:\right.jpg"));

        // Unplug primary twin: surviving twin keeps `-u40200`, restores cleanly, defers primary.
        let after =
            resolve_monitor_keys(&resolved.display_keys, &resolved.displays(), &[twin_right]);
        let remaining = MonitorTarget::from_resolved(&after);
        let right_pic = mgr.backend().wp("mon-right").unwrap();
        *mgr.backend().desktop.borrow_mut() =
            vec![desk("mon-right", Some(r_right), Some(&right_pic))];
        let out = mgr.restore(&remaining, &mut prev, |_| Ok(())).unwrap();
        assert_eq!(out.restored_keys, ["10ac-d0e4-0-u40200"]);
        assert_eq!(out.deferred_keys, ["10ac-d0e4-0"]);
        assert_eq!(
            mgr.backend().wp("mon-right").as_deref(),
            Some(r"C:\right.jpg")
        );
        assert_eq!(prev.get("10ac-d0e4-0"), Some(r"C:\left.jpg"));
        assert_eq!(prev.get("10ac-d0e4-0-u40200"), None);
    }

    #[test]
    fn library_variant_size_matches_pick_across_aspect_ratios_and_missing_scenes() {
        let dir = TempDir::new("variant-size");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "17:30"]);
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2400, &["06:30", "17:30"]);
        write_scheduled(&dir.0, "aurora-fjord", 5120, 2160, &["06:30", "17:30"]);
        std::fs::write(dir.0.join("pine-valley-2560x1440.jpg"), b"jpeg").unwrap();
        let lib = Library::load(dir.0.clone());

        // 16:9 picks 3840x2160, 16:10 picks 3840x2400, 21:9 ultrawide picks 5120x2160.
        assert_eq!(
            lib.variant_size("aurora-fjord", 1920, 1080),
            Some([3840, 2160])
        );
        assert_eq!(
            lib.variant_size("aurora-fjord", 2880, 1800),
            Some([3840, 2400])
        );
        assert_eq!(
            lib.variant_size("aurora-fjord", 3440, 1440),
            Some([5120, 2160])
        );
        // Standalone JPEG variants work identically to scheduled JSON entries.
        assert_eq!(
            lib.variant_size("pine-valley", 1920, 1080),
            Some([2560, 1440])
        );
        // Unknown scenes and zero dimensions return None cleanly.
        assert_eq!(lib.variant_size("alpine-village", 1920, 1080), None);
        assert_eq!(lib.variant_size("aurora-fjord", 0, 1080), None);
        assert_eq!(lib.variant_size("aurora-fjord", 1920, 0), None);
    }

    #[test]
    fn active_ownership_tracks_mixed_external_replacements_unmatched_and_errors() {
        let dir = TempDir::new("active-ownership");
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "17:30"]);
        let r1 = rect(0, 1920, 1080);
        let r2 = rect(1920, 2560, 1440);
        let r3 = rect(4480, 1920, 1080);
        let targets = [
            MonitorTarget::new("a", r1),
            MonitorTarget::new("b", r2),
            MonitorTarget::new("c", r3),
        ];

        let backend = MockBackend::new(
            vec![
                desk("id-a", Some(r1), Some(r"C:\orig-a.jpg")),
                desk("id-b", Some(r2), Some(r"C:\orig-b.jpg")),
                // Monitor "c" is missing from desktop enumeration (disconnected).
            ],
            DWPOS_FILL_VAL,
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        assert_eq!(mgr.active_ownership(&[]), Vec::<bool>::new());
        assert_eq!(mgr.active_ownership(&targets), vec![false, false, false]);

        // After apply, matched monitors display Mistle's wallpaper; unmatched stays false.
        let mut prev = Previous::default();
        mgr.apply("aurora-fjord", &targets, hm(9, 0), &mut prev, |_| Ok(()))
            .unwrap();
        assert_eq!(mgr.active_ownership(&targets), vec![true, true, false]);

        // User externally replaces monitor "b" with their own photo while "a" keeps Mistle's.
        mgr.backend().desktop.borrow_mut()[1].wallpaper = Some(r"C:\Users\me\custom.jpg".into());
        assert_eq!(mgr.active_ownership(&targets), vec![true, false, false]);

        // Solid colour (empty path) and missing wallpaper reading both report false.
        mgr.backend().desktop.borrow_mut()[0].wallpaper = Some(String::new());
        mgr.backend().desktop.borrow_mut()[1].wallpaper = None;
        assert_eq!(mgr.active_ownership(&targets), vec![false, false, false]);

        // Duplicate caller keys are rejected safely rather than aliasing another monitor.
        let our_file = path_to_win_string(&dir.0.join("aurora-fjord-3840x2160-0.jpg")).unwrap();
        mgr.backend().desktop.borrow_mut()[0].wallpaper = Some(our_file.clone());
        mgr.backend().desktop.borrow_mut()[1].wallpaper = Some(our_file);
        let dup_targets = [MonitorTarget::new("dup", r1), MonitorTarget::new("dup", r2)];
        assert_eq!(mgr.active_ownership(&dup_targets), vec![false, false]);

        // Backend query errors degrade cleanly to all-false without panicking.
        mgr.backend().unreachable.set(true);
        assert_eq!(mgr.active_ownership(&targets), vec![false, false, false]);
    }

    #[test]
    fn light_moves_only_over_the_scene_as_mistle_places_it() {
        let dir = TempDir::new("shows-scene");
        let (scene, other) = ("aurora-fjord", "pine-valley");
        write_scheduled(&dir.0, scene, 3840, 2160, &["06:30", "12:00"]);
        write_scheduled(&dir.0, scene, 5120, 2160, &["06:30", "12:00"]);
        std::fs::write(dir.0.join("pine-valley-3840x2160.jpg"), b"jpeg").unwrap();
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("a", frame)];
        let file = |name: &str| path_to_win_string(&dir.0.join(name)).unwrap();
        let backend = MockBackend::new(vec![desk("a", Some(frame), None)], DWPOS_FILL_VAL);
        let mgr = Manager::new(Library::load(dir.0.clone()), backend);
        for (picture, shown, found) in [
            (file("aurora-fjord-3840x2160-0.jpg"), scene, true),
            (file("AURORA-fjord-3840x2160-1.JPG"), scene, true),
            (file("aurora-fjord-3840x2160-0.jpg"), other, false),
            (file("pine-valley-3840x2160.jpg"), other, true),
            // One for a wider monitor, and a photo that only has the same name.
            (file("aurora-fjord-5120x2160-0.jpg"), scene, false),
            (r"C:\aurora-fjord-3840x2160-0.jpg".into(), scene, false),
        ] {
            mgr.backend().show("a", &picture);
            let lit = mgr.shows_scene(&targets, shown);
            assert_eq!(lit, (vec![found], true), "{picture}");
        }

        mgr.backend()
            .show("a", &file("aurora-fjord-3840x2160-0.jpg"));
        for fit in 0..=5 {
            mgr.backend().set_position(fit).unwrap();
            let lit = mgr.shows_scene(&targets, scene);
            assert_eq!(lit, (vec![fit == DWPOS_FILL_VAL], true), "fit {fit}");
            assert_eq!(mgr.active_ownership(&targets), [true]);
        }
        assert_eq!(mgr.shows_scene(&[], scene), (vec![], true));

        // Windows did not say. The light stops, and someone has to ask again.
        mgr.backend().desktop.borrow_mut()[0].wallpaper = None;
        mgr.backend().set_position(DWPOS_FILL_VAL).unwrap();
        assert_eq!(mgr.shows_scene(&targets, scene), (vec![false], false));
    }

    #[test]
    fn wallpaper_time_modes_select_expected_frames_and_schedule_only_in_auto() {
        let dir = TempDir::new("wallpaper-time-modes");
        let times = ["06:30", "12:00", "17:30", "22:00"];
        write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &times);
        let frame = rect(0, 1920, 1080);
        let targets = [MonitorTarget::new("main", frame)];
        let backend = MockBackend::new(
            vec![desk("id-main", Some(frame), Some(r"C:\orig.jpg"))],
            DWPOS_FILL_VAL,
        );
        let mut mgr = Manager::new(Library::load(dir.0.clone()), backend);
        let mut prev = Previous::default();

        // Day mode picks `-1.jpg` even at 23:30 and schedules no timer (`None`).
        let next = mgr
            .apply_for_mode(
                "aurora-fjord",
                &targets,
                hm(23, 30),
                WallpaperTime::Day,
                false,
                &mut prev,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(next, None);
        assert!(
            mgr.backend()
                .wp("id-main")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-1.jpg")
        );

        // Night mode picks `-3.jpg` even at 12:30 and schedules no timer (`None`).
        let next = mgr
            .apply_for_mode(
                "aurora-fjord",
                &targets,
                hm(12, 30),
                WallpaperTime::Night,
                false,
                &mut prev,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(next, None);
        assert!(
            mgr.backend()
                .wp("id-main")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-3.jpg")
        );

        // `advance_due_for_mode` also respects Day/Night without scheduling a timer.
        let next = mgr
            .advance_due_for_mode(
                "aurora-fjord",
                &targets,
                hm(23, 30),
                WallpaperTime::Day,
                &prev,
            )
            .unwrap();
        assert_eq!(next, None);
        assert!(
            mgr.backend()
                .wp("id-main")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-1.jpg")
        );

        // Auto mode picks live time (09:00 -> `-0.jpg`) and schedules `Some(NextChange)`.
        let next = mgr
            .apply_for_mode(
                "aurora-fjord",
                &targets,
                hm(9, 0),
                WallpaperTime::Auto,
                false,
                &mut prev,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(next, due(12, 0, 3 * 3600));
        assert!(
            mgr.backend()
                .wp("id-main")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-0.jpg")
        );

        // Conversions and motion minutes stay consistent.
        for (mode, token, raw) in [
            (WallpaperTime::Auto, "auto", 0),
            (WallpaperTime::Day, "day", 1),
            (WallpaperTime::Night, "night", 2),
        ] {
            assert_eq!(mode.as_str(), token);
            assert_eq!(WallpaperTime::parse(token), Some(mode));
            assert_eq!(mode.as_u8(), raw);
            assert_eq!(WallpaperTime::from_u8(raw), mode);
        }
        assert_eq!(WallpaperTime::parse("dusk"), None);
        assert_eq!(WallpaperTime::from_u8(99), WallpaperTime::Auto);
        assert_eq!(WallpaperTime::Auto.effective_motion_minute(515), 515);
        assert_eq!(WallpaperTime::Day.effective_motion_minute(1380), 720);
        assert_eq!(WallpaperTime::Night.effective_motion_minute(720), 1320);
        assert!(WallpaperTime::Auto.schedules_next());
        assert!(!WallpaperTime::Day.schedules_next());
        assert!(!WallpaperTime::Night.schedules_next());
    }

    #[test]
    fn wallpaper_time_persistence_round_trips_and_falls_back_to_auto() {
        let dir = TempDir::new("wallpaper-time-persist");
        let settings_path = dir.0.join("nested").join("settings.json");
        let path = wallpaper_time_path(&settings_path);
        assert_eq!(path, dir.0.join("nested").join("wallpaper-time.json"));

        // Missing file defaults cleanly to Auto.
        assert_eq!(load_wallpaper_time(&path), WallpaperTime::Auto);

        // Round-trip all three modes (also creating missing parent directories).
        for mode in [
            WallpaperTime::Day,
            WallpaperTime::Night,
            WallpaperTime::Auto,
        ] {
            save_wallpaper_time(&path, mode).unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                format!("{{\"mode\":\"{}\"}}\n", mode.as_str())
            );
            assert_eq!(load_wallpaper_time(&path), mode);
        }

        // Arbitrary JSON whitespace is accepted.
        std::fs::write(&path, "  {\n\t\"mode\" : \r\n \"night\" \n }  ").unwrap();
        assert_eq!(load_wallpaper_time(&path), WallpaperTime::Night);
        std::fs::write(&path, "{ \"mode\" : \"day\" }").unwrap();
        assert_eq!(load_wallpaper_time(&path), WallpaperTime::Day);

        // Corrupt, extra-key, oversized, or invalid-UTF8 payloads fall back safely to Auto.
        for bad in [
            b"".as_slice(),
            b"not json",
            b"{}",
            b"{\"mode\":\"dusk\"}",
            b"{\"mode\":1}",
            b"{\"mode\":\"day\",\"extra\":\"x\"}",
            b"{\"mode\":\"day\",}",
            b"{\"mode\":\"day\"} trailing",
            b"\xff\xfe",
        ] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(load_wallpaper_time(&path), WallpaperTime::Auto);
        }
        let oversized = format!("{{\"mode\":\"day\"}} {}", " ".repeat(5000));
        std::fs::write(&path, oversized).unwrap();
        assert_eq!(load_wallpaper_time(&path), WallpaperTime::Auto);

        // Non-regular target (directory) defaults to Auto on load and fails cleanly on save.
        let dir_target = dir.0.join("as-dir");
        std::fs::create_dir_all(&dir_target).unwrap();
        assert_eq!(load_wallpaper_time(&dir_target), WallpaperTime::Auto);
        assert!(save_wallpaper_time(&dir_target, WallpaperTime::Night).is_err());
    }
}
