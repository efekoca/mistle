//! GNOME, where an extension of ours does what KWin does for its scripts. It comes with Mistle,
//! which puts it in the user's folder; GNOME looks there only when a session starts.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::fs;
use std::io;
use std::path::Path;

#[cfg(target_os = "linux")]
mod bus;
#[cfg(target_os = "linux")]
pub use bus::{Shell, enter, gsettings, here};

const ID: &str = "mistle@getmistle.app";
/// What the running extension has to say it is: a new one is only heard after the next login.
const VERSION: u32 = 1;
const BODY: &str = include_str!("gnome/mistle.js");
/// From here on extensions are modules.
const MODULES: u32 = 45;
/// The first one with everything the extension needs.
const FIRST: u32 = 43;
/// GNOME takes no extension that doesn't name its version, and most live on through the next ones.
const AHEAD: u32 = 4;

/// The names the body uses, by where GNOME keeps them.
const IMPORTS: [(&str, &str); 3] = [
    ("Main", "main"),
    ("PanelMenu", "panelMenu"),
    ("PopupMenu", "popupMenu"),
];
const LIBRARIES: [&str; 5] = ["Gio", "GLib", "Meta", "Shell", "St"];

/// When GNOME has to look again for what is under the pointer. It doesn't notice that a surface
/// takes the pointer elsewhere than before.
#[derive(Default)]
pub struct Look {
    left: u8,
    pointer: Option<[f64; 2]>,
}

impl Look {
    pub fn changed(&mut self) {
        // The first may come before the surface's next picture does.
        self.left = 2;
    }

    /// Whether it is now, with the pointer at `pointer`: one that rests looks at nothing new.
    pub fn due(&mut self, pointer: Option<[f64; 2]>) -> bool {
        let moved = std::mem::replace(&mut self.pointer, pointer) != pointer;
        let due = moved && self.left > 0;
        self.left -= u8::from(due);
        due
    }
}

/// The version of GNOME in "50.1".
fn major(version: &str) -> Option<u32> {
    version.split(['.', ' ']).next()?.parse().ok()
}

