//! Host-testable Windows desktop objects store: per-display snowballs, snowmen, tree placement,
//! snowman memory cards, Hesper visit scheduling, and pure hit-testing/geometry helpers.
//!
//! All state lives inside an owned `Arc<DesktopStore>` backed by a single serial writer thread
//! (`"mistle-objects"`), with no global mutable statics.

#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod hit;

#[cfg(windows)]
pub use hit::{HitWindow, confirm_remove_snowballs, system_idle_duration};

#[cfg(any(windows, test))]
pub use effects_core::objects::HitKind;
pub use effects_core::objects::{HitArea, SnowballScope};

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

#[cfg(test)]
use effects_core::Window;
use effects_core::hesper_schedule::{self, Calendar, Visits};
use effects_core::ipc::{self, Snowballs};
use effects_core::memory::Memories;
use effects_core::objects::{Desk, Desks, Objects, SnowballState};
use effects_core::tree::{Tree, TreeGifts};
use effects_core::{ObjectLayer, Rect, SnowmanStyle};
#[cfg(test)]
use effects_render::{faded_at, object_windows};

use crate::displays::KeyedMonitor;
use crate::geometry::{Monitor, PixelRect};

fn message_point(lparam: isize) -> [i32; 2] {
    [i32::from(lparam as i16), i32::from((lparam >> 16) as i16)]
}

/// Converts a monitor-local DIP `area` into global virtual-screen physical pixels, clipped to
/// `monitor.frame`. Returns `None` for non-finite, empty, or out-of-bounds rectangles.
pub fn hit_area_to_pixel_rect(monitor: &Monitor, area: Rect) -> Option<PixelRect> {
    if !area.x.is_finite()
        || !area.y.is_finite()
        || !area.width.is_finite()
        || !area.height.is_finite()
        || area.width <= 0.0
        || area.height <= 0.0
    {
        return None;
    }
    let scale = if monitor.scale > 0.0 && monitor.scale.is_finite() {
        monitor.scale
    } else {
        1.0
    };
    let left_px = (area.x * scale).floor();
    let top_px = (area.y * scale).floor();
    let right_px = ((area.x + area.width) * scale).ceil();
    let bottom_px = ((area.y + area.height) * scale).ceil();
    if !left_px.is_finite()
        || !top_px.is_finite()
        || !right_px.is_finite()
        || !bottom_px.is_finite()
    {
        return None;
    }
    let left = monitor.frame.left.saturating_add(left_px as i32);
    let top = monitor.frame.top.saturating_add(top_px as i32);
    let right = monitor.frame.left.saturating_add(right_px as i32);
    let bottom = monitor.frame.top.saturating_add(bottom_px as i32);
    PixelRect::new(left, top, right, bottom).intersect(monitor.frame)
}

/// Resolves a target display key and preferred local-DIP `x` coordinate for a snowball action.
pub fn snowball_screen_for_monitors(
    monitors: &[KeyedMonitor],
    requested: Option<&str>,
    off: &[String],
    cursor_px: Option<(i32, i32)>,
) -> Result<(String, f64), &'static str> {
    let Some(req_key) = requested else {
        let Some((cx, cy)) = cursor_px else {
            return Err("Try again on a connected display.");
        };
        let Some(m) = monitors
            .iter()
            .find(|m| m.monitor.frame.contains_point(cx, cy))
        else {
            return Err("Try again on a connected display.");
        };
        if !off.iter().any(|k| k == &m.key) {
            return Ok((m.key.clone(), m.monitor.pixel_point_to_local(cx, cy)[0]));
        }
        let Some(fallback) = monitors
            .iter()
            .find(|other| !off.iter().any(|k| k == &other.key))
        else {
            return Err("Turn on a display in Snow first.");
        };
        return Ok((
            fallback.key.clone(),
            fallback.monitor.size_points()[0] / 2.0,
        ));
    };
    let Some(m) = monitors.iter().find(|m| m.key == req_key) else {
        return Err("The selected display is no longer connected.");
    };
    if off.iter().any(|k| k == &m.key) {
        return Err("Turn on the selected display in Snow first.");
    }
    let x = match cursor_px {
        Some((cx, cy)) if m.monitor.frame.contains_point(cx, cy) => {
            m.monitor.pixel_point_to_local(cx, cy)[0]
        }
        _ => m.monitor.size_points()[0] / 2.0,
    };
    Ok((m.key.clone(), x))
}

/// A click can hide the hit window between frames without changing the object under the pointer.
pub fn hover_due(
    last: Option<(HitArea, f64)>,
    area: Option<HitArea>,
    now: f64,
    hidden_at: f64,
) -> bool {
    match (last, area) {
        (None, None) => false,
        (Some((was, at)), Some(area)) => was != area || at <= hidden_at || now - at > 1.0,
        _ => true,
    }
}

/// Builds a Hesper `Calendar` from a local civil `(year, month, day)` and Unix timestamp.
pub fn local_calendar_from_ymd(year: u16, month: u16, day: u16, unix_seconds: u64) -> Calendar {
    let month = i32::from(month.clamp(1, 12));
    let day = i32::from(day.clamp(1, 31));
    let y = i32::from(year) - i32::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let civil_days = era * 146_097 + doe - 719_468;
    Calendar {
        day: civil_days,
        unix_seconds,
    }
}

/// Formats the English confirmation prompt for removing snowballs and snowmen from a display.
pub fn format_remove_prompt(counts: Snowballs) -> String {
    let balls = if counts.loose == 1 {
        "1 snowball".to_owned()
    } else {
        format!("{} snowballs", counts.loose)
    };
    let stacks = if counts.snowmen == 1 {
        "1 snowman".to_owned()
    } else {
        format!("{} snowmen", counts.snowmen)
    };
    match (counts.loose, counts.snowmen) {
        (0, 0) => "Remove snowballs and snowmen from this display?".to_owned(),
        (_, 0) => format!("Remove {balls} from this display?"),
        (0, _) => format!("Remove {stacks} from this display?"),
        _ => format!("Remove {balls} and {stacks} from this display?"),
    }
}

fn read_error(error: &std::io::Error) -> String {
    format!("Couldn’t read desktop positions. Check objects.json and restart Mistle. {error}")
}

fn write_objects((path, objects): (PathBuf, Objects)) -> Result<(), String> {
    objects
        .save(&path)
        .map_err(|e| format!("Couldn’t save desktop positions. {e}"))
}

enum OwnedScope {
    Screen(String),
    All,
}

impl OwnedScope {
    fn from_scope(scope: SnowballScope<'_>) -> Self {
        match scope {
            SnowballScope::Screen(key) => Self::Screen(key.to_owned()),
            SnowballScope::All => Self::All,
        }
    }

    fn as_scope(&self) -> SnowballScope<'_> {
        match self {
            Self::Screen(key) => SnowballScope::Screen(key),
            Self::All => SnowballScope::All,
        }
    }
}

struct DesktopState {
    desks: Desks,
    objects_error: Option<String>,
    tree: Tree,
    gifts: TreeGifts,
    layer: ObjectLayer,
    style: SnowmanStyle,
    tree_scale: f64,
    top_insets: Vec<(String, f64)>,
}

