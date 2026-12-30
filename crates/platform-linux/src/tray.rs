//! The icon in the system tray and its menu, both offered over D-Bus: the desktop draws them.

use effects_core::ipc::Command;
use effects_core::panel::{Action, Availability, BREAK_TITLE, Button, GAUGE_TITLES, Panel};
use effects_core::{Settings, tr, tr_with};

use crate::update::Offer;

#[cfg(target_os = "linux")]
mod bus;
#[cfg(target_os = "linux")]
pub use bus::{Tray, ask, last_word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    Check(bool),
    Radio(bool),
}

/// What an entry does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Panel(Action),
    /// Lets the cat in or out.
    Cat,
    /// Whether Hesper comes unasked.
    Surprises,
}

impl Choice {
    /// What a notification is called that says why it didn't happen.
    pub fn refusal(self) -> Option<&'static str> {
        match self {
            Self::Panel(action) => action.refusal(),
            Self::Cat | Self::Surprises => None,
        }
    }

    pub fn command(self, settings: &Settings) -> Option<Command> {
        match self {
            // On the screen the menu is on, without asking first: the entry after it takes it back.
            Self::Panel(Action::Remove) => Some(Command::RemoveSnowballs {
                all: false,
                screen: None,
                confirmed: None,
            }),
            Self::Panel(action) => action.command(settings),
            Self::Cat => Some(Command::SetCatEnabled {
                enabled: !settings.cat_enabled(),
            }),
            Self::Surprises => Some(Command::SetHesperAuto {
                enabled: !settings.hesper_auto(),
            }),
        }
    }
}

/// A notification's title and what is under it: the first sentence, then the rest.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn told(text: &str) -> (String, String) {
    let (title, more) = text.split_once(". ").unwrap_or((text, ""));
    (title.trim_end_matches('.').into(), plain(more))
}

/// The text under a notification's title may have markup, the title may not.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Something to choose, or to read when it has no action.
    Item {
        text: String,
        mark: Mark,
        action: Option<Choice>,
        enabled: bool,
    },
    Submenu {
        /// The same whatever `text` says now.
        name: &'static str,
        text: String,
        entries: Vec<Entry>,
    },
    Separator,
}

/// What the tray shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub menu: Vec<Entry>,
    pub tip: String,
    pub sleeping: bool,
}

