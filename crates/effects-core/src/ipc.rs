//! What the agent and Home say to each other over a Unix socket: one JSON object a line, its kind
//! in `type`. Example lines both sides test against are in `protocol.jsonl` beside this crate.

pub mod server;

use serde::{Deserialize, Serialize};

use crate::{DENSITIES, Settings, WINDS};

/// Raised whenever a change would break the other side.
pub const VERSION: u32 = 2;

/// The longest line either side accepts, newline included.
pub const MAX_LINE: usize = 64 * 1024;

/// Home to the agent. Each sets a value rather than toggling one, so sending one twice is harmless.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SetDensity {
        name: String,
    },
    SetWind {
        name: String,
    },
    SetPaused {
        paused: bool,
    },
    /// Turning it on asks for Accessibility, unless already granted.
    SetDockSupport {
        on: bool,
    },
    SetKeepWindowsClean {
        on: bool,
    },
    SetScreen {
        key: String,
        on: bool,
    },
    /// Puts our wallpaper on every screen, or what they showed before back.
    SetWallpaper {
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
}

/// The agent to Home.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Sent on connecting and after every change, whatever made it.
    State(State),
    /// A line the agent could not act on; the connection stays.
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    /// Preset names, lightest and calmest first.
    pub densities: Vec<String>,
    pub winds: Vec<String>,
    /// The saved choices, whatever a preview shows.
    pub density: String,
    pub wind: String,
    pub paused: bool,
    /// The menu's status line.
    pub status: String,
    pub dock_support: DockSupport,
    pub keep_windows_clean: bool,
    pub screens: Vec<Screen>,
    pub previewing: bool,
    pub wallpaper: bool,
    /// This build has wallpapers to put on.
    pub wallpaper_available: bool,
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
}

impl Command {
    /// A line from Home, or what to answer it with.
    pub fn parse(line: &str) -> Result<Self, String> {
        serde_json::from_str(line).map_err(|e| format!("bad command: {e}"))
    }

    /// Checks the preset names a command carries.
    fn check(&self) -> Result<(), String> {
        match self {
            Command::SetDensity { name } => known(Some(name), &DENSITIES, "density"),
            Command::SetWind { name } => known(Some(name), &WINDS, "wind"),
            Command::Preview { density, wind } => known(density.as_ref(), &DENSITIES, "density")
                .and(known(wind.as_ref(), &WINDS, "wind")),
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
        line
    }
}

impl Settings {
    /// Applies a command to the saved settings; a preview changes nothing here.
    pub fn apply(&mut self, command: &Command) -> Result<(), String> {
        command.check()?;
        match command {
            Command::SetDensity { name } => self.density = Some(name.clone()),
            Command::SetWind { name } => self.wind = Some(name.clone()),
            Command::SetPaused { paused } => self.paused = *paused,
            Command::SetDockSupport { on } => self.dock_support = *on,
            Command::SetKeepWindowsClean { on } => self.keep_windows_clean = *on,
            Command::SetWallpaper { on } => self.wallpaper = *on,
            Command::SetScreen { key, on } => {
                self.screens_off.retain(|k| k != key);
                if !on {
                    self.screens_off.push(key.clone());
                }
            }
            Command::Preview { .. } | Command::EndPreview => {}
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
            "set_density",
            "set_wind",
            "set_paused",
            "set_dock_support",
            "set_keep_windows_clean",
            "set_screen",
            "set_wallpaper",
            "preview",
            "end_preview",
            "state",
            "error",
        ] {
            assert!(kinds.iter().any(|k| k == kind), "no example of {kind}");
        }
    }

    #[test]
    fn the_example_state_matches_this_version_and_these_presets() {
        let (line, _) = examples().find(|(_, v)| v["type"] == "state").unwrap();
        let Message::State(state) = serde_json::from_str(line).unwrap() else {
            unreachable!()
        };
        assert_eq!(state.version, VERSION);
        assert_eq!(state.densities, names(&DENSITIES));
        assert_eq!(state.winds, names(&WINDS));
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
            r#"{"type":"preview","wind":"Gale"}"#,
            r#"{"type":"toggle_paused"}"#,
            r#"{"type":"set_paused"}"#,
            "not json",
        ] {
            assert!(set(&mut s, bad).is_err(), "{bad}");
        }
        set(&mut s, r#"{"type":"preview","density":"Very heavy"}"#).unwrap();
        assert_eq!(
            s, before,
            "refused commands and previews leave the settings alone"
        );
    }
}
