//! Changes from the control panel and Home update the running effects, saved settings and
//! both interfaces together on the main thread.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::render::{Event as DesktopEvent, FULL_WIND};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use effects_core::crash::Reports;
use effects_core::effects_break::{Clock, MAX_MINUTES};
use effects_core::ipc::server::{Client, Event, Server};
use effects_core::ipc::{self, Command, DockSupport, Message, State};
use effects_core::memory::Memories;
use effects_core::objects::{SnowballScope, SnowballState};
use effects_core::panel::{Action, State as PanelState, Status};
use effects_core::recipe::Recipe;
use effects_core::wallpaper::MotionScene;
use effects_core::weather::{Automatic, Chosen, Weather};
use effects_core::{
    CatCoat, DEFAULT_FPS, DEFAULT_WIND, DEFAULT_WINDOW_SNOW, DENSITIES, FRAME_RATES, Settings,
    WINDS, tr, tr_with,
};
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSScreen, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{
    NSArray, NSBundle, NSDate, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer, NSURL,
};
use objc2_quartz_core::CACurrentMediaTime;

/// Live choices, including previews, shared with the renderer and newly attached screens.
pub(crate) static WEATHER: Mutex<Chosen> = Mutex::new(Chosen::DEFAULT);
pub(crate) static FPS: AtomicU32 = AtomicU32::new(DEFAULT_FPS);
pub(crate) static CLEAN: AtomicBool = AtomicBool::new(false);
pub(crate) static WINDOW_SNOW: AtomicU8 = AtomicU8::new(DEFAULT_WINDOW_SNOW);
pub(crate) static PLOW_AUTO: AtomicBool = AtomicBool::new(false);
pub(crate) static COZY_BOX: AtomicBool = AtomicBool::new(false);
pub(crate) static CAT_PURR: AtomicBool = AtomicBool::new(false);
static CAT_SIZE: AtomicU16 = AtomicU16::new(100);
static CAT_ENABLED: AtomicBool = AtomicBool::new(false);
static CAT_COAT: AtomicU8 = AtomicU8::new(CatCoat::Ginger as u8);
/// The saved profile never picked a wind, so the default breeze rests over the day.
pub(crate) static RESTING_WIND: AtomicBool = AtomicBool::new(false);
/// The share of a wind that doesn't rest, as `f32` bits.
pub(crate) static HELD_WIND: AtomicU32 = AtomicU32::new(FULL_WIND);

pub(crate) fn cat_settings() -> (bool, CatCoat) {
    let coat = match CAT_COAT.load(Relaxed) {
        n if n == CatCoat::Grey as u8 => CatCoat::Grey,
        n if n == CatCoat::Black as u8 => CatCoat::Black,
        n if n == CatCoat::White as u8 => CatCoat::White,
        _ => CatCoat::Ginger,
    };
    (CAT_ENABLED.load(Relaxed), coat)
}

/// How many times as large as in her rig she is drawn.
pub(crate) fn cat_size() -> f64 {
    f64::from(CAT_SIZE.load(Relaxed)) / 100.
}

pub(crate) fn cat_unavailable() {
    if CAT_ENABLED.swap(false, Relaxed) {
        COZY_BOX.store(false, Relaxed);
        CAT_PURR.store(false, Relaxed);
        crate::hit::hide_cozy_box();
        crate::hit::cancel_cat(None);
        crate::render::remove_cat();
        publish();
    }
}

/// How often, and how many times, to look whether Accessibility was granted after asking.
const TRUST_CHECK: Duration = Duration::from_secs(2);
const TRUST_CHECKS: u32 = 300;

/// Weather a client shows without saving it. A memory and a recipe share this one slot.
#[derive(Clone, Debug, PartialEq)]
struct Preview {
    client: Client,
    density: Option<usize>,
    wind: PreviewWind,
    recipe: Option<ipc::RecipeTrial>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PreviewWind {
    Keep,
    Rest,
    Preset(usize),
}

struct Control {
    /// As the agent runs them: command-line choices may differ from the saved file.
    settings: Settings,
    break_timer: Option<Retained<NSTimer>>,
    /// Where changes are saved; `None` while measuring.
    path: Option<PathBuf>,
    /// Excludes command-line overrides and retains unsaved changes for the next write.
    saved: Result<Settings, String>,
    settings_error: Option<String>,
    memories: Option<Arc<Mutex<Memories>>>,
    memory: Option<ipc::Memory>,
    memory_error: Option<String>,
    objects_error: Option<String>,
    library: Rc<crate::wallpaper::Library>,
    wallpaper_blocker: Option<String>,
    wallpaper_changing: bool,
    unconfirmed_wallpaper: Option<crate::wallpaper::Pending>,
    deferred_desktop: Option<bool>,
    quit_after_wallpaper: bool,
    server: Option<Server>,
    preview: Option<Preview>,
    /// The automatic weather since it was turned on.
    automatic: Option<Automatic>,
    status: PanelState,
    power_saving: bool,
    last_broadcast: Option<SnowballState>,
    reports: Option<Reports>,
}

impl Control {
    fn arm_break(&mut self) {
        if let Some(timer) = self.break_timer.take() {
            timer.invalidate();
        }
        let Some(current) = self.settings.effects_break else {
            return;
        };
        let date = NSDate::dateWithTimeIntervalSince1970(current.until_ms as f64 / 1000.);
        let fire = RcBlock::new(|_: NonNull<NSTimer>| check_break());
        // Common modes keep the deadline live during event tracking.
        let timer = unsafe {
            let timer = NSTimer::initWithFireDate_interval_repeats_block(
                NSTimer::alloc(),
                &date,
                0.,
                false,
                &fire,
            );
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };
        self.break_timer = Some(timer);
    }

    fn status(&self) -> Status {
        self.status
            .status(self.settings_error.is_some(), self.objects_error.is_some())
            .over(&self.settings)
    }
}

thread_local! {
    static CONTROL: RefCell<Option<Control>> = const { RefCell::new(None) };
    static TRUST_LEFT: Cell<u32> = const { Cell::new(0) };
}

fn with<T>(f: impl FnOnce(&mut Control) -> T) -> Option<T> {
    CONTROL.with(|c| c.borrow_mut().as_mut().map(f))
}

/// Starts from `settings`. With a `path`, saves changes there and listens beside it for Home.
pub(crate) fn install(settings: Settings, path: Option<PathBuf>) -> std::io::Result<()> {
    crate::login::refresh();
    let server = path
        .as_deref()
        .map(|path| {
            let socket = path.with_file_name("agent.sock");
            // Each client has its own reader. Let it wait here while the main queue is busy.
            let heard = |_: &Server, event| DispatchQueue::main().exec_sync(move || heard(event));
            crate::ipc::listen(&socket, heard)
        })
        .transpose()?;
    // Never write a fallback over a file recovered while this session was running.
    let saved = path
        .as_deref()
        .map_or_else(|| Ok(Settings::default()), Settings::recover)
        .map_err(|e| {
            tr_with("Couldn't read your settings. Check the file and restart Mistle to save changes. {0}", &[&e])
        });
    let memories = path
        .as_ref()
        .map(|p| Memories::recover(&p.with_file_name("memory.json")))
        .transpose();
    let memory_error = memories.as_ref().err().map(|e| {
        tr_with(
            "Couldn’t read your memory. Check memory.json and restart Mistle. {0}",
            &[&e],
        )
    });
    let memories = memories.ok().flatten();
    crate::render::hesper::install(path.as_deref(), settings.hesper_auto());
    FPS.store(settings.fps(), Relaxed);
    CONTROL.with(|c| {
        *c.borrow_mut() = Some(Control {
            settings,
            break_timer: None,
            path,
            settings_error: saved.as_ref().err().cloned(),
            memory: memories.as_ref().and_then(Memories::visible).cloned(),
            memories: memories.map(|cards| Arc::new(Mutex::new(cards))),
            memory_error,
            objects_error: None,
            saved,
            library: Rc::new(crate::wallpaper::Library::bundled()),
            wallpaper_blocker: None,
            wallpaper_changing: false,
            unconfirmed_wallpaper: None,
            deferred_desktop: None,
            quit_after_wallpaper: false,
            server,
            preview: None,
            automatic: None,
            status: PanelState::Starting,
            power_saving: false,
            last_broadcast: None,
            reports: None,
        })
    });
    show();
    Ok(())
}

pub(crate) fn start_reports() {
    with(|c| c.reports = c.path.as_deref().and_then(crate::crash::install));
}

pub(crate) fn finish_reports() {
    if let Some(reports) = with(|c| c.reports.take()).flatten() {
        let _ = reports.finish();
    }
}

pub(crate) fn flush_settings() {
    if with(|c| c.settings_error.is_some() && c.saved.is_ok()) == Some(true) {
        let _ = save(|_| {});
    }
}

/// The settings as the agent runs them.
pub(crate) fn settings() -> Settings {
    with(|c| c.settings.clone()).unwrap_or_default()
}

pub(crate) fn status() -> Status {
    with(|c| c.status()).unwrap_or_else(|| PanelState::Starting.status(false, false))
}

fn break_clock() -> Clock {
    // Darwin's monotonic clock includes sleep and survives agent restarts.
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let uptime = (unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) } == 0)
        .then(|| Duration::new(time.tv_sec as u64, time.tv_nsec as u32));
    Clock::new(SystemTime::now(), uptime)
}

