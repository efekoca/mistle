//! The agent's hand in the wallpaper: what the user chooses, the next picture when its hour comes,
//! and the light that moves over it.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use effects_core::ipc::Command;
use effects_core::profile;
use effects_core::recipe::Recipe;
use effects_core::wallpaper::library::Library;
use effects_core::wallpaper::motion::{MotionClock, due, frame_period, motion_uniforms};
use effects_core::wallpaper::schedule::{SECONDS_PER_DAY, TimeOfDay};
use effects_core::wallpaper::skein::{Sky, Watch};
use effects_core::wallpaper::time::WallpaperTime;
use effects_core::wallpaper::{Light, MotionScene};
use effects_core::{Settings, tr, tr_with};
use effects_render::motion::artwork;

use super::{App, Event, clock, eased, local_seconds_at, unix_seconds};
use crate::gnome;
use crate::ipc::Kept;
use crate::kwin::Screen;
use crate::motion::Motion;
use crate::overlay::{Page, Place};
use crate::plasma::when_ready;
use crate::wallpaper::{Changes, Desktops, Wallpapers};

/// Plasma makes the desktop of a new screen or activity a moment after KWin has it.
const MOMENT: Duration = Duration::from_secs(3);
/// The clock may be set, and the computer sleep, so the hour is looked up this often.
const OFTEN: Duration = Duration::from_secs(60);
/// A Plasma that hasn't answered by now isn't there, or hangs; this long later it is asked again.
const LATER: Duration = Duration::from_secs(600);
/// Seconds a window has to hide the desktop before the light behind it goes.
const HIDDEN: f64 = 1.0;

/// The light on one screen.
#[derive(Default)]
struct View {
    clock: Option<MotionClock>,
    light: Option<Light>,
    /// When it was last drawn.
    drawn: Option<f64>,
    geese: Watch,
    /// The rows the geese fly on, while they do.
    sky: Option<Place>,
}

pub struct Backdrop {
    wallpapers: Wallpapers<Desktops>,
    /// What the pictures keep to, as every client hears it.
    pub kept: Kept,
    /// When Plasma last gave a sign: right after one, what it is asked for won't keep the snow
    /// waiting.
    answered: Option<Instant>,
    /// Since when it is being asked for one.
    asked: Option<Instant>,
    /// Its desktops may show something else than they did.
    stale: bool,
    /// When to put right what is on the desktops.
    settle: Option<Instant>,
    /// When to look for the next picture, and whether there is one.
    look: Instant,
    turn: bool,
    /// Plasma has written down something, perhaps a picture that the user chose.
    pub changes: Option<Changes>,
    /// Made with the first light.
    motion: Option<Motion>,
    /// By output.
    views: HashMap<u32, View>,
    /// Since when a window hides the desktop, by output.
    hidden: HashMap<u32, f64>,
}

impl Backdrop {
    pub fn new(settings: Option<&Path>) -> Self {
        // Nothing would remember the user's own pictures.
        let library = settings
            .and_then(|_| std::env::current_exe().ok())
            .and_then(|exe| Some(exe.parent()?.parent()?.join("share/mistle/wallpapers")))
            .map(Library::load);
        let folder = profile::data().join("wallpapers");
        Self {
            wallpapers: Wallpapers::new(library.unwrap_or_default(), folder, Desktops::here()),
            kept: Kept::new(settings.map(WallpaperTime::load).unwrap_or_default().into()),
            answered: None,
            asked: None,
            stale: false,
            settle: None,
            look: Instant::now(),
            turn: false,
            changes: Changes::follow()
                .inspect_err(|e| eprintln!("can't follow the desktop's settings: {e}"))
                .ok(),
            motion: None,
            views: HashMap::new(),
            hidden: HashMap::new(),
        }
    }

    pub fn scenes(&self) -> Vec<String> {
        self.wallpapers.scenes().to_vec()
    }

    pub fn has_work(&self, settings: &Settings) -> bool {
        settings.wallpaper || !settings.wallpaper_before.0.is_empty()
    }

    pub fn hear_plasma(&mut self) {
        self.asked = None;
        self.answered = Some(Instant::now());
    }

    /// Notes where the screens are.
    pub fn see(&self, screens: &[Screen]) {
        let at = screens.iter().map(|s| [s.x, s.y, s.w, s.h]);
        self.wallpapers.shell().see(at);
    }

    pub fn settle_soon(&mut self) {
        self.settle = Some(Instant::now() + MOMENT);
    }

    /// The time the pictures show.
    fn time(&self) -> TimeOfDay {
        let seconds = local_seconds_at(unix_seconds()).rem_euclid(SECONDS_PER_DAY.into());
        let now = TimeOfDay::from_seconds(seconds as u32).expect("within a day");
        self.kept.lock().expect("no panic while held").at(now)
    }
}

