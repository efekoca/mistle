//! What the agent is set to do: the settings as it runs them, the ones it saves, and its answers
//! to commands.

use std::path::PathBuf;

use effects_core::cat::{CAT_NAME_LIMIT, DEFAULT_CAT_NAME};
use effects_core::effects_break::{Clock, MAX_MINUTES};
use effects_core::ipc::{self, Command, DockSupport};
use effects_core::panel::{self, Panel};
use effects_core::weather::{Automatic, Chosen, RestingWind, Weather};
use effects_core::{DENSITIES, FRAME_RATES, Settings, WINDS};

use crate::desktop::Counts;

/// Seconds between looks at the resting wind, which changes far slower than that.
const SHARE_EVERY: f64 = 30.0;

pub struct Control {
    /// As the agent runs them: command-line choices may differ from the saved file.
    settings: Settings,
    path: Option<PathBuf>,
    /// Without command-line choices; an error keeps a file that couldn't be read from being
    /// written over.
    saved: Result<Settings, String>,
    settings_error: Option<String>,
    /// Why what lies on the desktop can't be read or saved.
    pub objects_error: Option<String>,
    /// The automatic weather since it was turned on.
    automatic: Option<Automatic>,
    resting: RestingWind,
    share: f32,
    share_due: f64,
    /// Fewer flakes fall, to use less power.
    pub saving: bool,
    /// A game is in front.
    pub game: bool,
    /// There are frames to draw a cat from.
    pub cats: bool,
    /// There is a settings window to open.
    pub home: bool,
    /// What crosses the screens now, and whether anything could.
    pub event: panel::Event,
    pub lively: bool,
}

