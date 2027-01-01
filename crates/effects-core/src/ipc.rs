//! What the agent and Home say to each other over a Unix socket: one JSON object a line, its kind
//! in `type`. Example lines both sides test against are in `protocol.jsonl` beside this crate.

pub mod server;

use serde::{Deserialize, Serialize};

use crate::effects_break::{Clock, EffectsBreak};
use crate::recipe::Recipe;
use crate::tree::{Tree, TreeGifts};
use crate::{
    CatCoat, DEFAULT_WIND, DENSITIES, FRAME_RATES, FlakeMode, FlakeSize, Language, MotionLevel,
    ObjectLayer, Settings, SnowmanStyle, WINDS, tr, tr_with,
};

/// Raised whenever a change would break the other side.
pub const VERSION: u32 = 3;

/// The longest line either side accepts, newline included.
pub const MAX_LINE: usize = 64 * 1024;

/// Home to the agent. A setting is given its value rather than toggled, so sending it twice stores
/// the same. What it asks of the system, actions on the desktop and breaks happen again each time:
/// never resend a command because its answer was lost.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Request a fresh snapshot without changing settings.
    Refresh,
    SetLanguage {
        language: Language,
    },
    SetDensity {
        name: String,
    },
    SetWind {
        name: String,
    },
    /// Forgets the chosen wind, so the default breeze rests over the day again.
    RestWind,
    /// Keeps the wind as strong as it is now, resting or not. The agent fills in `share` from
    /// the screen; without one the wind blows at full strength.
    HoldWind {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        share: Option<f32>,
    },
    SetFps {
        fps: u32,
    },
    SetPaused {
        paused: bool,
    },
    StartBreak {
        minutes: u32,
    },
    EndBreak,
    /// Turning it on asks for Accessibility, unless already granted.
    SetDockSupport {
        on: bool,
    },
    SetKeepWindowsClean {
        on: bool,
    },
    /// How much of the falling snow still shows in front of windows, from 0 to 100.
    SetWindowSnow {
        percent: u16,
    },
    SetTree {
        tree: Tree,
    },
    SetTreeGifts {
        gifts: TreeGifts,
    },
    SetTreeSize {
        percent: u16,
    },
    SetObjectLayer {
        layer: ObjectLayer,
    },
    SetSnowmanStyle {
        style: SnowmanStyle,
    },
    SetFlakeMode {
        mode: FlakeMode,
    },
    SetFlakeSize {
        size: FlakeSize,
    },
    /// Stops or starts the falling snow alone; everything else stays on the desktop.
    SetSnowfall {
        on: bool,
    },
    /// Lets snow and wind come and go by themselves. Turning it on also turns snowfall on.
    SetAutomaticWeather {
        on: bool,
    },
    /// Returns each tree to automatic placement without changing its design or size.
    ResetTreePositions,
    RunSnowplow,
    InviteHesper,
    EndHesperVisit,
    SetCatEnabled {
        enabled: bool,
    },
    SetCozyBox {
        on: bool,
    },
    SetCatPurr {
        on: bool,
    },
    SetCatSize {
        percent: u16,
    },
    SetCatCoat {
        coat: CatCoat,
    },
    SetCatName {
        name: crate::cat::CatName,
    },
    SetHesperAuto {
        enabled: bool,
    },
    SetSnowplowAuto {
        on: bool,
    },
    /// Desktop actions without a screen key follow the pointer, like the menu.
    MakeSnowball {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<String>,
    },
    /// Drops a loose snowball onto another to build a snowman.
    StackSnowballs {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<String>,
    },
    /// Lifts the top ball off a snowman.
    SeparateSnowman {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<String>,
    },
    /// Asked only after the user confirms. `all` includes disconnected displays.
    RemoveSnowballs {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirmed: Option<Snowballs>,
    },
    /// Saves the offered memory card, replacing the kept one.
    KeepMemory,
    /// Discards the offered card, or the kept one when none is offered.
    ForgetMemory,
    SetScreen {
        key: String,
        on: bool,
    },
    /// Puts our wallpaper on every screen, or what they showed before back.
    SetWallpaper {
        on: bool,
    },
    SetWallpaperMotion {
        on: bool,
    },
    SetWallpaperMotionLevel {
        level: MotionLevel,
    },
    SetWallpaperMotionDetails {
        on: bool,
    },
    SetWallpaperScene {
        scene: String,
    },
    CheckForUpdates,
    SetAutomaticChecks {
        on: bool,
    },
    SetLaunchAtLogin {
        on: bool,
    },
    /// Shows presets on screen without saving them, until `EndPreview` or the sender leaves.
    Preview {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        density: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wind: Option<String>,
    },
    EndPreview,
    /// Shows a recipe's weather on screen, and its tree and scene in Home, until `EndPreview`.
    PreviewRecipe {
        code: String,
    },
    /// Applies all of a recipe or none of it. It never turns the wallpaper on.
    ApplyRecipe {
        code: String,
    },
    UndoRemoveSnowballs,
    DismissCrashReport {
        report_ms: u64,
    },
    ResetEffects,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Updates {
    pub automatic: bool,
    pub can_check: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_version: Option<String>,
}

