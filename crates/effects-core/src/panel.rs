//! The controls shared by the status item and the system tray.

use crate::ipc::Command;
use crate::{DENSITIES, Settings, WINDS, tr, word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Snowing,
    PowerSaver,
    Off,
    Paused,
    Break,
    Game,
    Thermal,
    FullScreen,
    Overview,
}

impl State {
    /// In English: Home tells the states apart by this name.
    pub fn title(self) -> &'static str {
        match self {
            Self::Starting => word("Starting"),
            Self::Snowing => word("Snowing"),
            Self::PowerSaver => word("Snowing (power saver)"),
            Self::Off => word("Off on every screen"),
            Self::Paused => word("Paused"),
            Self::Break => word("Paused for a break"),
            Self::Game => word("Paused for game"),
            Self::Thermal => word("Paused for thermal limit"),
            Self::FullScreen => word("Paused for full screen"),
            Self::Overview => word("Paused for Mission Control"),
        }
    }

    pub fn sleeping(self, user_paused: bool) -> bool {
        user_paused || !matches!(self, Self::Starting | Self::Snowing | Self::PowerSaver)
    }

    pub fn status(self, settings_error: bool, objects_error: bool) -> Status {
        Status {
            state: self,
            sky: Sky::Snowing,
            warning: match (settings_error, objects_error) {
                (true, true) => Some(word("Settings and objects not saved")),
                (true, false) => Some(word("Settings not saved")),
                (false, true) => Some(word("Objects not saved")),
                (false, false) => None,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    pub sky: Sky,
    pub warning: Option<&'static str>,
}

/// What the user asked to fall while effects run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Snowing,
    Clear,
    Automatic,
}

impl Status {
    pub fn over(mut self, settings: &Settings) -> Self {
        self.sky = if !settings.snowfall() {
            Sky::Clear
        } else if settings.automatic_weather {
            Sky::Automatic
        } else {
            Sky::Snowing
        };
        self
    }

    /// In English, like [`State::title`].
    pub fn title(self) -> &'static str {
        match (self.state, self.sky) {
            (State::Snowing | State::PowerSaver, Sky::Clear) => word("Snowfall off"),
            (State::Snowing, Sky::Automatic) => word("Automatic weather"),
            (State::PowerSaver, Sky::Automatic) => word("Automatic (power saver)"),
            (state, _) => state.title(),
        }
    }

    pub fn line(self) -> String {
        match self.warning {
            Some(warning) => format!("{}. {warning}", self.title()),
            None => self.title().into(),
        }
    }

    /// The line as people read it.
    pub fn text(self) -> String {
        match self.warning {
            Some(warning) => format!("{}. {}", tr(self.title()), tr(warning)),
            None => tr(self.title()).into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Event {
    Idle,
    Plow,
    Hesper,
}

impl Event {
    pub fn admits(self, request: Event) -> Result<bool, &'static str> {
        match self {
            _ if self == request => Ok(false),
            Event::Idle => Ok(true),
            Event::Plow => Err(tr("Wait for the snowplow to finish.")),
            Event::Hesper => Err(tr("Wait for Hesper to finish the visit.")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Pause,
    Resume,
    StartBreak(u32),
    EndBreak,
    Density(usize),
    Wind(usize),
    Snowfall,
    Automatic,
    Dock,
    Tree,
    Make,
    Remove,
    Plow,
    Invite,
    EndVisit,
    Settings,
    Quit,
    UndoRemove,
    InstallUpdate,
    /// Leaves only the wallpaper and the effects on show.
    HideElse,
    ShowElse,
}

impl Action {
    pub fn stays_open(self) -> bool {
        matches!(
            self,
            Self::Density(_)
                | Self::Wind(_)
                | Self::Snowfall
                | Self::Automatic
                | Self::Dock
                | Self::Tree
        )
    }

    /// The title over the reason why it was refused.
    pub fn refusal(self) -> Option<&'static str> {
        Some(match self {
            Self::Make => tr("Can’t Make a Snowball"),
            Self::Remove => tr("No Snowballs Were Removed"),
            Self::UndoRemove => tr("No Snowballs Were Restored"),
            Self::Plow => tr("Can’t Run the Snowplow"),
            Self::Invite => tr("Can’t Invite Hesper"),
            _ => return None,
        })
    }

    pub fn command(self, settings: &Settings) -> Option<Command> {
        Some(match self {
            Self::Pause | Self::Resume => Command::SetPaused {
                paused: self == Self::Pause,
            },
            Self::StartBreak(minutes) => Command::StartBreak { minutes },
            Self::EndBreak => Command::EndBreak,
            Self::Density(i) => Command::SetDensity {
                name: DENSITIES.get(i)?.0.into(),
            },
            Self::Wind(i) => Command::SetWind {
                name: WINDS.get(i)?.0.into(),
            },
            Self::Snowfall => Command::SetSnowfall {
                on: !settings.snowfall(),
            },
            Self::Automatic => Command::SetAutomaticWeather {
                on: !settings.automatic_weather,
            },
            Self::Dock => Command::SetDockSupport {
                on: !settings.dock_support,
            },
            Self::Tree => {
                let mut tree = settings.tree();
                tree.enabled = !tree.enabled;
                Command::SetTree { tree }
            }
            Self::Make => Command::MakeSnowball { screen: None },
            Self::Plow => Command::RunSnowplow,
            Self::InstallUpdate => Command::CheckForUpdates,
            Self::UndoRemove => Command::UndoRemoveSnowballs,
            Self::Invite => Command::InviteHesper,
            Self::EndVisit => Command::EndHesperVisit,
            // Removal needs a count-checked confirmation on the original screen.
            Self::Remove | Self::HideElse | Self::ShowElse | Self::Settings | Self::Quit => {
                return None;
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Enabled,
    Disabled,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub action: Action,
    pub label: &'static str,
    pub availability: Availability,
    pub checked: bool,
}

impl Button {
    fn new(action: Action, label: &'static str) -> Self {
        Self {
            action,
            label,
            availability: Availability::Enabled,
            checked: false,
        }
    }

    fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    fn enabled_if(mut self, enabled: bool) -> Self {
        if !enabled {
            self.availability = Availability::Disabled;
        }
        self
    }

    pub fn enabled(self) -> bool {
        self.availability == Availability::Enabled
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakLine {
    /// Says `{0}` where `time` goes.
    pub sentence: &'static str,
    pub time: String,
    pub note: Option<&'static str>,
}

impl BreakLine {
    /// What stands before the time and after it.
    pub fn around_time(&self) -> (&'static str, &'static str) {
        self.sentence
            .split_once("{0}")
            .unwrap_or((self.sentence, ""))
    }

    pub fn text(&self) -> String {
        let (before, after) = self.around_time();
        let line = format!("{before}{}{after}", self.time);
        match self.note {
            Some(note) => format!("{line}. {note}"),
            None => line,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    pub status: Status,
    pub primary: Button,
    pub break_line: Option<BreakLine>,
    pub end_break: Option<Button>,
    pub density: [Button; DENSITIES.len()],
    pub wind: [Button; WINDS.len()],
    pub switches: [Button; 4],
    pub tiles: [Button; 4],
    pub hide_else: Button,
    pub settings: Button,
    pub quit: Button,
    pub undo_remove: Option<Button>,
    pub update: Option<Button>,
}

/// In English, for `tr` to look up where they are shown.
pub const BREAK_TITLE: &str = word("Take a Break");
pub const GAUGE_TITLES: [&str; 2] = [word("Density"), word("Wind")];
const BREAKS: [(u32, &str); 3] = [
    (10, word("10 Minutes")),
    (30, word("30 Minutes")),
    (60, word("1 Hour")),
];

#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub status: Status,
    pub event: Event,
    pub event_available: bool,
    pub can_remove: bool,
    pub has_home: bool,
    pub can_undo_remove: bool,
    /// Whether there is a desktop to show alone, and whether it is shown so now.
    pub can_hide_else: bool,
    pub else_hidden: bool,
}

impl Panel {
    pub fn with_update(mut self, available: bool) -> Self {
        self.update =
            available.then_some(Button::new(Action::InstallUpdate, tr("Install Update…")));
        self
    }

    pub fn new(
        settings: &Settings,
        context: Context,
        local_minutes: impl FnOnce(u64) -> u64,
    ) -> Self {
        use Action::*;
        let break_line = settings.effects_break.map(|current| {
            let minute = local_minutes(current.until_ms) % 1440;
            let (sentence, note) = if settings.paused {
                (tr("Break ends at {0}"), Some(tr("Effects stay paused")))
            } else {
                (tr("Effects resume at {0}"), None)
            };
            BreakLine {
                sentence,
                time: format!("{:02}:{:02}", minute / 60, minute % 60),
                note,
            }
        });
        let end = Button::new(EndBreak, tr("End Break"));
        let primary = if settings.paused {
            Button::new(Resume, tr("Resume Effects"))
        } else if break_line.is_some() {
            end
        } else {
            Button::new(Pause, tr("Pause Effects"))
        };
        let active = context.event_available
            && matches!(context.status.state, State::Snowing | State::PowerSaver)
            && !settings.effects_paused();
        let idle = active && context.event == Event::Idle;
        // No preset describes weather that changes by itself.
        let chosen = |on| on && !settings.automatic_weather;
        let density = settings.density();
        let wind = settings.wind();
        Self {
            status: context.status,
            primary,
            end_break: (settings.paused && break_line.is_some()).then_some(end),
            break_line,
            density: std::array::from_fn(|i| {
                Button::new(Density(i), tr(DENSITIES[i].0)).checked(chosen(i == density))
            }),
            wind: std::array::from_fn(|i| {
                Button::new(Wind(i), tr(WINDS[i].0)).checked(chosen(i == wind))
            }),
            switches: [
                Button::new(Snowfall, tr("Snowfall")).checked(settings.snowfall()),
                Button::new(Automatic, tr("Automatic")).checked(settings.automatic_weather),
                Button::new(Dock, tr("Dock Support")).checked(settings.dock_support),
                Button::new(Tree, tr("Christmas Tree")).checked(settings.tree().enabled),
            ],
            tiles: [
                Button::new(Make, tr("Make a Snowball")).enabled_if(active),
                Button::new(Remove, tr("Remove Snowballs…")).enabled_if(context.can_remove),
                if context.event == Event::Plow {
                    Button {
                        availability: Availability::Busy,
                        ..Button::new(Plow, tr("Snowplow Running…"))
                    }
                } else {
                    Button::new(Plow, tr("Run Snowplow")).enabled_if(idle)
                },
                if context.event == Event::Hesper {
                    Button::new(EndVisit, tr("End Visit")).enabled_if(active)
                } else {
                    Button::new(Invite, tr("Invite Hesper")).enabled_if(idle)
                },
            ],
            hide_else: if context.else_hidden {
                Button::new(ShowElse, tr("Show Everything"))
            } else {
                Button::new(HideElse, tr("Hide Everything Else")).enabled_if(context.can_hide_else)
            },
            settings: Button::new(Settings, tr("Settings…")).enabled_if(context.has_home),
            quit: Button::new(Quit, tr("Quit")),
            update: None,
            undo_remove: context
                .can_undo_remove
                .then_some(Button::new(UndoRemove, tr("Undo Remove Snowballs"))),
        }
    }

    /// The tiles that also show while everything else is hidden.
    pub fn stage(&self) -> [Button; 3] {
        let [make, _, plow, visit] = self.tiles;
        [make, plow, visit]
    }

    pub fn durations(&self) -> Option<[Button; 3]> {
        self.break_line.is_none().then(|| {
            BREAKS.map(|(minutes, label)| Button::new(Action::StartBreak(minutes), tr(label)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects_break::Clock;

    fn context() -> Context {
        Context {
            status: State::Snowing.status(false, false),
            event: Event::Idle,
            event_available: true,
            can_remove: true,
            has_home: true,
            can_undo_remove: false,
            can_hide_else: true,
            else_hidden: false,
        }
    }

    #[test]
    fn what_the_desktop_can_refuse_has_a_title_for_the_reason() {
        let panel = Panel::new(
            &Settings::default(),
            Context {
                can_undo_remove: true,
                ..context()
            },
            |_| 0,
        );
        let mut asked = panel.tiles.into_iter().chain(panel.undo_remove);
        assert!(asked.all(|button| button.action.refusal().is_some()));
        assert_eq!(panel.primary.action.refusal(), None);
    }

    #[test]
    fn a_break_only_replaces_pause_when_there_is_no_manual_pause() {
        let mut s = Settings::default();
        let panel = Panel::new(&s, context(), |_| unreachable!());
        assert_eq!(panel.primary.action, Action::Pause);
        let durations = panel.durations().unwrap();
        assert_eq!(
            durations.map(|b| b.action),
            [10, 30, 60].map(Action::StartBreak)
        );
        s.apply_at(
            &durations[1].action.command(&s).unwrap(),
            Clock {
                unix_ms: 0,
                uptime_ms: None,
            },
        )
        .unwrap();
        let panel = Panel::new(&s, context(), |ms| {
            assert_eq!(ms, 30 * 60_000);
            1440 + 14 * 60 + 30
        });
        assert_eq!(
            panel.break_line.as_ref().unwrap().text(),
            "Effects resume at 14:30"
        );
        assert_eq!(panel.primary.action, Action::EndBreak);
        assert!(panel.durations().is_none() && panel.end_break.is_none());
        assert!(!panel.tiles[0].enabled());
        assert!(panel.tiles[2..].iter().all(|b| !b.enabled()));

        s.paused = true;
        let panel = Panel::new(&s, context(), |_| 5);
        assert_eq!(
            panel.break_line.unwrap().text(),
            "Break ends at 00:05. Effects stay paused"
        );
        assert_eq!(panel.primary.action, Action::Resume);
        let mut ended = s.clone();
        ended
            .apply(&panel.end_break.unwrap().action.command(&s).unwrap())
            .unwrap();
        assert!(ended.paused && ended.effects_break.is_none());
        s.apply(&panel.primary.action.command(&s).unwrap()).unwrap();
        assert!(!s.effects_paused());
    }

    #[test]
    fn everything_else_can_be_hidden_on_a_desktop_and_shown_from_anywhere() {
        for (can_hide_else, else_hidden, action, enabled) in [
            (true, false, Action::HideElse, true),
            (false, false, Action::HideElse, false),
            (true, true, Action::ShowElse, true),
            (false, true, Action::ShowElse, true),
        ] {
            let context = Context {
                can_hide_else,
                else_hidden,
                ..context()
            };
            let settings = Settings::default();
            let button = Panel::new(&settings, context, |_| unreachable!()).hide_else;
            assert_eq!((button.action, button.enabled()), (action, enabled));
            assert_eq!(action.command(&settings), None);
        }
    }

    #[test]
    fn tiles_and_settings_follow_the_desktop_and_the_opening_screen() {
        use Availability::*;
        let panel = |event, available| {
            Panel::new(
                &Settings::default(),
                Context {
                    event,
                    event_available: available,
                    has_home: false,
                    can_remove: false,
                    ..context()
                },
                |_| unreachable!(),
            )
        };
        let idle = panel(Event::Idle, true);
        assert!(!idle.settings.enabled());
        assert!(idle.undo_remove.is_none());
        let settings = Settings::default();
        let undo = Panel::new(
            &settings,
            Context {
                can_undo_remove: true,
                ..context()
            },
            |_| 0,
        )
        .undo_remove
        .unwrap();
        assert_eq!(
            undo.action.command(&settings),
            Some(Command::UndoRemoveSnowballs)
        );
        assert_eq!(
            idle.tiles.map(|b| b.availability),
            [Enabled, Disabled, Enabled, Enabled]
        );
        let plow = panel(Event::Plow, true);
        assert_eq!(plow.tiles[2].label, "Snowplow Running…");
        assert_eq!(
            plow.tiles.map(|b| b.availability),
            [Enabled, Disabled, Busy, Disabled]
        );
        let visit = panel(Event::Hesper, true);
        assert_eq!(visit.tiles[3].action, Action::EndVisit);
        assert_eq!(
            visit.tiles.map(|b| b.availability),
            [Enabled, Disabled, Disabled, Enabled]
        );
        for event in [Event::Idle, Event::Plow, Event::Hesper] {
            let p = panel(event, false);
            assert!(!p.tiles[0].enabled());
            assert!(p.tiles[2..].iter().all(|b| !b.enabled()));
        }
    }

    #[test]
    fn a_system_pause_cannot_start_an_event_even_during_a_transition() {
        for state in [
            State::Starting,
            State::Off,
            State::Paused,
            State::Break,
            State::Game,
            State::Thermal,
            State::FullScreen,
            State::Overview,
        ] {
            let p = Panel::new(
                &Settings::default(),
                Context {
                    status: state.status(false, false),
                    ..context()
                },
                |_| unreachable!(),
            );
            assert_eq!(p.primary.action, Action::Pause);
            assert!(!p.tiles[0].enabled());
            assert!(p.tiles[2..].iter().all(|b| !b.enabled()));
        }
        let paused = Settings {
            paused: true,
            ..Settings::default()
        };
        let p = Panel::new(&paused, context(), |_| unreachable!());
        assert!(!p.tiles[0].enabled());
        assert!(p.tiles[2..].iter().all(|b| !b.enabled()));
        assert_eq!(Event::Idle.admits(Event::Plow), Ok(true));
        assert_eq!(Event::Hesper.admits(Event::Hesper), Ok(false));
        assert!(Event::Hesper.admits(Event::Plow).is_err());
        assert!(Event::Plow.admits(Event::Hesper).is_err());
    }

    #[test]
    fn in_place_choices_round_trip_without_resetting_tree_decorations() {
        let mut s = Settings::default();
        let mut tree = s.tree();
        tree.star = false;
        s.tree = Some(tree);
        for action in [
            Action::Density(4),
            Action::Wind(3),
            Action::Dock,
            Action::Tree,
            Action::Snowfall,
        ] {
            assert!(action.stays_open());
            s.apply(&action.command(&s).unwrap()).unwrap();
        }
        let p = Panel::new(&s, context(), |_| unreachable!());
        assert_eq!(
            p.density.map(|b| b.checked),
            [false, false, false, false, true]
        );
        assert_eq!(p.wind.map(|b| b.checked), [false, false, false, true]);
        assert_eq!(
            p.switches.map(|b| (b.action, b.checked)),
            [
                (Action::Snowfall, false),
                (Action::Automatic, false),
                (Action::Dock, true),
                (Action::Tree, true),
            ]
        );
        assert!(!s.tree().star);
        for b in p.tiles.into_iter().chain([p.primary, p.settings, p.quit]) {
            assert!(b.enabled() && !b.action.stays_open());
        }
    }

    #[test]
    fn automatic_weather_checks_no_preset_until_one_is_chosen() {
        let mut s = Settings::default();
        s.apply(&Action::Automatic.command(&s).unwrap()).unwrap();
        let p = Panel::new(&s, context(), |_| unreachable!());
        assert!(p.switches[1].checked);
        assert!(p.density.iter().chain(&p.wind).all(|b| !b.checked));

        s.apply(&Action::Wind(1).command(&s).unwrap()).unwrap();
        let p = Panel::new(&s, context(), |_| unreachable!());
        assert!(!p.switches[1].checked);
        assert!(p.wind[1].checked);
        assert_eq!(p.density.iter().filter(|b| b.checked).count(), 1);
    }

    #[test]
    fn the_status_says_what_falls_only_while_effects_run() {
        let mut s = Settings::default();
        let line = |state: State, s: &Settings| state.status(false, false).over(s).line();
        assert_eq!(line(State::Snowing, &s), "Snowing");
        s.automatic_weather = true;
        assert_eq!(line(State::Snowing, &s), "Automatic weather");
        assert_eq!(line(State::PowerSaver, &s), "Automatic (power saver)");
        s.snowfall = Some(false);
        for state in [State::Snowing, State::PowerSaver] {
            assert_eq!(line(state, &s), "Snowfall off");
        }
        for state in [State::Starting, State::Paused, State::Off, State::Overview] {
            assert_eq!(line(state, &s), state.title());
        }
    }

    #[test]
    fn sleeping_glyph_tracks_pauses_independently_of_warnings() {
        for state in [State::Snowing, State::Starting, State::PowerSaver] {
            assert!(!state.sleeping(false));
            assert!(state.sleeping(true));
        }
        for state in [
            State::Paused,
            State::Break,
            State::Off,
            State::FullScreen,
            State::Game,
            State::Overview,
            State::Thermal,
        ] {
            assert!(state.sleeping(false));
        }
        assert_eq!(
            State::Break.status(true, true).line(),
            "Paused for a break. Settings and objects not saved"
        );
    }
}