/// The extension's files for GNOME `major`.
fn files(major: u32) -> [(&'static str, String); 2] {
    let modules = major >= MODULES;
    let mut code = String::new();
    for name in LIBRARIES {
        code += &match modules {
            true => format!("import {name} from \"gi://{name}\";\n"),
            false => format!("const {name} = imports.gi.{name};\n"),
        };
    }
    for (name, file) in IMPORTS {
        code += &match modules {
            true => {
                format!("import * as {name} from \"resource:///org/gnome/shell/ui/{file}.js\";\n")
            }
            false => format!("const {name} = imports.ui.{file};\n"),
        };
    }
    code += match modules {
        true => {
            "import { PACKAGE_VERSION } from \"resource:///org/gnome/shell/misc/config.js\";\n\n"
        }
        false => "const { PACKAGE_VERSION } = imports.misc.config;\n\n",
    };
    code += BODY;
    code += match modules {
        true => "\nexport default Mistle;\n",
        false => "\nfunction init() {\n    return new Mistle();\n}\n",
    };
    let versions = match modules {
        true => MODULES..=major + AHEAD,
        false => FIRST..=MODULES - 1,
    };
    let about = serde_json::json!({
        "uuid": ID,
        "name": "Mistle",
        "description": "Lets it snow over your windows. It comes with Mistle and does nothing without it.",
        "url": "https://getmistle.app",
        "shell-version": versions.map(|v| v.to_string()).collect::<Vec<_>>(),
    });
    [
        ("extension.js", code),
        ("metadata.json", format!("{about:#}\n")),
    ]
}

/// Writes `files` to `folder` where they differ; whether any did.
fn put(folder: &Path, files: &[(&str, String)]) -> io::Result<bool> {
    let differs = |(name, text): &&(&str, String)| {
        fs::read(folder.join(name)).ok().as_deref() != Some(text.as_bytes())
    };
    let new: Vec<_> = files.iter().filter(differs).collect();
    if !new.is_empty() {
        fs::create_dir_all(folder)?;
    }
    for (name, text) in &new {
        effects_core::replace_file(&folder.join(name), text.as_bytes())?;
    }
    Ok(!new.is_empty())
}

/// How the extension is in GNOME.
#[derive(Debug, PartialEq)]
enum Standing {
    Unknown,
    /// Turned off, or about to come.
    Coming,
    Active,
    /// It failed, or isn't for this GNOME.
    Broken,
}

/// What GNOME's number for the state of an extension means, with the error it names.
fn standing(state: Option<f64>, error: &str) -> Standing {
    match state {
        None => Standing::Unknown,
        Some(1.0) => Standing::Active,
        // GNOME says so of every extension until it has loaded it, but then without an error.
        Some(3.0) if error.is_empty() => Standing::Coming,
        Some(3.0 | 4.0) => Standing::Broken,
        Some(_) => Standing::Coming,
    }
}

/// The list of extensions `list`, as `gsettings` tells and takes it, with ours or without; `None`
/// where that changes nothing.
fn listed(list: &str, on: bool) -> Option<String> {
    let inside = list.trim().trim_start_matches("@as").trim();
    let inside = inside.strip_prefix('[')?.strip_suffix(']')?;
    let ours = format!("'{ID}'");
    let names = inside.split(',').map(str::trim).filter(|n| !n.is_empty());
    let (own, mut names): (Vec<_>, Vec<_>) = names.partition(|name| *name == ours);
    if own.is_empty() != on {
        return None;
    }
    names.extend(on.then_some(&*ours));
    Some(format!("[{}]", names.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_has_the_form_that_each_gnome_reads() {
        assert_eq!(
            [major("43.9"), major("50.1"), major("51.beta")],
            [43, 50, 51].map(Some)
        );
        assert_eq!(major("GNOME"), None);
        for (major, form, not, other) in [
            (43, "imports.ui.main", "import ", "50"),
            (50, "export default", "imports.", "43"),
        ] {
            let [(_, code), (_, about)] = files(major);
            assert!(code.contains(form) && !code.contains(not), "GNOME {major}");
            let about: serde_json::Value = serde_json::from_str(&about).unwrap();
            let versions = about["shell-version"].as_array().unwrap();
            assert!(versions.contains(&major.to_string().into()));
            // The other form would fail there.
            assert!(!versions.contains(&other.into()));
        }
        assert!(BODY.contains(&format!("const VERSION = {VERSION};")));
    }

    #[test]
    fn the_extension_says_and_hears_what_mistle_does() {
        use crate::kwin::{INTERFACE, PATH, SERVICE};
        for name in [SERVICE, PATH, INTERFACE] {
            assert!(BODY.contains(&format!("\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn gnome_looks_again_once_the_pointer_moves_after_a_change() {
        let mut look = Look::default();
        let mut at = |x: f64| look.due(Some([x, 0.0]));
        assert!(!at(1.0) && !at(2.0));
        look.changed();
        let mut at = |x: f64| look.due(Some([x, 0.0]));
        assert!(!at(2.0), "it rests");
        assert!(at(3.0) && at(4.0) && !at(5.0));
    }

    #[test]
    fn it_is_written_only_where_it_is_not_there_yet() {
        let folder = std::env::temp_dir().join(format!("mistle-gnome-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let folder = folder.join("extensions").join(ID);
        assert!(put(&folder, &files(50)).unwrap());
        assert!(!put(&folder, &files(50)).unwrap());
        assert!(put(&folder, &files(43)).unwrap());
        assert_eq!(
            fs::read_to_string(folder.join("extension.js")).unwrap(),
            files(43)[0].1
        );
        fs::remove_dir_all(folder.ancestors().nth(2).unwrap()).unwrap();
    }

    #[test]
    fn an_extension_that_gnome_still_loads_has_not_failed() {
        assert_eq!(standing(None, ""), Standing::Unknown);
        assert_eq!(standing(Some(1.0), ""), Standing::Active);
        assert_eq!(standing(Some(3.0), ""), Standing::Coming);
        assert_eq!(standing(Some(3.0), "no such file"), Standing::Broken);
        assert_eq!(standing(Some(4.0), ""), Standing::Broken);
        for off in [2.0, 6.0, 8.0] {
            assert_eq!(standing(Some(off), ""), Standing::Coming);
        }
    }

    #[test]
    fn it_joins_the_extensions_the_user_has() {
        let with = Some(format!("['a@b', '{ID}']"));
        assert_eq!(listed("['a@b']\n", true), with);
        assert_eq!(listed("@as []", true), Some(format!("['{ID}']")));
        assert_eq!(listed(&format!("['{ID}', 'a@b']"), true), None);
        assert_eq!(
            listed(&format!("['{ID}', 'a@b']"), false),
            Some("['a@b']".into())
        );
        assert_eq!(listed("@as []", false), None);
        assert_eq!(listed("nothing", true), None);
    }
}