impl Control {
    /// Without a `path`, nothing is saved.
    pub fn new(settings: Settings, path: Option<PathBuf>, clock: Clock, now: f64) -> Self {
        let saved = path
            .as_deref()
            .map_or_else(
                || Ok(Settings::default()),
                |path| Settings::recover_with_dock_default(path, true),
            )
            .map_err(|e| {
                format!(
                    "Couldn't read your settings. Check the file and restart Mistle to save changes. {e}"
                )
            });
        let mut control = Self {
            automatic: Automatic::follow(None, settings.automatic_weather, now),
            settings,
            path,
            settings_error: saved.as_ref().err().cloned(),
            objects_error: None,
            saved,
            resting: RestingWind::new(),
            share: 1.0,
            share_due: now,
            saving: false,
            game: false,
            cats: false,
            home: false,
            event: panel::Event::Idle,
            lively: false,
        };
        control.check_break(clock);
        control
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Carries out a command that changes a setting.
    pub fn apply(&mut self, command: Command, clock: Clock, now: f64) -> Result<(), String> {
        if !supported(&command) {
            return Err("Mistle can't do this on Linux yet.".into());
        }
        let command = match command {
            Command::HoldWind { share: None } => Command::HoldWind {
                share: Some(self.shown_share()),
            },
            command => command,
        };
        self.settings.apply_at(&command, clock)?;
        self.automatic = Automatic::follow(self.automatic, self.settings.automatic_weather, now);
        self.save(|saved| {
            saved.apply_at(&command, clock).expect("validated command");
        })
    }

    /// Ends a break whose time is up; true if there was one.
    pub fn check_break(&mut self, clock: Clock) -> bool {
        let before = self.settings.effects_break;
        self.settings.check_break(clock);
        let after = self.settings.effects_break;
        if before != after {
            // A failed save stays in `settings_error`.
            let _ = self.save(|saved| saved.effects_break = after);
        }
        before.is_some() && after.is_none()
    }

    /// True once for a profile that has not seen the tour, if that can be remembered.
    pub fn owes_tour(&mut self) -> bool {
        if self.path.is_none() || self.settings.toured {
            return false;
        }
        self.settings.toured = true;
        self.save(|saved| saved.toured = true).is_ok()
    }

    /// Only what `edit` changes is written, so command-line choices stay out of the file.
    fn save(&mut self, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let saved = self.saved.as_mut().map_err(|e| e.clone())?;
        edit(saved);
        let result = saved.save(path).map_err(|e| {
            format!("Couldn't save your settings. Changes may be lost when Mistle quits. {e}")
        });
        self.settings_error = result.as_ref().err().cloned();
        result
    }

    /// A profile that never picked a wind lets it rest over the day. A run that saves nothing
    /// keeps the wind it was given.
    fn rests(&self) -> bool {
        self.path.is_some() && self.settings.wind.is_none()
    }

    fn shown_share(&self) -> f32 {
        if self.rests() {
            self.share
        } else {
            self.settings.held_share().unwrap_or(1.0)
        }
    }

    /// What falls and blows at `now`, monotonic seconds; `minutes` tells the local time.
    pub fn weather(&mut self, now: f64, minutes: impl FnOnce() -> f64) -> Weather {
        if self.rests() && now >= self.share_due {
            self.share_due = now + SHARE_EVERY;
            self.share = self.resting.update(now, minutes(), false) as f32;
        }
        Chosen {
            density: self.settings.density(),
            wind: self.settings.wind(),
            snowfall: self.settings.snowfall(),
            automatic: self.automatic,
            preview: false,
        }
        .at(now, self.shown_share())
    }

    /// `screens` in order: key, name, and whether a full-screen window covers it.
    pub fn state(&self, screens: &[(String, String, bool)], counts: &Counts) -> ipc::State {
        let s = &self.settings;
        let lying = |key: &String| counts.screens.iter().find(|(k, ..)| k == key);
        let on = |key: &String| !s.screens_off.contains(key);
        ipc::State {
            version: ipc::VERSION,
            densities: ipc::names(&DENSITIES),
            winds: ipc::names(&WINDS),
            frame_rates: FRAME_RATES.to_vec(),
            density: DENSITIES[s.density()].0.into(),
            wind: WINDS[s.wind()].0.into(),
            fps: s.fps(),
            paused: s.effects_paused(),
            break_max_minutes: Some(MAX_MINUTES),
            break_until_ms: s.effects_break.map(|b| b.until_ms),
            paused_manually: s.effects_break.map(|_| s.paused),
            status: self.status(screens).line(),
            settings_error: self.settings_error.clone(),
            dock_support: if s.dock_support {
                DockSupport::Exact
            } else {
                DockSupport::Off
            },
            keep_windows_clean: s.keep_windows_clean,
            window_snow: Some(s.window_snow()),
            tree: Some(s.tree()),
            tree_gifts: Some(s.tree_gifts()),
            tree_size: Some(s.tree_size()),
            object_layer: Some(s.object_layer()),
            snowman_style: Some(s.snowman_style()),
            flake_mode: Some(s.flake_mode()),
            flake_size: Some(s.flake_size()),
            snowfall: Some(s.snowfall()),
            automatic_weather: Some(s.automatic_weather),
            snowplow_auto: Some(s.snowplow_auto.unwrap_or(false)),
            snowplow_running: Some(self.event == panel::Event::Plow),
            snowplow_available: Some(self.lively && self.event != panel::Event::Hesper),
            cat_enabled: self.cats.then(|| s.cat_enabled()),
            cat_coat: self.cats.then(|| s.cat_coat()),
            cat_name: self.cats.then(|| s.cat_name().to_owned()),
            cat_default_name: self.cats.then(|| DEFAULT_CAT_NAME.to_owned()),
            cat_name_limit: self.cats.then_some(CAT_NAME_LIMIT),
            hesper_auto: Some(s.hesper_auto()),
            hesper_running: Some(self.event == panel::Event::Hesper),
            hesper_available: Some(self.lively && self.event != panel::Event::Plow),
            screens: screens
                .iter()
                .map(|(key, name, covered)| ipc::Screen {
                    key: key.clone(),
                    name: name.clone(),
                    on: on(key),
                    paused_reason: on(key)
                        .then(|| self.paused_reason(*covered))
                        .flatten()
                        .map(str::to_owned),
                    snowballs: lying(key).map(|&(_, here, _)| here),
                    undo_snowballs: lying(key).and_then(|&(.., undo)| undo),
                })
                .collect(),
            previewing: false,
            wallpaper: false,
            wallpaper_available: false,
            wallpaper_scenes: Vec::new(),
            wallpaper_scene: None,
            wallpaper_blocker: None,
            wallpaper_changing: None,
            wallpaper_motion: None,
            wallpaper_motion_level: None,
            wallpaper_motion_details: None,
            wallpaper_motion_scenes: None,
            updates: None,
            launch_at_login: false,
            launch_at_login_available: false,
            launch_at_login_requires_approval: None,
            power_saving: self.saving,
            wind_resting: Some(self.rests()),
            wind_held: Some(s.held_share().is_some()),
            snowballs: Some(counts.all),
            snowman: None,
            memory: None,
            recipe: None,
            recipe_trial: None,
            objects_error: self.objects_error.clone(),
            undo_snowballs: counts.undo,
            restored_snowballs: None,
            crash_report_ms: None,
            wallpaper_restore_keys: None,
            applied: None,
        }
    }

    /// Why a screen that is on shows no effects, in the words the other systems use.
    fn paused_reason(&self, covered: bool) -> Option<&'static str> {
        let s = &self.settings;
        if s.paused {
            Some("Effects are paused on every display.")
        } else if s.effects_break.is_some() {
            Some("Paused for a break.")
        } else if self.game {
            Some("Paused while a game is active.")
        } else {
            covered.then_some("Paused while an app is in full screen.")
        }
    }