struct MemoryState {
    path: Option<PathBuf>,
    profile: Option<Memories>,
    visible: Option<ipc::Memory>,
    error: Option<String>,
}

struct HesperState {
    path: Option<PathBuf>,
    schedule: Option<hesper_schedule::Schedule>,
}

type WriteJob = Box<dyn FnOnce() + Send>;

struct WriterHandle {
    tx: mpsc::Sender<WriteJob>,
    thread: JoinHandle<()>,
}

struct StoreInner {
    desktop: Mutex<DesktopState>,
    memory: Mutex<MemoryState>,
    hesper: Mutex<HesperState>,
    on_change: Box<dyn Fn() + Send + Sync>,
}

impl StoreInner {
    fn save(&self) {
        let pending = self.desktop.lock().unwrap().desks.take_write();
        let Some(snapshot) = pending else { return };
        let result = write_objects(snapshot);
        let changed = {
            let mut state = self.desktop.lock().unwrap();
            let next_error = result.as_ref().err();
            if next_error.is_some() {
                state.desks.write_failed();
            }
            if state.objects_error.as_ref() != next_error {
                state.objects_error = next_error.cloned();
                true
            } else {
                false
            }
        };
        if let Err(message) = result {
            eprintln!("{message}");
        }
        if changed {
            (self.on_change)();
        }
    }

    /// The last release, or an edit whose write failed.
    fn save_pending(&self) {
        if self.desktop.lock().unwrap().desks.has_unsaved_changes() {
            self.save();
        }
    }
}

/// Owned desktop objects, memory card, and Hesper schedule store backed by a serial writer thread.
pub struct DesktopStore {
    hidden_at: AtomicU64,
    inner: Arc<StoreInner>,
    writer: Mutex<Option<WriterHandle>>,
}

impl DesktopStore {
    pub fn hidden_at(&self) -> f64 {
        f64::from_bits(self.hidden_at.load(Relaxed))
    }

