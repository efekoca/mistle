//! The agent's one loop: it hears KWin, commands and signals, and draws every screen that shows
//! snow. It sleeps whenever no screen wants a picture.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ash::vk;
use effects_core::effects_break::Clock;
use effects_core::ipc::server::{Event as ServerEvent, Server};
use effects_core::ipc::{Command, Message};
use effects_core::objects::{Desks, Objects, PlacementError, snowball_screen};
use effects_core::panel::Action;
use effects_core::power::PowerState;
use effects_core::screens::Snapshot;
use effects_core::weather::Weather;
use effects_core::{Rect, Settings};
use effects_render::piles::Ledger;
use effects_render::{Snow, has_heap, object_windows};

use crate::control::Control;
use crate::kwin::{self, Feed, Windows};
use crate::overlay::{Overlay, Page, Size, Touch};
use crate::scene::{Frame, Painter, Scene, outfit};
use crate::system::{self, Change, Session};
use crate::tray::{Shown, Tray};
use crate::{Options, games, ipc};

/// Breeze rounds its windows this much. Provisional: a theme can change it.
const WINDOW_RADIUS: f32 = 5.0;
/// Seconds the snow takes to appear, or to disappear when the user stops it.
const FADE: f64 = 0.3;

enum Event {
    Kwin(Instant, kwin::Event),
    Client(ServerEvent),
    System(Change),
    /// From the tray menu.
    Chosen(Action),
    /// How writing the objects went.
    Saved(Result<(), String>),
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
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd.
    unsafe { libc::poll(&mut poll, 1, 0) > 0 }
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

/// Local wall-clock minutes from the epoch to `unix` seconds.
fn local_minutes_at(unix: u64) -> f64 {
    let at = unix as libc::time_t;
    // SAFETY: `tm` is plain data that `localtime_r` fills in.
    let offset = unsafe {
        let mut tm = std::mem::zeroed::<libc::tm>();
        libc::localtime_r(&at, &mut tm);
        tm.tm_gmtoff
    };
    (at + offset) as f64 / 60.0
}

fn local_minutes() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    local_minutes_at(now.unwrap_or_default().as_secs())
}

/// Writes the objects in order, away from the loop: every write waits for the disk.
struct Saver {
    queue: Option<Sender<(PathBuf, Objects)>>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    fn start(mailbox: Mailbox) -> io::Result<Self> {
        let (queue, asked) = mpsc::channel::<(PathBuf, Objects)>();
        let thread = thread::Builder::new()
            .name("objects".into())
            .spawn(move || {
                while let Ok((path, objects)) = asked.recv() {
                    let saved = objects.save(&path);
                    let saved = saved.map_err(|e| format!("Couldn't save desktop positions. {e}"));
                    mailbox.post(Event::Saved(saved));
                }
            })?;
        Ok(Self {
            queue: Some(queue),
            thread: Some(thread),
        })
    }

    fn save(&self, desks: &Desks) {
        if let (Some(queue), Some(objects)) = (&self.queue, desks.to_save()) {
            let _ = queue.send(objects);
        }
    }
}