pub(crate) fn check_break() {
    let Some((settings, changed)) = with(|c| {
        let previous = c.settings.effects_break?;
        c.settings.check_break(break_clock());
        c.arm_break();
        Some((
            c.settings.clone(),
            c.settings.effects_break != Some(previous),
        ))
    })
    .flatten() else {
        return;
    };
    if settings.effects_break.is_none() {
        crate::pause::set_by_user(&settings);
    }
    if changed {
        let _ = save(|saved| saved.effects_break = settings.effects_break);
        publish();
    }
    crate::menu::refresh(&settings);
}

pub(crate) fn animated_wallpaper() -> Option<(Rc<crate::wallpaper::Library>, Settings)> {
    with(|c| {
        let s = &c.settings;
        (s.wallpaper
            && s.wallpaper_motion()
            && MotionScene::from_id(s.scene()).is_some()
            && !c.wallpaper_changing)
            .then(|| (c.library.clone(), s.clone()))
    })
    .flatten()
}

/// Carries out `command`, from the panel or from Home's client `from`. [`heard`] sees to the login
/// item itself.
pub(crate) fn apply(command: Command, from: Option<Client>) -> Result<(), String> {
    let mtm = MainThreadMarker::new().expect("main thread");
    command.check_screen(|key| {
        NSScreen::screens(mtm)
            .iter()
            .any(|s| crate::screen_key(&s) == key)
    })?;
    let command = match command {
        Command::HoldWind { share: None } => Command::HoldWind {
            share: Some(crate::render::shown_share()),
        },
        command => command,
    };
    if matches!(
        command,
        Command::SetWallpaper { .. } | Command::SetWallpaperScene { .. }
    ) {
        let result = change_wallpaper(mtm, &command);
        refresh_wallpaper(mtm);
        publish();
        return result;
    }
    if command == Command::Quit {
        if with(|c| c.wallpaper_changing) == Some(true) {
            return Err(tr("Wait for the wallpaper change to finish before quitting.").into());
        }
        NSApplication::sharedApplication(mtm).terminate(None);
        return Ok(());
    }
    if command == Command::EndHesperVisit {
        crate::render::end_visit();
        return Ok(());
    }
    // Desktop actions never edit settings.json.
    let target = |screen: Option<String>| {
        with(|c| crate::hit::snowball_screen(mtm, screen.as_deref(), &c.settings.screens_off))
            .ok_or(tr("Mistle isn’t running."))?
    };
    match command {
        Command::CheckForUpdates => return crate::updates::check(),
        Command::SetAutomaticChecks { on } => return crate::updates::set_automatic(on),
        Command::SetCatEnabled { enabled } if enabled == cat_settings().0 => return Ok(()),
        Command::SetCatCoat { coat } if coat == cat_settings().1 => return Ok(()),
        Command::MakeSnowball { screen } => {
            let (key, x) = target(screen)?;
            crate::render::add_snowball(key, x, from);
            return Ok(());
        }
        Command::StackSnowballs { screen } => {
            let (key, _) = target(screen)?;
            crate::render::stack_snowballs(key, from);
            return Ok(());
        }
        Command::SeparateSnowman { screen } => {
            let (key, _) = target(screen)?;
            crate::render::separate_snowman(key, from);
            return Ok(());
        }
        Command::RemoveSnowballs {
            all,
            screen,
            confirmed,
        } => {
            if all {
                if screen.is_some() {
                    return Err(tr("Choose one display or all displays.").into());
                }
                return crate::hit::clear(SnowballScope::All, confirmed);
            }
            let (key, _) = target(screen)?;
            return crate::hit::clear(SnowballScope::Screen(&key), confirmed);
        }
        Command::UndoRemoveSnowballs => {
            let enabled = crate::hit::enabled_screens(mtm, &settings().screens_off);
            return crate::hit::undo_on(&enabled);
        }
        Command::DismissCrashReport { report_ms } => {
            with(|c| {
                if let Some(reports) = &mut c.reports {
                    reports
                        .dismiss(report_ms)
                        .map_err(|e| tr_with("Couldn’t dismiss the report. {0}", &[&e]))?;
                }
                Ok::<_, String>(())
            })
            .ok_or(tr("Mistle isn’t running."))??;
            publish();
            return Ok(());
        }
        Command::KeepMemory | Command::ForgetMemory => {
            let shown = with(|c| c.memory.clone())
                .flatten()
                .ok_or(tr("There’s no memory to edit."))?;
            return edit_memory(move |cards| {
                // A second click on a disappearing offer must not discard the kept card below.
                if cards.visible() != Some(&shown) {
                    return false;
                }
                if command == Command::KeepMemory {
                    cards.keep()
                } else {
                    cards.forget()
                }
            });
        }
        _ => {}
    }
    if matches!(command, Command::RunSnowplow | Command::InviteHesper) {
        if !crate::pause::event_available() {
            return Err(tr("Wait for snow to resume on a display, then try again.").into());
        }
        let request = if matches!(command, Command::RunSnowplow) {
            DesktopEvent::Plow
        } else {
            DesktopEvent::Hesper
        };
        if crate::render::event().admits(request)? {
            crate::render::start_event(request, from);
        }
        return Ok(());
    }
    // The scene goes first, through the wallpaper; if it can't change, nothing else does.
    if let Command::ApplyRecipe { code } = &command {
        let scene = Recipe::decode(code)?.scene;
        if settings().scene() != scene {
            change_wallpaper(mtm, &Command::SetWallpaperScene { scene })?;
            refresh_wallpaper(mtm);
        }
    }
    let now = break_clock();
    let (settings, resting_trial) = with(|c| -> Result<_, String> {
        let previous_break = c.settings.effects_break;
        let resting_trial = preview_wind(c.preview.as_ref()) == PreviewWind::Rest;
        c.settings.apply_shown(&command, now, resting_trial)?;
        if previous_break != c.settings.effects_break {
            c.arm_break();
        }
        c.preview = next_preview(c.preview.take(), &command, from);
        Ok((c.settings.clone(), resting_trial))
    })
    .ok_or_else(|| tr("Mistle isn’t running.").to_owned())??;
    if command.invalidates_snowball_undo() {
        crate::hit::forget_removal();
    }
    if matches!(command, Command::SetFps { .. } | Command::ResetEffects) {
        FPS.store(settings.fps(), Relaxed);
        crate::render::set_fps(settings.fps() as f32);
    }
    let mut result = Ok(());
    match &command {
        Command::SetLanguage { language } => crate::speak(*language),
        Command::SetTreeGifts { gifts } => crate::render::set_tree_gifts(*gifts),
        Command::ResetTreePositions => result = crate::hit::reset_tree_positions(),
        Command::SetFlakeMode { .. }
        | Command::SetFlakeSize { .. }
        | Command::ApplyRecipe { .. }
        | Command::ResetEffects => {
            crate::render::set_flakes(settings.flake_mode(), settings.flake_size());
        }
        Command::SetPaused { .. } | Command::StartBreak { .. } | Command::EndBreak => {
            crate::pause::set_by_user(&settings);
        }
        Command::SetHesperAuto { enabled } => crate::render::hesper::enable(*enabled),
        Command::SetWallpaperMotion { .. } => crate::pause::refresh_motion(),
        Command::SetDockSupport { on } => {
            crate::dock::support(mtm, *on, *on);
            if *on && !crate::ax::on() && TRUST_LEFT.replace(TRUST_CHECKS) == 0 {
                wait_for_trust();
            }
        }
        Command::SetScreen { .. } => crate::pause::set_off(&settings.screens_off),
        _ => {}
    }
    if !matches!(
        command,
        Command::Preview { .. }
            | Command::EndPreview
            | Command::PreviewRecipe { .. }
            | Command::ResetTreePositions
            | Command::Refresh
    ) {
        result = save(|saved| {
            saved
                .apply_shown(&command, now, resting_trial)
                .expect("validated command");
        });
    }
    show();
    publish();
    result
}

