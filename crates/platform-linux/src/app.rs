//! The agent's one loop: it hears KWin, commands and signals, and draws every screen that shows
//! snow. It sleeps whenever no screen wants a picture.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ash::vk;
use effects_core::crash::Reports;
use effects_core::effects_break::Clock;
use effects_core::hesper_schedule::{Activity, Calendar, returned};
use effects_core::ipc::server::{Client, Event as ServerEvent, Server};
use effects_core::ipc::{Command, Message};
use effects_core::memory::Memories;
use effects_core::objects::{Desk, SnowballScope, SnowballState, snowball_screen};
use effects_core::panel::{self, Action};
use effects_core::plow::Plow;
use effects_core::power::PowerState;
use effects_core::screens::Display as Monitor;
use effects_core::screens::Snapshot;
use effects_core::star_path::Stage;
use effects_core::visit::{Arrival, Plan, Visit};
use effects_core::wallpaper::time::WallpaperTime;
use effects_core::weather::Weather;
use effects_core::{Rect, Settings, tr, tr_with, word};
use effects_render::cat::{Display, HourCache, display};
use effects_render::piles::Ledger;
use effects_render::{Snow, atlas::CozyBox, has_heap, object_windows, tree};

use crate::cat::{self, Resident};
use crate::control::Control;
use crate::desktop::{self, Desktop, Room, Wish};
use crate::hesper::Hesper;
use crate::hide::Curtain;
use crate::ipc::Said;
use crate::kwin::{self, Bar, Feed, Windows};
use crate::overlay::{LOST, Overlay, Page, Place, REFUSED, Size};
use crate::pace::Pace;
use crate::plasma::when_ready;
use crate::purr;
use crate::scene::{Frame, Look, Painter, Scene, outfit};
use crate::shaders::PLOW_SCALE;
use crate::system::{self, Change, Session};
use crate::tray::{Choice, Shown, Tray, last_word};
use crate::update::{self, Offer, Updates, Way};
use crate::vulkan::{SHORT, STUCK};
use crate::{Options, crash, games, gnome, home, ipc, login, screens};

mod away;
mod backdrop;

use away::Away;
use backdrop::Backdrop;

/// Breeze and GNOME round their windows and panels this much. Provisional: a theme can change it.
fn radius() -> f32 {
    if gnome::here() { 12.0 } else { 5.0 }
}
/// How long KWin may take to start again after a crash.
const RETURN: Duration = Duration::from_secs(30);
/// What goes wrong sooner after Mistle's start would do so again, or is because of Mistle, which
/// then stays away.
const SETTLED: Duration = Duration::from_secs(60);
/// Set where every picture is to be copied to the screen: by Mistle once the straight way failed,
/// or by hand, as some drivers need it.
const COPY: &str = "MISTLE_COPY_FRAMES";
/// How many seconds the Mistle before this one waited for memory, if it had none left.
pub const WAITED: &str = "MISTLE_WAITED";
/// Seconds the snow takes to appear, or to disappear when the user stops it.
const FADE: f64 = 0.3;
/// Seconds without a picture after which a screen counts as asleep.
const ASLEEP: f64 = 1.0;

enum Event {
    Kwin(Instant, kwin::Event),
    Client(ServerEvent),
    /// A client asks for another time of day on the wallpaper.
    Hour(Client, WallpaperTime),
    /// Plasma has its desktops up.
    Desktops,
    System(Change),
    /// From the tray menu.
    Chosen(Choice),
    /// How writing the objects went.
    Saved(Result<(), String>),
    /// Why the settings window didn't open.
    Homeless(String),
    Update(update::News),
}

/// Wakes the loop from another thread.
#[derive(Clone)]
struct Mailbox {
    events: Sender<Event>,
    bell: Arc<OwnedFd>,
}

impl Mailbox {
    fn new() -> io::Result<(Self, Receiver<Event>)> {
        // SAFETY: a plain call; the descriptor it returns is ours.
        let bell = unsafe {
            let raw = libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK);
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(raw)
        };
        let (events, inbox) = mpsc::channel();
        let bell = Arc::new(bell);
        Ok((Self { events, bell }, inbox))
    }

    fn post(&self, event: Event) {
        if self.events.send(event).is_ok() {
            let one = 1u64;
            // SAFETY: an eventfd takes eight bytes; it only refuses them when it already rings.
            unsafe { libc::write(self.bell.as_raw_fd(), (&raw const one).cast(), 8) };
        }
    }

    fn silence(&self) {
        let mut count = 0u64;
        // SAFETY: as above, the other way round.
        unsafe { libc::read(self.bell.as_raw_fd(), (&raw mut count).cast(), 8) };
    }
}

/// Turns the signals that end a session into something the loop can wait for. Threads started
/// later inherit the mask, so this comes first.
fn ending() -> io::Result<OwnedFd> {
    // SAFETY: `set` is initialised by `sigemptyset` before use, and the descriptor is ours.
    unsafe {
        let mut set = std::mem::zeroed::<libc::sigset_t>();
        libc::sigemptyset(&mut set);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, signal);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        let raw = libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK);
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(raw))
    }
}

fn rings(fd: &OwnedFd) -> bool {
    rings_within(fd, Duration::ZERO)
}

fn rings_within(fd: &OwnedFd, wait: Duration) -> bool {
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd.
    unsafe { libc::poll(&mut poll, 1, wait.as_millis() as libc::c_int) > 0 }
}

/// Whether the compositor, which has just gone, starts again before the session ends.
fn compositor_returns(ending: &OwnedFd) -> bool {
    let (tell, heard) = mpsc::channel();
    std::thread::spawn(move || {
        // Its socket may outlive it, and then nothing answers before it is back.
        while Overlay::connect().is_err() {
            std::thread::sleep(Duration::from_millis(500));
        }
        let _ = tell.send(());
    });
    let lost = Instant::now();
    while lost.elapsed() < RETURN {
        if rings_within(ending, Duration::from_millis(100)) {
            return false;
        }
        if heard.try_recv().is_ok() {
            return true;
        }
    }
    false
}

/// How many seconds to wait for memory, after `waited` before.
fn patience(waited: Option<&str>) -> u64 {
    let waited = waited.and_then(|waited| waited.parse().ok()).unwrap_or(1);
    u64::clamp(waited, 1, 30) * 2
}

fn clock() -> Clock {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is valid; this clock counts sleep and survives restarts of the agent.
    let read = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) } == 0;
    let uptime = read.then(|| Duration::new(time.tv_sec as u64, time.tv_nsec as u32));
    Clock::new(SystemTime::now(), uptime)
}

unsafe extern "C" {
    fn tzset();
}

/// Local wall-clock seconds from the epoch to `unix` seconds.
fn local_seconds_at(unix: u64) -> i64 {
    let at = unix as libc::time_t;
    // SAFETY: `tm` is plain data that `localtime_r` fills in; nothing changes the environment,
    // which `tzset` reads.
    let offset = unsafe {
        let mut tm = std::mem::zeroed::<libc::tm>();
        // `localtime_r` alone keeps to the time zone of its first call.
        tzset();
        libc::localtime_r(&at, &mut tm);
        tm.tm_gmtoff
    };
    at + offset
}

fn local_minutes_at(unix: u64) -> f64 {
    local_seconds_at(unix) as f64 / 60.0
}

fn unix_seconds() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

fn local_minutes() -> f64 {
    local_minutes_at(unix_seconds())
}

fn calendar() -> Calendar {
    let unix_seconds = unix_seconds();
    Calendar {
        day: (local_minutes_at(unix_seconds) / 1440.0) as i32,
        unix_seconds,
    }
}