impl Drop for Saver {
    /// Waits for what is still to be written.
    fn drop(&mut self) {
        self.queue = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A screen's snow. It outlives the surface it is shown on, so a pause keeps the piles.
struct Fall {
    points: [u32; 2],
    scene: Scene,
    snow: Snow,
    local: Snapshot,
    weather: Weather,
    /// How far it has appeared, from 0 to 1, and whether it is to stay.
    seen: f64,
    stays: bool,
    /// When the last picture was drawn.
    drawn: f64,
    /// The generation of the packed piles whose peaks the last frame measured.
    packed: Option<u64>,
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
        snow.set_window_corner_radius(WINDOW_RADIUS);
        snow.set_dock_corner_radius(0.0);
        snow.set_power_scale(around.power.flake_scale());
        snow.set_reduce_motion(around.session.reduce_motion);
        let mut fall = Self {
            points: size.points,
            scene: Scene::new(painter)?,
            snow,
            local: Snapshot::default(),
            weather,
            seen: 0.0,
            stays: true,
            drawn: 0.0,
            packed: None,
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
}

/// How far snow has appeared `passed` seconds after it was at `seen`.
fn faded(seen: f64, stays: bool, passed: f64) -> f64 {
    let step = if stays { passed } else { -passed } / FADE;
    (seen + step).clamp(0.0, 1.0)
}

/// Starts and ends gently.
fn eased(seen: f64) -> f64 {
    seen * seen * (3.0 - 2.0 * seen)
}

/// What the system says, as far as the snow heeds it.
#[derive(Clone, Copy, Default)]
struct Around {
    power: PowerState,
    session: Session,
}

struct App {
    control: Control,
    overlay: Overlay,
    painter: Rc<Painter>,
    windows: Windows,
    /// `None` where there is no KWin.
    feed: Option<Feed>,
    around: Around,
    /// The app in front, by process and class.
    front: Option<(u32, String)>,
    /// By output.
    falls: HashMap<u32, Fall>,
    ledger: Ledger<vk::Buffer>,
    /// What lies on each screen, by its key.
    desks: Desks,
    saver: Saver,
    /// The user holds something from the desktop.
    held: bool,
    server: Option<Server>,
    tray: Option<Tray>,
    /// The outputs as the last frame found them.
    outputs: Vec<(u32, String)>,
    /// Clients and the tray have yet to hear of a change.
    changed: bool,
    start: Instant,
    /// When the next frame is due.
    due: Instant,
}

pub fn run(options: Options) -> Result<(), String> {
    let ending = ending().map_err(|e| format!("signals: {e}"))?;
    let (mailbox, inbox) = Mailbox::new().map_err(|e| format!("eventfd: {e}"))?;
    // Whoever holds the socket is the one agent; nothing else may start before that is settled.
    let server = options
        .path
        .as_deref()
        .map(|path| {
            let mailbox = mailbox.clone();
            ipc::listen(&path.with_file_name("agent.sock"), move |_, event| {
                mailbox.post(Event::Client(event));
            })
        })
        .transpose()
        .map_err(|e| match e.kind() {
            io::ErrorKind::AddrInUse => "Mistle is already running".to_owned(),
            _ => format!("couldn't open Mistle's folder: {e}"),
        })?;
    let overlay = Overlay::connect()?;
    // For trying the slower way, which some drivers need, on any machine.
    let copying = std::env::var_os("MISTLE_COPY_FRAMES").is_some();
    let painter = Painter::new((!copying).then_some(overlay.connection()))?;
    let way = match painter.gpu.presenter {
        Some(_) => "straight to the screen",
        None => "copying every picture",
    };
    eprintln!("drawing on {}, {way}", painter.gpu.name);
    let feed = {
        let mailbox = mailbox.clone();
        Feed::start(move |event| mailbox.post(Event::Kwin(Instant::now(), event)))
    };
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
    let desks = Desks::load(options.path.clone());
    let mut control = Control::new(options.settings, options.path, clock(), 0.0);
    control.objects_error = desks.load_error().map(|e| {
        format!("Couldn't read desktop positions. Check objects.json and restart Mistle. {e}")
    });
    let start = Instant::now();
    let mut app = App {
        control,
        overlay,
        painter,
        windows: Windows::new(std::process::id()),
        feed,
        around: Around::default(),
        front: None,
        falls: HashMap::new(),
        ledger: Ledger::default(),
        desks,
        saver: Saver::start(mailbox.clone()).map_err(|e| e.to_string())?,
        held: false,
        server,
        tray: None,
        outputs: Vec::new(),
        changed: true,
        start,
        due: start,
    };
    let tray = {
        let mailbox = mailbox.clone();
        Tray::start(app.shown(), move |action| {
            mailbox.post(Event::Chosen(action))
        })
    };
    app.tray = tray.inspect_err(|e| eprintln!("no tray icon: {e}")).ok();
    loop {
        mailbox.silence();
        for event in inbox.try_iter() {
            if app.hear(event) == Heard::Quit {
                app.overlay.close();
                return Ok(());
            }
        }
        if rings(&ending) {
            app.overlay.close();
            return Ok(());
        }
        app.touch();
        app.changed |= app.control.check_break(clock());
        let timeout = app.frame()?;
        app.publish();
        app.overlay
            .wait(timeout, &[mailbox.bell.as_fd(), ending.as_fd()])?;
    }
}

#[derive(PartialEq)]
enum Heard {
    Fine,
    Quit,
}

impl App {
    fn seconds(&self, at: Instant) -> f64 {
        at.duration_since(self.start).as_secs_f64()
    }

    fn hear(&mut self, event: Event) -> Heard {
        match event {
            Event::Kwin(at, event) => {
                let at = self.seconds(at);
                let before = self.covered();
                match event {
                    kwin::Event::Windows(report) => self.windows.report(report, at),
                    kwin::Event::Moved(window) => {
                        self.windows.moved(window, at);
                    }
                    kwin::Event::ShowingDesktop(on) => self.windows.showing_desktop = on,
                }
                self.changed |= self.covered() != before;
                self.watch_for_games();
            }
            Event::Client(ServerEvent::Joined(client))
            | Event::Client(ServerEvent::Said(client, Command::Refresh)) => {
                self.answer(client, self.state());
            }
            Event::Client(ServerEvent::Said(_, Command::Quit)) => return Heard::Quit,
            Event::Client(ServerEvent::Said(client, command)) => {
                if let Err(message) = self.obey(command) {
                    self.answer(client, Message::Error { message });
                }
            }
            Event::Chosen(Action::Quit) => return Heard::Quit,
            Event::Chosen(action) => {
                if let Some(command) = action.command(self.control.settings())
                    && let Err(e) = self.obey(command)
                {
                    eprintln!("{e}");
                }
            }
            Event::Client(ServerEvent::Left(_)) => {}
            Event::System(change) => self.heed(change),
            Event::Saved(saved) => {
                let error = saved.err();
                self.changed |= self.control.objects_error != error;
                self.control.objects_error = error;
            }
        }
        Heard::Fine
    }

    /// Lets the user's hand move what it holds.
    fn touch(&mut self) {
        let now = self.seconds(Instant::now());
        let layer = self.control.settings().object_layer();
        for (output, touch) in self.overlay.touches() {
            let name = self.outputs.iter().find(|(id, _)| *id == output);
            let (Some((_, name)), Some(fall)) = (name, self.falls.get(&output)) else {
                continue;
            };
            let held = &mut self.held;
            self.desks
                .desk(name, fall.points.map(f64::from), |desk| match touch {
                    Touch::Down(at) => {
                        *held = desk.hit_area(at, &[], None, layer, false).is_some()
                            && desk.grab(at, now);
                    }
                    Touch::Drag(at) if *held => desk.drag(at, now),
                    Touch::Up(at) if std::mem::take(held) => {
                        if desk.holding_cat() {
                            desk.drag(at, now);
                        }
                        desk.release(now);
                    }
                    _ => {}
                });
        }
    }

    /// Puts a snowball on the screen called `screen`, or on the one the pointer is on.
    fn make_snowball(&mut self, screen: Option<&str>) -> Result<(), String> {
        let screens: Vec<(String, Rect)> = self
            .outputs
            .iter()
            .filter_map(|(_, name)| Some((name.clone(), self.windows.screen(name)?)))
            .collect();
        let pointer = self.feed.as_ref().and_then(Feed::pointer);
        let pointer = pointer.unwrap_or([f64::NAN; 2]);
        let settings = self.control.settings();
        let (key, x) = snowball_screen(screen, &settings.screens_off, pointer, screens)?;
        let output = self.outputs.iter().find(|(_, name)| *name == key);
        let fall = output.and_then(|(id, _)| self.falls.get(id));
        let fall = fall.ok_or("Try again on a connected display.")?;
        let windows = object_windows(settings.object_layer(), &fall.local.windows);
        let (dock, still) = (fall.snow.dock(), self.around.session.reduce_motion);
        self.desks
            .desk(&key, fall.points.map(f64::from), |desk| {
                desk.make_snowball(x, dock, windows, still)
            })
            .map_err(|e| {
                match e {
                    PlacementError::Full => "This display has reached its snowball limit.",
                    PlacementError::NoRoom => {
                        "Make some space along the bottom of the screen and try again."
                    }
                }
                .into()
            })
    }

    fn obey(&mut self, command: Command) -> Result<(), String> {
        if let Command::MakeSnowball { screen } = &command {
            return self.make_snowball(screen.as_deref());
        }
        let now = self.seconds(Instant::now());
        let before = self.state();
        let result = self.control.apply(command, clock(), now);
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

    fn answer(&self, client: effects_core::ipc::server::Client, message: Message) {
        if let Some(server) = &self.server {
            server.send(client, &message);
        }
    }

    fn publish(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        if let Some(server) = self.server.as_ref().filter(|s| s.has_clients()) {
            server.broadcast(&self.state());
        }
        if let Some(tray) = &self.tray {
            tray.show(self.shown());
        }
    }

    /// Which outputs a full-screen window covers.
    fn covered(&self) -> Vec<bool> {
        self.overlay
            .outputs()
            .iter()
            .map(|o| {
                self.windows
                    .screen(&o.name)
                    .is_some_and(|frame| self.windows.full_screen(&frame))
            })
            .collect()
    }

    fn state(&self) -> Message {
        Message::State(Box::new(self.control.state(&self.screens())))
    }

    fn shown(&self) -> Shown {
        let minute = |unix_ms| local_minutes_at(unix_ms / 1000) as u64 % 1440;
        let panel = self.control.panel(&self.screens(), minute);
        Shown::new(&panel, self.control.settings().paused)
    }

    /// Key, name and whether a full-screen window covers it.
    fn screens(&self) -> Vec<(String, String, bool)> {
        self.overlay
            .outputs()
            .iter()
            .zip(self.covered())
            .map(|(o, covered)| {
                let name = if o.description.is_empty() {
                    &o.name
                } else {
                    &o.description
                };
                (o.name.clone(), name.clone(), covered)
            })
            .collect()
    }

    /// Shows, hides and draws what is due; returns how long the loop may sleep.
    fn frame(&mut self) -> Result<Option<Duration>, String> {
        let settings = self.control.settings().clone();
        let outputs: Vec<(u32, String)> = self
            .overlay
            .outputs()
            .iter()
            .map(|o| (o.id, o.name.clone()))
            .collect();
        if outputs != self.outputs {
            self.falls
                .retain(|id, _| outputs.iter().any(|(output, _)| output == id));
            self.forget_piles();
            self.outputs.clone_from(&outputs);
            self.changed = true;
        }
        let mut showing = false;
        let elsewhere = self.control.game || self.around.session.locked;
        for ((id, name), covered) in outputs.iter().zip(self.covered()) {
            let taken = covered || elsewhere;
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
            self.overlay.show(*id, on || leaving);
            showing |= on;
        }
        if let Some(feed) = &mut self.feed {
            feed.follow_pointer(showing);
        }
        let ready: Vec<(u32, String, Size)> = outputs
            .into_iter()
            .filter_map(|(id, name)| Some((id, name, self.overlay.wants(id)?)))
            .collect();
        // A break ends by the wall clock, which may be set meanwhile: look every minute.
        let wake = settings.effects_break.map(|b| {
            let left = b.until_ms.saturating_sub(clock().unix_ms);
            Duration::from_millis(left.clamp(1, 60_000))
        });
        if ready.is_empty() {
            return Ok(wake);
        }
        let now = Instant::now();
        if now < self.due {
            return Ok(Some(self.due - now));
        }
        let interval = Duration::from_secs_f64(1.0 / f64::from(settings.fps()));
        self.due += interval;
        if self.due <= now {
            self.due = now + interval;
        }
        let seconds = self.seconds(now);
        let weather = self.control.weather(seconds, local_minutes);
        let snapshot = self.windows.snapshot(seconds);
        for (id, name, size) in ready {
            self.draw(id, &name, size, &settings, weather, &snapshot, seconds)?;
        }
        Ok(Some(Duration::ZERO))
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
        now: f64,
    ) -> Result<(), String> {
        if self.falls.get(&id).is_none_or(|f| f.points != size.points) {
            let fall = Fall::new(&self.painter, size, weather, settings, self.around)?;
            if self.falls.insert(id, fall).is_some() {
                self.forget_piles();
            }
        }
        let shared = self.falls.len() > 1;
        let fall = self.falls.get_mut(&id).expect("made above");
        let Some(page) = self.overlay.page(id, size, &self.painter) else {
            return Ok(());
        };
        let [width, height] = size.points.map(f64::from);
        // Before KWin's first report, or without KWin, there are no windows to place anyway.
        let frame = self
            .windows
            .screen(name)
            .unwrap_or(Rect::new(0.0, 0.0, width, height));
        let Fall {
            scene,
            snow,
            local,
            weather: shown,
            seen,
            stays,
            drawn,
            packed,
            ..
        } = fall;
        // The first picture in a while counts as one frame, so that it starts faint.
        let frame_time = 1.5 / f64::from(settings.fps());
        let passed = (now - std::mem::replace(drawn, now)).min(frame_time);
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
        let panel = self.windows.panel(&frame).filter(|_| settings.dock_support);
        let panel = snow.dock_towards(panel);
        snow.set_dock(panel);
        snow.set_panels(&local.panels);
        let pointer = self.feed.as_ref().and_then(Feed::pointer);
        match pointer.filter(|&at| frame.contains(at)) {
            Some([x, y]) => snow.set_pointer(now, [x - frame.x, y - frame.y]),
            None => snow.hide_pointer(),
        }
        let layer = settings.object_layer();
        let scooped = Some(scene.scooped());
        let (edited, heads) = self.desks.desk(name, [width, height], |desk| {
            let edited = snow.step_objects(desk, layer, &local.windows, now, scooped);
            (edited, desk.snowman_heads())
        });
        if edited {
            self.saver.save(&self.desks);
        }
        if !self.held {
            let windows = object_windows(layer, &local.windows);
            let pointer = pointer.map(|[x, y]| [x - frame.x, y - frame.y]);
            let area = self.desks.desk(name, [width, height], |desk| {
                let params = snow.params();
                params.desktop_hover(desk, pointer?, &local.windows, panel, layer)
            });
            let covers = windows.iter().map(|w| w.frame).chain(panel);
            self.overlay.reach(id, area.map(|a| a.rect), covers);
        }
        snow.track(local.trail.make_contiguous());
        snow.step(&local.windows, &local.held);
        *packed = has_heap(snow.params()).then(|| snow.heap_generation());
        let copies = Ledger::copies(&incoming, snow);
        let step = Frame {
            params: snow.params(),
            copies: &copies,
            shatter: snow.shatter_frame(),
            outfit: outfit(heads, settings.snowman_style()),
        };
        let picture = match page {
            Page::Straight(target) => {
                scene.render(step, &target)?;
                None
            }
            Page::Copied => Some(scene.picture(size.pixels, step)?),
        };
        self.overlay.present(id, size, eased(*seen), picture)?;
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
}