pub(crate) fn offer_memory(
    now: SystemTime,
    balls: usize,
    style: effects_core::SnowmanStyle,
    weather: &Weather,
) {
    let minutes = crate::render::local_minutes(now).floor() as i64;
    let (density, drift) = (weather.presets.0, weather.wind.drift);
    let _ = edit_memory(move |cards| cards.offer(minutes, balls, style, density, drift));
}

/// Only the serial writer touches the full profile. AppKit shows its last committed card.
fn edit_memory(edit: impl FnOnce(&mut Memories) -> bool + Send + 'static) -> Result<(), String> {
    let (path, profile) = with(|c| {
        Some((
            c.path.as_ref()?.with_file_name("memory.json"),
            c.memories.clone()?,
        ))
    })
    .flatten()
    .ok_or(tr("Memories are unavailable."))?;
    crate::hit::WRITES.exec_async(move || {
        let mut cards = profile.lock().unwrap();
        let mut next = cards.clone();
        if !edit(&mut next) {
            return;
        }
        let error = match next.save(&path) {
            Ok(()) => {
                *cards = next;
                None
            }
            Err(e) => Some(tr_with("Couldn’t save your memory. {0}", &[&e])),
        };
        let visible = cards.visible().cloned();
        drop(cards);
        DispatchQueue::main().exec_async(move || {
            with(|c| {
                c.memory = visible;
                c.memory_error = error;
            });
            publish();
        });
    });
    Ok(())
}

/// A failed wallpaper save must never be retried implicitly with an unrelated setting.
fn persist_wallpaper(next: &Settings) -> Result<(), String> {
    with(|c| {
        let path = c
            .path
            .as_ref()
            .ok_or(tr("Wallpaper settings are unavailable."))?;
        let mut disk = c.saved.clone()?;
        let copy = |s: &mut Settings| {
            s.wallpaper = next.wallpaper;
            s.wallpaper_scene.clone_from(&next.wallpaper_scene);
            s.wallpaper_before.clone_from(&next.wallpaper_before);
        };
        copy(&mut disk);
        disk.save(path)
            .map_err(|e| tr_with("Couldn't save wallpaper settings. {0}", &[&e]))?;
        c.saved = Ok(disk);
        copy(&mut c.settings);
        if c.settings_error.take().is_some() {
            crate::menu::show_status(c.status());
        }
        Ok(())
    })
    .unwrap_or_else(|| Err(tr("Mistle isn’t running.").into()))
}

type WallpaperChange = (Rc<crate::wallpaper::Library>, Settings, Settings);

/// The refusals that come before anything changes.
fn plan_wallpaper(command: &Command) -> Result<WallpaperChange, String> {
    if with(|c| c.wallpaper_changing) == Some(true) {
        return Err(tr("Please wait for the current wallpaper change to finish.").into());
    }
    let (library, old) =
        with(|c| (c.library.clone(), c.settings.clone())).ok_or(tr("Mistle isn’t running."))?;
    let mut next = old.clone();
    next.apply(command)?;
    if (next.wallpaper || matches!(command, Command::SetWallpaperScene { .. }))
        && !library.scenes.iter().any(|id| id == next.scene())
    {
        return Err(tr("The selected scene is missing from this build.").into());
    }
    Ok((library, old, next))
}

/// Terminates immediately, or once an in-flight wallpaper change settles or times out.
pub(crate) fn quit(mtm: MainThreadMarker) {
    if defer_quit() {
        return;
    }
    NSApplication::sharedApplication(mtm).terminate(None);
}

fn defer_quit() -> bool {
    with(|c| {
        if c.wallpaper_changing {
            c.quit_after_wallpaper = true;
            true
        } else {
            false
        }
    }) == Some(true)
}

#[derive(Debug, PartialEq, Eq)]
enum AfterWallpaper {
    Quit,
    Sync(bool),
    Idle,
}

fn finish_wallpaper_wait(left: crate::wallpaper::Pending) -> AfterWallpaper {
    with(|c| {
        c.wallpaper_changing = false;
        if c.quit_after_wallpaper {
            c.quit_after_wallpaper = false;
            c.deferred_desktop = None;
            c.unconfirmed_wallpaper = None;
            return AfterWallpaper::Quit;
        }
        let deferred = c.deferred_desktop.take();
        // Only retry a late confirmation while still on the same Space.
        c.unconfirmed_wallpaper = (!left.is_empty() && deferred.is_none()).then_some(left);
        match deferred {
            Some(screens_changed) => AfterWallpaper::Sync(screens_changed),
            None => AfterWallpaper::Idle,
        }
    })
    .unwrap_or(AfterWallpaper::Idle)
}

/// If macOS confirmed a previous wallpaper change after the 2 s poll ended, finish clearing
/// its confirmed restore records while we are still on that Space.
fn reconcile_unconfirmed(mtm: MainThreadMarker) {
    let Some(pending) = with(|c| c.unconfirmed_wallpaper.take()).flatten() else {
        return;
    };
    let mut next = settings();
    let left = pending.check(mtm, &mut next);
    if next.wallpaper_before != settings().wallpaper_before
        && let Err(message) = persist_wallpaper(&next)
    {
        wallpaper_error(message);
    }
    if !left.is_empty() {
        with(|c| c.unconfirmed_wallpaper = Some(left));
    }
}

fn change_wallpaper(mtm: MainThreadMarker, command: &Command) -> Result<(), String> {
    if with(|c| c.wallpaper_changing) != Some(true) {
        reconcile_unconfirmed(mtm);
    }
    let (library, old, next) = plan_wallpaper(command)?;
    if matches!(command, Command::SetWallpaperScene { .. }) && !next.wallpaper {
        return persist_wallpaper(&next);
    }
    with(|c| c.unconfirmed_wallpaper = None);
    let mut pending = crate::wallpaper::Pending::default();
    let result = library.change(mtm, &old, next, persist_wallpaper, &mut pending);
    if !pending.is_empty() {
        with(|c| {
            c.wallpaper_changing = true;
            c.wallpaper_blocker = None;
        });
        wait_for_wallpaper(pending, 40);
    }
    crate::pause::refresh_motion();
    result
}

fn wallpaper_error(message: String) {
    eprintln!("{message}");
    if let Some(server) = with(|c| c.server.clone()).flatten() {
        server.broadcast(&Message::Error { message });
    }
}