impl App {
    /// Has `Event::Desktops` come once Plasma has its desktops up and answers. GNOME's settings
    /// always do.
    pub fn await_desktops(&mut self) {
        self.backdrop.asked = Some(Instant::now());
        let mailbox = self.mailbox.clone();
        if gnome::here() {
            return mailbox.post(Event::Desktops);
        }
        when_ready(move || mailbox.post(Event::Desktops));
    }

    pub fn change_wallpaper(&mut self, command: &Command) -> Result<(), String> {
        let old = self.control.settings().clone();
        let mut next = old.clone();
        next.apply(command)?;
        let time = self.backdrop.time();
        let control = &mut self.control;
        self.changed = true;
        self.backdrop
            .wallpapers
            .change(&old, next, time, |s| control.keep_wallpaper(s))
    }

    /// Changes to the scene of a recipe.
    pub fn take_scene(&mut self, code: &str) -> Result<(), String> {
        let scene = Recipe::decode(code)?.scene;
        if self.control.scenes.is_empty() || scene == self.control.settings().scene() {
            return Ok(());
        }
        self.change_wallpaper(&Command::SetWallpaperScene { scene })
    }

    pub fn set_hour(&mut self, time: WallpaperTime) -> Result<(), String> {
        let path = self
            .control
            .path()
            .ok_or(tr("Wallpaper settings are unavailable."))?;
        time.save(path)
            .map_err(|e| tr_with("Couldn’t save the wallpaper’s time of day. {0}", &[&e]))?;
        *self.backdrop.kept.lock().expect("no panic while held") = time;
        self.changed = true;
        let time = self.backdrop.time();
        self.backdrop.wallpapers.turn(self.control.settings(), time)
    }

    /// Does what is due and says when to come back.
    pub fn mind_wallpaper(&mut self) -> Option<Duration> {
        // Read in any case: what waits there would keep waking the loop.
        self.backdrop.stale |= self.backdrop.changes.as_ref().is_some_and(Changes::any);
        if !self.backdrop.has_work(self.control.settings()) {
            return None;
        }
        let now = Instant::now();
        let time = self.backdrop.time();
        let Backdrop {
            wallpapers,
            answered,
            asked,
            stale,
            settle,
            look,
            turn,
            ..
        } = &mut self.backdrop;
        if *look <= now {
            *look = now + OFTEN;
            *turn = wallpapers.is_due(self.control.settings(), time);
        }
        let settles = settle.is_some_and(|at| at <= now);
        if settles || *turn || *stale {
            if answered.take().is_some_and(|at| now - at < MOMENT) {
                self.freshen(settles, now, time);
            } else if asked.is_none_or(|at| now - at >= LATER) {
                self.await_desktops();
            }
        }
        // While Plasma is being asked, its answer wakes the loop.
        let settle = self.backdrop.settle.filter(|at| *at > now);
        let next = settle.into_iter().chain([self.backdrop.look]).min();
        next.map(|at| at.saturating_duration_since(now))
    }

    fn freshen(&mut self, settles: bool, now: Instant, time: TimeOfDay) {
        let control = &mut self.control;
        let wallpapers = &mut self.backdrop.wallpapers;
        self.backdrop.stale = false;
        let turns = std::mem::take(&mut self.backdrop.turn);
        let settings = control.settings().clone();
        let done = if settles {
            let done = wallpapers.settle(&settings, time, |s| control.keep_wallpaper(s));
            self.backdrop.settle = done.is_err().then(|| now + OFTEN);
            self.changed = true;
            done
        } else if turns {
            wallpapers.turn(&settings, time)
        } else {
            wallpapers.refresh();
            Ok(())
        };
        if let Err(e) = done {
            eprintln!("wallpaper: {e}");
        }
    }