impl Shown {
    /// `cats` when there is one to let in. `shelf` names the support for what
    /// lies along the bottom of this desktop.
    pub fn new(
        panel: &Panel,
        settings: &Settings,
        cats: bool,
        offer: Offer,
        shelf: &'static str,
    ) -> Self {
        let say = |text: String| Entry::Item {
            text,
            mark: Mark::None,
            action: None,
            enabled: false,
        };
        let item = |b: Button, mark| Entry::Item {
            text: match b.action {
                Action::Dock => tr(shelf).into(),
                Action::Remove => tr("Remove Snowballs").into(),
                _ => b.label.into(),
            },
            mark,
            action: Some(Choice::Panel(b.action)),
            enabled: b.availability == Availability::Enabled,
        };
        let gauge = |title, buttons: &[Button]| Entry::Submenu {
            name: title,
            text: match buttons.iter().find(|b| b.checked) {
                Some(active) => tr_with("{0} — {1}", &[&tr(title), &active.label]),
                None => tr(title).into(),
            },
            entries: buttons
                .iter()
                .map(|&b| item(b, Mark::Radio(b.checked)))
                .collect(),
        };
        let line = panel.status.text();
        let rest = panel.break_line.as_ref().map(|b| b.text());
        let tip = tr_with("Mistle — {0}", &[rest.as_ref().unwrap_or(&line)]);

        let mut menu = vec![say(line)];
        menu.extend(rest.map(say));
        menu.push(Entry::Separator);
        menu.push(item(panel.primary, Mark::None));
        menu.extend(panel.end_break.map(|b| item(b, Mark::None)));
        menu.extend(panel.durations().map(|breaks| Entry::Submenu {
            name: BREAK_TITLE,
            text: tr(BREAK_TITLE).into(),
            entries: breaks.map(|b| item(b, Mark::None)).into(),
        }));
        menu.push(Entry::Separator);
        menu.push(gauge(GAUGE_TITLES[0], &panel.density));
        menu.push(gauge(GAUGE_TITLES[1], &panel.wind));
        menu.push(Entry::Separator);
        let switch = |text: &str, on, choice| Entry::Item {
            text: text.into(),
            mark: Mark::Check(on),
            action: Some(choice),
            enabled: true,
        };
        menu.extend(panel.switches.map(|b| item(b, Mark::Check(b.checked))));
        menu.extend(cats.then(|| switch(settings.cat_name(), settings.cat_enabled(), Choice::Cat)));
        menu.push(Entry::Separator);
        let [make, remove, plow, hesper] = panel.tiles;
        let balls = [make, remove].into_iter().chain(panel.undo_remove);
        menu.extend(balls.map(|b| item(b, Mark::None)));
        menu.push(Entry::Separator);
        menu.extend([plow, hesper].map(|b| item(b, Mark::None)));
        let surprises = settings.hesper_auto();
        menu.push(switch(tr("Surprise Visits"), surprises, Choice::Surprises));
        menu.push(Entry::Separator);
        menu.extend(panel.update.map(|b| match offer {
            Offer::Installing => say(tr("Installing Update…").into()),
            _ => item(b, Mark::None),
        }));
        menu.push(item(panel.hide_else, Mark::None));
        let settings_entry = (panel.settings.availability == Availability::Enabled)
            .then(|| item(panel.settings, Mark::None));
        menu.extend(settings_entry);
        menu.push(item(panel.quit, Mark::None));
        Self {
            menu,
            tip,
            sleeping: panel.status.state.sleeping(settings.paused),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::panel::{Context, Event, State};

    fn shown(settings: &Settings, state: State) -> Shown {
        let context = Context {
            status: state.status(false, false).over(settings),
            event: Event::Idle,
            event_available: state == State::Snowing,
            can_remove: false,
            has_home: true,
            can_undo_remove: state == State::Snowing,
            can_hide_else: true,
            else_hidden: state == State::Paused,
        };
        let panel = Panel::new(settings, context, |_| 14 * 60 + 5);
        Shown::new(&panel, settings, true, Offer::None, "Panel Support")
    }

    fn texts(entries: &[Entry]) -> Vec<&str> {
        let text = |e| match e {
            &Entry::Item { ref text, .. } | &Entry::Submenu { ref text, .. } => text.as_str(),
            Entry::Separator => "-",
        };
        entries.iter().map(text).collect()
    }

    #[test]
    fn a_notification_has_its_first_sentence_as_the_title() {
        let both = |title: &str, more: &str| (title.to_owned(), more.to_owned());
        assert_eq!(
            told("Mistle 1.1.0 is available. Choose <it> now."),
            both("Mistle 1.1.0 is available", "Choose &lt;it> now.")
        );
        assert_eq!(told("Not now."), both("Not now", ""));
    }

    #[test]
    fn the_menu_offers_only_what_works_here() {
        let settings = Settings::default();
        let s = shown(&settings, State::Snowing);
        let density = format!(
            "Density — {}",
            effects_core::DENSITIES[settings.density()].0
        );
        let wind = format!("Wind — {}", effects_core::WINDS[settings.wind()].0);
        assert_eq!(
            texts(&s.menu),
            [
                "Snowing",
                "-",
                "Pause Effects",
                "Take a Break",
                "-",
                &density,
                &wind,
                "-",
                "Snowfall",
                "Automatic",
                "Panel Support",
                "Christmas Tree",
                "Kiri",
                "-",
                "Make a Snowball",
                "Remove Snowballs",
                "Undo Remove Snowballs",
                "-",
                "Run Snowplow",
                "Invite Hesper",
                "Surprise Visits",
                "-",
                "Hide Everything Else",
                "Settings…",
                "Quit"
            ]
        );
        let enabled = |wanted: &str| {
            s.menu
                .iter()
                .any(|e| matches!(e, Entry::Item { text, enabled: true, .. } if text == wanted))
        };
        assert!(enabled("Make a Snowball") && enabled("Quit"));
        assert!(!enabled("Remove Snowballs") && !enabled("Snowing"));
        assert!(enabled("Hide Everything Else"));
        assert!(texts(&shown(&settings, State::Paused).menu).contains(&"Show Everything"));
        assert_eq!((&*s.tip, s.sleeping), ("Mistle — Snowing", false));
    }

    /// The agent itself sees to these; any other entry without a command would do nothing.
    #[test]
    fn every_entry_does_something() {
        let settings = Settings::default();
        let choices = shown(&settings, State::Snowing).menu.into_iter();
        let idle: Vec<Choice> = choices
            .filter_map(|entry| match entry {
                Entry::Item { action, .. } => action,
                _ => None,
            })
            .filter(|choice| choice.command(&settings).is_none())
            .collect();
        assert_eq!(
            idle,
            [Action::HideElse, Action::Settings, Action::Quit].map(Choice::Panel)
        );
    }

    #[test]
    fn a_break_says_when_it_ends_and_offers_to_end_it() {
        let mut settings = Settings::default();
        let start = effects_core::ipc::Command::StartBreak { minutes: 30 };
        settings.apply(&start).unwrap();
        let s = shown(&settings, State::Break);
        assert_eq!(
            texts(&s.menu)[..4],
            [
                "Paused for a break",
                "Effects resume at 14:05",
                "-",
                "End Break"
            ]
        );
        assert_eq!(
            (&*s.tip, s.sleeping),
            ("Mistle — Effects resume at 14:05", true)
        );
    }
}