/// A screen's snow. It outlives the surface it is shown on, so a pause keeps the piles.
struct Fall {
    points: [u32; 2],
    room: Room,
    scene: Scene,
    snow: Snow,
    local: Snapshot,
    weather: Weather,
    /// How far it has appeared, from 0 to 1, and whether it is to stay.
    seen: f64,
    stays: bool,
    /// There is a surface for it.
    shown: bool,
    /// When the last picture was drawn, and in which beat.
    drawn: f64,
    turn: Option<Instant>,
    following: bool,
    /// The generation of the packed piles whose peaks the last frame measured.
    packed: Option<u64>,
    plow: Plow,
    visit: Visit,
    /// The firs and gates either comes from and goes to.
    stage: Option<Stage>,
}

impl Fall {
    fn new(
        painter: &Rc<Painter>,
        size: Size,
        weather: Weather,
        settings: &Settings,
        around: Around,
    ) -> Result<Self, String> {
        let [width, height] = size.points.map(|n| n as f32);
        let mut snow = Snow::new(width, height, weather.density, settings.fps() as f32);
        snow.set_wind(weather.wind);
        snow.set_window_corner_radius(radius());
        snow.set_power_scale(around.power.flake_scale());
        snow.set_reduce_motion(around.session.reduce_motion);
        let mut fall = Self {
            points: size.points,
            room: Room {
                size: size.points.map(f64::from),
                top: 0.0,
            },
            scene: Scene::new(painter)?,
            snow,
            local: Snapshot::default(),
            weather,
            seen: 0.0,
            stays: true,
            shown: true,
            drawn: 0.0,
            turn: None,
            following: false,
            packed: None,
            plow: Plow::with_scale(PLOW_SCALE),
            visit: Visit::default(),
            stage: None,
        };
        fall.set(settings);
        Ok(fall)
    }

    fn set(&mut self, settings: &Settings) {
        self.snow.set_fps(settings.fps() as f32);
        self.snow
            .set_flakes(settings.flake_mode(), settings.flake_size());
        self.snow.set_clean_windows(settings.keep_windows_clean);
        self.snow.set_window_snow(settings.window_snow());
        self.snow.set_snowman_style(settings.snowman_style());
    }

    /// It shows its snow and goes on doing so.
    fn lively(&self) -> bool {
        self.shown && self.stays
    }

    /// Something can cross it `now`: a screen that sleeps wants no pictures.
    fn ready(&self, now: f64) -> bool {
        self.lively() && now - self.drawn < ASLEEP
    }

    fn event(&self) -> panel::Event {
        if self.plow.running() {
            panel::Event::Plow
        } else if self.visit.running() {
            panel::Event::Hesper
        } else {
            panel::Event::Idle
        }
    }
}

/// Kiri's box is hers, so it goes when she does.
fn has_box(settings: &Settings) -> bool {
    settings.cat_enabled() && settings.cozy_box()
}

const NOT_NOW: &str = word("Wait for snow to resume on a display, then try again.");

/// How far snow has appeared `passed` seconds after it was at `seen`.
fn faded(seen: f64, stays: bool, passed: f64) -> f64 {
    let step = if stays { passed } else { -passed } / FADE;
    (seen + step).clamp(0.0, 1.0)
}

/// Starts and ends gently.
fn eased(seen: f64) -> f64 {
    seen * seen * (3.0 - 2.0 * seen)
}

/// How long the user has done nothing, where the desktop tells.
fn idle(overlay: &mut Overlay, feed: Option<&Feed>) -> Option<Duration> {
    let quiet = cat::quiet();
    overlay.idle(quiet).or_else(|| feed?.idle(quiet))
}

/// What the system says, as far as the snow heeds it.
#[derive(Clone, Copy, Default)]
struct Around {
    power: PowerState,
    session: Session,
}

struct App {
    mailbox: Mailbox,
    control: Control,
    overlay: Overlay,
    painter: Rc<Painter>,
    windows: Windows,
    /// `None` where neither KWin nor GNOME tells anything.
    feed: Option<Feed>,
    /// GNOME's extension is gone for now, as behind the lock screen, and nothing keeps the layers
    /// in their place.
    adrift: bool,
    around: Around,
    /// The app in front, by process and class.
    front: Option<(u32, String)>,
    /// By output.
    falls: HashMap<u32, Fall>,
    ledger: Ledger<vk::Buffer>,
    desktop: Desktop,
    /// Kiri, while a screen has her.
    resident: Option<Resident>,
    hour: HourCache,
    hesper: Hesper,
    server: Option<Server>,
    tray: Option<Tray>,
    backdrop: Backdrop,
    reports: Option<Reports>,
    updates: Option<Updates>,
    /// Hides everything else; needs KWin and a place for its note.
    curtain: Option<Curtain>,
    away: Option<Away>,
    /// The screens as their keys were last chosen.
    displays: Vec<Monitor>,
    /// The outputs as the last frame found them, with the keys of their screens.
    outputs: Vec<(u32, String)>,
    /// The screen the pointer is on, where a menu would open.
    here: Option<String>,
    /// Clients and the tray have yet to hear of a change.
    changed: bool,
    /// Seconds from UTC to local time when they last heard.
    zone: i64,
    start: Instant,
    pace: Pace,
    look: gnome::Look,
}

pub fn run(options: Options) -> Result<(), String> {
    options.settings.language.speak();
    let ending = ending().map_err(|e| format!("signals: {e}"))?;
    // Another one may take over, which has to find the socket free.
    let runs = |path: &Path| ipc::is_heard(&path.with_file_name("agent.sock"));
    if gnome::here()
        && !options.path.as_deref().is_some_and(runs)
        && let Err(door) = gnome::enter()
    {
        crate::child::heed();
        return door.leave();
    }
    let (mailbox, inbox) = Mailbox::new().map_err(|e| format!("eventfd: {e}"))?;
    let backdrop = Backdrop::new(options.path.as_deref());
    // Whoever holds the socket is the one agent; nothing else may start before that is settled.
    let server = options
        .path
        .as_deref()
        .map(|path| {
            let mailbox = mailbox.clone();
            let kept = backdrop.kept.clone();
            ipc::listen(&path.with_file_name("agent.sock"), kept, move |said| {
                mailbox.post(match said {
                    Said::Shared(event) => Event::Client(event),
                    Said::SetWallpaperTime(client, time) => Event::Hour(client, time),
                });
            })
        })
        .transpose();
    let server = match server {
        Ok(server) => server,
        // Whoever starts it again looks for its settings.
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            return if home::reached(last_word) {
                Ok(())
            } else {
                Err("Mistle is already running".into())
            };
        }
        Err(e) => {
            let folder = options.path.as_deref().and_then(Path::parent);
            let folder = folder.unwrap_or(Path::new("")).display();
            last_word(&tr_with(
                "Mistle can’t use its settings folder, {0}. Make sure it belongs to you, then start Mistle again.",
                &[&folder],
            ));
            return Err(format!("couldn't open {folder}: {e}"));
        }
    };
    let reports = options.path.as_deref().and_then(crash::install);
    let path = options.path.clone();
    let start = Instant::now();
    let ran = attend(
        options,
        server,
        backdrop,
        mailbox,
        inbox,
        &ending,
        reports.clone(),
    );
    // Without a compositor there is nothing left to do, which is no crash.
    if let Some(Err(e)) = reports.map(|reports| reports.finish()) {
        eprintln!("can't note that Mistle ended well: {e}");
    }
    let mut ends = false;
    if let Err(e) = &ran {
        let settled = start.elapsed() > SETTLED;
        // Pictures the compositor can't read end the connection, and ones the driver never finishes
        // stop everything. Copied ones do neither, so that is worth a try at once.
        let mut told = (e.starts_with(REFUSED) || e.starts_with(STUCK))
            .then(|| (COPY, "1".into()))
            .filter(|(copy, _)| std::env::var_os(copy).is_none());
        if e.starts_with(SHORT) {
            let waited = std::env::var(WAITED).ok().filter(|_| !settled);
            let wait = patience(waited.as_deref());
            eprintln!("{e}; trying again in {wait} s");
            ends = rings_within(&ending, Duration::from_secs(wait));
            told = Some((WAITED, wait.to_string()));
        }
        // A driver that was reset takes its device along, and only a new one draws again.
        let again =
            told.is_some() || settled && (!e.starts_with(LOST) || compositor_returns(&ending));
        if again
            && !ends
            && let Some(program) = login::program()
        {
            eprintln!("starting again, as {e}");
            let e = update::restart(&program, told);
            return Err(format!("couldn't start again: {e}"));
        }
    }
    if let Some(path) = &path {
        // The lock beside it is still ours. A refused connection says the same, so it may fail.
        let _ = std::fs::remove_file(path.with_file_name("agent.sock"));
    }
    if ends {
        return Ok(());
    }
    let Some(image) = ran? else {
        return Ok(());
    };
    let home = path
        .as_deref()
        .and_then(Path::parent)
        .is_some_and(home::close);
    let e = update::restart(&image, home.then(|| (home::REOPEN, "1".into())));
    Err(format!("the new version didn't start: {e}"))
}