/// Check only during a transition, for at most two seconds. Never block AppKit.
fn wait_for_wallpaper(pending: crate::wallpaper::Pending, checks: u32) {
    let when = DispatchTime::try_from(Duration::from_millis(50)).expect("short delay");
    let _ = DispatchQueue::main().after(when, move || {
        let mtm = MainThreadMarker::new().expect("main queue");
        let mut next = settings();
        let left = pending.check(mtm, &mut next);
        if !left.is_empty() && checks > 1 {
            wait_for_wallpaper(pending, checks - 1);
            return;
        }
        if next.wallpaper_before != settings().wallpaper_before
            && let Err(message) = persist_wallpaper(&next)
        {
            wallpaper_error(message);
        }
        let quitting = with(|c| c.quit_after_wallpaper) == Some(true);
        if !left.is_empty() {
            let message = tr("macOS couldn’t confirm the wallpaper change. Check your desktop.");
            if quitting {
                eprintln!("{message}");
            } else {
                wallpaper_error(message.into());
            }
        }
        match finish_wallpaper_wait(left) {
            AfterWallpaper::Quit => NSApplication::sharedApplication(mtm).terminate(None),
            AfterWallpaper::Sync(screens_changed) => sync_wallpaper(mtm, screens_changed),
            AfterWallpaper::Idle => {
                crate::pause::refresh_motion();
                refresh_wallpaper(mtm);
                publish();
            }
        }
    });
}

fn refresh_wallpaper(mtm: MainThreadMarker) {
    if with(|c| c.wallpaper_changing) == Some(true) {
        return;
    }
    reconcile_unconfirmed(mtm);
    if let Some((library, settings)) =
        with(|c| (!c.wallpaper_changing).then(|| (c.library.clone(), c.settings.clone()))).flatten()
    {
        let blocker = library.blocker(mtm, settings);
        with(|c| c.wallpaper_blocker = blocker);
    }
}

/// A launch or Space switch can expose an outstanding restore or a picture Mistle left behind when
/// it was moved, but is never a request to put our scene on another desktop.
fn wallpaper_request(s: &Settings, refresh: bool) -> Option<bool> {
    if s.wallpaper {
        refresh.then_some(true)
    } else {
        (!s.wallpaper_before.0.is_empty()).then_some(false)
    }
}

pub(crate) fn desktop_changed() {
    with(|c| c.unconfirmed_wallpaper = None);
    sync_wallpaper(MainThreadMarker::new().expect("main thread"), false);
}

pub(crate) fn screens_changed(mtm: MainThreadMarker) {
    sync_wallpaper(mtm, true);
}

fn sync_wallpaper(mtm: MainThreadMarker, screens_changed: bool) {
    let refresh = screens_changed
        || with(|c| c.settings.wallpaper.then(|| c.library.clone()))
            .flatten()
            .is_some_and(|library| library.moved(mtm));
    let Some((request, clients)) = with(|c| {
        if c.wallpaper_changing {
            c.deferred_desktop = Some(screens_changed || c.deferred_desktop == Some(true));
            return None;
        }
        c.server.as_ref().map(|server| {
            (
                wallpaper_request(&c.settings, refresh),
                server.has_clients(),
            )
        })
    })
    .flatten() else {
        return;
    };
    if let Some(on) = request
        && let Err(message) = change_wallpaper(mtm, &Command::SetWallpaper { on })
    {
        wallpaper_error(message);
    }
    crate::pause::refresh_motion();
    if clients {
        refresh_wallpaper(mtm);
        publish();
    }
}

/// Changes the saved file, unless measuring: only what `edit` changes, so command-line choices
/// stay out of it.
fn save(edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
    with(|c| {
        let Some(path) = &c.path else { return Ok(()) };
        let saved = c.saved.as_mut().map_err(|e| e.clone())?;
        edit(saved);
        let result = saved.save(path).map_err(|e| {
            eprintln!("saving settings to {}: {e}", path.display());
            tr_with(
                "Couldn't save your settings. Changes may be lost when Mistle quits. {0}",
                &[&e],
            )
        });
        let changed = c.settings_error.is_some() != result.is_err();
        c.settings_error = result.as_ref().err().cloned();
        if changed {
            crate::menu::show_status(c.status());
        }
        result
    })
    .unwrap_or(Ok(()))
}

/// The latest weather choice wins over any preview, and a new preview replaces the old one.
fn next_preview(
    current: Option<Preview>,
    command: &Command,
    from: Option<Client>,
) -> Option<Preview> {
    let index = |name: &str, presets: Vec<String>| presets.iter().position(|p| p == name);
    let density = |name: &str| index(name, ipc::names(&DENSITIES));
    let wind =
        |name: &str| index(name, ipc::names(&WINDS)).map_or(PreviewWind::Keep, PreviewWind::Preset);
    match command {
        Command::Preview {
            density: d,
            wind: w,
        } => from.map(|client| Preview {
            client,
            density: d.as_deref().and_then(density),
            wind: w.as_deref().map_or(PreviewWind::Keep, wind),
            recipe: None,
        }),
        Command::PreviewRecipe { code } => {
            let recipe = Recipe::decode(code).ok()?;
            from.map(|client| Preview {
                client,
                density: density(&recipe.density),
                wind: if recipe.wind_resting {
                    PreviewWind::Rest
                } else {
                    wind(&recipe.wind)
                },
                recipe: Some(ipc::RecipeTrial {
                    code: recipe.code(),
                    recipe,
                }),
            })
        }
        Command::EndPreview => current.filter(|p| Some(p.client) != from),
        Command::SetDensity { .. }
        | Command::SetWind { .. }
        | Command::RestWind
        | Command::HoldWind { .. }
        | Command::SetSnowfall { .. }
        | Command::SetAutomaticWeather { .. }
        | Command::ApplyRecipe { .. }
        | Command::ResetEffects => None,
        _ => current,
    }
}

fn preview_wind(preview: Option<&Preview>) -> PreviewWind {
    preview.map_or(PreviewWind::Keep, |p| p.wind)
}

/// Only a saved profile rests the wind: one that never picked a wind, or a preview of a recipe
/// that lets it rest. A measurement keeps the wind it was given.
fn rests(saving: bool, settings: &Settings, preview: Option<&Preview>) -> bool {
    saving
        && match preview_wind(preview) {
            PreviewWind::Keep => settings.wind.is_none(),
            PreviewWind::Rest => true,
            PreviewWind::Preset(_) => false,
        }
}

fn shown_wind(settings: &Settings, preview: Option<&Preview>) -> usize {
    match preview_wind(preview) {
        PreviewWind::Keep => settings.wind(),
        PreviewWind::Rest => DEFAULT_WIND,
        PreviewWind::Preset(wind) => wind,
    }
}

/// A preview shows its own weather, as choosing it would.
fn shown_weather(
    settings: &Settings,
    preview: Option<&Preview>,
    automatic: Option<Automatic>,
) -> Chosen {
    let density = preview.and_then(|p| p.density);
    Chosen {
        density: density.unwrap_or(settings.density()),
        wind: shown_wind(settings, preview),
        snowfall: density.is_some() || settings.snowfall(),
        automatic: automatic.filter(|_| preview.is_none()),
        preview: preview.is_some(),
    }
}

/// The share of a wind that doesn't rest: what Keep Steady froze, unless a preview shows a wind.
fn held_share(settings: &Settings, preview: Option<&Preview>) -> u32 {
    let keep = preview_wind(preview) == PreviewWind::Keep;
    let held = settings.held_share().filter(|_| keep);
    held.map_or(FULL_WIND, f32::to_bits)
}

pub(crate) fn remember_displays(keys: effects_core::screens::DisplayKeys) {
    with(|c| c.settings.display_keys = keys.clone());
    if let Err(error) = save(|saved| saved.display_keys = keys) {
        eprintln!("{error}");
    }
}

