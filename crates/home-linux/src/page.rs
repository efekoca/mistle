//! What the window shows: the page packed into the program, and the pictures beside it.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::{env, fs};

use effects_core::language::TURKISH;
use home_win::words::script;

use crate::words;

include!(concat!(env!("OUT_DIR"), "/ui.rs"));

/// The page and its pictures share one origin, so nothing has to cross between two.
pub const URL: &str = "mistle://home/index.html";
const SHIM: &str = concat!(include_str!("clips.js"), include_str!("shim.js"));

/// What the page runs first.
pub fn shim() -> String {
    script(&format!("{{ ...{TURKISH}, ...{} }}", words::TURKISH)) + SHIM
}

/// Where the page expects its pictures, and where they are here.
const PLACES: [(&str, &str); 2] = [
    ("https://art.mistle.local", "mistle://home/art"),
    (
        "https://wallpapers.mistle.local",
        "mistle://home/wallpapers",
    ),
];

/// The card about new versions, which the other systems don’t need.
const UPDATES: (&str, &str) = ("js/linux/updates.js", include_str!("updates.js"));
const CARD: [(&str, &str); 2] = [
    (
        "import { openRemovalWizardModal } from \"./removal-modal.js\";",
        "import { openRemovalWizardModal } from \"./removal-modal.js\";\nimport { updatesCards } from \"../linux/updates.js\";",
    ),
    (
        "  // 5. About\n",
        "  nodes.push(...updatesCards(state.updates, send));\n\n  // 5. About\n",
    ),
];

/// Without `:has()`, which the web engine of Qt 6.4 doesn't know.
const PLAIN: [(&str, &str); 4] = [
    (
        ".segments.tabs:has(> :nth-child(4):last-child)",
        ".segments.tabs.four",
    ),
    (
        "  if (kind !== \"text\") classes.push(kind);\n",
        "  if (kind !== \"text\") classes.push(kind);\n  if (isTabs && choices.length === 4) classes.push(\"four\");\n",
    ),
    (
        ".postcard-stage:has(.postcard-canvas.portrait)",
        ".postcard-stage.portrait",
    ),
    (
        "className: \"postcard-stage\",",
        "className: postcard.aspect === \"portrait\" ? \"postcard-stage portrait\" : \"postcard-stage\",",
    ),
];

/// Where the files that came with the program are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    pub art: PathBuf,
    pub wallpapers: PathBuf,
}

impl Folders {
    /// `<prefix>/share/mistle` for a program in `<prefix>/bin` or `<prefix>/lib/mistle`.
    pub fn of(program: &Path) -> Self {
        let share = program
            .ancestors()
            .skip(1)
            .take(3)
            .map(|prefix| prefix.join("share/mistle"))
            .find(|share| share.is_dir())
            .unwrap_or_default();
        Self {
            art: share.join("art"),
            wallpapers: share.join("wallpapers"),
        }
    }

    pub fn here() -> Self {
        env::current_exe().map_or_else(|_| Self::default(), |program| Self::of(&program))
    }

    /// The file at `path` on the page, with its kind.
    pub fn file(&self, path: &str) -> Option<(&'static str, Cow<'static, [u8]>)> {
        let path = path.trim_start_matches('/');
        let kind = kind(path)?;
        for (name, folder) in [("art/", &self.art), ("wallpapers/", &self.wallpapers)] {
            let Some(rest) = path.strip_prefix(name) else {
                continue;
            };
            let inside = Path::new(rest)
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
            return (inside && folder.is_absolute())
                .then(|| fs::read(folder.join(rest)).ok())?
                .map(|bytes| (kind, bytes.into()));
        }
        let (_, text) = files().find(|(name, _)| *name == path)?;
        Some((
            kind,
            words::here(&placed(text)).into_owned().into_bytes().into(),
        ))
    }
}

pub(crate) fn files() -> impl Iterator<Item = (&'static str, &'static str)> {
    UI.iter().copied().chain([UPDATES])
}

fn placed(text: &str) -> Cow<'_, str> {
    (PLACES.iter().chain(&CARD).chain(&PLAIN)).fold(
        text.into(),
        |text: Cow<'_, str>, (there, here)| {
            if text.contains(there) {
                text.replace(there, here).into()
            } else {
                text
            }
        },
    )
}

fn kind(path: &str) -> Option<&'static str> {
    Some(match path.rsplit_once('.')?.1 {
        "html" => "text/html",
        "js" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) use files as sources;

#[cfg(test)]
mod tests {
    use super::*;

    fn text(folders: &Folders, path: &str) -> String {
        let (_, bytes) = folders.file(path).unwrap_or_else(|| panic!("no {path}"));
        String::from_utf8(bytes.into_owned()).unwrap()
    }

    #[test]
    fn every_piece_that_changes_is_still_on_the_page() {
        for (there, _) in PLACES.iter().chain(&CARD).chain(&PLAIN) {
            assert!(sources().any(|(_, text)| text.contains(there)), "{there}");
        }
    }

    #[test]
    fn the_page_asks_for_nothing_that_the_oldest_engine_lacks() {
        let folders = Folders::default();
        for (name, _) in sources() {
            let shown = text(&folders, name);
            let newer = [":has(", "\n  scale:", "\n  translate:", "\n  rotate:"];
            let found = newer.iter().find(|new| shown.contains(**new));
            assert_eq!(found.filter(|_| name.ends_with(".css")), None, "{name}");
        }
    }

    #[test]
    fn every_file_the_page_loads_is_there_and_asks_for_nothing_elsewhere() {
        let folders = Folders::default();
        let index = text(&folders, "/index.html");
        assert!(index.contains("app.js") && index.contains("styles.css"));
        for (name, source) in sources() {
            let shown = text(&folders, name);
            assert!(!shown.contains("https://"), "{name}");
            if !name.ends_with(".js") {
                continue;
            }
            let folder = Path::new(name).parent().unwrap();
            for import in source.split("from \"").skip(1) {
                let import = import.split('"').next().unwrap();
                let parts = folder.join(import);
                let mut path = PathBuf::new();
                for part in parts.components() {
                    match part {
                        Component::ParentDir => assert!(path.pop()),
                        Component::Normal(part) => path.push(part),
                        _ => {}
                    }
                }
                text(&folders, path.to_str().unwrap());
            }
        }
    }

    #[test]
    fn pictures_come_only_from_their_own_folders() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let folders = Folders {
            art: repo.join("assets/art"),
            wallpapers: PathBuf::new(),
        };
        let (kind, _) = folders.file("/art/Tree.png").unwrap();
        assert_eq!(kind, "image/png");
        assert!(folders.file("/art/tokens.json").is_some());
        for path in [
            "/art/../../README.json",
            "/art//etc/passwd.json",
            "/art/nothing.png",
            "/wallpapers/Tree.png",
            "/Cargo.toml",
            "/",
        ] {
            assert!(folders.file(path).is_none(), "{path}");
        }
    }

    #[test]
    fn the_files_are_beside_the_program_wherever_it_is_installed() {
        let root = env::temp_dir().join(format!("mistle-home-{}", std::process::id()));
        let share = root.join("usr/share/mistle");
        fs::create_dir_all(&share).unwrap();
        for program in ["usr/bin/mistle-home", "usr/lib/mistle/mistle-home"] {
            assert_eq!(Folders::of(&root.join(program)).art, share.join("art"));
        }
        fs::remove_dir_all(root).unwrap();
    }
}