    /// Draws the light over the wallpaper where it is due, on the screens that show snow; says when
    /// to come back.
    pub fn enliven(&mut self) -> Result<Option<Duration>, String> {
        let settings = self.control.settings();
        let scene = settings.scene().to_owned();
        let still = self.around.session.reduce_motion || self.overlay.copies(&self.painter);
        let moves = settings.wallpaper && settings.wallpaper_motion() && !still;
        let kind = MotionScene::from_id(&scene).filter(|_| moves);
        let level = settings.wallpaper_motion_level();
        let details = settings.wallpaper_motion_details();
        let saving = self.around.power.flake_scale() < 1.0;
        // Since the computer started, so that a restart doesn't bring the same geese at once.
        let now = clock().uptime_ms.unwrap_or_default() as f64 / 1000.0;
        let minute = (self.backdrop.time().seconds() / 60) as u16;
        let mut wait: Option<f64> = None;
        let mut soon = |at: f64| wait = Some(wait.map_or(at, |wait| wait.min(at)));
        for (id, name) in self.outputs.clone() {
            let fall = self
                .falls
                .get(&id)
                .filter(|fall| fall.shown && fall.seen > 0.0);
            let screen = self.windows.screen(&name);
            let hides = screen.is_some_and(|screen| self.windows.hides_desktop(&screen));
            let since = hides.then(|| *self.backdrop.hidden.entry(id).or_insert(now));
            if since.is_none() {
                self.backdrop.hidden.remove(&id);
            }
            let hidden = since.is_some_and(|since| now - since >= HIDDEN);
            let drawing = screen.filter(|_| !hidden).and_then(|screen| {
                self.backdrop
                    .wallpapers
                    .drawing(&scene, [screen.x, screen.y])
            });
            let live = kind.zip(drawing).zip(fall);
            self.overlay.show(id, Place::Back, live.is_some());
            let Some(((kind, drawing), fall)) = live else {
                if let Some(sky) = self.backdrop.views.remove(&id).and_then(|view| view.sky) {
                    self.overlay.show(id, sky, false);
                }
                continue;
            };
            if let Some(since) = since {
                soon(since + HIDDEN);
            }
            let strength = eased(fall.seen);
            let art = artwork(fall.points, drawing);
            let view = self.backdrop.views.entry(id).or_default();
            if self.backdrop.motion.is_none() {
                self.backdrop.motion = Some(Motion::new(&self.painter)?);
            }
            let motion = self.backdrop.motion.as_ref().expect("made above");

            if due(view.drawn, now, saving)
                && let Some(size) = self.overlay.wants(id, Place::Back)
                && let Some(Page::Straight(target)) =
                    self.overlay.page(id, Place::Back, size, &self.painter)
            {
                let passed = view.drawn.map_or(0.0, |drawn| now - drawn);
                // On time again after a late one, as long as it wasn't too late.
                let period = frame_period(saving);
                let on_time = view.drawn.map(|drawn| drawn + period);
                view.drawn = Some(on_time.filter(|at| now - at < period).unwrap_or(now));
                let target_light = Light::at(minute);
                let light = view.light.unwrap_or(target_light);
                let light = light.toward(target_light, passed);
                view.light = Some(light);
                let wind = fall.weather.presets.1;
                let clock = MotionClock::sample(view.clock, now, level, wind, details);
                view.clock = Some(clock);
                let uniforms = motion_uniforms(art, kind, light, now, &clock, false);
                motion.light(&target, &uniforms, clock.detail_mix as f32)?;
                self.overlay
                    .present(id, Place::Back, size, strength, None)?;
            }
            // While the compositor wants no picture yet, its word wakes the loop.
            if let Some(drawn) = view.drawn.filter(|_| !due(view.drawn, now, saving)) {
                soon(drawn + frame_period(saving));
            }

            let light = view.light.unwrap_or(Light::at(minute));
            let points = fall.points.map(|n| n as f32);
            match view.geese.look(now, art, points, light.daylight, saving) {
                Sky::Empty => {
                    if let Some(sky) = view.sky.take() {
                        self.overlay.show(id, sky, false);
                    }
                }
                Sky::Unchanged => {}
                Sky::Frame(strip, uniforms) => {
                    let sky = Place::Sky([strip.top as u32, strip.height as u32]);
                    if view.sky.is_some_and(|shown| shown != sky) {
                        self.overlay.show(id, sky, false);
                    }
                    view.sky = Some(sky);
                    self.overlay.show(id, sky, true);
                    if let Some(size) = self.overlay.wants(id, sky)
                        && let Some(Page::Straight(target)) =
                            self.overlay.page(id, sky, size, &self.painter)
                    {
                        motion.geese(&target, &uniforms)?;
                        self.overlay.present(id, sky, size, strength, None)?;
                    }
                }
            }
            if let Some(at) = view.geese.next_frame() {
                soon(at);
            }
        }
        self.backdrop
            .views
            .retain(|id, _| self.outputs.iter().any(|(output, _)| output == id));
        Ok(wait.map(|at| Duration::from_secs_f64((at - now).clamp(0.001, 60.0))))
    }

    pub fn leave_wallpaper(&mut self) {
        let settings = self.control.settings().clone();
        let (time, control) = (self.backdrop.time(), &mut self.control);
        let left = (self.backdrop.wallpapers).leave(&settings, time, |s| control.keep_wallpaper(s));
        if let Err(e) = left {
            eprintln!("wallpaper: {e}");
        }
    }

    /// The screens that wait for the user's own picture.
    pub fn owed_pictures(&self) -> Vec<String> {
        let screen = |at: [f64; 4]| self.windows.screen_at(at[0], at[1]).map(str::to_owned);
        self.backdrop
            .wallpapers
            .owed(self.control.settings(), screen)
    }
}