/// Puts the settings, or a preview, on screen and in the panel.
fn show() {
    let Some((settings, preview, saving, automatic)) = with(|c| {
        c.automatic = Automatic::follow(
            c.automatic,
            c.settings.automatic_weather,
            CACurrentMediaTime(),
        );
        (
            c.settings.clone(),
            c.preview.clone(),
            c.path.is_some(),
            c.automatic,
        )
    }) else {
        return;
    };
    let preview = preview.as_ref();
    *WEATHER.lock().unwrap() = shown_weather(&settings, preview, automatic);
    RESTING_WIND.store(rests(saving, &settings, preview), Relaxed);
    HELD_WIND.store(held_share(&settings, preview), Relaxed);
    CLEAN.store(settings.keep_windows_clean, Relaxed);
    WINDOW_SNOW.store(settings.window_snow(), Relaxed);
    PLOW_AUTO.store(settings.snowplow_auto.unwrap_or(false), Relaxed);
    CAT_COAT.store(settings.cat_coat() as u8, Relaxed);
    let enabled = settings.cat_enabled() && crate::snow::cat_available();
    CAT_PURR.store(enabled && settings.cat_purr(), Relaxed);
    CAT_SIZE.store(settings.cat_size(), Relaxed);
    let show_box = enabled && settings.cozy_box();
    if COZY_BOX.swap(show_box, Relaxed) && !show_box {
        crate::hit::hide_cozy_box();
        if enabled {
            crate::render::remove_cozy_box();
        }
    }
    if CAT_ENABLED.swap(enabled, Relaxed) && !enabled {
        crate::hit::cancel_cat(None);
        crate::render::remove_cat();
    }
    crate::hit::update_cat_label(&settings);
    crate::hit::set_objects(
        settings.tree(),
        settings.tree_size(),
        settings.object_layer(),
        settings.snowman_style(),
    );
    crate::hit::set_tree_gifts(settings.tree_gifts());
    crate::ambient::set_motion(
        settings.wallpaper_motion_level(),
        settings.wallpaper_motion_details(),
    );
    crate::menu::show_status(status());
    crate::menu::refresh(&settings);
}

pub(crate) fn send_error(from: Option<Client>, reason: &'static str) {
    if let Some(client) = from
        && let Some(server) = with(|c| c.server.clone()).flatten()
    {
        server.send(
            client,
            &Message::Error {
                message: reason.into(),
            },
        );
    }
}

/// The render queue can reject a request after the panel or IPC handler
/// has returned. Only the client that made the request should see the error.
pub(crate) fn event_failed(from: Option<Client>, request: DesktopEvent, reason: &'static str) {
    if from.is_some() {
        send_error(from, reason);
    } else {
        let asked = match request {
            DesktopEvent::Hesper => Action::Invite,
            _ => Action::Plow,
        };
        crate::menu::refused(asked, reason);
    }
}

pub(crate) fn event_changed() {
    crate::menu::refresh_panel();
    publish();
}

pub(crate) fn set_objects_error(error: Option<String>) -> bool {
    if let Some(line) = with(|c| {
        if c.objects_error == error {
            return None;
        }
        c.objects_error = error;
        Some(c.status())
    })
    .flatten()
    {
        crate::menu::show_status(line);
        return true;
    }
    false
}

/// The panel's status line or a screen's pause reason changed.
pub(crate) fn show_status(status: PanelState, reasons_changed: bool) {
    if let Some(line) =
        with(|c| (std::mem::replace(&mut c.status, status) != status).then(|| c.status())).flatten()
    {
        crate::menu::show_status(line);
        event_changed();
    } else if reasons_changed {
        event_changed();
    }
}

/// An action or settle can change the postcard snowman even if the counts stay the same.
pub(crate) fn snowballs_changed() {
    crate::menu::refresh_panel();
    if with(|c| c.server.as_ref().is_some_and(Server::has_clients)) != Some(true) {
        crate::hit::undo_counts();
        return;
    }
    let mtm = MainThreadMarker::new().expect("main thread");
    let keys: Vec<String> = NSScreen::screens(mtm)
        .iter()
        .map(|screen| crate::screen_key(&screen))
        .collect();
    let now = crate::hit::snowballs(keys);
    if with(|c| c.last_broadcast.as_ref() != Some(&now)) == Some(true) {
        publish();
    }
}

pub(crate) fn set_power_saving(saving: bool) {
    let Some((was, status)) = with(|c| (std::mem::replace(&mut c.power_saving, saving), c.status))
    else {
        return;
    };
    if was == saving {
        return;
    }
    crate::pause::set_power_saving(saving);
    // A changed status already published the new power state.
    if with(|c| c.status) == Some(status) {
        publish();
    }
}

/// Tells every client of Home how things stand.
pub(crate) fn publish() {
    publish_objects(None);
}

pub(crate) fn publish_objects(restored: Option<ipc::Snowballs>) {
    if let Some((server, mut state)) = with(|c| {
        let server = c.server.as_ref().filter(|s| s.has_clients())?;
        let (state, objects) = state(c);
        c.last_broadcast = Some(objects);
        Some((server.clone(), state))
    })
    .flatten()
    {
        state.restored_snowballs = restored;
        server.broadcast(&Message::State(Box::new(state)));
    }
}

fn state(c: &Control) -> (State, SnowballState) {
    let mtm = MainThreadMarker::new().expect("main thread");
    let screens = NSScreen::screens(mtm);
    let keys: Vec<String> = screens.iter().map(|s| crate::screen_key(&s)).collect();
    let objects = crate::hit::snowballs(keys);
    let s = &c.settings;
    let cat_available = crate::snow::cat_available();
    let login = crate::login::current();
    let event = crate::render::event();
    let available = crate::pause::event_available();
    let state = State {
        version: ipc::VERSION,
        language: Some(s.language),
        densities: ipc::names(&DENSITIES),
        winds: ipc::names(&WINDS),
        frame_rates: FRAME_RATES.to_vec(),
        density: DENSITIES[s.density()].0.into(),
        wind: WINDS[s.wind()].0.into(),
        flake_mode: Some(s.flake_mode()),
        flake_size: Some(s.flake_size()),
        snowfall: Some(s.snowfall()),
        automatic_weather: Some(s.automatic_weather),
        fps: s.fps(),
        paused: s.effects_paused(),
        break_max_minutes: Some(MAX_MINUTES),
        break_until_ms: s.effects_break.map(|b| b.until_ms),
        paused_manually: s.effects_break.map(|_| s.paused),
        status: c.status().line(),
        settings_error: match (&c.settings_error, &c.memory_error) {
            (Some(settings), Some(memory)) => Some(format!("{settings}\n{memory}")),
            (settings, memory) => settings.clone().or_else(|| memory.clone()),
        },
        dock_support: if !crate::dock::supported() {
            DockSupport::Off
        } else if crate::ax::on() {
            DockSupport::Exact
        } else {
            DockSupport::Estimated
        },
        keep_windows_clean: s.keep_windows_clean,
        window_snow: Some(s.window_snow()),
        tree: Some(s.tree()),
        tree_gifts: Some(s.tree_gifts()),
        tree_size: Some(s.tree_size()),
        object_layer: Some(s.object_layer()),
        snowman_style: Some(s.snowman_style()),
        snowplow_auto: Some(s.snowplow_auto.unwrap_or(false)),
        snowplow_running: Some(event == DesktopEvent::Plow),
        snowplow_available: Some(available && event != DesktopEvent::Hesper),
        cat_enabled: cat_available.then(|| s.cat_enabled()),
        cozy_box: cat_available.then(|| s.cozy_box()),
        cat_purr: cat_available.then(|| s.cat_purr()),
        cat_size: cat_available.then(|| s.cat_size()),
        cat_coat: cat_available.then(|| s.cat_coat()),
        cat_name: cat_available.then(|| s.cat_name().to_owned()),
        cat_default_name: cat_available.then(|| effects_core::cat::DEFAULT_CAT_NAME.to_owned()),
        cat_name_limit: cat_available.then_some(effects_core::cat::CAT_NAME_LIMIT),
        hesper_auto: Some(s.hesper_auto()),
        hesper_running: Some(event == DesktopEvent::Hesper),
        hesper_available: Some(available && event != DesktopEvent::Plow),
        screens: screens
            .iter()
            .zip(&objects.per_screen)
            .map(|(screen, (key, counts))| {
                let on = !s.screens_off.contains(key);
                let paused_reason = on
                    .then(|| crate::pause::paused_reason(key))
                    .flatten()
                    .map(str::to_owned);
                ipc::Screen {
                    on,
                    name: screen.localizedName().to_string(),
                    key: key.clone(),
                    paused_reason,
                    snowballs: Some(*counts),
                    undo_snowballs: objects.undo.get(key).copied(),
                }
            })
            .collect(),
        previewing: c.preview.is_some(),
        recipe: Some(Recipe::of(s).code()),
        recipe_trial: c.preview.as_ref().and_then(|p| p.recipe.clone()),
        wallpaper: s.wallpaper,
        wallpaper_available: !c.library.scenes.is_empty(),
        wallpaper_scenes: c.library.scenes.clone(),
        wallpaper_scene: (!c.library.scenes.is_empty()).then(|| s.scene().to_owned()),
        wallpaper_blocker: c.wallpaper_blocker.clone(),
        wallpaper_changing: c.wallpaper_changing.then_some(true),
        wallpaper_motion: Some(s.wallpaper_motion()),
        wallpaper_motion_level: Some(s.wallpaper_motion_level()),
        wallpaper_motion_details: Some(s.wallpaper_motion_details()),
        wallpaper_motion_scenes: Some(
            c.library
                .scenes
                .iter()
                .filter(|id| MotionScene::from_id(id).is_some())
                .cloned()
                .collect(),
        ),
        updates: crate::updates::state(),
        launch_at_login: login.as_ref().is_some_and(|item| item.enabled),
        launch_at_login_available: login.is_some(),
        launch_at_login_requires_approval: login.map(|item| item.requires_approval),
        power_saving: c.power_saving,
        wind_resting: Some(RESTING_WIND.load(Relaxed)),
        wind_held: Some(s.held_share().is_some()),
        snowballs: Some(objects.total),
        snowman: objects.snowman.clone(),
        memory: c.memory.clone(),
        objects_error: c.objects_error.clone(),
        undo_snowballs: (!objects.undo.is_empty()).then(|| ipc::Snowballs {
            loose: objects.undo.values().map(|counts| counts.loose).sum(),
            snowmen: objects.undo.values().map(|counts| counts.snowmen).sum(),
        }),
        restored_snowballs: None,
        crash_report_ms: c.reports.as_ref().and_then(Reports::unreviewed),
        wallpaper_restore_keys: Some(s.wallpaper_before.keys()),
        applied: None,
    };
    (state, objects)
}

