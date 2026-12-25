//! The agent's hand in the wallpaper: what the user chooses, and the next picture when its hour
//! comes.

use std::path::Path;
use std::time::{Duration, Instant};

use effects_core::Settings;
use effects_core::ipc::Command;
use effects_core::profile;
use effects_core::recipe::Recipe;
use effects_core::wallpaper::library::Library;
use effects_core::wallpaper::schedule::{SECONDS_PER_DAY, TimeOfDay};
use effects_core::wallpaper::time::WallpaperTime;

use super::{App, Event, local_seconds_at, unix_seconds};
use crate::ipc::Kept;
use crate::wallpaper::{Plasma, Wallpapers, when_ready};

/// Plasma makes the desktop of a new screen or activity a moment after KWin has it.
const MOMENT: Duration = Duration::from_secs(3);
/// The clock may be set, and the computer sleep, so the hour is looked up this often.
const OFTEN: Duration = Duration::from_secs(60);

pub struct Backdrop {
    wallpapers: Wallpapers<Plasma>,
    /// What the pictures keep to, as every client hears it.
    pub kept: Kept,
    /// Plasma has shown its desktops, so it can be asked without waiting.
    found: bool,
    /// When to put right what is on the desktops.
    settle: Option<Instant>,
    /// When to look for the next picture.
    look: Instant,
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
            wallpapers: Wallpapers::new(library.unwrap_or_default(), folder, Plasma),
            kept: Kept::new(settings.map(WallpaperTime::load).unwrap_or_default().into()),
            found: false,
            settle: None,
            look: Instant::now(),
        }
    }

    pub fn scenes(&self) -> Vec<String> {
        self.wallpapers.scenes().to_vec()
    }

    pub fn has_work(&self, settings: &Settings) -> bool {
        settings.wallpaper || !settings.wallpaper_before.0.is_empty()
    }

    pub fn found_desktops(&mut self) {
        self.found = true;
        self.settle = Some(Instant::now());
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
    pub fn await_desktops(&self) {
        let mailbox = self.mailbox.clone();
        when_ready(move || mailbox.post(Event::Desktops));
    }

    pub fn change_wallpaper(&mut self, command: &Command) -> Result<(), String> {
        let old = self.control.settings().clone();
        let mut next = old.clone();
        next.apply(command)?;
        let time = self.backdrop.time();
        let control = &mut self.control;
        let done = self
            .backdrop
            .wallpapers
            .change(&old, next, time, |s| control.keep_wallpaper(s));
        // The hours are followed from now on, whether or not Plasma was there at the start.
        self.backdrop.found |= done.is_ok();
        self.changed = true;
        done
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
            .ok_or("Wallpaper settings are unavailable.")?;
        time.save(path)
            .map_err(|e| format!("Couldn’t save the wallpaper’s time of day. {e}"))?;
        *self.backdrop.kept.lock().expect("no panic while held") = time;
        self.changed = true;
        let time = self.backdrop.time();
        self.backdrop.wallpapers.turn(self.control.settings(), time)
    }

    /// Does what is due and says when to come back.
    pub fn mind_wallpaper(&mut self) -> Option<Duration> {
        if !self.backdrop.found || !self.backdrop.has_work(self.control.settings()) {
            return None;
        }
        let now = Instant::now();
        let time = self.backdrop.time();
        let control = &mut self.control;
        let mut done = Ok(());
        if self.backdrop.settle.is_some_and(|at| at <= now) {
            let settings = control.settings().clone();
            let keep = |s: &Settings| control.keep_wallpaper(s);
            done = self.backdrop.wallpapers.settle(&settings, time, keep);
            self.backdrop.settle = done.is_err().then(|| now + OFTEN);
            self.changed = true;
        }
        if done.is_ok() && self.backdrop.look <= now {
            self.backdrop.look = now + OFTEN;
            if self.backdrop.wallpapers.is_due(control.settings(), time) {
                done = self.backdrop.wallpapers.turn(control.settings(), time);
            }
        }
        if let Err(e) = done {
            eprintln!("wallpaper: {e}");
        }
        let next = self.backdrop.settle.into_iter().chain([self.backdrop.look]);
        next.min().map(|at| at.saturating_duration_since(now))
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