    /// The tray menu's model for the screen `here`; `minute` tells the local minute of the day at
    /// a Unix time in milliseconds.
    pub fn panel(
        &self,
        screens: &[(String, String, bool)],
        counts: &Counts,
        here: Option<&str>,
        minute: impl FnOnce(u64) -> u64,
    ) -> Panel {
        let mut lying = counts.screens.iter();
        let context = panel::Context {
            status: self.status(screens),
            event: self.event,
            event_available: self.lively,
            can_remove: lying
                .any(|(key, balls, _)| Some(&**key) == here && *balls != ipc::Snowballs::default()),
            has_home: self.home,
            can_undo_remove: counts.undo.is_some(),
            can_hide_else: false,
            else_hidden: false,
        };
        Panel::new(&self.settings, context, minute)
    }

    fn status(&self, screens: &[(String, String, bool)]) -> panel::Status {
        self.standing(screens)
            .status(self.settings_error.is_some(), self.objects_error.is_some())
            .over(&self.settings)
    }

    fn standing(&self, screens: &[(String, String, bool)]) -> panel::State {
        let s = &self.settings;
        let mut on = screens
            .iter()
            .filter(|(key, ..)| !s.screens_off.contains(key))
            .peekable();
        if on.peek().is_none() {
            panel::State::Off
        } else if s.paused {
            panel::State::Paused
        } else if s.effects_break.is_some() {
            panel::State::Break
        } else if self.game {
            panel::State::Game
        } else if on.all(|&(_, _, covered)| covered) {
            panel::State::FullScreen
        } else if self.saving {
            panel::State::PowerSaver
        } else {
            panel::State::Snowing
        }
    }
}