fn private_state(c: &mut Control) -> State {
    let (state, objects) = state(c);
    // A private reply can see a change that reverses before its notice arrives.
    if c.last_broadcast.as_ref() != Some(&objects) {
        c.last_broadcast = None;
    }
    state
}

fn heard(event: Event) {
    let Some(server) = with(|c| c.server.clone()).flatten() else {
        return;
    };
    match event {
        Event::Joined(client) | Event::Said(client, Command::Refresh) => {
            refresh_wallpaper(MainThreadMarker::new().expect("main thread"));
            crate::login::refresh();
            if let Some(state) = with(private_state) {
                server.send(client, &Message::State(Box::new(state)));
            }
        }
        // The answer can take macOS seconds.
        Event::Said(client, command @ Command::SetLaunchAtLogin { on }) => {
            crate::login::set(on, move |result| answer(client, command, result));
        }
        Event::Said(client, command) => {
            let result = apply(command.clone(), Some(client));
            answer(client, command, result);
        }
        Event::Left(client) => {
            let ended = with(|c| c.preview.take_if(|p| p.client == client).is_some());
            if ended == Some(true) {
                show();
                publish();
            }
        }
    }
}

/// Tells `client` what went wrong with its `command`, or that a step of the removal guide is over.
/// A broadcast can precede a failed save, so only this acknowledges it.
fn answer(client: Client, command: Command, result: Result<(), String>) {
    let step = matches!(
        command,
        Command::SetLaunchAtLogin { on: false }
            | Command::SetWallpaper { on: false }
            | Command::SetPaused { paused: true }
    );
    let message = match result {
        Err(message) => Message::Error { message },
        Ok(()) if step => {
            let Some(mut state) = with(private_state) else {
                return;
            };
            state.applied = Some(command);
            Message::State(Box::new(state))
        }
        Ok(()) => return,
    };
    if let Some(server) = with(|c| c.server.clone()).flatten() {
        server.send(client, &message);
    }
}

/// After asking for Accessibility, takes up the exact Dock once it is granted.
fn wait_for_trust() {
    let when = DispatchTime::try_from(TRUST_CHECK).expect("short delay");
    let _ = DispatchQueue::main().after(when, move || {
        let checks = TRUST_LEFT.take();
        if !crate::dock::supported() || crate::ax::on() {
            return;
        }
        if crate::ax::trusted() {
            let mtm = MainThreadMarker::new().expect("main queue");
            crate::dock::support(mtm, true, false);
        } else if checks > 1 {
            TRUST_LEFT.set(checks - 1);
            wait_for_trust();
        }
    });
}

/// Home, inside the agent's bundle; none when the agent runs on its own, as from `cargo run`.
fn home() -> Option<Retained<NSURL>> {
    let path = format!(
        "{}/Contents/Helpers/Home.app",
        NSBundle::mainBundle().bundlePath()
    );
    std::path::Path::new(&path)
        .exists()
        .then(|| NSURL::fileURLWithPath(&NSString::from_str(&path)))
}

pub(crate) fn close_home() {
    let Some(url) = home() else { return };
    for app in NSWorkspace::sharedWorkspace().runningApplications() {
        if app.bundleURL().as_deref() == Some(&url) {
            app.terminate();
        }
    }
}

pub(crate) fn has_home() -> bool {
    home().is_some()
}

/// Opens Home, on its first-run tour if `tour`.
pub(crate) fn open_home(tour: bool) -> bool {
    let Some(url) = home() else {
        return false;
    };
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(true);
    if tour {
        config.setArguments(&NSArray::from_retained_slice(&[NSString::from_str(
            "--tour",
        )]));
    }
    NSWorkspace::sharedWorkspace()
        .openApplicationAtURL_configuration_completionHandler(&url, &config, None);
    true
}