/// Everything from the first picture to the last, as the one agent. Gives back the program to go
/// on with after an update.
fn attend(
    options: Options,
    server: Option<Server>,
    backdrop: Backdrop,
    mailbox: Mailbox,
    inbox: Receiver<Event>,
    ending: &OwnedFd,
    reports: Option<Reports>,
) -> Result<Option<PathBuf>, String> {
    let overlay = Overlay::connect().inspect_err(|_| {
        last_word(match std::env::var_os("WAYLAND_DISPLAY") {
            None => tr("Mistle needs a Wayland session. Choose Plasma (Wayland) where you log in."),
            Some(_) => tr("Mistle needs KDE Plasma or GNOME. This desktop can’t show it yet."),
        });
    })?;
    let straight = std::env::var_os(COPY).is_none();
    let connection = straight.then_some(overlay.connection());
    let painter = Painter::new(connection, overlay.card()).inspect_err(|e| {
        if !e.starts_with(SHORT) {
            last_word(tr(
                "Mistle needs a graphics driver with Vulkan. Install one, then start Mistle again.",
            ));
        }
    })?;
    let way = match painter.gpu.presenter {
        Some(_) => "straight to the screen",
        None => "copying every picture",
    };
    eprintln!("drawing on {}, {way}", painter.gpu.name);
    let follow = || {
        let mailbox = mailbox.clone();
        Feed::start(move |event| mailbox.post(Event::Kwin(Instant::now(), event)))
    };
    let mut feed = follow();
    // The Mistle before this one may just be leaving the bus.
    for _ in 0..10 {
        if !matches!(feed, Err(kwin::Error::Taken)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
        feed = follow();
    }
    // Dropping the feed takes its scripts out of KWin.
    let feed = match feed {
        Ok(feed) => Some(feed),
        Err(e @ kwin::Error::Taken) => return Err(e.to_string()),
        Err(e) => {
            eprintln!("Snow won't settle on windows: {e}");
            None
        }
    };
    {
        let mailbox = mailbox.clone();
        system::follow(move |change| mailbox.post(Event::System(change)));
    }
    let desktop = {
        let mailbox = mailbox.clone();
        let told = move |saved| mailbox.post(Event::Saved(saved));
        Desktop::load(options.path.clone(), &options.settings, told).map_err(|e| e.to_string())?
    };
    let seed = SystemTime::now().duration_since(UNIX_EPOCH);
    let hesper = Hesper::new(
        options.path.as_deref(),
        options.settings.hesper_auto(),
        seed.unwrap_or_default().as_nanos() as u64,
        calendar(),
    );
    let start = Instant::now();
    let folder = options.path.as_deref();
    let updates = Way::here().zip(folder);
    let updates = updates.map(|(way, path)| Updates::new(way, path, start));
    let curtain = feed.as_ref().zip(folder).map(|(feed, path)| {
        let mailbox = mailbox.clone();
        Curtain::new(path, feed, move || {
            let mailbox = mailbox.clone();
            when_ready(move || mailbox.post(Event::Desktops));
        })
    });
    let mut control = Control::new(options.settings, options.path, clock(), 0.0);
    control.objects_error = desktop.load_error();
    control.can_hide = curtain.is_some();
    let mut app = App {
        mailbox: mailbox.clone(),
        control,
        overlay,
        painter,
        windows: Windows::new(std::process::id()),
        feed,
        adrift: false,
        around: Around::default(),
        front: None,
        falls: HashMap::new(),
        ledger: Ledger::default(),
        desktop,
        resident: None,
        hour: HourCache::new(),
        hesper,
        server,
        tray: None,
        backdrop,
        reports,
        updates,
        curtain,
        away: None,
        displays: Vec::new(),
        outputs: Vec::new(),
        here: None,
        changed: true,
        zone: 0,
        start,
        pace: Pace::new(start),
        look: gnome::Look::default(),
    };
    let tray = {
        let mailbox = mailbox.clone();
        let gnome = app.feed.as_ref().and_then(Feed::gnome).cloned();
        Tray::start(app.shown(), gnome, move |action| {
            mailbox.post(Event::Chosen(action))
        })
    };
    app.tray = tray.inspect_err(|e| eprintln!("no tray icon: {e}")).ok();
    login::refresh();
    app.control.scenes = app.backdrop.scenes();
    app.control.moves = !app.overlay.copies(&app.painter);
    if app.curtain.as_ref().is_some_and(Curtain::owes) {
        app.await_desktops();
    }
    app.control.home = home::program().is_some();
    if app.control.home && app.control.owes_tour() {
        app.open_home(true);
    } else if std::env::var_os(home::REOPEN).is_some() {
        app.open_home(false);
    }
    let ended = app.follow(&mailbox, &inbox, ending);
    if ended.as_ref().is_err_and(|e| e.starts_with(STUCK)) {
        // The driver would wait for the GPU before it lets go of anything.
        (app.feed, app.server, app.tray, app.curtain) = (None, None, None, None);
        app.desktop.finish();
        std::mem::forget(app);
    }
    ended
}

#[derive(PartialEq)]
enum Heard {
    Fine,
    Quit,
    /// A new version lies in the place of the program at this path.
    Replaced(PathBuf),
}

impl App {
    /// Lets it snow until Mistle has to end; gives the program that then takes its place, if any.
    fn follow(
        &mut self,
        mailbox: &Mailbox,
        inbox: &Receiver<Event>,
        ending: &OwnedFd,
    ) -> Result<Option<PathBuf>, String> {
        loop {
            mailbox.silence();
            for event in inbox.try_iter() {
                match self.hear(event) {
                    Heard::Fine => {}
                    Heard::Quit => {
                        purr::OUTPUT.stop();
                        self.overlay.close();
                        self.leave_wallpaper();
                        return Ok(None);
                    }
                    Heard::Replaced(image) => {
                        purr::OUTPUT.stop();
                        self.overlay.close();
                        return Ok(Some(image));
                    }
                }
            }
            if rings(ending) {
                purr::OUTPUT.stop();
                self.overlay.close();
                return Ok(None);
            }
            self.touch();
            self.changed |= self.control.check_break(clock());
            let away = self.mind_away();
            let frame = self.frame()?;
            let timeouts = [
                frame,
                away,
                self.mind_wallpaper(),
                self.enliven()?,
                self.mind_updates(),
            ];
            self.publish();
            let mut others = vec![mailbox.bell.as_fd(), ending.as_fd()];
            others.extend(self.backdrop.changes.as_ref().map(AsFd::as_fd));
            self.overlay
                .wait(timeouts.into_iter().flatten().min(), &others)?;
        }
    }

    fn seconds(&self, at: Instant) -> f64 {
        at.duration_since(self.start).as_secs_f64()
    }

    fn hear(&mut self, event: Event) -> Heard {
        match event {
            Event::Kwin(at, event) => {
                let at = self.seconds(at);
                let before = self.covered();
                match event {
                    kwin::Event::Windows(report) => {
                        if self.windows.shows_elsewhere(&report) {
                            self.backdrop.see(&report.screens);
                            self.backdrop.settle_soon();
                        }
                        self.windows.report(report, at);
                    }
                    kwin::Event::Moved(window) => {
                        self.windows.moved(window, at);
                    }
                    kwin::Event::ShowingDesktop(on) => self.windows.showing_desktop = on,
                    kwin::Event::Here(on) => {
                        self.adrift = !on;
                        if !on {
                            // The extension has brought everything back.
                            self.show_else();
                        } else if let Some(gnome) = self.feed.as_ref().and_then(Feed::gnome) {
                            gnome.repeat();
                        }
                    }
                    kwin::Event::Escaped => self.show_else(),
                    kwin::Event::Chosen(id, token) => {
                        let tray = self.tray.as_ref();
                        if let Some(choice) = tray.and_then(|tray| tray.chosen(id, token)) {
                            return self.hear(Event::Chosen(choice));
                        }
                    }
                }
                self.changed |= self.covered() != before;
                self.watch_for_games();
            }
            Event::Client(ServerEvent::Joined(client))
            | Event::Client(ServerEvent::Said(client, Command::Refresh)) => {
                let state = self.state();
                self.answer(client, state);
            }
            Event::Client(ServerEvent::Said(_, Command::Quit)) => return Heard::Quit,
            Event::Client(ServerEvent::Said(client, command)) => {
                let step = matches!(
                    command,
                    Command::SetLaunchAtLogin { on: false }
                        | Command::SetWallpaper { on: false }
                        | Command::SetPaused { paused: true }
                )
                .then(|| command.clone());
                match self.obey(command, Some(client)) {
                    Err(message) => self.answer(client, Message::Error { message }),
                    // Removing Mistle goes on only once a step is done and saved.
                    Ok(()) if step.is_some() => {
                        let Message::State(mut state) = self.state() else {
                            unreachable!("a state is asked for");
                        };
                        state.applied = step;
                        self.answer(client, Message::State(state));
                    }
                    Ok(()) => {}
                }
            }
            Event::Hour(client, time) => {
                if let Err(message) = self.set_hour(time) {
                    self.answer(client, Message::Error { message });
                }
            }
            Event::Desktops => {
                self.backdrop.hear_plasma();
                if let Some(curtain) = self.curtain.as_mut().filter(|c| c.owes()) {
                    curtain.open(None);
                }
            }
            Event::Chosen(Choice::Panel(Action::Quit)) => return Heard::Quit,
            Event::Chosen(Choice::Panel(Action::Settings)) => self.open_home(false),
            Event::Chosen(Choice::Panel(Action::HideElse)) => self.hide_else(),
            Event::Chosen(Choice::Panel(Action::ShowElse)) => self.show_else(),
            Event::Homeless(why) => self.tell(&why),
            Event::Update(news) => {
                let time = clock().unix_ms;
                let updates = self.updates.as_mut();
                let next = updates.map(|u| u.hear(news, Instant::now(), time));
                self.changed = true;
                match next {
                    Some(update::Next::Restart(image)) => return Heard::Replaced(image),
                    next => self.update(next.unwrap_or(update::Next::Nothing)),
                }
            }
            Event::Chosen(choice) => {
                if let Some(command) = choice.command(self.control.settings())
                    && let Err(why) = self.obey(command, None)
                {
                    match (&self.tray, choice.refusal()) {
                        (Some(tray), Some(title)) => tray.refuse(title, &why),
                        _ => self.tell(&why),
                    }
                }
            }
            Event::Client(ServerEvent::Left(client)) => self.changed |= self.control.left(client),
            Event::System(change) => self.heed(change),
            Event::Saved(saved) => {
                let error = saved.err();
                if error.is_some() {
                    self.desktop.save_failed();
                }
                self.changed |= self.control.objects_error != error;
                self.control.objects_error = error;
            }
        }
        Heard::Fine
    }

    /// Looks for a new version when it is time; says when to come back.
    fn mind_updates(&mut self) -> Option<Duration> {
        let updates = self.updates.as_mut()?;
        if let Some(news) = updates.renewed(Instant::now(), update::successor) {
            self.mailbox.post(Event::Update(news));
        }
        match updates.mind(Instant::now(), clock().unix_ms) {
            Ok(next) => {
                self.update(next);
                None
            }
            Err(wait) => Some(wait),
        }
    }

    fn update(&mut self, next: update::Next) {
        let mailbox = self.mailbox.clone();
        self.changed |= next != update::Next::Nothing;
        match next {
            update::Next::Nothing | update::Next::Restart(_) => {}
            update::Next::Tell(what) => self.tell(&what),
            update::Next::Check => {
                std::thread::spawn(move || mailbox.post(Event::Update(update::latest())));
            }
            update::Next::Install(release, image) => {
                std::thread::spawn(move || {
                    mailbox.post(Event::Update(update::install(&release, &image)));
                });
            }
            update::Next::OpenPage => {
                if let Err(e) = update::open_page() {
                    eprintln!("open the download page: {e}");
                    self.tell(&tr_with("Get the new version from {0}", &[&update::PAGE]));
                }
            }
        }
    }

    /// Shows `why` something the user asked for didn't happen.
    fn tell(&self, why: &str) {
        match &self.tray {
            Some(tray) => tray.tell(why),
            None => eprintln!("{why}"),
        }
    }

    fn open_home(&self, tour: bool) {
        let mailbox = self.mailbox.clone();
        let token = self.tray.as_ref().and_then(Tray::token);
        let failed = move |why| mailbox.post(Event::Homeless(why));
        if let Err(e) = home::open(tour, token, failed) {
            self.tell(&tr_with("Settings couldn’t open: {0}", &[&e]));
        }
    }

    /// Lets the user's hand move what it holds.
    fn touch(&mut self) {
        let touches = self.overlay.touches();
        if touches.is_empty() {
            return;
        }
        let now = self.seconds(Instant::now());
        for (output, touch, ago) in touches {
            let name = self.outputs.iter().find(|(id, _)| *id == output);
            if let (Some((_, name)), Some(fall)) = (name, self.falls.get(&output))
                && self
                    .desktop
                    .touch(name, fall.room, touch, now - ago.as_secs_f64())
            {
                self.hesper.toy(Duration::from_secs_f64(now), name);
            }
        }
        self.changed |= self.desktop.discard_edited_removal();
    }

    /// Where the pointer was last seen; nowhere before it has moved.
    fn pointer(&self) -> [f64; 2] {
        let pointer = self.feed.as_ref().and_then(Feed::pointer);
        pointer.unwrap_or([f64::NAN; 2])
    }

    /// The key of the screen called `screen`, or of the one the pointer is on, and a place there.
    fn target(&self, screen: Option<&str>) -> Result<(String, f64), String> {
        let screens: Vec<(String, Rect)> = self
            .outputs
            .iter()
            .filter_map(|(_, name)| Some((name.clone(), self.windows.screen(name)?)))
            .collect();
        let off = &self.control.settings().screens_off;
        Ok(snowball_screen(screen, off, self.pointer(), screens)?)
    }

    fn grant(
        &mut self,
        screen: Option<&str>,
        wish: impl FnOnce(f64) -> Wish,
    ) -> Result<(), String> {
        let (key, x) = self.target(screen)?;
        let output = self.outputs.iter().find(|(_, name)| *name == key);
        let fall = output.and_then(|(id, _)| self.falls.get(id));
        let fall = fall.ok_or(tr("Try again on a connected display."))?;
        let layer = self.control.settings().object_layer();
        let windows = object_windows(layer, &fall.local.windows);
        let still = self.around.session.reduce_motion;
        let panel = fall.snow.dock();
        self.changed = true;
        self.desktop
            .grant(wish(x), &key, fall.room, panel, windows, still)?;
        // Built with a button, a snowman is as much the user's as with the hand.
        let formed = self.desktop.on(&key, fall.room, Desk::take_new_snowman);
        if let Some(balls) = formed {
            self.control.offer(balls, local_minutes(), &fall.weather);
        }
        self.hesper.toy(self.start.elapsed(), &key);
        Ok(())
    }

    /// Does what a command asks of the things on the desktop; gives back one that asks something
    /// else.
    fn arrange(&mut self, command: Command) -> Result<Result<(), String>, Command> {
        let done = match command {
            Command::MakeSnowball { screen } => self.grant(screen.as_deref(), Wish::Snowball),
            Command::StackSnowballs { screen } => self.grant(screen.as_deref(), |_| Wish::Stack),
            Command::SeparateSnowman { screen } => {
                self.grant(screen.as_deref(), |_| Wish::Separate)
            }
            Command::RemoveSnowballs {
                all: true,
                screen,
                confirmed,
            } => match screen {
                Some(_) => Err(tr("Choose one display or all displays.").into()),
                None => (self.desktop).remove_snowballs(SnowballScope::All, confirmed),
            },
            Command::RemoveSnowballs {
                all: false,
                screen,
                confirmed,
            } => self.target(screen.as_deref()).and_then(|(key, _)| {
                let here = SnowballScope::Screen(&key);
                self.desktop.remove_snowballs(here, confirmed)
            }),
            Command::UndoRemoveSnowballs => {
                let off = &self.control.settings().screens_off;
                let on: Vec<_> = self
                    .outputs
                    .iter()
                    .filter(|(_, name)| !off.contains(name))
                    .filter_map(|(id, name)| Some((name.clone(), self.falls.get(id)?.room.size)))
                    .collect();
                self.desktop.undo_removal(&on).map(|restored| {
                    self.control.restored = Some(restored);
                })
            }
            Command::KeepMemory => self.control.settle_memory(Memories::keep),
            Command::ForgetMemory => self.control.settle_memory(Memories::forget),
            Command::RunSnowplow => self.run_plow(),
            Command::InviteHesper => self.call_hesper(None),
            Command::EndHesperVisit => {
                for fall in self.falls.values_mut() {
                    fall.visit.end();
                }
                Ok(())
            }
            Command::ResetTreePositions => self.desktop.reset_tree_positions(),
            other => return Err(other),
        };
        self.changed = true;
        Ok(done)
    }

    /// Sends the snowplow along every screen that has room for it.
    fn run_plow(&mut self) -> Result<(), String> {
        if !self.control.event.admits(panel::Event::Plow)? {
            return Ok(());
        }
        let now = self.seconds(Instant::now());
        let mut lively = self.falls.values_mut().filter(|f| f.ready(now)).peekable();
        if lively.peek().is_none() {
            return Err(tr(NOT_NOW).into());
        }
        let started = lively.fold(false, |started, fall| {
            fall.plow.start(fall.room.size, fall.snow.dock());
            started | fall.plow.running()
        });
        if !started {
            return Err(tr("The snowplow needs a wider stretch of snow.").into());
        }
        Ok(())
    }

    /// Lets Hesper walk where there is most room: invited, or as a `surprise` with the screen he
    /// would like best.
    fn call_hesper(&mut self, surprise: Option<Option<String>>) -> Result<(), String> {
        if !self.control.event.admits(panel::Event::Hesper)? {
            return Ok(());
        }
        let now = self.seconds(Instant::now());
        let layer = self.control.settings().object_layer();
        let mut lively = false;
        let mut best: Option<(u32, Plan)> = None;
        for (id, name) in &self.outputs {
            let Some(fall) = self.falls.get(id).filter(|fall| fall.ready(now)) else {
                continue;
            };
            lively = true;
            let arrival = match &surprise {
                None => Arrival::Invited,
                Some(likes) => Arrival::Surprise {
                    preferred: likes.as_ref() == Some(name),
                },
            };
            let (dock, windows) = (fall.snow.dock(), &fall.local.windows);
            let plan = self.desktop.on(name, fall.room, |desk| {
                Plan::new(fall.room.size, dock, windows, Some((desk, layer)), arrival)
            });
            let resident = self.resident.as_ref().filter(|r| r.output == *id);
            let plan = plan.map(|plan| match resident {
                Some(resident) => plan.meet(resident.cat.place(), windows, dock),
                None => plan,
            });
            let better = |plan: &Plan| {
                let best = best.as_ref();
                best.is_none_or(|(_, best)| plan.priority() > best.priority())
            };
            best = plan.filter(better).map(|plan| (*id, plan)).or(best);
        }
        let Some((id, plan)) = best else {
            return Err(match lively {
                false => tr(NOT_NOW),
                true if gnome::here() => {
                    tr("Hesper needs a little more space along the bottom of the screen.")
                }
                true => {
                    tr("Hesper needs a little more space on the panel or along the bottom of the screen.")
                }
            }
            .into());
        };
        let fall = self.falls.get_mut(&id).expect("planned on it");
        fall.visit = plan.start();
        self.hesper.started(self.start.elapsed(), calendar());
        Ok(())
    }

    /// Lets Hesper come unasked when it is time and nobody is at the desk.
    fn expect_hesper(&mut self) {
        let now = self.start.elapsed();
        let day = calendar().day;
        let may = Activity {
            power_allows: self.around.power.allows_surprises(),
            event_running: self.control.event != panel::Event::Idle,
            // Whoever moves a window is at the desk.
            window_held: false,
            object_held: self.desktop.holding(),
        };
        let due = self.hesper.due(now, day);
        let walks = self.control.event == panel::Event::Hesper;
        if self.resident.is_none() && !due && !walks {
            self.overlay.forget_idle();
            if let Some(feed) = &self.feed {
                feed.forget_idle();
            }
        }
        if due && may.allows_visit() {
            let idle = idle(&mut self.overlay, self.feed.as_ref());
            if self.hesper.ready(now, day, idle) {
                let likes = self.hesper.preferred().map(str::to_owned);
                // Without room he tries again later.
                let _ = self.call_hesper(Some(likes));
            }
        }
    }

    /// Does what `command` asks, `from` a client or the tray.
    fn obey(&mut self, command: Command, from: Option<Client>) -> Result<(), String> {
        let command = match self.arrange(command) {
            Ok(done) => return done,
            Err(command) => command,
        };
        match &command {
            Command::SetWallpaper { .. } | Command::SetWallpaperScene { .. } => {
                return self.change_wallpaper(&command);
            }
            Command::DismissCrashReport { report_ms } => {
                if let Some(reports) = &mut self.reports {
                    let dismissed = reports.dismiss(*report_ms);
                    dismissed.map_err(|e| tr_with("Couldn’t dismiss the report. {0}", &[&e]))?;
                }
                self.changed = true;
                return Ok(());
            }
            Command::CheckForUpdates | Command::SetAutomaticChecks { .. } => {
                let updates = self.updates.as_mut();
                let updates = updates.ok_or(tr("Updates are unavailable in this build."))?;
                self.changed = true;
                if let Command::SetAutomaticChecks { on } = command {
                    return updates.set_automatic(on);
                }
                let next = updates.ask();
                self.update(next);
                return Ok(());
            }
            Command::SetLaunchAtLogin { on } => {
                login::set(*on)?;
                self.changed = true;
                return Ok(());
            }
            // First, so that a recipe changes nothing at all where this fails.
            Command::ApplyRecipe { code } => self.take_scene(code)?,
            _ => {}
        }
        command.check_screen(|key| self.outputs.iter().any(|(_, name)| name == key))?;
        let now = self.seconds(Instant::now());
        let before = self.state();
        let settings = self.control.settings().clone();
        let forget = command.invalidates_snowball_undo();
        let result = self.control.apply(command, from, clock(), now);
        self.control.settings().language.speak();
        if forget && (result.is_ok() || *self.control.settings() != settings) {
            self.desktop.forget_removal();
        }
        if has_box(&settings) && !has_box(self.control.settings()) {
            self.desktop.hide_cozy_box();
        }
        self.desktop.set(self.control.settings());
        for fall in self.falls.values_mut() {
            fall.set(self.control.settings());
        }
        // A choice that couldn't be saved still runs; a refused one changed nothing.
        self.changed |= result.is_ok() || self.state() != before;
        result
    }

    fn heed(&mut self, change: Change) {
        match change {
            Change::Power(power) => {
                self.around.power = power;
                self.changed |= self.control.saving != power.saving();
                self.control.saving = power.saving();
            }
            Change::Session(session) => self.around.session = session,
        }
        for fall in self.falls.values_mut() {
            fall.snow.ease_power_scale(self.around.power.flake_scale());
            fall.snow
                .set_reduce_motion(self.around.session.reduce_motion);
        }
    }

    /// Looks whether a game is in front, once for every app that comes there.
    fn watch_for_games(&mut self) {
        let front = self.windows.in_front();
        if front == self.front.as_ref().map(|(pid, class)| (*pid, &**class)) {
            return;
        }
        let game = front.is_some_and(|(pid, class)| games::is_game(pid, class));
        self.front = front.map(|(pid, class)| (pid, class.to_owned()));
        self.changed |= self.control.game != game;
        self.control.game = game;
    }

    fn answer(&self, client: Client, message: Message) {
        if let Some(server) = &self.server {
            server.send(client, &message);
        }
    }

    fn publish(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        if self.server.as_ref().is_some_and(Server::has_clients) {
            let state = self.state();
            if let Some(server) = &self.server {
                server.broadcast(&state);
            }
        }
        if self.tray.is_some() {
            let shown = self.shown();
            if let Some(tray) = &self.tray {
                tray.show(shown);
            }
        }
        self.control.tell();
    }

    /// Which outputs a full-screen window covers.
    fn covered(&self) -> Vec<bool> {
        self.overlay
            .outputs()
            .iter()
            .map(|o| {
                self.windows
                    .screen(&o.key)
                    .is_some_and(|frame| self.windows.full_screen(&frame))
            })
            .collect()
    }

    fn state(&mut self) -> Message {
        self.control.owed = self.owed_pictures();
        self.control.crash = self.reports.as_ref().and_then(Reports::unreviewed);
        self.control.purrs = purr::available();
        // The desktop's own settings can turn it off too.
        self.control.starts = login::starts_mistle();
        self.control.updates = self.updates.as_ref().map(Updates::state);
        let balls = self.snowballs();
        Message::State(Box::new(self.control.state(&self.screens(), &balls)))
    }

    fn snowballs(&mut self) -> SnowballState {
        let keys = self.overlay.outputs().iter().map(|o| o.key.clone());
        self.desktop.snowballs(keys.collect())
    }

    fn shown(&mut self) -> Shown {
        let minute = |unix_ms| local_minutes_at(unix_ms / 1000) as u64 % 1440;
        let balls = self.snowballs();
        let here = self.here.as_deref();
        let offer = self.updates.as_ref().map(Updates::offer);
        let offer = offer.unwrap_or_default();
        let away = self.away.is_some();
        let panel = self
            .control
            .panel(&self.screens(), &balls, here, away, minute);
        let panel = panel.with_update(offer != Offer::None);
        let shelf = if gnome::here() {
            word("Dock Support")
        } else {
            word("Panel Support")
        };
        let settings = self.control.settings();
        Shown::new(&panel, settings, self.control.cats, offer, shelf)
    }

    /// Key, name and whether a full-screen window covers it.
    fn screens(&self) -> Vec<(String, String, bool)> {
        self.overlay
            .outputs()
            .iter()
            .zip(self.covered())
            .map(|(o, covered)| {
                // A screen without a maker is told with a space before its name.
                let name = match o.description.trim() {
                    "" => &o.name,
                    told => told,
                };
                (o.key.clone(), name.to_owned(), covered)
            })
            .collect()
    }

    /// Gives every screen the key it had before, on whatever connector it is now.
    fn know_screens(&mut self) {
        let outputs = self.overlay.outputs();
        let displays: Vec<Monitor> = outputs
            .iter()
            .map(|o| screens::display(&o.make, &o.model, &o.name))
            .collect();
        // Without a name yet, the rest is on its way.
        if displays == self.displays || outputs.iter().any(|o| o.name.is_empty()) {
            return;
        }
        let mut known = self.control.settings().display_keys.clone();
        let keys = known.resolve(&self.displays, &displays);
        let names = outputs.iter().map(|o| o.name.clone());
        self.windows
            .set_keys(names.zip(keys.iter().cloned()).collect());
        self.overlay.set_keys(keys);
        self.control.remember_displays(known);
        self.displays = displays;
    }

    /// Finds out what crosses the screens now.
    fn note_event(&mut self) {
        let mut events = self.falls.values().map(Fall::event);
        let event = events.find(|event| *event != panel::Event::Idle);
        let event = event.unwrap_or(panel::Event::Idle);
        let before = std::mem::replace(&mut self.control.event, event);
        self.changed |= before != event;
        if before == panel::Event::Plow && event != before {
            self.desktop.finish_plow();
        }
    }

    /// Shows, hides and draws what is due; returns how long the loop may sleep.
    fn frame(&mut self) -> Result<Option<Duration>, String> {
        self.know_screens();
        // Not under the user's hand.
        if !self.desktop.holding() {
            self.overlay.retry();
        }
        let settings = self.control.settings().clone();
        let outputs: Vec<(u32, String)> = self
            .overlay
            .outputs()
            .iter()
            .map(|o| (o.id, o.key.clone()))
            .collect();
        if outputs != self.outputs {
            self.falls
                .retain(|id, _| outputs.iter().any(|(output, _)| output == id));
            self.forget_piles();
            let now = self.seconds(Instant::now());
            self.desktop
                .keep_screens(|key| outputs.iter().any(|(_, name)| name == key), now);
            self.outputs.clone_from(&outputs);
            self.backdrop.settle_soon();
            self.changed = true;
        }
        let mut showing = false;
        let elsewhere = self.control.game || self.around.session.locked || self.adrift;
        for ((id, name), covered) in outputs.iter().zip(self.covered()) {
            // GNOME's extension knows where the layers belong once it has named the screens.
            let lost = gnome::here() && self.windows.screen(name).is_none();
            let taken = covered || elsewhere || lost;
            let on = !settings.effects_paused() && !settings.screens_off.contains(name) && !taken;
            // Whatever else needs the screen gets it at once.
            let fades = self.overlay.fades() && !taken && settings.effects_break.is_none();
            let fall = self.falls.get_mut(id);
            let leaving = !on && fades && fall.as_ref().is_some_and(|f| f.seen > 0.0);
            if let Some(fall) = fall {
                fall.stays = on;
                if !on && !leaving {
                    fall.seen = 0.0;
                }
            }
            self.overlay.show(*id, Place::Front, on || leaving);
            showing |= on;
            if !(on || leaving) {
                self.stop(*id, name, taken);
            }
        }
        let lively = self.falls.values().any(Fall::lively);
        self.changed |= std::mem::replace(&mut self.control.lively, lively) != lively;
        self.note_event();
        let since = self.start.elapsed();
        self.hesper.set(since, lively, settings.hesper_auto());
        self.expect_hesper();
        self.note_event();
        let cats = cat::available();
        self.changed |= std::mem::replace(&mut self.control.cats, cats) != cats;
        let moves = !self.overlay.copies(&self.painter);
        self.changed |= std::mem::replace(&mut self.control.moves, moves) != moves;
        let home = self.home(&settings, &outputs);
        if let Some(feed) = &mut self.feed {
            feed.follow_pointer(showing);
        }
        let here = self.target(None).ok().map(|(key, _)| key);
        self.changed |= std::mem::replace(&mut self.here, here.clone()) != here;
        let mut ready: Vec<(u32, String, Size)> = outputs
            .into_iter()
            .filter_map(|(id, name)| Some((id, name, self.overlay.wants(id, Place::Front)?)))
            .collect();
        // A break ends by the wall clock, which may be set meanwhile: look every minute.
        let wake = settings.effects_break.map(|b| {
            let left = b.until_ms.saturating_sub(clock().unix_ms);
            Duration::from_millis(left.clamp(1, 60_000))
        });
        // Its end is told in local time, and the user may have come to another zone.
        if wake.is_some() {
            let unix = unix_seconds();
            let zone = local_seconds_at(unix) - unix as i64;
            self.changed |= std::mem::replace(&mut self.zone, zone) != zone;
        }
        if ready.is_empty() {
            return Ok(wake);
        }
        let now = Instant::now();
        let interval = Duration::from_secs_f64(1.0 / f64::from(settings.fps()));
        let beat = self.pace.reach(now, interval);
        let falls = &self.falls;
        ready.retain(|(id, ..)| {
            falls
                .get(id)
                .is_none_or(|f| self.pace.due(f.turn, f.following))
        });
        if ready.is_empty() {
            return Ok(Some((beat + interval).saturating_duration_since(now)));
        }
        if let Some(gnome) = self.feed.as_ref().and_then(Feed::gnome)
            && self.look.due(self.feed.as_ref().and_then(Feed::pointer))
        {
            gnome.look();
        }
        let seconds = self.seconds(now);
        let weather = self.control.weather(seconds, local_minutes);
        let snapshot = self.windows.snapshot(seconds);
        for (id, name, size) in ready {
            let at_home = home == Some(id);
            self.draw(
                id, &name, size, &settings, weather, &snapshot, at_home, seconds,
            )?;
            if let Some(fall) = self.falls.get_mut(&id) {
                fall.turn = Some(beat);
            }
        }
        Ok(Some(Duration::ZERO))
    }

    /// A screen has just stopped showing snow; `taken` when something else covers it.
    fn stop(&mut self, id: u32, name: &str, taken: bool) {
        let Some(fall) = self.falls.get_mut(&id) else {
            return;
        };
        if !std::mem::take(&mut fall.shown) {
            return;
        }
        fall.snow.hide_pointer();
        fall.following = false;
        // A pause may last for good, and nothing may wait in it.
        fall.plow.cancel();
        fall.visit.cancel();
        fall.stage = None;
        fall.snow.set_plow_frame(None);
        fall.snow.set_visit(None);
        if let Some(resident) = self.resident.as_mut().filter(|r| r.output == id) {
            purr::OUTPUT.stop();
            self.desktop.on(name, fall.room, |desk| {
                resident.cat.freeze(desk);
                desk.cancel_cat();
            });
            if !taken {
                resident.cat.notify_snowfall_stopped();
            }
        }
    }

    /// The output Kiri belongs on now. From any other one she is gone at once.
    fn home(&mut self, settings: &Settings, outputs: &[(u32, String)]) -> Option<u32> {
        let displays = outputs.iter().map(|(_, name)| {
            let screen = self.windows.screen(name);
            // Where the panel is decides how she comes in, so KWin has to have told.
            let known = screen.is_some() || self.feed.is_none();
            let panel = screen.and_then(|s| self.windows.panel(&s));
            Display {
                floor: screen.map_or(0.0, |s| s.height),
                dock: panel.map(|bar| bar.rect).filter(|_| settings.dock_support),
                enabled: known && !settings.screens_off.contains(name),
            }
        });
        let lives = self.resident.as_ref().map(|r| r.output);
        let current = outputs.iter().position(|(id, _)| Some(*id) == lives);
        let home = if self.control.cats && settings.cat_enabled() {
            display(current, displays).map(|i| outputs[i].0)
        } else {
            None
        };
        if lives.is_some() && home != lives {
            if let Some(fall) = lives.and_then(|id| self.falls.get_mut(&id)) {
                fall.scene.forget_pose();
            }
            self.resident = None;
            self.desktop.cancel_cat();
            purr::OUTPUT.stop();
        }
        home
    }

    /// The ledger names buffers, and those of a scene that is gone must not be read again.
    fn forget_piles(&mut self) {
        self.ledger = Ledger::default();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        id: u32,
        name: &str,
        size: Size,
        settings: &Settings,
        weather: Weather,
        snapshot: &Snapshot,
        at_home: bool,
        now: f64,
    ) -> Result<(), String> {
        if self.falls.get(&id).is_none_or(|f| f.points != size.points) {
            let mut fall = Fall::new(&self.painter, size, weather, settings, self.around)?;
            if let Some(old) = self.falls.get_mut(&id) {
                if let Some(resident) = self.resident.as_mut().filter(|r| r.output == id) {
                    let [from, to] = [old.points, size.points].map(|p| f64::from(p[0]));
                    resident.cat.rebind_display(from, to);
                    fall.scene.take_cat(&mut old.scene)?;
                }
                self.forget_piles();
            }
            self.falls.insert(id, fall);
        }
        let shared = self.falls.len() > 1;
        let fall = self.falls.get_mut(&id).expect("made above");
        let Some(page) = self.overlay.page(id, Place::Front, size, &self.painter) else {
            return Ok(());
        };
        let [width, height] = size.points.map(f64::from);
        // Before KWin's first report, or without KWin, there are no windows to place anyway.
        let frame = self
            .windows
            .screen(name)
            .unwrap_or(Rect::new(0.0, 0.0, width, height));
        let open = self.windows.open(&frame);
        fall.room.top = open.y;
        fall.shown = true;
        let Fall {
            room,
            scene,
            snow,
            local,
            weather: shown,
            seen,
            stays,
            drawn,
            following,
            packed,
            plow,
            visit,
            stage,
            ..
        } = fall;
        // The first picture in a while counts as one frame, so that it starts faint.
        let frame_time = 1.5 / f64::from(settings.fps());
        let passed = (now - std::mem::replace(drawn, now)).min(frame_time);
        let fps = if *following && passed > 0. {
            1. / passed.max(0.001)
        } else {
            f64::from(settings.fps())
        };
        snow.set_fps(fps as f32);
        *seen = faded(*seen, *stays, passed);
        if *shown != weather {
            snow.follow(&weather);
            *shown = weather;
        }
        snapshot.project(&frame, local);
        if let Some(generation) = packed.take() {
            snow.apply_peaks(&scene.peaks(), generation);
        }
        // Only with more than one screen may a pile change screen.
        let screen = id as usize;
        let incoming = if shared {
            let ids: Vec<u32> = local.windows.iter().map(|w| w.id).collect();
            self.ledger.before(screen, snow, &ids)
        } else {
            Vec::new()
        };
        for &window in &local.minimised {
            snow.spill(window);
        }
        let bar = self.windows.panel(&frame).filter(|_| settings.dock_support);
        if let Some(Bar { gap, .. }) = bar {
            let radius = if gap > 0.0 { radius() } else { 0.0 };
            snow.set_dock_glass([0.0, 0.0, gap as f32], radius);
        }
        let panel = snow.dock_towards(bar.map(|bar| bar.rect));
        snow.set_dock(panel);
        snow.set_panels(&local.panels);
        let pointer = self.feed.as_ref().and_then(Feed::pointer);
        let idle = (at_home || visit.running())
            .then(|| idle(&mut self.overlay, self.feed.as_ref()))
            .flatten();
        let still = self.around.session.reduce_motion;
        let by_itself = settings.snowplow_auto.unwrap_or(false)
            && self.around.power.flake_scale() >= 1.0
            && *stays;
        let dt = f64::from(snow.params().dt);
        // Without falling snow, or while Hesper walks, the next run of its own waits where it was.
        let hesper = self.control.event == panel::Event::Hesper;
        let pass = if !hesper && (plow.running() || snow.falling() > 0) {
            plow.step(dt, room.size, panel, by_itself, still)
        } else {
            plow.hold(by_itself, still);
            None
        };
        snow.set_plow_frame(pass.as_ref());
        let mut visitor = None;
        if visit.running() {
            // Unasked, he must not walk in front of windows, or not while somebody looks.
            if let Some([x, y]) = pointer.filter(|&at| frame.contains(at)) {
                visit.watch([x - frame.x, y - frame.y]);
            }
            let back = visit.covered() && idle.is_some_and(returned);
            let blocked = visit.guarded() && !visit.clear_path(room.size, panel, &local.windows);
            if back || blocked {
                visit.end();
            }
            let step = visit.step(dt, room.size, panel, still);
            snow.set_visit(step.as_ref());
            visitor = step.map(|step| (step, visit.opacity(&step)));
        }
        let next = pass.and_then(|pass| pass.stage).or_else(|| visit.stage());
        *stage = snow.transition(*stage, next);
        let cat_size = f64::from(settings.cat_size()) / 100.0;
        if at_home && self.resident.is_none() {
            self.resident = Some(Resident::new(id, now.to_bits(), snow, cat_size));
        }
        let mut resident = self.resident.as_mut().filter(|r| r.output == id);
        if let Some(resident) = &mut resident {
            if resident.wear(settings.cat_coat()) {
                scene.forget_pose();
            }
            let hour = || (local_minutes() / 60.0).rem_euclid(24.0) as u8;
            resident.cat.set_local_hour(self.hour.hour(now, hour));
            resident.cat.set_purr(settings.cat_purr());
            resident.cat.set_size(cat_size);
        }
        match pointer.filter(|&at| *stays && frame.contains(at)) {
            Some([x, y]) => snow.set_pointer(now, [x - frame.x, y - frame.y]),
            None => snow.hide_pointer(),
        }
        let layer = settings.object_layer();
        let scooped = Some(scene.scooped());
        let boxed = at_home && has_box(settings);
        let (edited, formed, heads, stand, cozy_box) = self.desktop.on(name, *room, |desk| {
            desk.set_cozy_box(boxed && resident.is_some());
            let play = resident.as_mut().and_then(|resident| {
                if !*stays {
                    resident.cat.freeze(desk);
                    return None;
                }
                resident.keep_within(open, &local.panels);
                Some(resident.play(idle, visit, plow))
            });
            let windows = &local.windows;
            let edited = snow.step_objects_with_cat(desk, layer, windows, now, scooped, play);
            let stand = desk.tree_base().map(|base| tree::Stand {
                base,
                scale: desk.tree_scale(),
            });
            let formed = edited.then(|| desk.take_new_snowman()).flatten();
            let inside = resident.as_ref().is_some_and(|r| r.cat.behind_box());
            let front = desk.cozy_box_front(layer, inside);
            let cozy_box = desk.cozy_box_base();
            let cozy_box = cozy_box.map(|base| CozyBox::new(base, desk.cat_size(), inside, front));
            (edited, formed, desk.snowman_heads(), stand, cozy_box)
        });
        if let Some(balls) = formed {
            self.control.offer(balls, local_minutes(), shown);
        }
        if edited {
            self.desktop.save();
            self.changed = true;
        }
        let tree = stand.map_or_else(Vec::new, |stand| {
            tree::sprites(&settings.tree(), &settings.tree_gifts(), stand, still, now)
        });
        snow.track(local.trail.make_contiguous());
        snow.step(&local.windows, &local.held);
        let mut grip = None;
        if let Some(resident) = &mut resident {
            resident.cat.sync_window_surface(snow);
            grip = resident
                .target(snow, &local.windows, visit, plow, *stage)
                .filter(|_| *stays);
        }
        let pointer = pointer.map(|[x, y]| [x - frame.x, y - frame.y]);
        let areas = self.desktop.on(name, *room, |desk| {
            desk.set_cat(grip);
            *following = *stays && self.around.power.allows_surprises() && desk.following_hand();
            let hover = |at| snow.desktop_hover(desk, at, &local.windows, panel, layer);
            let mut areas = desktop::grips(desk, grip.as_ref(), layer);
            areas.extend(pointer.and_then(hover).map(|area| area.rect));
            areas
        });
        if !self.desktop.holding() {
            let windows = object_windows(layer, &local.windows);
            let covers = windows.iter().map(|w| w.frame).chain(panel);
            if self.overlay.reach(id, &areas, covers) {
                self.look.changed();
            }
        }
        let cat = resident
            .as_mut()
            .map(|r| &mut r.cat)
            .filter(|cat| cat.visible().and_then(|d| d.preview_frame()).is_some());
        let seen_cat = cat.is_some();
        let bed = cat
            .as_ref()
            .filter(|cat| cat.wants_bed())
            .map(|cat| cat.bed_frame(snow.params(), snow.frame()));
        *packed = has_heap(snow.params()).then(|| snow.heap_generation());
        let copies = Ledger::copies(&incoming, snow);
        let step = Frame {
            params: snow.params(),
            copies: &copies,
            shatter: snow.shatter_frame(),
            outfit: outfit(heads, settings.snowman_style()),
            tree: &tree,
            cozy_box,
            cat: cat.map(|cat| Look {
                cat,
                bed: bed.map(|bed| bed.upper_slot()),
            }),
            plow: pass.map(|pass| pass.pose),
            visitor,
            stage: *stage,
        };
        let picture = match page {
            Page::Straight(target) => {
                scene.render(step, &target)?;
                None
            }
            Page::Copied => Some(scene.picture(size.pixels, step)?),
        };
        self.overlay
            .present(id, Place::Front, size, eased(*seen), picture)?;
        if let Some(resident) = &resident {
            if *stays && seen_cat {
                purr::OUTPUT.update::<purr::Pulse>(resident.cat.purr());
            } else {
                purr::OUTPUT.stop();
            }
        }
        if let (Some(resident), Some(bed)) = (resident, bed) {
            resident.cat.set_bed(&scene.bed(), bed);
        }
        if shared {
            self.ledger.after(screen, snow, scene.piles(), now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_turned_round_goes_on_from_where_it_was() {
        let half = faded(0.0, true, FADE / 2.0);
        assert_eq!(eased(half), 0.5);
        assert_eq!(faded(half, false, FADE / 4.0), 0.25);
        assert_eq!(faded(half, true, FADE), 1.0);
        assert_eq!(faded(half, false, FADE), 0.0);
    }

    #[test]
    fn it_waits_ever_longer_for_memory_but_never_gives_up() {
        let waits = [None, Some("2"), Some("16"), Some("60"), Some("odd")].map(patience);
        assert_eq!(waits, [2, 4, 32, 60, 2]);
    }
}