fn supported(command: &Command) -> bool {
    matches!(
        command,
        Command::SetDensity { .. }
            | Command::SetWind { .. }
            | Command::RestWind
            | Command::HoldWind { .. }
            | Command::SetFps { .. }
            | Command::SetPaused { .. }
            | Command::StartBreak { .. }
            | Command::EndBreak
            | Command::SetDockSupport { .. }
            | Command::SetKeepWindowsClean { .. }
            | Command::SetWindowSnow { .. }
            | Command::SetFlakeMode { .. }
            | Command::SetFlakeSize { .. }
            | Command::SetSnowfall { .. }
            | Command::SetAutomaticWeather { .. }
            | Command::SetScreen { .. }
            | Command::SetTree { .. }
            | Command::SetTreeGifts { .. }
            | Command::SetTreeSize { .. }
            | Command::SetObjectLayer { .. }
            | Command::SetSnowmanStyle { .. }
            | Command::SetSnowplowAuto { .. }
            | Command::SetHesperAuto { .. }
            | Command::SetCatEnabled { .. }
            | Command::SetCatCoat { .. }
            | Command::SetCatName { .. }
            | Command::ResetEffects
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::ipc::Snowballs;
    use std::path::Path;

    fn clock(seconds: u64) -> Clock {
        Clock {
            unix_ms: 1_800_000_000_000 + 1000 * seconds,
            uptime_ms: Some(10_000_000 + 1000 * seconds),
        }
    }

    fn in_folder(name: &str, test: impl FnOnce(&Path)) {
        let dir = std::env::temp_dir().join(format!("mistle-ctl-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        test(&dir.join("settings.json"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn screens(covered: [bool; 2]) -> [(String, String, bool); 2] {
        [
            ("a".into(), "Left".into(), covered[0]),
            ("b".into(), "Right".into(), covered[1]),
        ]
    }

    #[test]
    fn a_choice_is_run_and_saved_without_the_command_lines_choices() {
        in_folder("save", |path| {
            let mut run = Settings::default();
            run.set_fps(60);
            let mut c = Control::new(run, Some(path.into()), clock(0), 0.0);
            let name = "Heavy".to_owned();
            c.apply(Command::SetDensity { name }, clock(0), 0.0)
                .unwrap();
            assert_eq!((c.settings().density(), c.settings().fps()), (3, 60));
            let saved = Settings::recover(path).unwrap();
            assert_eq!(saved.density(), 3);
            assert_eq!(saved.fps(), Settings::default().fps());
            assert!(
                saved.dock_support,
                "snow lies on the panel unless told not to"
            );
        });
    }

    #[test]
    fn the_tour_is_owed_once() {
        in_folder("tour", |path| {
            let start = || {
                let settings = Settings::recover(path).unwrap();
                Control::new(settings, Some(path.into()), clock(0), 0.0)
            };
            assert!(start().owes_tour());
            assert!(!start().owes_tour());
        });
        in_folder("broken-tour", |path| {
            std::fs::write(path, "{").unwrap();
            let mut broken = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            assert!(!broken.owes_tour(), "it would come back every time");
        });
    }

    #[test]
    fn what_linux_lacks_is_refused_and_changes_nothing() {
        in_folder("refuse", |path| {
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            for command in [
                Command::SetWallpaper { on: true },
                Command::SetLaunchAtLogin { on: true },
                Command::CheckForUpdates,
            ] {
                assert!(c.apply(command, clock(0), 0.0).is_err());
            }
            let fps = Command::SetFps { fps: 1 };
            assert!(c.apply(fps, clock(0), 0.0).is_err(), "not a frame rate");
            assert_eq!(c.settings(), &Settings::default());
            assert!(!path.exists());
        });
    }

    #[test]
    fn an_unreadable_file_is_reported_and_left_alone() {
        in_folder("broken", |path| {
            std::fs::write(path, "{").unwrap();
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            assert!(c.apply(Command::SetFps { fps: 60 }, clock(0), 0.0).is_err());
            assert_eq!(c.settings().fps(), 60, "it still runs");
            assert_eq!(std::fs::read_to_string(path).unwrap(), "{");
            let state = c.state(&screens([false; 2]), &Counts::default());
            assert!(state.settings_error.is_some());
            assert_eq!(state.status, "Snowing. Settings not saved");
        });
    }

    #[test]
    fn a_break_ends_on_time_and_leaves_a_pause_alone() {
        let mut c = Control::new(Settings::default(), None, clock(0), 0.0);
        let status = |c: &Control| c.state(&screens([false; 2]), &Counts::default()).status;
        c.apply(Command::StartBreak { minutes: 1 }, clock(0), 0.0)
            .unwrap();
        assert_eq!(status(&c), "Paused for a break");
        assert!(!c.check_break(clock(59)));
        assert!(c.check_break(clock(60)));
        assert!(!c.check_break(clock(61)));
        assert_eq!(status(&c), "Snowing");
        c.apply(Command::SetPaused { paused: true }, clock(62), 0.0)
            .unwrap();
        assert_eq!(status(&c), "Paused");
        assert!(!c.check_break(clock(63)));
    }

    #[test]
    fn the_status_names_what_stops_every_screen() {
        let mut c = Control::new(Settings::default(), None, clock(0), 0.0);
        let state = c.state(&screens([true, false]), &Counts::default());
        assert_eq!(state.status, "Snowing");
        assert_eq!(
            state.screens[0].paused_reason.as_deref(),
            Some("Paused while an app is in full screen.")
        );
        assert_eq!(state.screens[1].paused_reason, None);
        c.saving = true;
        let state = c.state(&screens([true, false]), &Counts::default());
        assert_eq!(state.status, "Snowing (power saver)");
        assert_eq!(
            c.state(&screens([true; 2]), &Counts::default()).status,
            "Paused for full screen"
        );
        for key in ["a", "b"] {
            let (key, on) = (key.to_owned(), false);
            c.apply(Command::SetScreen { key, on }, clock(0), 0.0)
                .unwrap();
        }
        let state = c.state(&screens([true; 2]), &Counts::default());
        assert_eq!(state.status, "Off on every screen");
        assert!(
            state
                .screens
                .iter()
                .all(|s| !s.on && s.paused_reason.is_none())
        );
    }

    #[test]
    fn snowballs_are_offered_for_removal_only_where_they_lie() {
        let c = Control::new(Settings::default(), None, clock(0), 0.0);
        let one = Snowballs {
            loose: 1,
            ..Snowballs::default()
        };
        let counts = Counts {
            all: one,
            undo: None,
            screens: vec![
                ("a".into(), Snowballs::default(), None),
                ("b".into(), one, None),
            ],
        };
        let offered = |here| {
            let panel = c.panel(&screens([false; 2]), &counts, here, |_| 0);
            let [_, remove, ..] = panel.tiles;
            remove.availability == panel::Availability::Enabled
        };
        assert_eq!(
            [Some("a"), Some("b"), None].map(offered),
            [false, true, false]
        );
    }

    #[test]
    fn only_an_untouched_wind_rests_and_holding_keeps_what_blows() {
        in_folder("wind", |path| {
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            // Three in the morning: well below the breeze's full strength.
            let night = c.weather(0.0, || 180.0).wind;
            assert!(night.drift < WINDS[c.settings().wind()].1.drift);
            assert_eq!(
                c.weather(1.0, || panic!("not due yet")).wind,
                night,
                "the share is kept between looks"
            );
            c.apply(Command::HoldWind { share: None }, clock(1), 1.0)
                .unwrap();
            assert_eq!(c.weather(100.0, || panic!("held")).wind, night);
            let state = c.state(&[], &Counts::default());
            assert_eq!(
                (state.wind_resting, state.wind_held),
                (Some(false), Some(true))
            );
            let name = "Windy".to_owned();
            c.apply(Command::SetWind { name }, clock(2), 2.0).unwrap();
            assert_eq!(c.weather(200.0, || panic!("chosen")).wind, WINDS[2].1);
        });
    }
}