/// Shows the first-run tour, once, when there is a Home to show it in.
pub(crate) fn tour_once() {
    let due = with(|c| c.path.is_some() && !c.settings.toured) == Some(true);
    if due && open_home(true) {
        with(|c| c.settings.toured = true);
        let _ = save(|saved| saved.toured = true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expired_break_is_removed_from_the_profile_without_saving_overrides() {
        let dir = std::env::temp_dir().join(format!("mistle-expired-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut disk = Settings::default();
        disk.set_fps(20);
        disk.paused = true;
        disk.apply_at(
            &Command::StartBreak { minutes: 10 },
            Clock::new(SystemTime::UNIX_EPOCH, None),
        )
        .unwrap();
        disk.save(&path).unwrap();
        let mut live = Settings::load(&path);
        live.set_fps(60);
        install(live, Some(path.clone())).unwrap();
        check_break();
        assert_eq!(settings().fps(), 60);
        assert!(settings().paused && settings().effects_break.is_none());
        disk.effects_break = None;
        assert_eq!(Settings::load(&path), disk);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn object_warnings_are_independent_of_settings_and_pause() {
        install(Settings::default(), None).unwrap();
        with(|c| c.status = PanelState::Paused);
        assert!(set_objects_error(Some("Couldn’t save".into())));
        assert!(!set_objects_error(Some("Couldn’t save".into())));
        assert_eq!(
            with(|c| c.status().line()).unwrap(),
            "Paused. Objects not saved"
        );
        with(|c| c.settings_error = Some("Settings".into()));
        set_objects_error(Some("Disk full".into()));
        with(|c| {
            assert_eq!(c.objects_error.as_deref(), Some("Disk full"));
            assert_eq!(c.status().line(), "Paused. Settings and objects not saved");
        })
        .unwrap();
        set_objects_error(None);
        assert_eq!(
            with(|c| c.status().line()).unwrap(),
            "Paused. Settings not saved"
        );
    }

    #[test]
    fn motion_requires_an_enabled_scene_and_a_finished_desktop_change() {
        install(Settings::default(), None).unwrap();
        assert!(animated_wallpaper().is_none());
        with(|c| c.settings.wallpaper = true);
        assert!(animated_wallpaper().is_some());
        with(|c| c.wallpaper_changing = true);
        assert!(animated_wallpaper().is_none());
        with(|c| {
            c.wallpaper_changing = false;
            c.settings.wallpaper_motion = Some(false);
        });
        assert!(animated_wallpaper().is_none());
        for id in effects_core::wallpaper::SCENES {
            with(|c| {
                c.settings.wallpaper_scene = Some(id.into());
                c.settings.wallpaper_motion = Some(true);
            });
            assert_eq!(animated_wallpaper().unwrap().1.scene(), id);
            with(|c| c.wallpaper_changing = true);
            assert!(animated_wallpaper().is_none());
            with(|c| {
                c.wallpaper_changing = false;
                c.settings.wallpaper_motion = Some(false);
            });
            assert!(animated_wallpaper().is_none());
        }
    }

    #[test]
    fn a_recipe_whose_scene_cannot_change_is_refused_before_anything_changes() {
        install(Settings::default(), None).unwrap();
        let before = settings();
        let mut recipe = Recipe::of(&before);
        recipe.scene = effects_core::wallpaper::SCENES[1].into();
        assert_ne!(recipe.scene, before.scene());
        let code = recipe.code();
        let scene = Command::SetWallpaperScene {
            scene: Recipe::decode(&code).unwrap().scene,
        };
        // The test binary bundles no wallpapers.
        assert_eq!(
            plan_wallpaper(&scene).err().as_deref(),
            Some("The selected scene is missing from this build.")
        );
        with(|c| c.wallpaper_changing = true);
        assert_eq!(
            plan_wallpaper(&scene).err().as_deref(),
            Some("Please wait for the current wallpaper change to finish.")
        );
        assert_eq!(settings(), before);
    }

    fn preview(wind: PreviewWind) -> Preview {
        Preview {
            client: 1,
            density: None,
            wind,
            recipe: None,
        }
    }

    #[test]
    fn only_an_untouched_saved_wind_rests() {
        let mut s = Settings::default();
        let calm = preview(PreviewWind::Preset(0));
        assert!(rests(true, &s, None));
        assert!(!rests(false, &s, None));
        assert!(!rests(true, &s, Some(&calm)));
        s.set_wind(1);
        assert!(!rests(true, &s, None));
        assert!(rests(true, &s, Some(&preview(PreviewWind::Rest))));
        assert_eq!(shown_wind(&s, Some(&calm)), 0);
    }

    #[test]
    fn a_preview_shows_its_own_weather_over_an_automatic_or_a_clear_one() {
        let run = Automatic::follow(None, true, 0.0);
        let mut s = Settings::default();
        s.apply(&Command::SetAutomaticWeather { on: true }).unwrap();
        assert_eq!(shown_weather(&s, None, run).automatic, run);
        let windy = preview(PreviewWind::Preset(3));
        let shown = shown_weather(&s, Some(&windy), run);
        assert_eq!((shown.automatic, shown.wind), (None, 3));

        s.apply(&Command::SetSnowfall { on: false }).unwrap();
        assert!(!shown_weather(&s, None, run).snowfall);
        assert!(!shown_weather(&s, Some(&windy), run).snowfall);
        let heavy = Preview {
            density: Some(3),
            ..windy
        };
        let shown = shown_weather(&s, Some(&heavy), run);
        assert!(shown.snowfall);
        assert_eq!(shown.density, 3);
    }

    #[test]
    fn keeping_a_resting_recipe_holds_the_breeze_on_screen() {
        let mut s = Settings::default();
        s.set_wind(3);
        let trial = preview(PreviewWind::Rest);
        let shown = shown_wind(&s, Some(&trial));
        s.apply_shown(
            &Command::HoldWind { share: Some(0.4) },
            Clock::new(SystemTime::UNIX_EPOCH, None),
            trial.wind == PreviewWind::Rest,
        )
        .unwrap();
        assert_eq!(s.wind(), shown);
        assert_eq!(s.held_share(), Some(0.4));
    }

    #[test]
    fn a_held_breeze_keeps_its_share_until_a_preview_shows_a_wind() {
        let mut s = Settings::default();
        assert_eq!(held_share(&s, None), FULL_WIND);
        s.apply(&Command::HoldWind { share: Some(0.4) }).unwrap();
        assert!(!rests(true, &s, None));
        assert_eq!(held_share(&s, None), 0.4_f32.to_bits());
        assert_eq!(
            held_share(&s, Some(&preview(PreviewWind::Keep))),
            0.4_f32.to_bits()
        );
        for wind in [PreviewWind::Preset(3), PreviewWind::Rest] {
            assert_eq!(held_share(&s, Some(&preview(wind))), FULL_WIND);
        }
        s.wind = None;
        assert_eq!(held_share(&s, None), FULL_WIND);
    }

    #[test]
    fn weather_choices_end_a_preview_and_a_recipe_takes_the_memory_slot() {
        let memory = Command::Preview {
            density: Some("Heavy".into()),
            wind: Some("Calm".into()),
        };
        let tried = next_preview(None, &memory, Some(1)).unwrap();
        assert_eq!(
            (tried.density, tried.wind),
            (Some(3), PreviewWind::Preset(0))
        );
        assert_eq!(next_preview(None, &memory, None), None);
        for choice in [
            Command::SetDensity {
                name: "Light".into(),
            },
            Command::SetWind {
                name: "Windy".into(),
            },
            Command::RestWind,
            Command::HoldWind { share: Some(0.5) },
            Command::SetSnowfall { on: false },
            Command::SetAutomaticWeather { on: true },
            Command::ResetEffects,
        ] {
            assert_eq!(
                next_preview(Some(tried.clone()), &choice, None),
                None,
                "{choice:?}"
            );
        }
        let unrelated = Command::SetFps { fps: 60 };
        assert_eq!(
            next_preview(Some(tried.clone()), &unrelated, None),
            Some(tried.clone())
        );
        assert_eq!(
            next_preview(Some(tried.clone()), &Command::EndPreview, Some(2)),
            Some(tried.clone())
        );
        assert_eq!(
            next_preview(Some(tried.clone()), &Command::EndPreview, Some(1)),
            None
        );

        let mut resting = Recipe::of(&Settings::default());
        resting.density = "Very heavy".into();
        let code = resting.code();
        let trial = Command::PreviewRecipe {
            code: code.to_lowercase(),
        };
        let recipe = next_preview(Some(tried), &trial, Some(2)).unwrap();
        assert_eq!(
            (recipe.client, recipe.density, recipe.wind),
            (2, Some(4), PreviewWind::Rest)
        );
        assert_eq!(
            recipe.recipe.as_ref().map(|t| t.code.as_str()),
            Some(code.as_str())
        );
        let apply = Command::ApplyRecipe { code };
        assert_eq!(next_preview(Some(recipe), &apply, Some(2)), None);
    }

    #[test]
    fn launch_and_space_switch_only_retry_pending_restores() {
        let mut s = Settings::default();
        assert_eq!(wallpaper_request(&s, false), None);
        assert_eq!(wallpaper_request(&s, true), None);
        s.wallpaper_before
            .remember("B", "file:///original.jpg", false);
        assert_eq!(wallpaper_request(&s, false), Some(false));
        assert_eq!(wallpaper_request(&s, true), Some(false));
        s.wallpaper = true;
        assert_eq!(wallpaper_request(&s, false), None);
        assert_eq!(wallpaper_request(&s, true), Some(true));
    }

    #[test]
    fn menu_quit_waits_for_an_in_flight_wallpaper_change_and_skips_deferred_sync() {
        use crate::wallpaper::{Pending, late};
        install(Settings::default(), None).unwrap();
        assert!(!defer_quit());

        with(|c| {
            c.wallpaper_changing = true;
            c.deferred_desktop = Some(true);
        });
        assert!(defer_quit());
        assert_eq!(
            finish_wallpaper_wait(Pending::default()),
            AfterWallpaper::Quit
        );
        with(|c| {
            assert!(!c.wallpaper_changing);
            assert!(!c.quit_after_wallpaper);
            assert_eq!(c.deferred_desktop, None);
            assert!(c.unconfirmed_wallpaper.is_none());
        })
        .unwrap();

        // A timed-out change still quits if requested, and keeps unconfirmed state only when not
        // quitting and no Space change intervened.
        with(|c| c.wallpaper_changing = true);
        assert!(defer_quit());
        assert_eq!(finish_wallpaper_wait(late()), AfterWallpaper::Quit);

        with(|c| c.wallpaper_changing = true);
        assert_eq!(finish_wallpaper_wait(late()), AfterWallpaper::Idle);
        assert_eq!(with(|c| c.unconfirmed_wallpaper.is_some()), Some(true));

        with(|c| {
            c.wallpaper_changing = true;
            c.deferred_desktop = Some(false);
        });
        assert_eq!(finish_wallpaper_wait(late()), AfterWallpaper::Sync(false));
        assert_eq!(with(|c| c.unconfirmed_wallpaper.is_some()), Some(false));
    }

    #[test]
    fn remembering_twins_preserves_single_display_choices_and_excludes_cli_overrides() {
        use effects_core::screens::Display;

        let dir = std::env::temp_dir().join(format!("dw-twins-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut disk = Settings::default();
        disk.set_fps(20);
        disk.screens_off.push("1-2-0".into());
        disk.wallpaper_before
            .remember("1-2-0", "file:///original.jpg", false);
        disk.save(&path).unwrap();
        let mut live = disk.clone();
        live.set_fps(60);
        install(live, Some(path.clone())).unwrap();
        let a = Display {
            vendor: 1,
            model: 2,
            serial: 0,
            unit: 7,
            id: 93,
        };
        let b = Display {
            unit: 3,
            id: 55,
            ..a
        };
        disk.display_keys.resolve(&[a], &[b, a]);
        remember_displays(disk.display_keys.clone());
        assert_eq!(settings().display_keys, disk.display_keys);
        let mut restored = Settings::load(&path);
        assert_eq!(restored, disk);
        let keys = restored.display_keys.resolve(&[], &[a, b]);
        assert_eq!(restored.screens_off, [keys[0].clone()]);
        assert_eq!(
            restored.wallpaper_before.get(&keys[0]),
            Some("file:///original.jpg")
        );
        assert_eq!(restored.wallpaper_before.get(&keys[1]), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_recovered_profile_is_writable_without_losing_restore_records_or_saving_overrides() {
        let dir = std::env::temp_dir().join(format!("dw-backup-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut disk = Settings::default();
        disk.set_fps(20);
        disk.wallpaper_before
            .remember("B", "file:///before.jpg", false);
        disk.save(&path).unwrap();
        std::fs::write(&path, b"broken").unwrap();
        let mut live = Settings::load(&path);
        live.set_fps(60);
        install(live, Some(path.clone())).unwrap();
        assert_eq!(settings().wallpaper_before, disk.wallpaper_before);
        save(|s| s.set_wind(3)).unwrap();
        disk.set_wind(3);
        assert_eq!(Settings::load(&path), disk);
        assert_eq!(
            std::fs::read(dir.join("settings.corrupt-0")).unwrap(),
            b"broken"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn defaults_from_a_broken_file_cannot_replace_a_recovered_profile() {
        let dir = std::env::temp_dir().join(format!("dw-recovered-{}", std::process::id()));
        let path = dir.join("settings.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"fps":"#).unwrap();
        install(Settings::load(&path), Some(path.clone())).unwrap();
        let error = save(|s| s.toured = true).unwrap_err();
        assert_eq!(with(|c| c.settings_error.clone()), Some(Some(error)));

        let recovered = r#"{"fps":20,"wallpaper_before":[["B","file:///original.jpg"]]}"#;
        std::fs::write(&path, recovered).unwrap();
        assert!(save(|s| s.set_density(2)).is_err());
        assert!(persist_wallpaper(&settings()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), recovered);

        // A second simulated launch needs its own IPC listener.
        let restart = dir.join("again");
        std::fs::create_dir(&restart).unwrap();
        std::fs::rename(&path, restart.join("settings.json")).unwrap();
        let path = restart.join("settings.json");
        install(Settings::load(&path), Some(path.clone())).unwrap();
        save(|s| s.set_density(2)).unwrap();
        let disk = Settings::load(&path);
        assert_eq!((disk.fps(), disk.density()), (20, 2));
        assert_eq!(disk.wallpaper_before.get("B"), Some("file:///original.jpg"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_save_is_reported_and_retried_without_command_line_overrides() {
        let dir = std::env::temp_dir().join(format!("dw-control-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut disk = Settings::default();
        disk.set_fps(20);
        disk.save(&path).unwrap();
        let mut live = disk.clone();
        live.set_fps(60);
        install(live, Some(path.clone())).unwrap();
        assert_eq!(
            install(disk.clone(), Some(path.clone()))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AddrInUse
        );
        assert_eq!(settings().fps(), 60);
        let partial = path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        let message = save(|s| s.set_wind(2)).unwrap_err();
        assert!(message.contains("Couldn't save"));
        let original = settings();
        let mut attempt = original.clone();
        attempt.wallpaper = true;
        attempt.wallpaper_scene = Some("pine-valley".into());
        attempt
            .wallpaper_before
            .remember("A", "file:///a.jpg", false);
        assert!(persist_wallpaper(&attempt).is_err());
        assert_eq!(settings(), original);
        with(|c| {
            c.status = PanelState::Paused;
            assert_eq!(c.settings_error.as_ref(), Some(&message));
            assert_eq!(c.status().line(), "Paused. Settings not saved");
        })
        .unwrap();
        assert_eq!(Settings::load(&path), disk);
        std::fs::remove_dir(&partial).unwrap();
        flush_settings();
        let mut retried = disk;
        retried.set_wind(2);
        assert_eq!(Settings::load(&path), retried);
        save(|s| s.set_density(3)).unwrap();
        assert_eq!(with(|c| c.status().line()).unwrap(), "Paused");
        assert_eq!(with(|c| c.settings_error.clone()), Some(None));
        let after = Settings::load(&path);
        assert_eq!((after.fps(), after.wind(), after.density()), (20, 2, 3));
        assert!(!after.wallpaper);
        assert!(after.wallpaper_before.0.is_empty());
        assert_eq!(after.wallpaper_scene, None);
        let mut selected = settings();
        selected.wallpaper_scene = Some("pine-valley".into());
        persist_wallpaper(&selected).unwrap();
        let saved = Settings::load(&path);
        assert_eq!(saved.scene(), "pine-valley");
        assert_eq!((saved.fps(), settings().fps()), (20, 60));
        assert!(!saved.wallpaper);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_saved_coat_survives_edits_while_the_cat_is_off() {
        let dir = PathBuf::from("/tmp").join(format!("mistle-cat-3d-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut disk = Settings {
            cat_enabled: Some(false),
            cat_coat: Some(CatCoat::Black),
            ..Settings::default()
        };
        disk.set_fps(20);
        disk.save(&path).unwrap();
        install(Settings::load(&path), Some(path.clone())).unwrap();
        assert!(!settings().cat_enabled());
        assert_eq!(settings().cat_coat(), CatCoat::Black);
        save(|saved| saved.set_density(3)).unwrap();
        let reloaded = Settings::load(&path);
        assert_eq!(reloaded.cat_enabled, Some(false));
        assert_eq!(reloaded.cat_coat, Some(CatCoat::Black));
        assert_eq!((reloaded.fps(), reloaded.density()), (20, 3));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