/// The agent to Home.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Sent on connecting and after every change, whatever made it.
    State(Box<State>),
    /// A line the agent could not act on; the connection stays.
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    /// The language of every message here. Names, such as presets and `status`, stay in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
    /// Preset names, lightest and calmest first.
    pub densities: Vec<String>,
    pub winds: Vec<String>,
    pub frame_rates: Vec<u32>,
    /// The saved choices, whatever a preview shows.
    pub density: String,
    pub wind: String,
    pub fps: u32,
    /// Includes a break so older clients can still resume effects.
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_max_minutes: Option<u32>,
    /// Unix milliseconds, present only during a break.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_until_ms: Option<u64>,
    /// Whether an indefinite pause will outlast this break.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_manually: Option<bool>,
    /// The menu's status line.
    pub status: String,
    /// A write failed and the live settings still differ from the saved file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_error: Option<String>,
    pub dock_support: DockSupport,
    pub keep_windows_clean: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_snow: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<Tree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_gifts: Option<TreeGifts>,
    /// Present on agents supporting adjustable size and free placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_size: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_layer: Option<ObjectLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowman_style: Option<SnowmanStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flake_mode: Option<FlakeMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flake_size: Option<FlakeSize>,
    /// Whether any snow falls. `density` stays what it was while it is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowfall: Option<bool>,
    /// Snow and wind change by themselves. Choosing a density or a wind turns it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic_weather: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowplow_auto: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowplow_running: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowplow_available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cozy_box: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat_purr: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat_size: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat_coat: Option<CatCoat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat_default_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cat_name_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hesper_auto: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hesper_running: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hesper_available: Option<bool>,
    pub screens: Vec<Screen>,
    pub previewing: bool,
    pub wallpaper: bool,
    /// This build has wallpapers to put on.
    pub wallpaper_available: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wallpaper_scenes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_scene: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_blocker: Option<String>,
    /// The OS accepted the request but still reports the previous picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_changing: Option<bool>,
    /// Saved preference, omitted by agents without scene motion support.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_motion: Option<bool>,
    /// The selected strength, including while motion is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_motion_level: Option<MotionLevel>,
    /// Omitted by agents that only draw the original light pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_motion_details: Option<bool>,
    /// Absent on older agents which animate only Aurora Fjord. An empty list disables all scenes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_motion_scenes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates: Option<Updates>,
    pub launch_at_login: bool,
    pub launch_at_login_available: bool,
    /// Present when the agent supports refreshing login status on demand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_at_login_requires_approval: Option<bool>,
    pub power_saving: bool,
    /// The untouched default wind rests over the day; choosing a wind keeps it steady.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_resting: Option<bool>,
    /// Keep Steady froze the wind below full strength. Absent on agents that only keep a chosen
    /// wind at full strength.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_held: Option<bool>,
    /// Loose snowballs and snowmen across every display, including disconnected ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowballs: Option<Snowballs>,
    /// Ball radii in points, bottom first, of the tallest snowman on the current screens, for
    /// Home's postcards. No position or screen identity is part of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowman: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<Memory>,
    /// The code for the tree, scene and weather in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    /// The recipe on trial, decoded so Home can draw what the screen can't show yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_trial: Option<RecipeTrial>,
    /// Saving the desktop objects failed, so they may not survive a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objects_error: Option<String>,
    /// Includes displays waiting to be reconnected or enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_snowballs: Option<Snowballs>,
    /// Only on the update confirming a successful undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_snowballs: Option<Snowballs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crash_report_ms: Option<u64>,
    /// Screens with an original still on file. Never send the picture URLs to Home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_restore_keys: Option<Vec<String>>,
    /// Acknowledges a removal step to its sender, separately from unsolicited broadcasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied: Option<Command>,
}

/// Loose balls and whole snowmen on one or more displays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snowballs {
    pub loose: u32,
    pub snowmen: u32,
}

