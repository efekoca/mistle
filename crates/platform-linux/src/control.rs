//! What the agent is set to do: the settings as it runs them, the ones it saves, and its answers
//! to commands.

use std::path::{Path, PathBuf};

use effects_core::cat::{CAT_NAME_LIMIT, DEFAULT_CAT_NAME};
use effects_core::effects_break::{Clock, MAX_MINUTES};
use effects_core::ipc::server::Client;
use effects_core::ipc::{self, Command, DockSupport, Memory};
use effects_core::memory::Memories;
use effects_core::objects::SnowballState;
use effects_core::panel::{self, Panel};
use effects_core::preview::{self, Preview};
use effects_core::recipe::Recipe;
use effects_core::screens::DisplayKeys;
use effects_core::weather::{Automatic, RestingWind, Weather};
use effects_core::{DENSITIES, FRAME_RATES, Settings, WINDS, tr, tr_with, word};

/// Beside the settings.
const MEMORY: &str = "memory.json";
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
    /// The snowman's card. `None` where nothing is saved, or when its file can't be read.
    memories: Option<Memories>,
    /// The card that clients were told of last.
    told: Option<Memory>,
    memory_error: Option<String>,
    preview: Option<Preview>,
    /// What an undo has just brought back; told once.
    pub restored: Option<ipc::Snowballs>,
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
    /// There is something to play her purr with.
    pub purrs: bool,
    /// There is a settings window to open.
    pub home: bool,
    /// Everything but the effects can be put out of sight.
    pub can_hide: bool,
    /// The wallpapers at hand, and the screens that wait for the user's own picture.
    pub scenes: Vec<String>,
    pub owed: Vec<String>,
    /// When Mistle crashed, while the user hasn't looked at the note about it.
    pub crash: Option<u64>,
    /// The wallpaper can move.
    pub moves: bool,
    /// Whether the desktop starts Mistle; `None` where it can't.
    pub starts: Option<bool>,
    /// `None` where new versions come another way.
    pub updates: Option<ipc::Updates>,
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
                tr_with(
                    "Couldn't read your settings. Check the file and restart Mistle to save changes. {0}",
                    &[&e],
                )
            });
        let memories = path
            .as_deref()
            .map(|path| Memories::recover(&path.with_file_name(MEMORY)))
            .transpose();
        let mut control = Self {
            automatic: Automatic::follow(None, settings.automatic_weather, now),
            settings,
            path,
            settings_error: saved.as_ref().err().cloned(),
            objects_error: None,
            memory_error: memories.as_ref().err().map(|e| {
                tr_with(
                    "Couldn’t read your memory. Check memory.json and restart Mistle. {0}",
                    &[e],
                )
            }),
            memories: memories.ok().flatten(),
            told: None,
            preview: None,
            restored: None,
            saved,
            resting: RestingWind::new(),
            share: 1.0,
            share_due: now,
            saving: false,
            game: false,
            cats: false,
            purrs: false,
            home: false,
            can_hide: false,
            scenes: Vec::new(),
            owed: Vec::new(),
            crash: None,
            moves: false,
            starts: None,
            updates: None,
            event: panel::Event::Idle,
            lively: false,
        };
        control.check_break(clock);
        control
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Where the settings are saved.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Carries out a command that changes a setting, or what a client looks at.
    pub fn apply(
        &mut self,
        command: Command,
        from: Option<Client>,
        clock: Clock,
        now: f64,
    ) -> Result<(), String> {
        if !supported(&command) {
            return Err(tr("Mistle can't do this on Linux yet.").into());
        }
        let command = match command {
            Command::HoldWind { share: None } => Command::HoldWind {
                share: Some(self.shown_share()),
            },
            command => command,
        };
        let trial = preview::tries_rest(self.preview.as_ref());
        self.settings.apply_shown(&command, clock, trial)?;
        self.automatic = Automatic::follow(self.automatic, self.settings.automatic_weather, now);
        self.preview = Preview::after(self.preview.take(), &command, from);
        // A look around leaves the file alone.
        if matches!(
            command,
            Command::Preview { .. } | Command::EndPreview | Command::PreviewRecipe { .. }
        ) {
            return Ok(());
        }
        self.save(|saved| {
            let done = saved.apply_shown(&command, clock, trial);
            done.expect("validated command");
        })
    }

    /// Its preview goes with a client; true if there was one.
    pub fn left(&mut self, client: Client) -> bool {
        self.preview.take_if(|p| p.client == client).is_some()
    }

    /// Offers a card for the snowman of `balls` balls that the user has just built at `minutes`,
    /// local time, in `weather`.
    pub fn offer(&mut self, balls: usize, minutes: f64, weather: &Weather) {
        let (style, density) = (self.settings.snowman_style(), weather.presets.0);
        let drift = weather.wind.drift;
        let offer = |cards: &mut Memories| {
            cards.offer(minutes.floor() as i64, balls, style, density, drift)
        };
        // A failed save stays in `memory_error`.
        let _ = self.edit_memory(offer);
    }

    /// Keeps the card on show for good, or takes it away.
    pub fn settle_memory(
        &mut self,
        settle: impl FnOnce(&mut Memories) -> bool,
    ) -> Result<(), String> {
        let told = self.told.clone().ok_or(tr("There’s no memory to edit."))?;
        // A second click on an offer that is gone must not reach the card below it.
        self.edit_memory(|cards| cards.visible() == Some(&told) && settle(cards))
    }

    /// Clients hear of the state as it is now.
    pub fn tell(&mut self) {
        let shown = self.memories.as_ref().and_then(Memories::visible);
        self.told = shown.cloned();
        self.restored = None;
    }

    pub fn edit_memory(&mut self, edit: impl FnOnce(&mut Memories) -> bool) -> Result<(), String> {
        const NONE: &str = word("Memories are unavailable.");
        let path = self.path.as_ref().ok_or(tr(NONE))?.with_file_name(MEMORY);
        let mut next = self.memories.clone().ok_or(tr(NONE))?;
        if !edit(&mut next) {
            return Ok(());
        }
        let saved = next.save(&path);
        let saved = saved.map_err(|e| tr_with("Couldn’t save your memory. {0}", &[&e]));
        self.memory_error = saved.as_ref().err().cloned();
        if saved.is_ok() {
            self.memories = Some(next);
        }
        saved
    }

    /// Runs by what `next` says of the wallpaper once that is saved.
    pub fn keep_wallpaper(&mut self, next: &Settings) -> Result<(), String> {
        if self.path.is_none() {
            return Err(tr("Wallpaper settings are unavailable.").into());
        }
        let copy = |to: &mut Settings| {
            to.wallpaper = next.wallpaper;
            to.wallpaper_scene.clone_from(&next.wallpaper_scene);
            to.wallpaper_before.clone_from(&next.wallpaper_before);
        };
        self.save_or_forget(copy)?;
        copy(&mut self.settings);
        Ok(())
    }

    pub fn remember_displays(&mut self, keys: DisplayKeys) {
        if keys == self.settings.display_keys {
            return;
        }
        self.settings.display_keys = keys.clone();
        if let Err(e) = self.save(|saved| saved.display_keys = keys) {
            eprintln!("{e}");
        }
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
        self.save_or_forget(|saved| saved.toured = true).is_ok()
    }

    /// For what holds only once it is saved: a later save must not bring it back.
    fn save_or_forget(&mut self, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let before = self.saved.clone();
        let result = self.save(edit);
        if result.is_err() {
            self.saved = before;
        }
        result
    }

    /// Only what `edit` changes is written, so command-line choices stay out of the file.
    fn save(&mut self, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let saved = self.saved.as_mut().map_err(|e| e.clone())?;
        edit(saved);
        let result = saved.save(path).map_err(|e| {
            tr_with(
                "Couldn't save your settings. Changes may be lost when Mistle quits. {0}",
                &[&e],
            )
        });
        self.settings_error = result.as_ref().err().cloned();
        result
    }

    /// A run that saves nothing keeps the wind it was given.
    fn rests(&self) -> bool {
        self.path.is_some() && preview::rests(&self.settings, self.preview.as_ref())
    }

    fn shown_share(&self) -> f32 {
        if self.rests() {
            self.share
        } else {
            preview::held_share(&self.settings, self.preview.as_ref())
        }
    }

    /// What falls and blows at `now`, monotonic seconds; `minutes` tells the local time.
    pub fn weather(&mut self, now: f64, minutes: impl FnOnce() -> f64) -> Weather {
        if self.rests() && now >= self.share_due {
            self.share_due = now + SHARE_EVERY;
            self.share = self.resting.update(now, minutes(), false) as f32;
        }
        preview::weather(&self.settings, self.preview.as_ref(), self.automatic)
            .at(now, self.shown_share())
    }

    /// `screens` in order: key, name, and whether a full-screen window covers it.
    pub fn state(&self, screens: &[(String, String, bool)], balls: &SnowballState) -> ipc::State {
        let s = &self.settings;
        let lying = |key: &String| balls.per_screen.iter().find(|(k, _)| k == key);
        let undo = balls.undo.values().copied().reduce(|a, b| ipc::Snowballs {
            loose: a.loose + b.loose,
            snowmen: a.snowmen + b.snowmen,
        });
        let on = |key: &String| !s.screens_off.contains(key);
        ipc::State {
            version: ipc::VERSION,
            language: Some(s.language),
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
            settings_error: self.unsaved(),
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
            cozy_box: self.cats.then(|| s.cozy_box()),
            cat_purr: (self.cats && self.purrs).then(|| s.cat_purr()),
            cat_size: self.cats.then(|| s.cat_size()),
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
                    snowballs: lying(key).map(|&(_, here)| here),
                    undo_snowballs: balls.undo.get(key).copied(),
                })
                .collect(),
            previewing: self.preview.is_some(),
            wallpaper: s.wallpaper,
            wallpaper_available: !self.scenes.is_empty(),
            wallpaper_scenes: self.scenes.clone(),
            wallpaper_scene: (!self.scenes.is_empty()).then(|| s.scene().to_owned()),
            wallpaper_blocker: None,
            wallpaper_changing: None,
            wallpaper_motion: Some(s.wallpaper_motion()),
            wallpaper_motion_level: Some(s.wallpaper_motion_level()),
            wallpaper_motion_details: Some(s.wallpaper_motion_details()),
            wallpaper_motion_scenes: Some(if self.moves {
                self.scenes.clone()
            } else {
                Vec::new()
            }),
            updates: self.updates.clone(),
            launch_at_login: self.starts == Some(true),
            launch_at_login_available: self.starts.is_some(),
            launch_at_login_requires_approval: None,
            power_saving: self.saving,
            wind_resting: Some(self.rests()),
            wind_held: Some(s.held_share().is_some()),
            snowballs: Some(balls.total),
            snowman: balls.snowman.clone(),
            memory: self.memories.as_ref().and_then(Memories::visible).cloned(),
            recipe: Some(Recipe::of(s).code()),
            recipe_trial: self.preview.as_ref().and_then(|p| p.recipe.clone()),
            objects_error: self.objects_error.clone(),
            undo_snowballs: undo,
            restored_snowballs: self.restored,
            crash_report_ms: self.crash,
            wallpaper_restore_keys: Some(self.owed.clone()),
            applied: None,
        }
    }

    fn unsaved(&self) -> Option<String> {
        let errors = [&self.settings_error, &self.memory_error];
        let errors: Vec<&str> = errors.into_iter().flatten().map(String::as_str).collect();
        (!errors.is_empty()).then(|| errors.join("\n"))
    }

    /// Why a screen that is on shows no effects, in the words the other systems use.
    fn paused_reason(&self, covered: bool) -> Option<&'static str> {
        let s = &self.settings;
        if s.paused {
            Some(tr("Effects are paused on every display."))
        } else if s.effects_break.is_some() {
            Some(tr("Paused for a break."))
        } else if self.game {
            Some(tr("Paused while a game is active."))
        } else {
            covered.then_some(tr("Paused while an app is in full screen."))
        }
    }

    /// The tray menu's model for the screen `here`, with everything else on show or `else_hidden`;
    /// `minute` tells the local minute of the day at
    /// a Unix time in milliseconds.
    pub fn panel(
        &self,
        screens: &[(String, String, bool)],
        balls: &SnowballState,
        here: Option<&str>,
        else_hidden: bool,
        minute: impl FnOnce(u64) -> u64,
    ) -> Panel {
        let mut lying = balls.per_screen.iter();
        let mut on = screens
            .iter()
            .filter(|(key, ..)| !self.settings.screens_off.contains(key));
        let context = panel::Context {
            status: self.status(screens),
            event: self.event,
            event_available: self.lively,
            can_remove: lying
                .any(|(key, balls)| Some(&**key) == here && *balls != ipc::Snowballs::default()),
            has_home: self.home,
            can_undo_remove: on.any(|(key, ..)| balls.undo.contains_key(key)),
            // Under full-screen apps alone there is no desktop to see.
            can_hide_else: self.can_hide && screens.iter().any(|&(_, _, covered)| !covered),
            else_hidden,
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
        Command::SetLanguage { .. }
            | Command::SetDensity { .. }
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
            | Command::SetCozyBox { .. }
            | Command::SetCatPurr { .. }
            | Command::SetCatSize { .. }
            | Command::SetWallpaperMotion { .. }
            | Command::SetWallpaperMotionLevel { .. }
            | Command::SetWallpaperMotionDetails { .. }
            | Command::ResetEffects
            | Command::Preview { .. }
            | Command::EndPreview
            | Command::PreviewRecipe { .. }
            | Command::ApplyRecipe { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::ipc::Snowballs;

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
            c.apply(Command::SetDensity { name }, None, clock(0), 0.0)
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
    fn her_size_is_saved_and_shown_where_she_is_available() {
        in_folder("cat-size", |path| {
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            let size = |c: &Control| {
                c.state(&screens([false; 2]), &SnowballState::default())
                    .cat_size
            };
            assert_eq!(size(&c), None);
            c.cats = true;
            assert_eq!(size(&c), Some(100));
            for percent in [80, 155, 200] {
                c.apply(Command::SetCatSize { percent }, None, clock(0), 0.0)
                    .unwrap();
                assert_eq!(size(&c), Some(percent));
                assert_eq!(Settings::recover(path).unwrap().cat_size(), percent);
            }
            assert!(
                c.apply(Command::SetCatSize { percent: 205 }, None, clock(0), 0.0)
                    .is_err()
            );
            assert_eq!(size(&c), Some(200));
        });
    }

    #[test]
    fn a_preview_is_seen_until_its_client_ends_it_or_leaves_and_never_saved() {
        in_folder("preview", |path| {
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            let preview = || Command::Preview {
                density: Some("Heavy".into()),
                wind: Some("Blizzard".into()),
            };
            let falls = |c: &mut Control| c.weather(0.0, || 720.0).presets;
            let own = falls(&mut c);
            for leave in [false, true] {
                c.apply(preview(), Some(7), clock(0), 0.0).unwrap();
                assert_eq!(falls(&mut c), (3, 3));
                let state = c.state(&[], &SnowballState::default());
                assert!(state.previewing && state.wind_resting == Some(false));
                assert_eq!(state.density, DENSITIES[own.0].0, "the choice stays");
                c.apply(Command::EndPreview, Some(8), clock(0), 0.0)
                    .unwrap();
                assert!(!c.left(8), "another client's");
                if leave {
                    assert!(c.left(7));
                } else {
                    c.apply(Command::EndPreview, Some(7), clock(0), 0.0)
                        .unwrap();
                }
                assert_eq!(falls(&mut c), own);
            }
            assert!(!path.exists());
        });
    }

    #[test]
    fn a_snowmans_card_is_offered_kept_and_forgotten() {
        in_folder("memory", |path| {
            let start = || Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            let mut c = start();
            let weather = c.weather(0.0, || 720.0);
            c.offer(2, 720.0, &weather);
            let shown = |c: &Control| c.state(&[], &SnowballState::default()).memory;
            assert_eq!(shown(&c).map(|m| (m.balls, m.kept)), Some((2, false)));
            c.edit_memory(Memories::keep).unwrap();
            let mut c = start();
            assert_eq!(shown(&c).map(|m| m.kept), Some(true));
            c.edit_memory(Memories::forget).unwrap();
            assert_eq!(shown(&start()), None);
            std::fs::write(path.with_file_name(MEMORY), "[").unwrap();
            let _ = std::fs::remove_file(path.with_file_name(format!("{MEMORY}.bak")));
            let mut c = start();
            let error = c.state(&[], &SnowballState::default()).settings_error;
            println!("{error:?}");
            assert_eq!(c.edit_memory(Memories::keep).is_err(), error.is_some());
        });
        let mut c = Control::new(Settings::default(), None, clock(0), 0.0);
        assert!(c.edit_memory(Memories::keep).is_err(), "nothing is saved");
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
    fn what_counts_only_once_saved_doesnt_come_back_with_a_later_save() {
        in_folder("later", |path| {
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            // Nothing takes the place of a folder.
            std::fs::create_dir(path).unwrap();
            let next = Settings {
                wallpaper: true,
                ..Settings::default()
            };
            assert!(c.keep_wallpaper(&next).is_err());
            assert!(!c.owes_tour(), "it would come back every time");
            let name = "Heavy".to_owned();
            let density = Command::SetDensity { name };
            assert!(c.apply(density, None, clock(0), 0.0).is_err());
            std::fs::remove_dir(path).unwrap();
            c.apply(Command::SetFps { fps: 20 }, None, clock(0), 0.0)
                .unwrap();
            let saved = Settings::recover(path).unwrap();
            assert_eq!((saved.density(), saved.fps()), (3, 20));
            assert!(!saved.wallpaper && !saved.toured);
        });
    }

    #[test]
    fn what_linux_lacks_is_refused_and_changes_nothing() {
        in_folder("refuse", |path| {
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            for command in [
                Command::CheckForUpdates,
                Command::SetLaunchAtLogin { on: true },
                Command::CheckForUpdates,
            ] {
                assert!(c.apply(command, None, clock(0), 0.0).is_err());
            }
            let fps = Command::SetFps { fps: 1 };
            assert!(
                c.apply(fps, None, clock(0), 0.0).is_err(),
                "not a frame rate"
            );
            assert_eq!(c.settings(), &Settings::default());
            assert!(!path.exists());
        });
    }

    #[test]
    fn an_unreadable_file_is_reported_and_left_alone() {
        in_folder("broken", |path| {
            std::fs::write(path, "{").unwrap();
            let mut c = Control::new(Settings::default(), Some(path.into()), clock(0), 0.0);
            assert!(
                c.apply(Command::SetFps { fps: 60 }, None, clock(0), 0.0)
                    .is_err()
            );
            assert_eq!(c.settings().fps(), 60, "it still runs");
            assert_eq!(std::fs::read_to_string(path).unwrap(), "{");
            let state = c.state(&screens([false; 2]), &SnowballState::default());
            assert!(state.settings_error.is_some());
            assert_eq!(state.status, "Snowing. Settings not saved");
        });
    }

    #[test]
    fn a_break_ends_on_time_and_leaves_a_pause_alone() {
        let mut c = Control::new(Settings::default(), None, clock(0), 0.0);
        let status = |c: &Control| {
            c.state(&screens([false; 2]), &SnowballState::default())
                .status
        };
        c.apply(Command::StartBreak { minutes: 1 }, None, clock(0), 0.0)
            .unwrap();
        assert_eq!(status(&c), "Paused for a break");
        assert!(!c.check_break(clock(59)));
        assert!(c.check_break(clock(60)));
        assert!(!c.check_break(clock(61)));
        assert_eq!(status(&c), "Snowing");
        c.apply(Command::SetPaused { paused: true }, None, clock(62), 0.0)
            .unwrap();
        assert_eq!(status(&c), "Paused");
        assert!(!c.check_break(clock(63)));
    }

    #[test]
    fn the_status_names_what_stops_every_screen() {
        let mut c = Control::new(Settings::default(), None, clock(0), 0.0);
        let state = c.state(&screens([true, false]), &SnowballState::default());
        assert_eq!(state.status, "Snowing");
        assert_eq!(
            state.screens[0].paused_reason.as_deref(),
            Some("Paused while an app is in full screen.")
        );
        assert_eq!(state.screens[1].paused_reason, None);
        c.saving = true;
        let state = c.state(&screens([true, false]), &SnowballState::default());
        assert_eq!(state.status, "Snowing (power saver)");
        assert_eq!(
            c.state(&screens([true; 2]), &SnowballState::default())
                .status,
            "Paused for full screen"
        );
        for key in ["a", "b"] {
            let (key, on) = (key.to_owned(), false);
            c.apply(Command::SetScreen { key, on }, None, clock(0), 0.0)
                .unwrap();
        }
        let state = c.state(&screens([true; 2]), &SnowballState::default());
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
        let counts = SnowballState {
            total: one,
            per_screen: vec![("a".into(), Snowballs::default()), ("b".into(), one)],
            ..SnowballState::default()
        };
        let offered = |here| {
            let panel = c.panel(&screens([false; 2]), &counts, here, false, |_| 0);
            let [_, remove, ..] = panel.tiles;
            remove.availability == panel::Availability::Enabled
        };
        assert_eq!(
            [Some("a"), Some("b"), None].map(offered),
            [false, true, false]
        );
    }

    #[test]
    fn everything_else_can_be_hidden_only_where_a_desktop_shows() {
        let mut c = Control::new(Settings::default(), None, clock(0), 0.0);
        c.can_hide = true;
        let offered = |c: &Control, covered| {
            let balls = SnowballState::default();
            let panel = c.panel(&screens(covered), &balls, None, false, |_| 0);
            panel.hide_else.enabled()
        };
        assert!(offered(&c, [true, false]));
        assert!(!offered(&c, [true, true]));
        c.can_hide = false;
        assert!(!offered(&c, [false, false]));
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
            c.apply(Command::HoldWind { share: None }, None, clock(1), 1.0)
                .unwrap();
            assert_eq!(c.weather(100.0, || panic!("held")).wind, night);
            let state = c.state(&[], &SnowballState::default());
            assert_eq!(
                (state.wind_resting, state.wind_held),
                (Some(false), Some(true))
            );
            let name = "Windy".to_owned();
            c.apply(Command::SetWind { name }, None, clock(2), 2.0)
                .unwrap();
            assert_eq!(c.weather(200.0, || panic!("chosen")).wind, WINDS[2].1);
        });
    }
}
