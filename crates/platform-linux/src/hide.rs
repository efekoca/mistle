//! "Hide Everything Else": the app windows, the desktop's icons and the panels go out of sight,
//! until Esc, the menu or an app that comes to the front brings them back.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
mod curtain;
#[cfg(target_os = "linux")]
pub use curtain::Curtain;

/// A desktop can show files of some kinds only; there are none of this one.
const NOTHING: &str = "x-mistle/none";

/// What was put away, kept in a file until it is back, in case we crash.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Hidden {
    /// Back to front, as KWin knows them.
    windows: Vec<String>,
    panels: Vec<Panel>,
    folders: Vec<Folder>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Panel {
    id: u32,
    /// Plasma's word for when it hides.
    hiding: String,
}

/// A desktop with icons, and which files it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Folder {
    id: u32,
    mode: String,
    types: String,
}

impl Hidden {
    /// Also what could not be brought back the last time, which is still ours.
    fn and(mut self, kept: Self) -> Self {
        let Self {
            windows,
            panels,
            folders,
        } = kept;
        let new = |id: &String| !self.windows.contains(id);
        let mut all: Vec<_> = windows.into_iter().filter(new).collect();
        all.append(&mut self.windows);
        self.windows = all;
        for panel in panels {
            if !self.panels.iter().any(|p| p.id == panel.id) {
                self.panels.push(panel);
            }
        }
        for folder in folders {
            if !self.folders.iter().any(|f| f.id == folder.id) {
                self.folders.push(folder);
            }
        }
        self
    }

    fn save(&self, marker: &Path) -> io::Result<()> {
        effects_core::replace_file(marker, &serde_json::to_vec(self)?)
    }

    fn load(marker: &Path) -> Option<Self> {
        let hidden = serde_json::from_slice(&fs::read(marker).ok()?);
        if hidden.is_err() {
            // Nobody will ever read it, and it would stand for something hidden forever.
            let _ = fs::remove_file(marker);
        }
        hidden.ok()
    }

    /// What Plasma answered to `asking`. It calls a panel that windows cover one that never hides,
    /// but its settings `rc` tell.
    fn parse(answer: &str, rc: &str) -> Result<Self, String> {
        let mut hidden: Self = serde_json::from_str(answer.trim())
            .map_err(|_| format!("Plasma answered: {}", answer.trim()))?;
        for panel in &mut hidden.panels {
            if panel.hiding == "none" && goes_below(rc, panel.id) {
                panel.hiding = "windowsgobelow".into();
            }
        }
        Ok(hidden)
    }
}

fn goes_below(rc: &str, id: u32) -> bool {
    let group = format!("[PlasmaViews][Panel {id}]");
    rc.lines()
        .skip_while(|line| *line != group)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .any(|line| line == "panelVisibility=3")
}

fn marker(settings: &Path) -> PathBuf {
    settings.with_file_name("hidden-desktop.json")
}

/// Asks Plasma for what `hiding` changes, as JSON.
fn asking() -> String {
    format!(
        r#"const seen = {{ panels: [], folders: [] }};
for (const p of panels()) {{
    if (p.hiding != "autohide") seen.panels.push({{ id: p.id, hiding: String(p.hiding) }});
}}
for (const d of desktops()) {{
    if (d.type != "org.kde.plasma.folder") continue;
    d.currentConfigGroup = ["General"];
    const types = String(d.readConfig("filterMimeTypes", "all/all"));
    if (types == "{NOTHING}") continue;
    seen.folders.push({{ id: d.id, mode: String(d.readConfig("filterMode", "0")), types }});
}}
print(JSON.stringify(seen));
"#
    )
}

fn hiding(hidden: &Hidden) -> String {
    format!(
        r#"const hidden = {};
for (const {{ id }} of hidden.panels) {{
    const p = panelById(id);
    if (p) p.hiding = "autohide";
}}
for (const {{ id }} of hidden.folders) {{
    const d = desktopById(id);
    if (!d) continue;
    d.currentConfigGroup = ["General"];
    d.writeConfig("filterMode", "1");
    d.writeConfig("filterMimeTypes", "{NOTHING}");
    d.reloadConfig();
}}
"#,
        json(hidden)
    )
}