impl Snowballs {
    pub fn text(self) -> String {
        let balls = match self.loose {
            1 => tr("1 snowball").into(),
            loose => tr_with("{0} snowballs", &[&loose]),
        };
        let stacks = match self.snowmen {
            1 => tr("1 snowman").into(),
            snowmen => tr_with("{0} snowmen", &[&snowmen]),
        };
        match (self.loose, self.snowmen) {
            (_, 0) => balls,
            (0, _) => stacks,
            _ => tr_with("{0} and {1}", &[&balls, &stacks]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecipeTrial {
    pub code: String,
    pub recipe: Recipe,
}

/// The recipe of the moment two balls first became a snowman; a third ball grows it while it is
/// only offered. Home draws the card from it; no window, picture or screen identity is part of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub style: SnowmanStyle,
    pub balls: u8,
    /// Presets Home can preview to try that weather again.
    pub wind: String,
    pub density: String,
    pub light: Light,
    /// False while the card is only offered.
    pub kept: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    Morning,
    Day,
    Evening,
    Night,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockSupport {
    Off,
    /// On, without Accessibility: the Dock's place is estimated.
    Estimated,
    Exact,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Stays the same across replugging and launches.
    pub key: String,
    pub name: String,
    pub on: bool,
    /// Why this screen shows no effects right now, when it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_reason: Option<String>,
    /// Present when desktop actions accept this screen's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snowballs: Option<Snowballs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_snowballs: Option<Snowballs>,
}

impl Command {
    /// A line from Home, or what to answer it with.
    pub fn parse(line: &str) -> Result<Self, String> {
        serde_json::from_str(line).map_err(|e| format!("bad command: {e}"))
    }

    /// Only a connected display can add an entry to the persistent list of disabled screens.
    pub fn check_screen(&self, connected: impl FnOnce(&str) -> bool) -> Result<(), String> {
        if let Self::SetScreen { key, on: false } = self
            && !connected(key)
        {
            return Err(tr("The selected display is no longer connected.").into());
        }
        Ok(())
    }

    pub fn invalidates_snowball_undo(&self) -> bool {
        matches!(
            self,
            Self::ApplyRecipe { .. } | Self::SetSnowmanStyle { .. }
        )
    }

    /// Checks the presets and frame rate a command carries.
    fn check(&self) -> Result<(), String> {
        match self {
            Command::SetDensity { name } => known(Some(name), &DENSITIES, "density"),
            Command::SetWind { name } => known(Some(name), &WINDS, "wind"),
            Command::HoldWind { share: Some(s) } if !(0.0..=1.0).contains(s) => {
                Err(tr("The wind's share must be from 0 to 1.").into())
            }
            Command::SetWallpaperScene { scene }
                if !crate::wallpaper::SCENES.contains(&scene.as_str()) =>
            {
                Err(tr("Unknown wallpaper scene.").into())
            }
            Command::SetFps { fps } if !FRAME_RATES.contains(fps) => {
                Err(format!("unsupported frame rate '{fps}'"))
            }
            Command::SetWindowSnow { percent } if *percent > 100 => {
                Err(tr("Choose how much snow shows from 0% to 100%.").into())
            }
            Command::SetTreeSize { percent } if !crate::tree::valid_size(*percent) => {
                Err(tr("Choose a tree size from 60% to 150% in steps of 5%.").into())
            }
            Command::SetCatSize { percent } if !crate::cat::valid_size(*percent) => {
                Err(tr("Choose a cat size from 80% to 200% in steps of 5%.").into())
            }
            Command::Preview { density, wind } => known(density.as_ref(), &DENSITIES, "density")
                .and(known(wind.as_ref(), &WINDS, "wind")),
            Command::PreviewRecipe { code } | Command::ApplyRecipe { code } => {
                Recipe::decode(code).map(drop)
            }
            _ => Ok(()),
        }
    }
}

fn known<T>(name: Option<&String>, presets: &[(&str, T)], kind: &str) -> Result<(), String> {
    match name {
        Some(n) if !presets.iter().any(|(p, _)| p == n) => Err(format!("unknown {kind} '{n}'")),
        _ => Ok(()),
    }
}

/// The names of `presets`, in order.
pub fn names<T>(presets: &[(&str, T)]) -> Vec<String> {
    presets.iter().map(|p| p.0.to_owned()).collect()
}

impl Message {
    pub fn line(&self) -> String {
        let mut line = serde_json::to_string(self).expect("messages serialise");
        line.push('\n');
        // Quoting a rejected command can make its error longer than the input.
        if line.len() > MAX_LINE && matches!(self, Self::Error { .. }) {
            return "{\"type\":\"error\",\"message\":\"line too long\"}\n".into();
        }
        line
    }
}

impl Settings {
    /// Applies a command to the saved settings; a preview changes nothing here.
    pub fn apply(&mut self, command: &Command) -> Result<(), String> {
        self.apply_at(command, Clock::new(std::time::SystemTime::now(), None))
    }

    /// `apply_at` while a recipe on trial may show its own resting breeze. Holding that one keeps
    /// Breeze, whatever was chosen before.
    pub fn apply_shown(
        &mut self,
        command: &Command,
        now: Clock,
        resting_trial: bool,
    ) -> Result<(), String> {
        self.apply_at(command, now)?;
        if resting_trial && matches!(command, Command::HoldWind { .. }) {
            self.wind = Some(WINDS[DEFAULT_WIND].0.into());
        }
        Ok(())
    }

    pub fn apply_at(&mut self, command: &Command, now: Clock) -> Result<(), String> {
        command.check()?;
        match command {
            Command::SetLanguage { language } => self.language = *language,
            // Choosing the weather by hand ends the automatic one.
            Command::SetDensity { name } => {
                self.density = Some(name.clone());
                self.snowfall = None;
                self.automatic_weather = false;
            }
            Command::SetWind { name } => {
                self.wind = Some(name.clone());
                self.wind_share = None;
                self.automatic_weather = false;
            }
            Command::RestWind => {
                self.wind = None;
                self.wind_share = None;
                self.automatic_weather = false;
            }
            Command::HoldWind { share } => {
                self.set_wind(self.wind());
                self.wind_share = *share;
            }
            Command::SetSnowfall { on } => self.snowfall = (!on).then_some(false),
            Command::SetAutomaticWeather { on } => {
                self.automatic_weather = *on;
                if *on {
                    self.snowfall = None;
                }
            }
            Command::SetFps { fps } => self.set_fps(*fps),
            Command::SetPaused { paused } => {
                self.paused = *paused;
                if !paused {
                    self.effects_break = None;
                }
            }
            Command::StartBreak { minutes } => {
                self.effects_break = Some(EffectsBreak::start(*minutes, now)?);
            }
            Command::EndBreak => self.effects_break = None,
            Command::SetDockSupport { on } => self.dock_support = *on,
            Command::SetKeepWindowsClean { on } => self.keep_windows_clean = *on,
            Command::SetWindowSnow { percent } => self.window_snow = u8::try_from(*percent).ok(),
            Command::SetTree { tree } => self.tree = Some(*tree),
            Command::SetTreeGifts { gifts } => self.tree_gifts = Some(*gifts),
            Command::SetTreeSize { percent } => self.tree_size = Some(*percent),
            Command::SetObjectLayer { layer } => self.object_layer = Some(*layer),
            Command::SetSnowmanStyle { style } => self.snowman_style = Some(*style),
            Command::SetFlakeMode { mode } => self.flake_mode = Some(*mode),
            Command::SetFlakeSize { size } => self.flake_size = Some(*size),
            Command::SetCatEnabled { enabled } => self.cat_enabled = Some(*enabled),
            Command::SetCozyBox { on } => self.cozy_box = Some(*on),
            Command::SetCatPurr { on } => self.cat_purr = Some(*on),
            Command::SetCatSize { percent } => self.cat_size = Some(*percent),
            Command::SetCatCoat { coat } => self.cat_coat = Some(*coat),
            Command::SetCatName { name } => self.cat_name = Some(name.clone()),
            Command::SetHesperAuto { enabled } => self.hesper_auto = Some(*enabled),
            Command::SetSnowplowAuto { on } => self.snowplow_auto = Some(*on),
            // Desktop actions never edit settings.json.
            Command::ResetTreePositions
            | Command::RunSnowplow
            | Command::InviteHesper
            | Command::EndHesperVisit
            | Command::MakeSnowball { .. }
            | Command::StackSnowballs { .. }
            | Command::SeparateSnowman { .. }
            | Command::RemoveSnowballs { .. }
            | Command::KeepMemory
            | Command::ForgetMemory
            | Command::UndoRemoveSnowballs
            | Command::DismissCrashReport { .. } => {}
            Command::SetWallpaper { on } => self.wallpaper = *on,
            Command::SetWallpaperMotion { on } => self.wallpaper_motion = Some(*on),
            Command::SetWallpaperMotionDetails { on } => self.wallpaper_motion_details = Some(*on),
            Command::SetWallpaperMotionLevel { level } => {
                self.wallpaper_motion_level = Some(*level)
            }
            Command::SetWallpaperScene { scene } => self.wallpaper_scene = Some(scene.clone()),
            // Platform services persist these preferences.
            Command::SetLaunchAtLogin { .. }
            | Command::CheckForUpdates
            | Command::SetAutomaticChecks { .. }
            | Command::Refresh => {}
            Command::SetScreen { key, on } => {
                self.screens_off.retain(|k| k != key);
                if !on {
                    self.screens_off.push(key.clone());
                }
            }
            Command::ApplyRecipe { code } => self.apply_recipe(&Recipe::decode(code)?),
            Command::Preview { .. } | Command::EndPreview | Command::PreviewRecipe { .. } => {}
            Command::ResetEffects => {
                let defaults = Self::default();
                self.density = defaults.density;
                self.wind = defaults.wind;
                self.wind_share = defaults.wind_share;
                self.snowfall = defaults.snowfall;
                self.automatic_weather = defaults.automatic_weather;
                self.flake_mode = defaults.flake_mode;
                self.flake_size = defaults.flake_size;
                self.fps = defaults.fps;
                self.window_snow = defaults.window_snow;
                self.object_layer = defaults.object_layer;
                self.wallpaper_motion_level = defaults.wallpaper_motion_level;
                self.wallpaper_motion_details = defaults.wallpaper_motion_details;
            }
            Command::Quit => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLES: &str = include_str!("../protocol.jsonl");

    /// Example lines by their `type`, comments skipped.
    fn examples() -> impl Iterator<Item = (&'static str, serde_json::Value)> {
        EXAMPLES
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with("//"))
            .map(|l| {
                let value: serde_json::Value = serde_json::from_str(l).expect("example is JSON");
                (l, value)
            })
    }

    #[test]
    fn every_example_reads_and_writes_back_the_same() {
        let mut kinds = Vec::new();
        for (line, value) in examples() {
            let kind = value["type"].as_str().expect("type").to_owned();
            let back = if kind == "state" || kind == "error" {
                let m: Message = serde_json::from_str(line).expect(line);
                serde_json::to_value(m).unwrap()
            } else {
                serde_json::to_value(Command::parse(line).expect(line)).unwrap()
            };
            assert_eq!(back, value, "{line}");
            kinds.push(kind);
        }
        // Every kind of line has an example.
        for kind in [
            "refresh",
            "set_language",
            "set_density",
            "set_wind",
            "rest_wind",
            "hold_wind",
            "set_fps",
            "set_paused",
            "start_break",
            "end_break",
            "set_dock_support",
            "set_keep_windows_clean",
            "set_window_snow",
            "set_screen",
            "set_tree",
            "set_tree_gifts",
            "set_tree_size",
            "set_object_layer",
            "set_snowman_style",
            "set_flake_mode",
            "set_flake_size",
            "set_snowfall",
            "set_automatic_weather",
            "reset_tree_positions",
            "set_snowplow_auto",
            "run_snowplow",
            "invite_hesper",
            "end_hesper_visit",
            "set_cat_enabled",
            "set_cozy_box",
            "set_cat_purr",
            "set_cat_size",
            "set_cat_coat",
            "set_cat_name",
            "set_hesper_auto",
            "make_snowball",
            "stack_snowballs",
            "separate_snowman",
            "remove_snowballs",
            "keep_memory",
            "forget_memory",
            "set_wallpaper",
            "set_wallpaper_scene",
            "set_wallpaper_motion",
            "set_wallpaper_motion_level",
            "set_wallpaper_motion_details",
            "check_for_updates",
            "set_automatic_checks",
            "set_launch_at_login",
            "preview",
            "end_preview",
            "preview_recipe",
            "apply_recipe",
            "reset_effects",
            "quit",
            "state",
            "error",
            "undo_remove_snowballs",
            "dismiss_crash_report",
        ] {
            assert!(kinds.iter().any(|k| k == kind), "no example of {kind}");
        }
    }

    #[test]
    fn a_count_names_loose_balls_and_whole_snowmen() {
        let text = |loose, snowmen| Snowballs { loose, snowmen }.text();
        assert_eq!(text(3, 1), "3 snowballs and 1 snowman");
        assert_eq!(text(1, 0), "1 snowball");
        assert_eq!(text(0, 2), "2 snowmen");
    }

    #[test]
    fn a_partial_undo_and_an_unreviewed_report_are_optional_in_v3() {
        let (line, _) = examples()
            .find(|(_, v)| v["undo_snowballs"].is_object())
            .unwrap();
        let Message::State(state) = serde_json::from_str(line).unwrap() else {
            unreachable!()
        };
        assert_eq!(state.version, 3);
        assert_eq!(
            state.undo_snowballs,
            Some(Snowballs {
                loose: 2,
                snowmen: 1
            })
        );
        assert_eq!(state.screens[1].undo_snowballs, state.undo_snowballs);
        assert_eq!(
            state.restored_snowballs,
            Some(Snowballs {
                loose: 1,
                snowmen: 0
            })
        );
        assert_eq!(state.crash_report_ms, Some(1_797_345_000_000));
        assert_eq!(state.screens[0].undo_snowballs, None);
    }

    #[test]
    fn reset_only_changes_the_look_of_effects() {
        let mut kept = Settings {
            paused: true,
            dock_support: true,
            keep_windows_clean: true,
            screens_off: vec!["external".into()],
            display_keys: serde_json::from_str(r#"{"external":2}"#).unwrap(),
            toured: true,
            wallpaper: true,
            wallpaper_scene: Some("pine-valley".into()),
            wallpaper_motion: Some(false),
            tree: Some(Tree {
                enabled: true,
                ..Tree::default()
            }),
            tree_size: Some(135),
            snowman_style: Some(SnowmanStyle::Beanie),
            snowplow_auto: Some(true),
            cat_enabled: Some(true),
            cat_size: Some(150),
            cat_coat: Some(CatCoat::Black),
            cat_name: Some(crate::cat::CatName::try_from("Pati".to_owned()).unwrap()),
            hesper_auto: Some(false),
            ..Settings::default()
        };
        kept.wallpaper_before.remember("external", "lake", false);
        kept.apply(&Command::StartBreak { minutes: 10 }).unwrap();
        let mut changed = Settings {
            density: Some("Heavy".into()),
            wind: Some("Blizzard".into()),
            wind_share: Some(0.4),
            flake_mode: Some(FlakeMode::Rich),
            flake_size: Some(FlakeSize::Medium),
            fps: Some(60),
            window_snow: Some(0),
            object_layer: Some(ObjectLayer::Front),
            wallpaper_motion_level: Some(MotionLevel::Vivid),
            wallpaper_motion_details: Some(true),
            ..kept.clone()
        };
        for _ in 0..2 {
            changed.apply(&Command::ResetEffects).unwrap();
            assert_eq!(changed, kept);
        }
    }

    #[test]
    fn the_example_state_matches_this_version_and_these_presets() {
        let (line, _) = examples().find(|(_, v)| v["type"] == "state").unwrap();
        let Message::State(state) = serde_json::from_str(line).unwrap() else {
            unreachable!()
        };
        assert_eq!(state.version, VERSION);
        assert_eq!(
            state.break_max_minutes,
            Some(crate::effects_break::MAX_MINUTES)
        );
        assert_eq!(state.break_until_ms, None);
        let own = Recipe::of(&Settings::default());
        assert_eq!(state.recipe, Some(own.code()));
        assert_eq!(state.tree, Some(Tree::default()));
        assert_eq!(state.tree_gifts, Some(TreeGifts::default()));
        assert_eq!(state.tree_size, Some(100));
        assert_eq!(state.window_snow, Some(crate::DEFAULT_WINDOW_SNOW));
        assert_eq!(state.object_layer, Some(ObjectLayer::Behind));
        assert_eq!(state.snowman_style, Some(SnowmanStyle::TopHat));
        assert_eq!(state.flake_mode, Some(FlakeMode::Subtle));
        assert_eq!(state.flake_size, Some(FlakeSize::Small));
        assert_eq!(state.snowplow_auto, Some(false));
        assert_eq!(state.snowplow_running, Some(false));
        assert_eq!(state.snowplow_available, Some(true));
        assert_eq!(state.cat_enabled, Some(false));
        assert_eq!(state.cozy_box, Some(false));
        assert_eq!(state.cat_purr, Some(false));
        assert_eq!(state.cat_size, Some(100));
        assert_eq!(state.cat_coat, Some(CatCoat::Ginger));
        assert_eq!(
            state.cat_name.as_deref(),
            Some(crate::cat::DEFAULT_CAT_NAME)
        );
        assert_eq!(state.cat_default_name, state.cat_name);
        assert_eq!(state.cat_name_limit, Some(crate::cat::CAT_NAME_LIMIT));
        assert_eq!(state.hesper_auto, Some(true));
        assert_eq!(state.hesper_available, Some(true));
        assert_eq!(state.hesper_running, Some(false));
        assert_eq!(state.wallpaper_motion, Some(true));
        assert_eq!(state.wallpaper_motion_level, Some(MotionLevel::Natural));
        assert_eq!(state.wallpaper_motion_details, Some(false));
        assert_eq!(
            state.wallpaper_motion_scenes.as_ref(),
            Some(&state.wallpaper_scenes)
        );
        assert_eq!(state.launch_at_login_requires_approval, Some(true));
        assert_eq!(state.densities, names(&DENSITIES));
        assert_eq!(state.winds, names(&WINDS));
        assert_eq!(state.frame_rates, FRAME_RATES);
        assert_eq!(state.fps, crate::DEFAULT_FPS);
    }

    #[test]
    fn an_example_recipe_is_only_on_trial_during_a_preview() {
        let states = examples().filter(|(_, v)| v["type"] == "state");
        let mut trials = 0;
        for (line, _) in states {
            let Message::State(state) = serde_json::from_str(line).unwrap() else {
                unreachable!()
            };
            if let Some(trial) = state.recipe_trial {
                assert!(state.previewing && !state.paused, "{line}");
                assert_eq!(Recipe::decode(&trial.code), Ok(trial.recipe));
                trials += 1;
            }
        }
        assert_eq!(trials, 1);
    }

    #[test]
    fn outstanding_save_errors_are_optional_on_v3() {
        let (_, mut value) = examples().find(|(_, v)| v["type"] == "state").unwrap();
        value["settings_error"] = serde_json::json!("Write failed");
        let message: Message = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(message).unwrap(), value);
    }

    #[test]
    fn legacy_state_omits_motion_on_round_trip() {
        let (_, mut old) = examples().find(|(_, v)| v["type"] == "state").unwrap();
        for field in [
            "break_max_minutes",
            "window_snow",
            "object_layer",
            "snowman_style",
            "flake_mode",
            "flake_size",
            "snowplow_auto",
            "snowplow_running",
            "snowplow_available",
            "cat_enabled",
            "cozy_box",
            "cat_purr",
            "cat_size",
            "cat_coat",
            "cat_name",
            "cat_default_name",
            "cat_name_limit",
            "hesper_auto",
            "hesper_running",
            "hesper_available",
            "tree_gifts",
            "tree_size",
            "tree",
            "wallpaper_motion_details",
            "wallpaper_motion_scenes",
            "wallpaper_motion_level",
            "wallpaper_motion",
        ] {
            old.as_object_mut().unwrap().remove(field);
            let message: Message = serde_json::from_value(old.clone()).unwrap();
            assert_eq!(serde_json::to_value(message).unwrap(), old);
        }
    }

    #[test]
    fn object_layer_commands_persist_the_exact_wire_tokens() {
        let mut settings = Settings::default();
        for (token, layer) in [
            ("moving", ObjectLayer::Moving),
            ("front", ObjectLayer::Front),
            ("behind", ObjectLayer::Behind),
        ] {
            let line = format!(r#"{{"type":"set_object_layer","layer":"{token}"}}"#);
            let command = Command::parse(&line).unwrap();
            assert_eq!(command, Command::SetObjectLayer { layer });
            settings.apply(&command).unwrap();
            let saved = serde_json::to_value(&settings).unwrap();
            assert_eq!(saved["object_layer"], token);
            settings = serde_json::from_value(saved).unwrap();
            assert_eq!(settings.object_layer(), layer);
        }
    }

    #[test]
    fn window_snow_is_a_share_from_none_to_all() {
        let mut settings = Settings::default();
        let set = |s: &mut Settings, percent: u32| {
            let line = format!(r#"{{"type":"set_window_snow","percent":{percent}}}"#);
            s.apply(&Command::parse(&line)?)
        };
        for percent in [100, 0, 65, 30] {
            set(&mut settings, percent).unwrap();
            let saved = serde_json::to_value(&settings).unwrap();
            assert_eq!(saved["window_snow"], percent);
            settings = serde_json::from_value(saved).unwrap();
            assert_eq!(u32::from(settings.window_snow()), percent);
        }
        let before = settings.clone();
        for percent in [101, 256, 1000] {
            assert_eq!(
                set(&mut settings, percent),
                Err("Choose how much snow shows from 0% to 100%.".into())
            );
            assert_eq!(settings, before);
        }
    }

    #[test]
    fn snowman_style_is_optional_on_disk_and_strict_on_the_wire() {
        let mut settings: Settings = serde_json::from_str(r#"{"object_layer":"front"}"#).unwrap();
        assert_eq!(settings.snowman_style(), SnowmanStyle::TopHat);
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("snowman_style")
                .is_none()
        );
        for (token, style) in [
            ("plain", SnowmanStyle::Plain),
            ("beanie", SnowmanStyle::Beanie),
            ("top_hat", SnowmanStyle::TopHat),
        ] {
            let line = format!(r#"{{"type":"set_snowman_style","style":"{token}"}}"#);
            settings.apply(&Command::parse(&line).unwrap()).unwrap();
            let saved = serde_json::to_value(&settings).unwrap();
            assert_eq!(saved["snowman_style"], token);
            settings = serde_json::from_value(saved).unwrap();
            assert_eq!(settings.snowman_style(), style);
            assert_eq!(settings.object_layer(), ObjectLayer::Front);
        }
        let unknown: Settings =
            serde_json::from_str(r#"{"snowman_style":"unknown","tree_size":120}"#).unwrap();
        assert_eq!(unknown.snowman_style(), SnowmanStyle::TopHat);
        assert_eq!(unknown.tree_size(), 120);
    }

    #[test]
    fn flake_commands_persist_independently_of_each_other_and_density() {
        let mut settings: Settings = serde_json::from_str(r#"{"density":"Heavy"}"#).unwrap();
        for (mode_token, mode) in [
            ("natural", FlakeMode::Natural),
            ("subtle", FlakeMode::Subtle),
            ("rich", FlakeMode::Rich),
        ] {
            let previous_size = settings.flake_size;
            let line = format!(r#"{{"type":"set_flake_mode","mode":"{mode_token}"}}"#);
            settings.apply(&Command::parse(&line).unwrap()).unwrap();
            assert_eq!(settings.flake_size, previous_size);
            for (size_token, size) in [("small", FlakeSize::Small), ("medium", FlakeSize::Medium)] {
                let line = format!(r#"{{"type":"set_flake_size","size":"{size_token}"}}"#);
                settings.apply(&Command::parse(&line).unwrap()).unwrap();
                let saved = serde_json::to_value(&settings).unwrap();
                assert_eq!(saved["flake_mode"], mode_token);
                assert_eq!(saved["flake_size"], size_token);
                assert_eq!(saved["density"], "Heavy");
                settings = serde_json::from_value(saved).unwrap();
                assert_eq!(settings.flake_mode(), mode);
                assert_eq!(settings.flake_size(), size);
            }
        }
    }

    #[test]
    fn choosing_the_weather_by_hand_ends_the_automatic_one() {
        let sent = |s: &mut Settings, line: &str| s.apply(&Command::parse(line).unwrap()).unwrap();
        let weather = |s: &Settings| (s.snowfall(), s.automatic_weather);
        let mut s = Settings::default();
        assert_eq!(weather(&s), (true, false));

        sent(&mut s, r#"{"type":"set_density","name":"Heavy"}"#);
        sent(&mut s, r#"{"type":"set_snowfall","on":false}"#);
        assert_eq!(weather(&s), (false, false));
        assert_eq!(s.density.as_deref(), Some("Heavy"), "off keeps the choice");
        let saved = serde_json::to_string(&s).unwrap();
        s = serde_json::from_str(&saved).unwrap();
        assert_eq!(weather(&s), (false, false));

        sent(&mut s, r#"{"type":"set_automatic_weather","on":true}"#);
        assert_eq!(weather(&s), (true, true), "automatic weather snows");
        sent(&mut s, r#"{"type":"set_snowfall","on":false}"#);
        sent(&mut s, r#"{"type":"set_snowfall","on":true}"#);
        assert_eq!(weather(&s), (true, true));
        assert_eq!(s.density.as_deref(), Some("Heavy"));

        for by_hand in [
            r#"{"type":"set_density","name":"Light"}"#,
            r#"{"type":"set_wind","name":"Windy"}"#,
            r#"{"type":"hold_wind","share":0.5}"#,
            r#"{"type":"rest_wind"}"#,
            r#"{"type":"set_automatic_weather","on":false}"#,
            r#"{"type":"reset_effects"}"#,
        ] {
            sent(&mut s, r#"{"type":"set_automatic_weather","on":true}"#);
            sent(&mut s, by_hand);
            assert_eq!(weather(&s), (true, false), "{by_hand}");
        }
        for (off, snowing) in [
            (r#"{"type":"set_wind","name":"Windy"}"#, false),
            (r#"{"type":"set_density","name":"Light"}"#, true),
        ] {
            sent(&mut s, r#"{"type":"set_snowfall","on":false}"#);
            sent(&mut s, off);
            assert_eq!(s.snowfall(), snowing, "{off}");
        }
    }

    #[test]
    fn box_and_purr_are_optional_and_independent_of_the_cat_switch() {
        for disk in [
            r#"{"fps":20}"#,
            r#"{"fps":20,"cozy_box":"yes","cat_purr":1}"#,
        ] {
            let mut settings: Settings = serde_json::from_str(disk).unwrap();
            assert!(!settings.cozy_box());
            assert!(!settings.cat_purr());
            assert_eq!(settings.fps(), 20);
            settings
                .apply(&Command::SetCatEnabled { enabled: false })
                .unwrap();
            for on in [true, false] {
                settings.apply(&Command::SetCozyBox { on }).unwrap();
                settings.apply(&Command::SetCatPurr { on }).unwrap();
                settings = serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
                assert_eq!(settings.cozy_box(), on);
                assert_eq!(settings.cat_purr(), on);
                assert!(!settings.cat_enabled());
            }
        }
        assert!(Command::parse(r#"{"type":"set_cozy_box","on":1}"#).is_err());
        assert!(Command::parse(r#"{"type":"set_cat_purr","on":1}"#).is_err());
    }

    #[test]
    fn cat_preferences_fall_back_independently_but_commands_are_strict() {
        for profile in [
            r#"{"fps":20}"#,
            r#"{"fps":20,"cat_enabled":1,"cat_coat":"blue"}"#,
        ] {
            let s: Settings = serde_json::from_str(profile).unwrap();
            assert!(s.cat_enabled());
            assert_eq!(s.cat_coat(), CatCoat::Ginger);
            assert_eq!(s.fps(), 20);
        }
        let s: Settings = serde_json::from_str(r#"{"cat_enabled":false,"cat_coat":0}"#).unwrap();
        assert!(!s.cat_enabled());
        assert_eq!(s.cat_coat(), CatCoat::Ginger);
        for line in [
            r#"{"type":"set_cat_enabled","enabled":1}"#,
            r#"{"type":"set_cat_coat","coat":"gray"}"#,
            r#"{"type":"set_cat_coat","coat":{"grey":null}}"#,
            r#"{"type":"set_cat_coat","coat":0}"#,
        ] {
            assert!(Command::parse(line).is_err());
        }
    }

    #[test]
    fn cat_preferences_persist_even_while_disabled() {
        let mut s = Settings {
            cat_enabled: Some(false),
            ..Settings::default()
        };
        for (token, coat) in [
            ("grey", CatCoat::Grey),
            ("black", CatCoat::Black),
            ("white", CatCoat::White),
            ("ginger", CatCoat::Ginger),
        ] {
            let command = Command::SetCatCoat { coat };
            s.apply(&command).unwrap();
            assert!(!s.cat_enabled());
            for enabled in [true, false] {
                let toggle = Command::SetCatEnabled { enabled };
                s.apply(&toggle).unwrap();
                let saved = serde_json::to_value(&s).unwrap();
                assert_eq!(saved["cat_enabled"], enabled);
                assert_eq!(saved["cat_coat"], token);
                let loaded: Settings = serde_json::from_value(saved).unwrap();
                assert_eq!(loaded.cat_enabled(), enabled);
                assert_eq!(loaded.cat_coat(), coat);
                s.apply(&toggle).unwrap();
                s.apply(&command).unwrap();
                assert_eq!(s, loaded);
            }
        }
    }

    #[test]
    fn visits_are_on_by_default_and_only_the_preference_is_saved() {
        let mut s: Settings = serde_json::from_str(r#"{"hesper_auto":"old","fps":20}"#).unwrap();
        s.apply(&Command::InviteHesper).unwrap();
        s.apply(&Command::EndHesperVisit).unwrap();
        assert!(s.hesper_auto());
        assert!(
            serde_json::to_value(&s)
                .unwrap()
                .get("hesper_auto")
                .is_none()
        );
        assert!(Command::parse(r#"{"type":"set_hesper_auto","enabled":1}"#).is_err());
        for enabled in [false, true] {
            s.apply(&Command::SetHesperAuto { enabled }).unwrap();
            let saved = serde_json::to_value(&s).unwrap();
            assert_eq!(saved["hesper_auto"], enabled);
            assert!(saved.get("hesper_running").is_none());
            let loaded: Settings = serde_json::from_value(saved).unwrap();
            assert_eq!(loaded.hesper_auto(), enabled);
            assert_eq!(loaded.fps(), 20);
        }
    }

    #[test]
    fn only_the_automatic_plow_preference_is_persistent() {
        let mut s: Settings =
            serde_json::from_str(r#"{"tree_size":120,"snowplow_auto":"old"}"#).unwrap();
        assert_eq!(s.tree_size(), 120);
        assert_eq!(s.snowplow_auto, None);
        let old = s.clone();
        s.apply(&Command::InviteHesper).unwrap();
        s.apply(&Command::RunSnowplow).unwrap();
        assert_eq!(s, old);
        assert!(Command::parse(r#"{"type":"set_snowplow_auto","on":1}"#).is_err());
        for on in [true, false] {
            s.apply(&Command::SetSnowplowAuto { on }).unwrap();
            let json = serde_json::to_value(&s).unwrap();
            assert!(json.get("snowplow_running").is_none());
            let loaded: Settings = serde_json::from_value(json).unwrap();
            assert_eq!(loaded.snowplow_auto, Some(on));
            assert_eq!(loaded.tree_size(), 120);
        }
    }

    #[test]
    fn details_are_opt_in_and_independent_of_the_motion_switch_and_level() {
        let mut settings = Settings::default();
        assert!(!settings.wallpaper_motion_details());
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("wallpaper_motion_details")
                .is_none()
        );
        settings
            .wallpaper_before
            .remember("A", "file:///original.heic", false);
        settings
            .apply(&Command::SetWallpaperMotionDetails { on: true })
            .unwrap();
        settings
            .apply(&Command::SetWallpaperMotion { on: false })
            .unwrap();
        settings
            .apply(&Command::SetWallpaperMotionLevel {
                level: MotionLevel::Vivid,
            })
            .unwrap();
        let mut disk = serde_json::to_value(&settings).unwrap();
        let mut saved: Settings = serde_json::from_value(disk.clone()).unwrap();
        assert!(saved.wallpaper_motion_details());
        saved
            .apply(&Command::SetWallpaperMotionDetails { on: false })
            .unwrap();
        assert!(!saved.wallpaper_motion_details());
        assert!(!saved.wallpaper_motion());
        assert_eq!(saved.wallpaper_motion_level(), MotionLevel::Vivid);
        disk["wallpaper_motion_details"] = "unknown".into();
        let recovered: Settings = serde_json::from_value(disk).unwrap();
        assert!(!recovered.wallpaper_motion_details());
        assert_eq!(recovered.wallpaper_before, settings.wallpaper_before);
        assert!(
            serde_json::from_str::<Command>(r#"{"type":"set_wallpaper_motion_details","on":1}"#)
                .is_err()
        );
    }

    #[test]
    fn motion_defaults_on_and_persists_while_wallpaper_is_off() {
        let mut s: Settings = serde_json::from_str(r#"{"fps":20,"wallpaper":false}"#).unwrap();
        assert!(s.wallpaper_motion());
        assert!(
            serde_json::to_value(&s)
                .unwrap()
                .get("wallpaper_motion")
                .is_none()
        );
        for on in [false, true] {
            s.apply(&Command::SetWallpaperMotion { on }).unwrap();
            s = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
            assert_eq!(s.wallpaper_motion, Some(on));
            assert_eq!(s.wallpaper_motion(), on);
            assert!(!s.wallpaper);
            assert_eq!(s.fps(), 20);
        }
    }

    #[test]
    fn motion_level_persists_independently_of_the_motion_switch() {
        let mut s = Settings::default();
        for (token, level) in [
            ("gentle", MotionLevel::Gentle),
            ("natural", MotionLevel::Natural),
            ("vivid", MotionLevel::Vivid),
        ] {
            s.apply(&Command::SetWallpaperMotion { on: false }).unwrap();
            let line = format!(r#"{{"type":"set_wallpaper_motion_level","level":"{token}"}}"#);
            s.apply(&Command::parse(&line).unwrap()).unwrap();
            assert!(!s.wallpaper_motion());
            for on in [true, false] {
                s.apply(&Command::SetWallpaperMotion { on }).unwrap();
                let saved = serde_json::to_value(&s).unwrap();
                assert_eq!(saved["wallpaper_motion_level"], token);
                s = serde_json::from_value(saved).unwrap();
                assert_eq!(s.wallpaper_motion_level(), level);
                assert_eq!(s.wallpaper_motion(), on);
            }
        }
    }

    #[test]
    fn selecting_a_scene_is_independent_of_enabling_wallpaper() {
        let mut s: Settings = serde_json::from_str(r#"{"fps":20,"wallpaper":false}"#).unwrap();
        assert_eq!(s.scene(), crate::wallpaper::DEFAULT_SCENE);
        let cmd = Command::SetWallpaperScene {
            scene: "pine-valley".into(),
        };
        s.apply(&cmd).unwrap();
        let mut s: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(
            (s.scene(), s.wallpaper, s.fps()),
            ("pine-valley", false, 20)
        );
        s.apply(&Command::SetWallpaper { on: true }).unwrap();
        let before = s.clone();
        for bad in ["", "../alpine-village", "pine-valley-night"] {
            assert!(
                s.apply(&Command::SetWallpaperScene { scene: bad.into() })
                    .is_err()
            );
            assert_eq!(s, before);
        }
    }

    #[test]
    fn resting_the_wind_forgets_the_choice() {
        let mut settings = Settings::default();
        settings
            .apply(&Command::SetWind {
                name: "Calm".into(),
            })
            .unwrap();
        assert_eq!(settings.wind.as_deref(), Some("Calm"));
        settings.apply(&Command::RestWind).unwrap();
        assert_eq!(settings.wind, None);
        assert_eq!(WINDS[settings.wind()].0, "Breeze");
    }

    #[test]
    fn keeping_the_breeze_steady_keeps_its_strength_across_launches() {
        let mut settings = Settings::default();
        settings
            .apply(&Command::HoldWind { share: Some(0.4) })
            .unwrap();
        let line = serde_json::to_vec(&settings).unwrap();
        let loaded: Settings = serde_json::from_slice(&line).unwrap();
        assert_eq!(loaded.wind.as_deref(), Some("Breeze"));
        assert_eq!(loaded.held_share(), Some(0.4));

        let before = settings.clone();
        for share in [-0.1, 1.5, f32::NAN] {
            let hold = Command::HoldWind { share: Some(share) };
            assert!(settings.apply(&hold).is_err());
            assert_eq!(settings, before);
        }

        let mut chosen = settings.clone();
        chosen
            .apply(&Command::SetWind {
                name: "Windy".into(),
            })
            .unwrap();
        assert_eq!(chosen.held_share(), None);
        settings.apply(&Command::RestWind).unwrap();
        assert_eq!(
            (settings.wind.as_deref(), settings.wind_share),
            (None, None)
        );

        // A share left without a chosen wind, or out of range, never holds the resting breeze.
        for file in [r#"{"wind_share":0.4}"#, r#"{"wind":"Calm","wind_share":3}"#] {
            let edited: Settings = serde_json::from_str(file).unwrap();
            assert_eq!(edited.held_share(), None, "{file}");
        }
    }

    #[test]
    fn only_supported_frame_rates_are_saved() {
        let mut settings = Settings::default();
        for fps in FRAME_RATES {
            settings.apply(&Command::SetFps { fps }).unwrap();
            assert_eq!(settings.fps, Some(fps));
        }
        let before = settings.clone();
        for fps in [45, 120] {
            assert_eq!(
                settings.apply(&Command::SetFps { fps }),
                Err(format!("unsupported frame rate '{fps}'"))
            );
            assert_eq!(settings, before);
        }
    }

    #[test]
    fn invented_screen_keys_never_fill_the_settings_file() {
        let mut settings = Settings::default();
        let mut send = |key: String| {
            let cmd = Command::SetScreen { key, on: false };
            cmd.check_screen(|key| key == "1-2-3")?;
            settings.apply(&cmd)
        };
        assert!(send("4-5-6".into()).is_err());
        assert!(send("a".repeat(62_000)).is_err());
        send("1-2-3".into()).unwrap();
        assert_eq!(settings.screens_off, ["1-2-3"]);
    }

    #[test]
    fn rejecting_a_long_preset_name_keeps_the_reply_within_one_line() {
        let mut input = String::from(r#"{"type":"set_wind","name":""#);
        input.push_str(&"x".repeat(MAX_LINE - input.len() - 3));
        input.push_str("\"}\n");
        assert_eq!(input.len(), MAX_LINE);
        let message = Command::parse(&input).unwrap().check().unwrap_err();
        let reply = Message::Error { message }.line();
        assert!(reply.len() <= MAX_LINE);
        assert!(matches!(
            serde_json::from_str(&reply),
            Ok(Message::Error { .. })
        ));
    }

    #[test]
    fn commands_set_the_settings_and_unknown_presets_are_refused() {
        let mut s = Settings::default();
        let set = |s: &mut Settings, line: &str| s.apply(&Command::parse(line)?);
        set(&mut s, r#"{"type":"set_density","name":"Heavy"}"#).unwrap();
        set(&mut s, r#"{"type":"set_screen","key":"a","on":false}"#).unwrap();
        set(&mut s, r#"{"type":"set_screen","key":"a","on":false}"#).unwrap();
        set(&mut s, r#"{"type":"set_keep_windows_clean","on":true}"#).unwrap();
        assert_eq!(
            (s.density(), s.screens_off.as_slice(), s.keep_windows_clean),
            (3, ["a".to_owned()].as_slice(), true)
        );
        set(&mut s, r#"{"type":"set_screen","key":"a","on":true}"#).unwrap();
        assert!(s.screens_off.is_empty());
        let before = s.clone();
        for bad in [
            r#"{"type":"set_density","name":"Torrential"}"#,
            r#"{"type":"set_object_layer","layer":"future"}"#,
            r#"{"type":"set_object_layer","layer":"Front"}"#,
            r#"{"type":"set_object_layer","layer":1}"#,
            r#"{"type":"set_object_layer","layer":{"front":null}}"#,
            r#"{"type":"set_object_layer","layer":null}"#,
            r#"{"type":"set_object_layer"}"#,
            r#"{"type":"set_window_snow","percent":101}"#,
            r#"{"type":"set_window_snow","percent":-5}"#,
            r#"{"type":"set_window_snow","percent":30.5}"#,
            r#"{"type":"set_window_snow","percent":"30"}"#,
            r#"{"type":"set_window_snow","percent":null}"#,
            r#"{"type":"set_window_snow","snow":"soft"}"#,
            r#"{"type":"set_window_snow"}"#,
            r#"{"type":"set_snowman_style","style":"future"}"#,
            r#"{"type":"set_snowman_style","style":{"plain":null}}"#,
            r#"{"type":"set_snowman_style","style":false}"#,
            r#"{"type":"set_snowman_style"}"#,
            r#"{"type":"set_flake_mode","mode":"future"}"#,
            r#"{"type":"set_flake_mode","mode":"Rich"}"#,
            r#"{"type":"set_flake_mode","mode":{"rich":null}}"#,
            r#"{"type":"set_flake_mode","mode":1}"#,
            r#"{"type":"set_flake_mode","mode":null}"#,
            r#"{"type":"set_flake_mode"}"#,
            r#"{"type":"set_flake_size","size":"large"}"#,
            r#"{"type":"set_flake_size","size":"Medium"}"#,
            r#"{"type":"set_flake_size","size":{"medium":null}}"#,
            r#"{"type":"set_flake_size","size":1}"#,
            r#"{"type":"set_flake_size","size":null}"#,
            r#"{"type":"set_flake_size"}"#,
            r#"{"type":"set_wallpaper_motion_level","level":"future"}"#,
            r#"{"type":"set_wallpaper_motion_level","level":"Vivid"}"#,
            r#"{"type":"set_wallpaper_motion_level","level":1}"#,
            r#"{"type":"set_wallpaper_motion_level","level":{"vivid":null}}"#,
            r#"{"type":"set_wallpaper_motion_level"}"#,
            r#"{"type":"preview","wind":"Gale"}"#,
            r#"{"type":"toggle_paused"}"#,
            r#"{"type":"set_paused"}"#,
            "not json",
        ] {
            assert!(set(&mut s, bad).is_err(), "{bad}");
        }
        set(&mut s, r#"{"type":"preview","density":"Very heavy"}"#).unwrap();
        set(&mut s, r#"{"type":"refresh"}"#).unwrap();
        set(&mut s, r#"{"type":"set_launch_at_login","on":true}"#).unwrap();
        assert_eq!(
            s, before,
            "refused commands, previews and login items leave the settings alone"
        );
    }
}