    /// Opens the desktop object, memory, and Hesper visit profiles beside `settings_path` and
    /// starts the serial `"mistle-objects"` background writer thread.
    pub fn open(
        settings_path: Option<PathBuf>,
        hesper_auto: bool,
        calendar: Option<Calendar>,
        seed: u64,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self::new_store(
            settings_path,
            hesper_auto,
            calendar,
            seed,
            on_change,
        ))
    }

    fn new_store(
        settings_path: Option<PathBuf>,
        hesper_auto: bool,
        calendar: Option<Calendar>,
        seed: u64,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let desks = Desks::load(settings_path.clone());
        let objects_error = desks.load_error().map(read_error);

        let memory_state = match settings_path.as_deref() {
            Some(settings) => {
                let path = settings.with_file_name("memory.json");
                match Memories::recover(&path) {
                    Ok(profile) => {
                        let visible = profile.visible().cloned();
                        MemoryState {
                            path: Some(path),
                            profile: Some(profile),
                            visible,
                            error: None,
                        }
                    }
                    Err(e) => MemoryState {
                        path: Some(path),
                        profile: None,
                        visible: None,
                        error: Some(format!(
                            "Couldn’t read your memory. Check memory.json and restart Mistle. {e}"
                        )),
                    },
                }
            }
            None => MemoryState {
                path: None,
                profile: None,
                visible: None,
                error: None,
            },
        };

        let hesper_path = settings_path
            .as_deref()
            .map(|settings| settings.with_file_name("visits.json"));
        let schedule = calendar.and_then(|cal| {
            let visits = match hesper_path.as_deref().map(Visits::load).transpose() {
                Ok(visits) => visits.unwrap_or_default(),
                Err(e) => {
                    eprintln!("Cannot read Hesper's visit count: {e}");
                    return None;
                }
            };
            Some(hesper_schedule::Schedule::new(
                seed,
                hesper_auto,
                visits,
                cal,
            ))
        });

        let inner = Arc::new(StoreInner {
            desktop: Mutex::new(DesktopState {
                desks,
                objects_error,
                tree: Tree::default(),
                gifts: TreeGifts::default(),
                layer: ObjectLayer::default(),
                style: SnowmanStyle::default(),
                tree_scale: 1.0,
                top_insets: Vec::new(),
            }),
            memory: Mutex::new(memory_state),
            hesper: Mutex::new(HesperState {
                path: hesper_path,
                schedule,
            }),
            on_change: Box::new(on_change),
        });

        let (tx, rx) = mpsc::channel::<WriteJob>();
        let thread = std::thread::Builder::new()
            .name("mistle-objects".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job();
                }
            })
            .expect("spawn mistle-objects thread");

        Self {
            inner,
            hidden_at: AtomicU64::new(0),
            writer: Mutex::new(Some(WriterHandle { tx, thread })),
        }
    }

    fn send_async(&self, f: impl FnOnce(&StoreInner) + Send + 'static) -> bool {
        let Some(tx) = self.writer.lock().unwrap().as_ref().map(|w| w.tx.clone()) else {
            return false;
        };
        let inner = Arc::clone(&self.inner);
        tx.send(Box::new(move || f(&inner))).is_ok()
    }

    fn run_sync<T: Send + 'static>(
        &self,
        f: impl FnOnce(&StoreInner) -> T + Send + 'static,
    ) -> Option<T> {
        let tx = self.writer.lock().unwrap().as_ref().map(|w| w.tx.clone())?;
        let inner = Arc::clone(&self.inner);
        let (reply_tx, reply_rx) = mpsc::channel();
        tx.send(Box::new(move || {
            let value = f(&inner);
            let _ = reply_tx.send(value);
        }))
        .ok()?;
        reply_rx.recv().ok()
    }

    fn save_objects_with<T, P>(
        &self,
        prepare: impl FnOnce(&mut Desks) -> Result<((PathBuf, Objects), P), String> + Send + 'static,
        write: impl FnOnce((PathBuf, Objects)) -> Result<(), String> + Send + 'static,
        commit: impl FnOnce(&mut Desks, P) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        P: Send + 'static,
    {
        let Some((result, error_changed, resync_disk)) = self.run_sync(move |inner| {
            let prepared = {
                let mut state = inner.desktop.lock().unwrap();
                match state.desks.load_error() {
                    Some(e) => Err(read_error(e)),
                    None => prepare(&mut state.desks),
                }
            };
            let (snapshot, token) = match prepared {
                Ok(pair) => pair,
                Err(err) => return (Err(err), false, false),
            };

            // Drop `inner.desktop` before disk I/O (`sync_all`) so rendering never stalls.
            let write_result = write(snapshot);

            let mut state = inner.desktop.lock().unwrap();
            let previous_error = state.objects_error.clone();
            state.objects_error = write_result.as_ref().err().cloned();
            let error_changed = state.objects_error != previous_error;
            let (result, resync_disk) = match write_result {
                Ok(()) => match commit(&mut state.desks, token) {
                    Ok(value) => (Ok(value), false),
                    Err(err) => (Err(err), true),
                },
                Err(err) => (Err(err), false),
            };
            (result, error_changed, resync_disk)
        }) else {
            return Err("Desktop positions can’t be saved right now.".into());
        };
        if resync_disk {
            self.save_async();
        }
        if error_changed || result.is_ok() {
            (self.inner.on_change)();
        }
        result
    }

    fn save_objects<T, P>(
        &self,
        prepare: impl FnOnce(&mut Desks) -> Result<((PathBuf, Objects), P), String> + Send + 'static,
        commit: impl FnOnce(&mut Desks, P) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        P: Send + 'static,
    {
        self.save_objects_with(prepare, write_objects, commit)
    }

    pub fn set_objects(&self, tree: Tree, percent: u16, layer: ObjectLayer, style: SnowmanStyle) {
        let mut state = self.inner.desktop.lock().unwrap();
        state.tree = Tree {
            star: tree.visible_star(),
            ..tree
        };
        state.layer = layer;
        state.style = style;
        state.tree_scale = f64::from(percent) / 100.0;
    }

    pub fn set_tree_gifts(&self, gifts: TreeGifts) {
        self.inner.desktop.lock().unwrap().gifts = gifts;
    }

    pub fn set_top_insets(&self, insets: Vec<(String, f64)>) {
        self.inner.desktop.lock().unwrap().top_insets = insets;
    }

    pub fn layer(&self) -> ObjectLayer {
        self.inner.desktop.lock().unwrap().layer
    }

    pub fn desk<T>(
        &self,
        key: &str,
        size: [f64; 2],
        f: impl FnOnce(&mut Desk, Tree, ObjectLayer, SnowmanStyle) -> T,
    ) -> T {
        let mut state = self.inner.desktop.lock().unwrap();
        let tree = state.tree;
        let gifts = state.gifts;
        let layer = state.layer;
        let style = state.style;
        let scale = state.tree_scale;
        let top = state
            .top_insets
            .iter()
            .find(|(k, _)| k == key)
            .map_or(0.0, |(_, top)| *top);
        state.desks.desk(key, size, |desk| {
            desk.set_tree(tree.enabled, tree.star);
            desk.set_tree_layout(scale, top);
            desk.set_tree_gifts(tree.visible_gifts(&gifts));
            f(desk, tree, layer, style)
        })
    }

    pub fn finish_plow(&self) {
        self.inner.desktop.lock().unwrap().desks.finish_plow();
    }

    pub fn holding(&self) -> bool {
        self.inner.desktop.lock().unwrap().desks.holding()
    }

    pub fn hide_cozy_box(&self) -> bool {
        self.inner.desktop.lock().unwrap().desks.hide_cozy_box()
    }

    pub fn cancel_cat(&self, key: Option<&str>) -> bool {
        self.inner.desktop.lock().unwrap().desks.cancel_cat(key)
    }

    pub fn snowballs(&self, keys: Vec<String>) -> SnowballState {
        self.inner
            .desktop
            .lock()
            .unwrap()
            .desks
            .snowball_state(keys)
    }

    pub fn undo_counts(&self) -> BTreeMap<String, Snowballs> {
        self.inner.desktop.lock().unwrap().desks.undo_counts()
    }

    pub fn forget_removal(&self) {
        self.inner.desktop.lock().unwrap().desks.forget_removal();
    }

    pub fn discard_edited_removal(&self) -> bool {
        self.inner
            .desktop
            .lock()
            .unwrap()
            .desks
            .discard_edited_removal()
    }

    /// Reads both the local display and total snowball counts under one lock.
    /// An empty display never offers a global removal.
    pub fn removal_counts(&self, key: &str) -> Option<(Snowballs, Snowballs)> {
        let state = self.inner.desktop.lock().unwrap();
        let here = SnowballScope::Screen(key).counts(&state.desks);
        (here != Snowballs::default()).then(|| (here, SnowballScope::All.counts(&state.desks)))
    }

    pub fn objects_error(&self) -> Option<String> {
        self.inner.desktop.lock().unwrap().objects_error.clone()
    }

    pub fn memory(&self) -> Option<ipc::Memory> {
        self.inner.memory.lock().unwrap().visible.clone()
    }

    pub fn memory_error(&self) -> Option<String> {
        self.inner.memory.lock().unwrap().error.clone()
    }

    /// Queues an asynchronous save of every display's desktop objects on `"mistle-objects"`.
    pub fn save_async(&self) {
        self.send_async(StoreInner::save);
    }

    /// Waits for the queued writes and saves what they left, before answering a sign-out request.
    pub fn flush(&self) {
        self.run_sync(StoreInner::save_pending);
    }

    /// Drains queued writes, stops the `"mistle-objects"` thread, and joins it.
    pub fn shutdown(&self) {
        let handle = self.writer.lock().unwrap().take();
        if let Some(WriterHandle { tx, thread }) = handle {
            let inner = Arc::clone(&self.inner);
            let _ = tx.send(Box::new(move || inner.save_pending()));
            drop(tx);
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
    }

    pub fn reset_tree_positions(&self) -> Result<(), String> {
        self.save_objects(
            |desks| {
                let (path, mut objects) = desks
                    .to_save()
                    .ok_or("Desktop positions can’t be saved right now.")?;
                objects.reset_tree_positions();
                Ok(((path, objects), ()))
            },
            |desks, ()| {
                desks.reset_tree_positions();
                Ok(())
            },
        )
    }

    pub fn clear(
        &self,
        scope: SnowballScope<'_>,
        confirmed: Option<Snowballs>,
    ) -> Result<(), String> {
        let scope = OwnedScope::from_scope(scope);
        self.save_objects(
            move |desks| {
                let snapshot = scope.as_scope().prepare_removal(desks, confirmed)?;
                let expected = scope.as_scope().counts(desks);
                Ok((snapshot, (scope, expected)))
            },
            |desks, (scope, expected)| {
                if scope.as_scope().counts(desks) != expected {
                    return Err("The snowballs changed. Please try again.".into());
                }
                desks.clear(scope.as_scope());
                Ok(())
            },
        )
    }

    pub fn undo_on(&self, enabled: &[(String, [f64; 2])]) -> Result<Snowballs, String> {
        let enabled = enabled.to_vec();
        self.save_objects(
            move |desks| {
                let mut snapshot = None;
                match desks.undo_removal(&enabled, |pending| {
                    snapshot = Some(pending);
                    Err(String::new())
                }) {
                    Ok(_) => unreachable!("probe closure always declines commit"),
                    Err(err) => match snapshot {
                        Some(pending) => Ok((pending, enabled)),
                        None => Err(err),
                    },
                }
            },
            |desks, enabled| desks.undo_removal(&enabled, |_| Ok(())),
        )
    }

    fn queue_memory_edit(&self, edit: impl FnOnce(&mut Memories) -> bool + Send + 'static) -> bool {
        self.send_async(move |inner| {
            let Some((path, mut next)) = ({
                let state = inner.memory.lock().unwrap();
                state.path.clone().zip(state.profile.clone())
            }) else {
                return;
            };
            if !edit(&mut next) {
                return;
            }
            let save_result = next.save(&path);
            {
                let mut state = inner.memory.lock().unwrap();
                match save_result {
                    Ok(()) => {
                        state.visible = next.visible().cloned();
                        state.profile = Some(next);
                        state.error = None;
                    }
                    Err(e) => {
                        state.error = Some(format!("Couldn’t save your memory. {e}"));
                    }
                }
            }
            (inner.on_change)();
        })
    }

    pub fn offer_memory(
        &self,
        local_minutes: i64,
        balls: usize,
        style: SnowmanStyle,
        density: usize,
        drift: f32,
    ) {
        self.queue_memory_edit(move |cards| {
            cards.offer(local_minutes, balls, style, density, drift)
        });
    }

    pub fn edit_memory(&self, keep: bool) -> Result<(), String> {
        let shown = {
            let state = self.inner.memory.lock().unwrap();
            let shown = state.visible.clone().ok_or("There’s no memory to edit.")?;
            if state.path.is_none() || state.profile.is_none() {
                return Err("Memories are unavailable.".into());
            }
            shown
        };
        if !self.queue_memory_edit(move |cards| {
            // A second click on a disappearing offer must not discard the kept card below.
            if cards.visible() != Some(&shown) {
                return false;
            }
            if keep { cards.keep() } else { cards.forget() }
        }) {
            return Err("Memories are unavailable.".into());
        }
        Ok(())
    }

    pub fn set_hesper_active(&self, now: Duration, active: bool) {
        if let Some(schedule) = self.inner.hesper.lock().unwrap().schedule.as_mut() {
            schedule.set_active(now, active);
        }
    }

    pub fn set_hesper_enabled(&self, now: Duration, enabled: bool) {
        if let Some(schedule) = self.inner.hesper.lock().unwrap().schedule.as_mut() {
            schedule.set_enabled(now, enabled);
        }
    }

    pub fn hesper_toy(&self, now: Duration, key: &str) {
        if let Some(schedule) = self.inner.hesper.lock().unwrap().schedule.as_mut() {
            schedule.toy(now, key);
        }
    }

    #[cfg(test)]
    pub fn hesper_due(&self, now: Duration, day: i32) -> bool {
        self.inner
            .hesper
            .lock()
            .unwrap()
            .schedule
            .as_mut()
            .is_some_and(|schedule| schedule.due(now, day))
    }

    pub fn poll_hesper_ready(
        &self,
        now: Duration,
        calendar: Calendar,
        idle: Option<Duration>,
        activity: hesper_schedule::Activity,
    ) -> Option<Option<String>> {
        if !activity.allows_visit() {
            return None;
        }
        let mut state = self.inner.hesper.lock().unwrap();
        let schedule = state.schedule.as_mut()?;
        if !schedule.ready(now, calendar.day, idle) {
            return None;
        }
        Some(schedule.preferred().map(str::to_owned))
    }

    pub fn hesper_started(&self, now: Duration, calendar: Calendar) {
        let pending = {
            let mut state = self.inner.hesper.lock().unwrap();
            let Some(schedule) = state.schedule.as_mut() else {
                return;
            };
            let visits = schedule.started(now, calendar);
            state.path.clone().map(|path| (path, visits))
        };
        if let Some((path, visits)) = pending {
            self.send_async(move |_| {
                if let Err(e) = visits.save(&path) {
                    eprintln!("Cannot save Hesper's visit count: {e}");
                }
            });
        }
    }
}

impl Default for DesktopStore {
    fn default() -> Self {
        Self::new_store(None, false, None, 0, || {})
    }
}

impl Drop for DesktopStore {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use effects_core::hesper_schedule::Activity;
    use effects_core::ipc::Light;
    use effects_core::objects::{CatTarget, Outline, PICTURE, Saved};
    use effects_core::screens::Display;
    use effects_core::tree::TreeGift;
    use effects_core::{DENSITIES, WINDS};

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "mistle-win-objects-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn monitor(handle: u64, left: i32, top: i32, width: i32, height: i32, scale: f64) -> Monitor {
        let frame = PixelRect::from_xywh(left, top, width, height);
        Monitor {
            handle,
            frame,
            work_area: frame,
            scale,
            dpi_confirmed: true,
            primary: left == 0 && top == 0,
            display: Display {
                vendor: 0x10ac,
                model: 0x1234,
                serial: handle as u32,
                unit: handle as u32,
                id: handle as u32,
            },
        }
    }

    fn keyed(
        key: &str,
        handle: u64,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        scale: f64,
    ) -> KeyedMonitor {
        KeyedMonitor {
            monitor: monitor(handle, left, top, width, height, scale),
            key: key.to_owned(),
        }
    }

    #[test]
    fn captured_mouse_messages_can_leave_the_client_on_a_scaled_negative_display() {
        let screen = monitor(2, -1920, -1080, 1920, 1080, 1.5);
        let [x, y] = message_point(0xffa6_ffd3);
        assert_eq!([x, y], [-45, -90]);
        assert_eq!(
            screen.pixel_point_to_local(-1500 + x, -600 + y),
            [250., 260.]
        );
        assert_eq!(message_point(0x7fff_8000), [-32768, 32767]);
    }

    #[test]
    fn hit_area_to_pixel_rect_handles_scales_negative_coords_clipping_and_invalid_inputs() {
        let primary = monitor(1, 0, 0, 1920, 1080, 1.0);
        assert_eq!(
            hit_area_to_pixel_rect(&primary, Rect::new(10.2, 20.8, 30.1, 40.1)),
            Some(PixelRect::new(10, 20, 41, 61))
        );

        let scaled = monitor(2, 0, 0, 2880, 1620, 1.5);
        assert_eq!(
            hit_area_to_pixel_rect(&scaled, Rect::new(10.3, 20.1, 15.2, 12.4)),
            Some(PixelRect::new(15, 30, 39, 49))
        );

        let left_upper = monitor(3, -2880, -1620, 2880, 1620, 1.5);
        assert_eq!(
            hit_area_to_pixel_rect(&left_upper, Rect::new(10.3, 20.1, 15.2, 12.4)),
            Some(PixelRect::new(-2865, -1590, -2841, -1571))
        );

        // Partial overlap clips cleanly inside monitor.frame.
        assert_eq!(
            hit_area_to_pixel_rect(&left_upper, Rect::new(-20.0, 1070.0, 50.0, 30.0)),
            Some(PixelRect::new(-2880, -15, -2835, 0))
        );

        // Entirely outside monitor.frame returns None.
        assert_eq!(
            hit_area_to_pixel_rect(&primary, Rect::new(1920.0, 100.0, 20.0, 20.0)),
            None
        );
        assert_eq!(
            hit_area_to_pixel_rect(&primary, Rect::new(-50.0, 100.0, 50.0, 20.0)),
            None
        );

        // Zero, negative, and non-finite inputs return None.
        for bad in [
            Rect::new(10.0, 10.0, 0.0, 10.0),
            Rect::new(10.0, 10.0, 10.0, 0.0),
            Rect::new(10.0, 10.0, -5.0, 10.0),
            Rect::new(10.0, 10.0, 10.0, -5.0),
            Rect::new(f64::NAN, 10.0, 10.0, 10.0),
            Rect::new(10.0, f64::INFINITY, 10.0, 10.0),
            Rect::new(10.0, 10.0, f64::NAN, 10.0),
            Rect::new(10.0, 10.0, 10.0, f64::NEG_INFINITY),
        ] {
            assert_eq!(hit_area_to_pixel_rect(&primary, bad), None);
        }

        // Invalid monitor scale falls back to 1.0.
        let bad_scale = monitor(4, 100, 200, 800, 600, 0.0);
        assert_eq!(
            hit_area_to_pixel_rect(&bad_scale, Rect::new(10.0, 20.0, 30.0, 40.0)),
            Some(PixelRect::new(110, 220, 140, 260))
        );
    }

    #[test]
    fn snowball_screen_for_monitors_covers_single_mixed_dpi_off_disconnected_and_fallback() {
        let solo = [keyed("main", 1, 0, 0, 1920, 1080, 1.0)];
        assert_eq!(
            snowball_screen_for_monitors(&solo, None, &[], Some((420, 500))),
            Ok(("main".into(), 420.0))
        );
        assert_eq!(
            snowball_screen_for_monitors(&solo, None, &[], None),
            Err("Try again on a connected display.")
        );
        assert_eq!(
            snowball_screen_for_monitors(&solo, None, &[], Some((1920, 500))),
            Err("Try again on a connected display.")
        );

        let dual = [
            keyed("left", 1, -2880, 0, 2880, 1620, 1.5),
            keyed("right", 2, 0, 0, 1920, 1080, 1.0),
        ];
        // Pointer on left 150% monitor converts to monitor-local DIPs.
        assert_eq!(
            snowball_screen_for_monitors(&dual, None, &[], Some((-2580, 300))),
            Ok(("left".into(), 200.0))
        );
        // Requested left monitor with pointer inside it uses pointer x.
        assert_eq!(
            snowball_screen_for_monitors(&dual, Some("left"), &[], Some((-2580, 300))),
            Ok(("left".into(), 200.0))
        );
        // Requested right monitor with pointer on left falls back to right's DIP center.
        assert_eq!(
            snowball_screen_for_monitors(&dual, Some("right"), &[], Some((-2580, 300))),
            Ok(("right".into(), 960.0))
        );
        // Requested left monitor with no cursor falls back to left's DIP center (1920 / 2).
        assert_eq!(
            snowball_screen_for_monitors(&dual, Some("left"), &[], None),
            Ok(("left".into(), 960.0))
        );
        // Explicit screen turned off in Snow returns refusal.
        let off = vec!["left".to_owned()];
        assert_eq!(
            snowball_screen_for_monitors(&dual, Some("left"), &off, Some((-2580, 300))),
            Err("Turn on the selected display in Snow first.")
        );
        // Unspecified screen with cursor on an off display falls back to the first enabled monitor.
        assert_eq!(
            snowball_screen_for_monitors(&dual, None, &off, Some((-2580, 300))),
            Ok(("right".into(), 960.0))
        );
        assert_eq!(
            snowball_screen_for_monitors(&dual, None, &["right".to_owned()], Some((500, 300))),
            Ok(("left".into(), 960.0))
        );
        // Unspecified screen with every monitor turned off returns refusal.
        assert_eq!(
            snowball_screen_for_monitors(
                &dual,
                None,
                &["left".to_owned(), "right".to_owned()],
                Some((-2580, 300)),
            ),
            Err("Turn on a display in Snow first.")
        );
        // Disconnected screen returns refusal.
        assert_eq!(
            snowball_screen_for_monitors(&dual, Some("gone"), &[], Some((100, 100))),
            Err("The selected display is no longer connected.")
        );
    }

    #[test]
    fn hover_faded_object_windows_calendar_and_remove_prompt_helpers() {
        let a = HitArea {
            rect: Rect::new(10.0, 20.0, 30.0, 40.0),
            kind: HitKind::Object { front: false },
        };
        let b = HitArea {
            kind: HitKind::Object { front: true },
            ..a
        };
        assert!(hover_due(Some((a, 1.0)), Some(a), 1.1, 1.05));
        assert!(!hover_due(Some((a, 1.1)), Some(a), 1.2, 1.05));
        let hover_due = |last, area, now| hover_due(last, area, now, 0.);
        assert!(!hover_due(None, None, 0.0));
        assert!(hover_due(None, Some(a), 0.0));
        assert!(hover_due(Some((a, 0.0)), None, 0.1));
        assert!(!hover_due(Some((a, 1.0)), Some(a), 2.0));
        assert!(hover_due(Some((a, 1.0)), Some(a), 2.01));
        assert!(hover_due(Some((a, 1.0)), Some(b), 1.1));

        let mut params = *effects_render::Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0).params();
        params.fade_rect = [100.0, 50.0, 200.0, 150.0];
        params.fade = 0.5;
        assert!(!faded_at(&params, [150.0, 100.0]));
        params.fade = 1.0;
        assert!(faded_at(&params, [100.0, 50.0]));
        assert!(faded_at(&params, [300.0, 200.0]));
        assert!(!faded_at(&params, [99.5, 100.0]));
        assert!(!faded_at(&params, [150.0, 200.5]));

        let windows = [Window {
            id: 7,
            frame: Rect::new(0.0, 0.0, 400.0, 300.0),
            seen: 0.0,
        }];
        assert!(object_windows(ObjectLayer::Front, &windows).is_empty());
        assert_eq!(object_windows(ObjectLayer::Behind, &windows), &windows);
        assert_eq!(object_windows(ObjectLayer::Moving, &windows), &windows);

        let epoch = local_calendar_from_ymd(1970, 1, 1, 42);
        assert_eq!((epoch.day, epoch.unix_seconds), (0, 42));
        assert_eq!(local_calendar_from_ymd(1970, 1, 2, 0).day, 1);
        let feb28_leap = local_calendar_from_ymd(2024, 2, 28, 100);
        let feb29_leap = local_calendar_from_ymd(2024, 2, 29, 200);
        let mar01_leap = local_calendar_from_ymd(2024, 3, 1, 300);
        assert_eq!(feb29_leap.day, feb28_leap.day + 1);
        assert_eq!(mar01_leap.day, feb29_leap.day + 1);
        let feb28_common = local_calendar_from_ymd(2025, 2, 28, 0);
        let mar01_common = local_calendar_from_ymd(2025, 3, 1, 0);
        assert_eq!(mar01_common.day, feb28_common.day + 1);

        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 0,
                snowmen: 0
            }),
            "Remove snowballs and snowmen from this display?"
        );
        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 1,
                snowmen: 0
            }),
            "Remove 1 snowball from this display?"
        );
        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 3,
                snowmen: 0
            }),
            "Remove 3 snowballs from this display?"
        );
        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 0,
                snowmen: 1
            }),
            "Remove 1 snowman from this display?"
        );
        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 0,
                snowmen: 2
            }),
            "Remove 2 snowmen from this display?"
        );
        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 1,
                snowmen: 1
            }),
            "Remove 1 snowball and 1 snowman from this display?"
        );
        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 2,
                snowmen: 1
            }),
            "Remove 2 snowballs and 1 snowman from this display?"
        );
        assert_eq!(
            format_remove_prompt(Snowballs {
                loose: 1,
                snowmen: 4
            }),
            "Remove 1 snowball and 4 snowmen from this display?"
        );
    }

    #[test]
    fn shutdown_saves_a_box_released_either_side_of_the_last_frame() {
        for (stepped, sign_out) in [(true, false), (false, false), (false, true)] {
            let dir = TempDir::new("last-release");
            let store =
                DesktopStore::open(Some(dir.path().join("settings.json")), true, None, 1, || {});
            store.desk("A", [800., 500.], |desk, _, _, _| {
                desk.set_cozy_box(true);
                desk.step_on_desktop(1. / 30., None, &[]);
                let [x, y] = desk.cozy_box_base().unwrap();
                assert!(desk.grab([x, y - 12.], 0.));
                desk.drag([300., y - 12.], 0.1);
                desk.release(0.2);
                if stepped {
                    assert!(desk.step_on_desktop(1. / 30., None, &[]));
                }
            });
            if sign_out {
                store.flush();
            } else {
                store.shutdown();
            }
            let saved = Objects::load(&dir.path().join("objects.json"));
            assert_eq!(saved.cozy_box_x.get("A"), Some(&300.));
        }
    }

    #[test]
    fn shutdown_retries_an_edit_that_could_not_be_written() {
        let dir = TempDir::new("retry-write");
        let path = dir.path().join("objects.json");
        let store =
            DesktopStore::open(Some(dir.path().join("settings.json")), true, None, 1, || {});
        store.desk("A", [800., 500.], |desk, _, _, _| {
            desk.add(300.);
            assert!(desk.step_on_desktop(1. / 30., None, &[]));
        });
        let partial = path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        store.save_async();
        store.flush();
        assert!(store.objects_error().is_some());
        std::fs::remove_dir(&partial).unwrap();
        store.shutdown();
        assert_eq!(Objects::load(&path).screens["A"][0].x, 300.);
    }

    #[test]
    fn quitting_retries_a_write_that_fails_while_it_waits() {
        for sign_out in [true, false] {
            let dir = TempDir::new("retry-late");
            let store =
                DesktopStore::open(Some(dir.path().join("settings.json")), true, None, 1, || {});
            store.desk("A", [800., 500.], |desk, _, _, _| {
                desk.add(300.);
                assert!(desk.step_on_desktop(1. / 30., None, &[]));
            });
            let (writing, started) = mpsc::channel();
            store.send_async(move |inner| {
                inner.desktop.lock().unwrap().desks.take_write().unwrap();
                writing.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(50));
                inner.desktop.lock().unwrap().desks.write_failed();
            });
            started.recv().unwrap();
            if sign_out {
                store.flush();
            } else {
                store.shutdown();
            }
            let saved = Objects::load(&dir.path().join("objects.json"));
            assert_eq!(saved.screens["A"][0].x, 300.);
        }
    }

    #[test]
    fn desktop_store_save_async_preserves_offline_screens_and_recovers_backup() {
        let dir = TempDir::new("save-recover");
        let path = dir.path().join("objects.json");
        let mut original = Objects::default();
        original.tree_x.insert("B".into(), 450.0);
        original.screens.insert(
            "B".into(),
            vec![Saved {
                x: 260.0,
                radii: vec![22.0, 17.0],
            }],
        );
        original.save(&path).unwrap();
        std::fs::write(&path, b"broken").unwrap();

        let store =
            DesktopStore::open(Some(dir.path().join("settings.json")), true, None, 1, || {});
        assert!(store.objects_error().is_none());
        store.desk("A", [800.0, 500.0], |desk, _, _, _| desk.add(300.0));
        store.save_async();
        store.flush();

        let saved = Objects::load(&path);
        assert_eq!(saved.screens["B"], original.screens["B"]);
        assert_eq!(saved.tree_x, original.tree_x);
        assert_eq!(saved.screens["A"][0].x, 300.0);
        assert_eq!(
            std::fs::read(dir.path().join("objects.corrupt-0")).unwrap(),
            b"broken"
        );
        store.shutdown();
        store.flush();
    }

    #[test]
    fn desktop_store_corrupt_file_is_never_overwritten_until_reloaded() {
        let dir = TempDir::new("corrupt");
        let path = dir.path().join("objects.json");
        let settings = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"screens":{"#).unwrap();

        let store = DesktopStore::open(Some(settings.clone()), true, None, 1, || {});
        let error = store.objects_error().unwrap();
        assert!(error.contains("Couldn’t read"));

        let recovered = r#"{"tree_x":{"B":450},"screens":{"B":[{"x":260,"radii":[22,17]}]}}"#;
        std::fs::write(&path, recovered).unwrap();
        store.desk("A", [800.0, 500.0], |desk, _, _, _| desk.add(300.0));
        store.save_async();
        store.flush();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), recovered);
        assert_eq!(store.reset_tree_positions(), Err(error.clone()));
        assert_eq!(store.clear(SnowballScope::All, None), Err(error));
        assert_eq!(store.removal_counts("A").unwrap().0.loose, 1);
        store.shutdown();

        let reopened = DesktopStore::open(Some(settings), true, None, 1, || {});
        assert!(reopened.objects_error().is_none());
        reopened.desk("A", [800.0, 500.0], |desk, _, _, _| desk.add(300.0));
        reopened.save_async();
        reopened.flush();
        let after = Objects::load(&path);
        assert_eq!(after.tree_x["B"], 450.0);
        assert_eq!(after.screens["B"][0].radii, [22.0, 17.0]);
        assert_eq!(after.screens["A"][0].x, 300.0);
    }

    #[test]
    fn desktop_store_reset_tree_positions_and_error_notifications() {
        let dir = TempDir::new("reset-tree");
        let path = dir.path().join("objects.json");
        let original = r#"{"tree_x":{"A":200,"B":450},"tree_y":{"B":240},"screens":{"B":[{"x":123,"radii":[24,16]}]}}"#;
        std::fs::write(&path, original).unwrap();
        let initial = Objects::load(&path);

        let changes = Arc::new(AtomicUsize::new(0));
        let on_change_count = Arc::clone(&changes);
        let store = DesktopStore::open(
            Some(dir.path().join("settings.json")),
            true,
            None,
            1,
            move || {
                on_change_count.fetch_add(1, Ordering::Relaxed);
            },
        );
        store.desk("A", [800.0, 500.0], |_, _, _, _| {});

        // Failed reset sets objects_error, notifies on_change, and leaves disk/memory intact.
        let partial = path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        assert!(store.reset_tree_positions().is_err());
        assert!(store.objects_error().is_some());
        assert_eq!(changes.load(Ordering::Relaxed), 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::remove_dir(&partial).unwrap();

        // A later save clears objects_error without leaking the failed reset.
        store.desk("A", [800.0, 500.0], |desk, _, _, _| desk.add(300.0));
        store.save_async();
        store.flush();
        assert!(store.objects_error().is_none());
        assert_eq!(changes.load(Ordering::Relaxed), 2);
        let after = Objects::load(&path);
        assert_eq!(after.tree_x, initial.tree_x);
        assert_eq!(after.tree_y, initial.tree_y);
        assert_eq!(after.screens["B"], initial.screens["B"]);
        assert_eq!(after.screens["A"][0].x, 300.0);

        store.reset_tree_positions().unwrap();
        assert_eq!(changes.load(Ordering::Relaxed), 3);
        let reset = Objects::load(&path);
        assert!(reset.tree_x.is_empty() && reset.tree_y.is_empty());
        assert_eq!(reset.screens, after.screens);
    }

    #[test]
    fn desktop_store_save_objects_releases_desktop_lock_during_disk_write() {
        let dir = TempDir::new("unlock-during-save");
        let store =
            DesktopStore::open(Some(dir.path().join("settings.json")), true, None, 1, || {});
        store.desk("A", [800.0, 500.0], |desk, _, _, _| desk.add(300.0));

        let store_for_writer = Arc::clone(&store);
        let unlocked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&unlocked);
        store
            .save_objects_with(
                |desks| {
                    let (path, mut objects) = desks
                        .to_save()
                        .ok_or("Desktop positions can’t be saved right now.")?;
                    objects.reset_tree_positions();
                    Ok(((path, objects), ()))
                },
                move |snapshot| {
                    // Accessing `desk` inside the writer closure would deadlock if `inner.desktop`
                    // remained locked across disk `sync_all()`.
                    let count =
                        store_for_writer.desk("A", [800.0, 500.0], |desk, _, _, _| desk.count());
                    assert_eq!(count, 1);
                    flag.store(true, Ordering::Relaxed);
                    write_objects(snapshot)
                },
                |desks, ()| {
                    desks.reset_tree_positions();
                    Ok(())
                },
            )
            .unwrap();
        assert!(unlocked.load(Ordering::Relaxed));
    }

    #[test]
    fn desktop_store_clear_and_undo_round_trip() {
        let dir = TempDir::new("clear-undo");
        let path = dir.path().join("objects.json");
        let mut original = Objects::default();
        original.screens.insert(
            "A".into(),
            vec![Saved {
                x: 123.0,
                radii: vec![24.0, 16.0],
            }],
        );
        original.screens.insert(
            "B".into(),
            vec![Saved {
                x: 400.0,
                radii: vec![10.0],
            }],
        );
        original.tree_x.insert("A".into(), 200.0);
        original.tree_x.insert("B".into(), 450.0);
        original.tree_y.insert("B".into(), 240.0);
        original.save(&path).unwrap();

        let store =
            DesktopStore::open(Some(dir.path().join("settings.json")), true, None, 1, || {});
        store.desk("A", [800.0, 500.0], |_, _, _, _| {});

        let keys = vec!["A".to_owned(), "B".to_owned()];
        let both_total = Snowballs {
            loose: 1,
            snowmen: 1,
        };
        let snapshot = store.snowballs(keys);
        assert_eq!(snapshot.total, both_total);
        assert_eq!(snapshot.snowman, Some(vec![24.0, 16.0]));
        assert_eq!(
            snapshot.per_screen,
            vec![
                (
                    "A".into(),
                    Snowballs {
                        loose: 0,
                        snowmen: 1
                    }
                ),
                (
                    "B".into(),
                    Snowballs {
                        loose: 1,
                        snowmen: 0
                    }
                ),
            ]
        );
        let other = store.snowballs(vec!["C".to_owned()]);
        assert_eq!(other.per_screen, [("C".into(), Snowballs::default())]);
        assert_eq!(other.total, both_total);
        assert!(other.snowman.is_none());

        let here = SnowballScope::Screen("A");
        let (local, total) = store.removal_counts("A").unwrap();
        assert_ne!(local, total);
        assert!(store.removal_counts("empty").is_none());

        let partial = path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        assert!(store.clear(SnowballScope::Screen("empty"), None).is_err());
        assert!(store.clear(here, Some(total)).is_err());
        assert!(store.objects_error().is_none());

        let err = store.clear(here, None).unwrap_err();
        assert_eq!(store.objects_error().as_ref(), Some(&err));
        assert_eq!(store.removal_counts("A"), Some((local, total)));
        std::fs::remove_dir(&partial).unwrap();

        store.clear(here, Some(local)).unwrap();
        assert!(store.objects_error().is_none());
        assert!(store.removal_counts("A").is_none());
        let mut expected = original;
        expected.screens.remove("A");
        assert_eq!(Objects::load(&path), expected);

        let enabled = [("A".to_owned(), [800.0, 500.0])];
        std::fs::create_dir(&partial).unwrap();
        assert!(store.undo_on(&enabled).is_err());
        assert_eq!(store.undo_counts()["A"], local);
        std::fs::remove_dir(&partial).unwrap();

        let restored = store.undo_on(&enabled).unwrap();
        assert_eq!(restored, local);
        assert_eq!(Objects::load(&path).screens["A"][0].radii, [24.0, 16.0]);
        assert!(store.undo_counts().is_empty());

        store.clear(SnowballScope::All, None).unwrap();
        assert_eq!(store.undo_counts().len(), 2);
        store.desk("A", [800.0, 500.0], |desk, _, _, _| desk.add(250.0));
        assert!(store.discard_edited_removal());
        assert!(store.undo_counts().is_empty());

        store.clear(SnowballScope::All, None).unwrap();
        assert!(!store.undo_counts().is_empty());
        store.forget_removal();
        assert!(store.undo_counts().is_empty());
    }

    #[test]
    fn desktop_store_settings_top_insets_and_cat_cancel() {
        let store = DesktopStore::open(None, false, None, 1, || {});
        assert_eq!(store.layer(), ObjectLayer::Behind);

        let plain_tree = Tree {
            enabled: true,
            star: true,
            plain: true,
            ..Tree::default()
        };
        store.set_objects(plain_tree, 125, ObjectLayer::Front, SnowmanStyle::Beanie);
        assert_eq!(store.layer(), ObjectLayer::Front);
        store.set_top_insets(vec![("A".into(), 50.0)]);

        let (tree, layer, style, scale) =
            store.desk("A", [800.0, 250.0], |desk, tree, layer, style| {
                (tree, layer, style, desk.tree_scale())
            });
        assert!(!tree.star);
        assert_eq!(layer, ObjectLayer::Front);
        assert_eq!(style, SnowmanStyle::Beanie);
        assert_eq!(scale, 1.0);
        let scale_b = store.desk("B", [800.0, 250.0], |desk, _, _, _| desk.tree_scale());
        assert_eq!(scale_b, 1.25);

        let outline = Outline {
            rows: [u128::MAX; PICTURE[1]],
            corner: [244.0, 425.0],
            axes: [[1.0, 0.0], [0.0, 1.0]],
        };
        let target = CatTarget::new([300.0, 480.0], [800.0, 500.0], outline);
        store.desk("A", [800.0, 500.0], |desk, _, _, _| {
            desk.set_cat(Some(target));
            assert!(desk.grab([300.0, 448.0], 1.0));
        });
        assert!(store.holding());
        assert!(!store.cancel_cat(Some("B")));
        assert!(store.holding());
        assert!(store.cancel_cat(Some("A")));
        assert!(!store.holding());
    }

    #[test]
    fn the_tree_makes_room_for_the_boxes_shown() {
        let store = DesktopStore::open(None, false, None, 1, || {});
        let stands = |gifts, plain| {
            let tree = Tree {
                enabled: true,
                plain,
                ..Tree::default()
            };
            store.set_objects(tree, 100, ObjectLayer::default(), SnowmanStyle::default());
            store.set_tree_gifts(gifts);
            store.desk("A", [800.0, 500.0], |desk, _, _, _| {
                let bar = Rect::new(20.0, 420.0, 760.0, 80.0);
                desk.step_on_desktop(1.0, Some(bar), &[]);
                desk.tree_base()
            })
        };
        let far = TreeGifts::new(true, &[TreeGift { style: 3, x: -12.0 }]);
        assert_eq!(stands(TreeGifts::default(), false), Some([113.0, 420.0]));
        assert_eq!(stands(far, false), Some([137.0, 420.0]));
        assert_eq!(stands(far, true), Some([113.0, 420.0]));
    }

    #[test]
    fn desktop_store_memory_offer_keep_forget_and_error_handling() {
        let dir = TempDir::new("memory");
        let settings = dir.path().join("settings.json");
        let memory_path = dir.path().join("memory.json");
        let changes = Arc::new(AtomicUsize::new(0));
        let on_change_count = Arc::clone(&changes);

        let store = DesktopStore::open(Some(settings.clone()), true, None, 1, move || {
            on_change_count.fetch_add(1, Ordering::Relaxed);
        });
        assert!(store.memory().is_none());
        assert!(store.memory_error().is_none());
        assert_eq!(
            store.edit_memory(true),
            Err("There’s no memory to edit.".into())
        );

        store.offer_memory(8 * 60, 2, SnowmanStyle::Beanie, 2, WINDS[1].1.drift);
        store.flush();
        let offered = store.memory().expect("memory offered");
        assert!(!offered.kept);
        assert_eq!(offered.balls, 2);
        assert_eq!(offered.light, Light::Morning);
        assert_eq!(offered.style, SnowmanStyle::Beanie);
        assert_eq!(changes.load(Ordering::Relaxed), 1);

        // Keep the offered card, and verify a back-to-back forget snapshotting the same offered
        // card does not accidentally delete the newly kept card.
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        assert!(store.send_async(move |_| {
            let _ = gate_rx.recv();
        }));
        store.edit_memory(true).unwrap();
        store.edit_memory(false).unwrap();
        drop(gate_tx);
        store.flush();
        let kept = store.memory().expect("kept card survives stale forget");
        assert!(kept.kept);
        assert_eq!(changes.load(Ordering::Relaxed), 2);

        // Failed save sets memory_error and keeps the last committed card visible.
        let partial = memory_path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        store.edit_memory(false).unwrap();
        store.flush();
        assert!(store.memory_error().is_some());
        assert_eq!(store.memory(), Some(kept));
        std::fs::remove_dir(&partial).unwrap();

        // Successful forget clears memory and memory_error on disk too.
        store.edit_memory(false).unwrap();
        store.flush();
        assert!(store.memory().is_none());
        assert!(store.memory_error().is_none());
        assert!(Memories::recover(&memory_path).unwrap().visible().is_none());
        store.shutdown();

        // Corrupt memory.json reports memory_error and stays untouched.
        let bad_dir = TempDir::new("memory-corrupt");
        let bad_memory = bad_dir.path().join("memory.json");
        std::fs::write(&bad_memory, "{").unwrap();
        let bad_store = DesktopStore::open(
            Some(bad_dir.path().join("settings.json")),
            true,
            None,
            1,
            || {},
        );
        assert!(
            bad_store
                .memory_error()
                .unwrap()
                .contains("Couldn’t read your memory.")
        );
        bad_store.offer_memory(12 * 60, 2, SnowmanStyle::Plain, 0, 0.0);
        bad_store.flush();
        assert_eq!(std::fs::read_to_string(&bad_memory).unwrap(), "{");
    }

    #[test]
    fn desktop_store_hesper_schedule_and_visits_persistence() {
        let dir = TempDir::new("hesper");
        let settings = dir.path().join("settings.json");
        let visits_path = dir.path().join("visits.json");
        let today = local_calendar_from_ymd(2026, 12, 19, 1_797_700_000);
        let free = Activity {
            power_allows: true,
            event_running: false,
            window_held: false,
            object_held: false,
        };
        let busy = Activity {
            object_held: true,
            ..free
        };

        let store = DesktopStore::open(Some(settings.clone()), true, Some(today), 7, || {});
        store.set_hesper_active(Duration::ZERO, true);
        let sec = Duration::from_secs(1);
        store.hesper_toy(sec, "left");
        assert!(store.hesper_due(sec, today.day));

        // Busy activity or missing/short idle blocks readiness.
        assert_eq!(
            store.poll_hesper_ready(sec, today, Some(Duration::from_secs(180)), busy),
            None
        );
        assert_eq!(store.poll_hesper_ready(sec, today, None, free), None);
        assert_eq!(
            store.poll_hesper_ready(sec, today, Some(Duration::from_secs(180)), free),
            Some(Some("left".to_owned()))
        );

        // Recording a visit persists visits.json and enforces the restart gap across relaunches.
        store.hesper_started(sec, today);
        store.flush();
        assert!(visits_path.is_file());
        assert!(!store.hesper_due(sec, today.day));

        // Disabling Hesper clears pending opportunities.
        store.set_hesper_enabled(Duration::from_secs(30 * 60), false);
        store.hesper_toy(Duration::from_secs(31 * 60), "right");
        assert!(!store.hesper_due(Duration::from_secs(31 * 60), today.day));
        store.shutdown();

        // Reopening 60 seconds later still respects the 25-minute gap loaded from visits.json.
        let shortly_after = Calendar {
            day: today.day,
            unix_seconds: today.unix_seconds + 60,
        };
        let reopened = DesktopStore::open(Some(settings), true, Some(shortly_after), 9, || {});
        reopened.set_hesper_active(Duration::ZERO, true);
        reopened.hesper_toy(sec, "left");
        assert!(!reopened.hesper_due(sec, shortly_after.day));
        // After the remaining 24-minute gap elapses, the visit becomes due.
        let after_gap = Duration::from_secs(25 * 60);
        reopened.hesper_toy(after_gap, "left");
        assert!(reopened.hesper_due(after_gap, shortly_after.day));
        assert_eq!(
            reopened.poll_hesper_ready(
                after_gap,
                shortly_after,
                Some(Duration::from_secs(180)),
                free,
            ),
            Some(Some("left".to_owned()))
        );
        reopened.shutdown();

        // Corrupt visits.json leaves Hesper schedule disabled without overwriting the file.
        let bad_dir = TempDir::new("hesper-corrupt");
        let bad_visits = bad_dir.path().join("visits.json");
        std::fs::write(&bad_visits, "{").unwrap();
        let bad_store = DesktopStore::open(
            Some(bad_dir.path().join("settings.json")),
            true,
            Some(today),
            7,
            || {},
        );
        bad_store.set_hesper_active(Duration::ZERO, true);
        bad_store.hesper_toy(sec, "left");
        assert!(!bad_store.hesper_due(sec, today.day));
        bad_store.hesper_started(sec, today);
        bad_store.flush();
        assert_eq!(std::fs::read_to_string(&bad_visits).unwrap(), "{");
    }
}