/// Leaves alone what the user has changed meanwhile.
fn showing(hidden: &Hidden) -> String {
    format!(
        r#"const hidden = {};
for (const {{ id, hiding }} of hidden.panels) {{
    const p = panelById(id);
    if (p && p.hiding == "autohide") p.hiding = hiding;
}}
for (const {{ id, mode, types }} of hidden.folders) {{
    const d = desktopById(id);
    if (!d) continue;
    d.currentConfigGroup = ["General"];
    if (String(d.readConfig("filterMimeTypes", "")) != "{NOTHING}") continue;
    d.writeConfig("filterMode", mode);
    d.writeConfig("filterMimeTypes", types);
    d.reloadConfig();
}}
"#,
        json(hidden)
    )
}

fn json(hidden: &Hidden) -> String {
    serde_json::to_string(hidden).expect("strings and numbers serialise")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(id: u32, hiding: &str) -> Panel {
        let hiding = hiding.into();
        Panel { id, hiding }
    }

    fn folder(id: u32, types: &str) -> Folder {
        Folder {
            id,
            mode: "0".into(),
            types: types.into(),
        }
    }

    #[test]
    fn what_was_put_away_is_remembered_beside_the_settings() {
        let dir = std::env::temp_dir().join(format!("mistle-hide-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let marker = marker(&dir.join("settings.json"));
        assert_eq!(marker, dir.join("hidden-desktop.json"));
        assert_eq!(Hidden::load(&marker), None);
        let hidden = Hidden {
            windows: vec!["{a}".into()],
            panels: vec![panel(2, "none")],
            folders: vec![folder(1, "all/all")],
        };
        hidden.save(&marker).unwrap();
        assert_eq!(Hidden::load(&marker), Some(hidden));
        fs::write(&marker, "{").unwrap();
        assert_eq!(Hidden::load(&marker), None);
        assert!(!marker.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn plasmas_answer_and_its_settings_tell_when_panels_hide() {
        let answer = r#"{"panels":[{"id":2,"hiding":"none"},{"id":12,"hiding":"none"},{"id":5,"hiding":"dodgewindows"}],
            "folders":[{"id":1,"mode":"0","types":"all/all"}]}
"#;
        let rc = "[PlasmaViews][Panel 1]\npanelVisibility=3\n\n[PlasmaViews][Panel 12]\nfloating=0\n\
            panelVisibility=3\n\n[PlasmaViews][Panel 2]\nfloating=1\n\n[PlasmaViews][Panel 2][Defaults]\n\
            panelVisibility=3\n";
        let hidden = Hidden::parse(answer, rc).unwrap();
        let hiding: Vec<_> = hidden.panels.iter().map(|p| &*p.hiding).collect();
        assert_eq!(hiding, ["none", "windowsgobelow", "dodgewindows"]);
        assert_eq!(hidden.folders, [folder(1, "all/all")]);
        assert_eq!(
            Hidden::parse("Error: no\n", rc),
            Err("Plasma answered: Error: no".into())
        );
    }

    #[test]
    fn what_is_still_away_from_the_last_time_comes_back_too() {
        let hidden = |windows: &[&str], panels, folders| Hidden {
            windows: windows.iter().map(|&w| w.into()).collect(),
            panels,
            folders,
        };
        let kept = hidden(
            &["{a}", "{b}"],
            vec![panel(2, "none"), panel(3, "none")],
            vec![folder(1, "all/all")],
        );
        let seen = hidden(&["{b}", "{c}"], vec![panel(2, "dodgewindows")], Vec::new());
        assert_eq!(
            seen.and(kept),
            hidden(
                &["{a}", "{b}", "{c}"],
                vec![panel(2, "dodgewindows"), panel(3, "none")],
                vec![folder(1, "all/all")],
            )
        );
    }

    #[test]
    fn the_scripts_carry_what_was_hidden() {
        let hidden = Hidden {
            windows: Vec::new(),
            panels: vec![panel(2, "none")],
            folders: vec![folder(1, "text/\"plain")],
        };
        for script in [hiding(&hidden), showing(&hidden)] {
            let first = script.lines().next().unwrap();
            let json = first.strip_prefix("const hidden = ").unwrap();
            let json = json.strip_suffix(';').unwrap();
            assert_eq!(serde_json::from_str::<Hidden>(json).unwrap(), hidden);
            assert_eq!(script.matches('{').count(), script.matches('}').count());
        }
        assert!(asking().contains(NOTHING));
    }
}
