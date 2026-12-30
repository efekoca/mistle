//! Puts the winter wallpaper on the desktops and the user's own back. Plasma keeps a desktop for
//! every screen and activity, each with its own wallpaper plugin and settings. GNOME has one
//! picture for all screens.

use std::collections::HashSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::Duration;

use effects_core::wallpaper::change::{DIFFERENT, Display, Plan, Shown};
use effects_core::wallpaper::library::Library;
use effects_core::wallpaper::schedule::TimeOfDay;
use effects_core::{Settings, tr, tr_with, word};
use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
mod changes;
mod gnome;
#[cfg(target_os = "linux")]
mod plasma;
#[cfg(target_os = "linux")]
pub use changes::Changes;

/// Plasma's plugin that shows one picture. In GNOME it stands for the only kind there is.
const PICTURE: &str = "org.kde.image";
/// Its way to fill the screen and crop what is over.
const FILL: &str = "2";

/// What a desktop shows. The picture stays in the settings of its plugin while another one, such
/// as a slideshow, is in use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub plugin: String,
    pub image: String,
    pub fill: String,
    /// What GNOME shows in place of `image` while its style is dark, if that is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Desk {
    pub id: u32,
    #[serde(flatten)]
    pub look: Look,
    /// Its screen's x, y, width and height in points; `None` while no screen shows it.
    pub at: Option<[f64; 4]>,
    /// The other screens show it too.
    #[serde(default)]
    pub everywhere: bool,
}

const SETTINGS: &str = word("System Settings");

/// The desktops, as the shell keeps them.
pub trait Shell {
    /// How it says that a picture fills the screen.
    fn fill(&self) -> &'static str {
        FILL
    }
    /// The name of its settings.
    fn settings(&self) -> &'static str {
        SETTINGS
    }
    fn desks(&self) -> Result<Vec<Desk>, String>;
    fn dress(&self, id: u32, look: &Look) -> Result<(), String>;
}

/// The desktops of the session that Mistle runs in.
#[cfg(target_os = "linux")]
pub enum Desktops {
    Plasma(plasma::Plasma),
    Gnome(gnome::Gnome),
}

#[cfg(target_os = "linux")]
impl Desktops {
    pub fn here() -> Self {
        match crate::gnome::here() {
            true => Self::Gnome(gnome::Gnome::default()),
            false => Self::Plasma(plasma::Plasma),
        }
    }

    /// Plasma knows its screens itself.
    pub fn see(&self, screens: impl Iterator<Item = [f64; 4]>) {
        if let Self::Gnome(gnome) = self {
            gnome.see(screens);
        }
    }

    fn shell(&self) -> &dyn Shell {
        match self {
            Self::Plasma(plasma) => plasma,
            Self::Gnome(gnome) => gnome,
        }
    }
}

#[cfg(target_os = "linux")]
impl Shell for Desktops {
    fn fill(&self) -> &'static str {
        self.shell().fill()
    }

    fn settings(&self) -> &'static str {
        self.shell().settings()
    }

    fn desks(&self) -> Result<Vec<Desk>, String> {
        self.shell().desks()
    }

    fn dress(&self, id: u32, look: &Look) -> Result<(), String> {
        self.shell().dress(id, look)
    }
}

impl Look {
    fn text(&self) -> String {
        serde_json::to_string(self).expect("strings serialise")
    }

    /// Whether Plasma could show it: a picture named by its path must still be there.
    fn is_there(&self) -> bool {
        let path = self.image.strip_prefix("file://").unwrap_or(&self.image);
        if self.plugin != PICTURE || !path.starts_with('/') {
            return true;
        }
        let whole = decoded(path);
        // Plasma can note after a # which of a wallpaper's pictures to show.
        let plain = decoded(path.split('#').next().unwrap_or(path));
        on_disk(whole.into()) || on_disk(plain.into())
    }
}

/// How long a folder on the network has to say whether a picture is there.
const PATIENCE: Duration = Duration::from_secs(2);

fn on_disk(path: PathBuf) -> bool {
    answers(path, PATIENCE, |path| path.try_exists().unwrap_or(true))
}

/// What `look` says about `path`. A folder that doesn't answer hasn't lost its picture, and nobody
/// waits for it a second time.
fn answers(path: PathBuf, patience: Duration, look: fn(&Path) -> bool) -> bool {
    static WAITING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
    let waiting = |change: &dyn Fn(&mut HashSet<PathBuf>) -> bool| {
        let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
        change(waiting.get_or_insert_default())
    };
    if !waiting(&|paths| paths.insert(path.clone())) {
        return true;
    }
    let (say, hear) = mpsc::channel();
    let asked = path.clone();
    let asks = std::thread::Builder::new().spawn(move || {
        let there = look(&asked);
        waiting(&|paths| paths.remove(&asked));
        let _ = say.send(there);
    });
    if asks.is_err() {
        waiting(&|paths| paths.remove(&path));
        return true;
    }
    hear.recv_timeout(patience).unwrap_or(true)
}

fn key(id: u32) -> String {
    format!("desktop-{id}")
}

fn url(path: &Path) -> String {
    let mut url = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(byte.into());
        } else {
            write!(url, "%{byte:02X}").expect("a String takes everything");
        }
    }
    url
}

fn decoded(path: &str) -> String {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [first, after @ ..] = rest {
        let hex = |digits: &[u8]| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok();
        let escaped = after.get(..2).filter(|_| *first == b'%').and_then(hex);
        bytes.push(escaped.unwrap_or(*first));
        rest = if escaped.is_some() {
            &after[2..]
        } else {
            after
        };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    /// The user chose something.
    Change,
    /// Mistle starts, or a screen comes.
    Settle,
    /// Mistle quits; the next start puts its picture up again.
    Leave,
}

pub struct Wallpapers<S> {
    library: Library,
    /// Where the pictures in use are kept. The desktop shows them without Mistle too, so they
    /// can't stay in a package that may go.
    folder: PathBuf,
    shell: S,
    /// The desktops as last seen.
    desks: Vec<Desk>,
    /// What shows since the last change, to tell when the hour brings another picture.
    hour: Option<PathBuf>,
}

impl<S: Shell> Wallpapers<S> {
    pub fn new(library: Library, folder: PathBuf, shell: S) -> Self {
        Self {
            library,
            folder,
            shell,
            desks: Vec::new(),
            hour: None,
        }
    }

    pub fn shell(&self) -> &S {
        &self.shell
    }

    pub fn scenes(&self) -> &[String] {
        self.library.scenes()
    }

    fn ours(&self, look: &Look) -> bool {
        look.plugin == PICTURE && look.dark.is_none() && self.names_ours(look)
    }

    fn names_ours(&self, look: &Look) -> bool {
        let file = look.image.strip_prefix(&url(&self.folder));
        file.is_some_and(|file| file.starts_with('/'))
    }

    /// Takes our picture out of the settings of a desktop where the user has since chosen another
    /// kind of wallpaper, or it would show again as soon as they go back to a picture.
    fn forget(&self, desk: &Desk, before: Option<&str>) {
        let own = before.and_then(|text| serde_json::from_str(text).ok());
        if let Some(own) = own.filter(|own: &Look| self.names_ours(&desk.look) && own.is_there()) {
            let plugin = desk.look.plugin.clone();
            let _ = self.shell.dress(desk.id, &Look { plugin, ..own });
        }
    }

    /// The picture of the hour for `desk`, at hand in the folder.
    fn target(&self, scene: &str, desk: &Desk, now: TimeOfDay) -> Result<Look, String> {
        const MISSING: &str = word("The selected scene is missing from this build.");
        let [_, _, width, height] = desk.at.ok_or(tr(MISSING))?;
        let size = [width, height].map(|side| side.round() as u32);
        let picture = self.library.picture(scene, size, now).ok_or(tr(MISSING))?;
        let name = picture.file_name().ok_or(tr(MISSING))?;
        let file = self.folder.join(name);
        let length = |path: &Path| path.metadata().ok().map(|m| m.len());
        if length(&file) != length(&picture) {
            // Another name first: Plasma may be reading what is there.
            let part = file.with_extension("part");
            std::fs::create_dir_all(&self.folder)
                .and_then(|()| std::fs::copy(&picture, &part))
                .and_then(|_| std::fs::rename(&part, &file))
                .map_err(|e| {
                    tr_with(
                        "Couldn’t copy the wallpaper to your home folder. {0}",
                        &[&e],
                    )
                })?;
        }
        Ok(Look {
            plugin: PICTURE.into(),
            image: url(&file),
            fill: self.shell.fill().into(),
            dark: None,
        })
    }

    /// Goes from the settings `old` to `next`, as far as they are about the wallpaper. `persist`
    /// saves what comes of it, first of all the user's own pictures.
    pub fn change(
        &mut self,
        old: &Settings,
        next: Settings,
        now: TimeOfDay,
        persist: impl FnMut(&Settings) -> Result<(), String>,
    ) -> Result<(), String> {
        if !self.scenes().iter().any(|id| id == next.scene()) && (next.wallpaper || !old.wallpaper)
        {
            return Err(tr("The selected scene is missing from this build.").into());
        }
        self.go(Ask::Change, old, next, now, persist)
    }

    /// Puts the wallpaper on the desktops that should have it and don't yet, and the user's own on
    /// those where that was left undone.
    pub fn settle(
        &mut self,
        settings: &Settings,
        now: TimeOfDay,
        persist: impl FnMut(&Settings) -> Result<(), String>,
    ) -> Result<(), String> {
        if !settings.wallpaper && settings.wallpaper_before.0.is_empty() {
            return Ok(());
        }
        self.go(Ask::Settle, settings, settings.clone(), now, persist)
    }

    /// Puts the user's own pictures back before Mistle quits.
    pub fn leave(
        &mut self,
        settings: &Settings,
        now: TimeOfDay,
        mut persist: impl FnMut(&Settings) -> Result<(), String>,
    ) -> Result<(), String> {
        if settings.wallpaper_before.0.is_empty() {
            return Ok(());
        }
        let mut next = settings.clone();
        next.wallpaper = false;
        self.go(Ask::Leave, settings, next, now, |saved| {
            let mut saved = saved.clone();
            saved.wallpaper = settings.wallpaper;
            persist(&saved)
        })
    }

    fn go(
        &mut self,
        ask: Ask,
        old: &Settings,
        mut next: Settings,
        now: TimeOfDay,
        mut persist: impl FnMut(&Settings) -> Result<(), String>,
    ) -> Result<(), String> {
        if ask == Ask::Change && !old.wallpaper && !next.wallpaper {
            return persist(&next);
        }
        let desks = self.shell.desks()?;
        if ask == Ask::Change && !next.wallpaper && !desks.is_empty() {
            // Plasma deletes a desktop with its activity, and keeps one that no screen shows.
            for kept in next.wallpaper_before.keys() {
                if !desks.iter().any(|desk| key(desk.id) == kept) {
                    while next.wallpaper_before.take(&kept).is_some() {}
                }
            }
        }
        let mut displays = Vec::new();
        let mut ids = Vec::new();
        for desk in &desks {
            let (key, ours) = (key(desk.id), self.ours(&desk.look));
            let before = next.wallpaper_before.get(&key);
            if next.wallpaper {
                // With a picture kept for it but another one shown, the user has chosen that one.
                if desk.at.is_none() || (old.wallpaper && !ours && before.is_some()) {
                    continue;
                }
                // One screen whose picture is gone doesn't keep the others waiting at the start.
                if ask == Ask::Settle && !ours && !desk.look.is_there() {
                    continue;
                }
            } else if !ours {
                self.forget(desk, before);
                if ask != Ask::Leave {
                    while next.wallpaper_before.take(&key).is_some() {}
                }
                continue;
            } else if ask == Ask::Leave && !before.is_some_and(readable) {
                continue;
            }
            displays.push(Display {
                key,
                current: Some(desk.look.text()),
                ours,
                // Every desktop has its own key here.
                mark: None,
                target: match next.wallpaper {
                    true => Some(self.target(next.scene(), desk, now)?.text()),
                    false => None,
                },
            });
            ids.push(desk.id);
        }
        if displays.is_empty() {
            if ask == Ask::Change && next.wallpaper {
                return Err(match desks.iter().any(|desk| desk.at.is_some()) {
                    true => tr(DIFFERENT).into(),
                    false => tr("There is no desktop to show it.").into(),
                });
            }
            self.desks = desks;
            return if next == *old { Ok(()) } else { persist(&next) };
        }
        let scene = next.wallpaper.then(|| next.scene().to_owned());
        let current = |index: usize| {
            let desks = self.shell.desks().ok()?;
            let desk = desks.into_iter().find(|desk| desk.id == ids[index])?;
            let (url, mark) = (desk.look.text(), None);
            Some(Shown { url, mark })
        };
        let set = |index: usize, text: &str, _: Option<&str>| {
            let look = serde_json::from_str(text).map_err(|e| e.to_string())?;
            self.shell.dress(ids[index], &look)
        };
        let done = Plan::prepare(next, old.wallpaper, &displays, readable)
            .and_then(|plan| plan.execute(old, current, persist, set))
            .map_err(|e| {
                e.replace(tr("this Mac"), tr("this computer"))
                    .replace(tr(SETTINGS), tr(self.shell.settings()))
            });
        self.look_again();
        if done.is_ok() {
            self.hour = scene.and_then(|scene| self.hour_of(&scene, now));
        }
        done
    }

    /// Notes what the desktops show now, and throws out the pictures none of them does.
    fn look_again(&mut self) {
        let Ok(desks) = self.shell.desks() else {
            return;
        };
        self.desks = desks;
        for entry in std::fs::read_dir(&self.folder).into_iter().flatten() {
            let Ok(path) = entry.map(|entry| entry.path()) else {
                continue;
            };
            let shown = url(&path);
            if !self.desks.iter().any(|desk| desk.look.image == shown) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// What `scene` shows at `now` on any screen, to tell one part of the day from another.
    fn hour_of(&self, scene: &str, now: TimeOfDay) -> Option<PathBuf> {
        self.library.picture(scene, [16, 9], now)
    }

    /// Whether the time has come for the scene's next picture.
    pub fn is_due(&self, settings: &Settings, now: TimeOfDay) -> bool {
        settings.wallpaper && self.hour_of(settings.scene(), now) != self.hour
    }

    /// Puts the picture of the hour on the desktops that show one of ours.
    pub fn turn(&mut self, settings: &Settings, now: TimeOfDay) -> Result<(), String> {
        if !settings.wallpaper {
            return Ok(());
        }
        for desk in self.shell.desks()? {
            if self.ours(&desk.look) && desk.at.is_some() {
                let target = self.target(settings.scene(), &desk, now)?;
                if target != desk.look {
                    self.shell.dress(desk.id, &target)?;
                }
            }
        }
        self.look_again();
        self.hour = self.hour_of(settings.scene(), now);
        Ok(())
    }

    /// Finds out what the desktops show now.
    pub fn refresh(&mut self) {
        if let Ok(desks) = self.shell.desks() {
            self.desks = desks;
        }
    }

    /// The size of the drawing on the screen whose upper left corner is at `x`, `y`, if one of
    /// `scene` shows there.
    pub fn drawing(&self, scene: &str, [x, y]: [f64; 2]) -> Option<[u32; 2]> {
        let near = |a: f64, b: f64| (a - b).abs() < 1.0;
        let shows = |desk: &&Desk| {
            let there = desk.at.is_some_and(|at| near(at[0], x) && near(at[1], y));
            desk.everywhere || there
        };
        let look = &self.desks.iter().find(shows)?.look;
        let name = look.image.rsplit('/').next().filter(|_| self.ours(look))?;
        self.library.size(scene, name)
    }

    /// Which desktops wait for the user's own picture, by the name of the screen where one shows
    /// them.
    pub fn owed(
        &self,
        settings: &Settings,
        screen: impl Fn([f64; 4]) -> Option<String>,
    ) -> Vec<String> {
        let name = |kept: String| {
            let desk = self.desks.iter().find(|desk| key(desk.id) == kept);
            desk.and_then(|desk| screen(desk.at?)).unwrap_or(kept)
        };
        let mut names: Vec<_> = (settings.wallpaper_before.keys().into_iter())
            .map(name)
            .collect();
        names.dedup();
        names
    }
}

fn readable(text: &str) -> bool {
    serde_json::from_str(text).is_ok_and(|look: Look| look.is_there())
}

/// Asks Plasma for every desktop; the answer is JSON.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn asking() -> String {
    format!(
        r#"const all = [];
for (const d of desktops()) {{
    d.currentConfigGroup = ["Wallpaper", "{PICTURE}", "General"];
    const g = d.screen < 0 ? null : screenGeometry(d.screen);
    all.push({{
        id: d.id,
        plugin: String(d.wallpaperPlugin),
        image: String(d.readConfig("Image", "")),
        fill: String(d.readConfig("FillMode", "{FILL}")),
        at: g && [g.x, g.y, g.width, g.height],
    }});
}}
print(JSON.stringify(all));
"#
    )
}

/// Has Plasma show `look` on desktop `id`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn dressing(id: u32, look: &Look) -> String {
    let text = |text: &str| serde_json::to_string(text).expect("a string serialises");
    // A number that was never chosen is Plasma's own, and an empty one would mean another way.
    let fill = look
        .fill
        .parse::<u8>()
        .map_or(FILL.into(), |n| n.to_string());
    format!(
        r#"const d = desktopById({id});
if (!d) throw new Error("The desktop is gone.");
d.wallpaperPlugin = {plugin};
d.currentConfigGroup = ["Wallpaper", "{PICTURE}", "General"];
d.writeConfig("FillMode", {fill});
d.writeConfig("Image", {image});
"#,
        plugin = text(&look.plugin),
        image = text(&look.image),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Clone, Default)]
    struct Pretend(Rc<RefCell<Vec<Desk>>>);

    impl Shell for Pretend {
        fn desks(&self) -> Result<Vec<Desk>, String> {
            Ok(self.0.borrow().clone())
        }

        fn dress(&self, id: u32, look: &Look) -> Result<(), String> {
            let mut desks = self.0.borrow_mut();
            let desk = desks.iter_mut().find(|desk| desk.id == id).unwrap();
            desk.look = look.clone();
            Ok(())
        }
    }

    struct Room {
        dir: PathBuf,
        shell: Pretend,
        wallpapers: Wallpapers<Pretend>,
        settings: Settings,
    }

    fn look(plugin: &str, image: &str) -> Look {
        Look {
            plugin: plugin.into(),
            image: image.into(),
            fill: "1".into(),
            dark: None,
        }
    }

    fn time(hour: u8) -> TimeOfDay {
        TimeOfDay::from_hm(hour, 0).unwrap()
    }

    impl Room {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("mistle-wall {}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let bundle = dir.join("bundle");
            std::fs::create_dir_all(&bundle).unwrap();
            for scene in ["pine-valley", "aurora-fjord"] {
                for shape in ["3840x2160", "3840x2400"] {
                    let stem = format!("{scene}-{shape}");
                    for n in 0..2 {
                        std::fs::write(bundle.join(format!("{stem}-{n}.jpg")), &stem).unwrap();
                    }
                    let frames = format!(
                        r#"{{"frames":[{{"file":"{stem}-0.jpg","from":"06:30"}},{{"file":"{stem}-1.jpg","from":"22:00"}}]}}"#
                    );
                    std::fs::write(bundle.join(format!("{stem}.json")), frames).unwrap();
                }
            }
            std::fs::write(dir.join("mine.jpg"), "mine").unwrap();
            let mine = look(PICTURE, &url(&dir.join("mine.jpg")));
            let desk = |id, look, at| Desk {
                id,
                look,
                at,
                everywhere: false,
            };
            let shell = Pretend(Rc::new(RefCell::new(vec![
                desk(4, mine, Some([0.0, 0.0, 1920.0, 1080.0])),
                desk(
                    7,
                    look("org.kde.slideshow", ""),
                    Some([1920.0, 0.0, 1280.0, 800.0]),
                ),
                desk(9, look(PICTURE, "Next"), None),
            ])));
            Self {
                wallpapers: Wallpapers::new(Library::load(bundle), dir.join("kept"), shell.clone()),
                shell,
                settings: Settings::default(),
                dir,
            }
        }

        fn change(&mut self, hour: u8, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
            let old = self.settings.clone();
            let mut next = old.clone();
            edit(&mut next);
            let settings = &mut self.settings;
            self.wallpapers.change(&old, next, time(hour), |s| {
                *settings = s.clone();
                Ok(())
            })
        }

        fn settle(&mut self) {
            let settings = &mut self.settings;
            self.wallpapers
                .settle(&settings.clone(), time(12), |s| {
                    *settings = s.clone();
                    Ok(())
                })
                .unwrap();
        }

        fn leave(&mut self) {
            let settings = &mut self.settings;
            self.wallpapers
                .leave(&settings.clone(), time(12), |s| {
                    *settings = s.clone();
                    Ok(())
                })
                .unwrap();
        }

        /// The file every desktop shows, or its plugin.
        fn shown(&self) -> Vec<String> {
            let name = |desk: &Desk| match desk.look.plugin.as_str() {
                PICTURE => desk.look.image.rsplit('/').next().unwrap().to_owned(),
                other => other.to_owned(),
            };
            self.shell.0.borrow().iter().map(name).collect()
        }

        fn kept(&self) -> Vec<String> {
            let folder = std::fs::read_dir(self.dir.join("kept")).unwrap();
            let mut names: Vec<_> = folder
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn choose(&self, id: u32, look: Look) {
            self.shell.dress(id, &look).unwrap();
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const DAY: [&str; 3] = [
        "aurora-fjord-3840x2160-0.jpg",
        "aurora-fjord-3840x2400-0.jpg",
        "Next",
    ];
    const OWN: [&str; 3] = ["mine.jpg", "org.kde.slideshow", "Next"];

    #[test]
    fn it_comes_on_every_screen_and_leaves_the_users_own_as_it_was() {
        let mut room = Room::new("toggle");
        let own = room.shell.0.borrow().clone();
        room.change(12, |s| s.wallpaper = true).unwrap();
        assert_eq!(room.shown(), DAY);
        assert_eq!(room.kept(), DAY[..2]);
        assert_eq!(
            room.settings.wallpaper_before.keys(),
            ["desktop-4", "desktop-7"]
        );
        let screen = |at: [f64; 4]| (at[0] == 0.0).then(|| "DP-1".to_owned());
        assert_eq!(
            room.wallpapers.owed(&room.settings, screen),
            ["DP-1", "desktop-7"]
        );
        room.change(12, |s| s.wallpaper = false).unwrap();
        assert_eq!(*room.shell.0.borrow(), own);
        assert!(room.settings.wallpaper_before.0.is_empty() && room.kept().is_empty());
    }

    #[test]
    fn the_hour_and_the_scene_change_only_the_picture() {
        let mut room = Room::new("hour");
        room.change(12, |s| s.wallpaper = true).unwrap();
        let before = room.settings.wallpaper_before.clone();
        assert!(!room.wallpapers.is_due(&room.settings, time(21)));
        assert!(room.wallpapers.is_due(&room.settings, time(23)));
        room.wallpapers.turn(&room.settings, time(23)).unwrap();
        assert!(!room.wallpapers.is_due(&room.settings, time(23)));
        let night = DAY.map(|name| name.replace("-0.", "-1."));
        assert_eq!(room.shown(), night);
        assert_eq!(room.kept(), night[..2], "the day's pictures went");
        let size = |room: &Room, scene| room.wallpapers.drawing(scene, [1920.0, 0.0]);
        assert_eq!(size(&room, "aurora-fjord"), Some([3840, 2400]));
        assert_eq!(size(&room, "pine-valley"), None);
        assert_eq!(room.wallpapers.drawing("aurora-fjord", [7.0, 0.0]), None);
        room.change(23, |s| s.wallpaper_scene = Some("pine-valley".into()))
            .unwrap();
        assert_eq!(room.shown()[0], "pine-valley-3840x2160-1.jpg");
        assert_eq!(room.settings.wallpaper_before, before);
    }

    #[test]
    fn a_picture_chosen_by_hand_stays_until_the_wallpaper_is_turned_on_again() {
        let mut room = Room::new("hand");
        room.change(12, |s| s.wallpaper = true).unwrap();
        room.choose(4, look(PICTURE, "Honeywave"));
        room.wallpapers.turn(&room.settings, time(23)).unwrap();
        room.change(12, |s| s.wallpaper_scene = Some("pine-valley".into()))
            .unwrap();
        assert_eq!(
            room.shown()[..2],
            ["Honeywave", "pine-valley-3840x2400-0.jpg"]
        );
        room.choose(7, look("org.kde.color", ""));
        let refused = room.change(12, |s| s.wallpaper_scene = Some("aurora-fjord".into()));
        assert_eq!(refused, Err(DIFFERENT.into()));
        assert_eq!(room.settings.scene(), "pine-valley");
        room.change(12, |s| s.wallpaper = false).unwrap();
        assert_eq!(room.shown(), ["Honeywave", "org.kde.color", "Next"]);
        assert!(room.settings.wallpaper_before.0.is_empty());

        // The kind of wallpaper was changed, and our picture stayed behind in its settings.
        let mut room = Room::new("kind");
        room.change(12, |s| s.wallpaper = true).unwrap();
        room.shell.0.borrow_mut()[0].look.plugin = "org.kde.color".into();
        room.change(12, |s| s.wallpaper = false).unwrap();
        let desks = room.shell.0.borrow();
        assert_eq!(desks[0].look.plugin, "org.kde.color");
        assert!(desks[0].look.image.ends_with("mine.jpg"));
    }

    #[test]
    fn quitting_brings_the_users_own_back_and_a_start_the_wallpaper() {
        let mut room = Room::new("quit");
        room.change(12, |s| s.wallpaper = true).unwrap();
        room.leave();
        assert_eq!(room.shown(), OWN);
        assert!(room.settings.wallpaper);
        room.settle();
        assert_eq!(room.shown(), DAY);

        // A choice made by hand stays through both.
        room.choose(4, look(PICTURE, "Honeywave"));
        room.leave();
        assert_eq!(room.shown(), ["Honeywave", "org.kde.slideshow", "Next"]);
        room.settle();
        assert_eq!(room.shown(), ["Honeywave", DAY[1], "Next"]);
    }

    #[test]
    fn a_screen_that_comes_later_gets_it_and_one_that_is_away_is_put_right() {
        let mut room = Room::new("later");
        room.change(12, |s| s.wallpaper = true).unwrap();
        room.shell.0.borrow_mut()[2].at = Some([0.0, 0.0, 1920.0, 1200.0]);
        room.settle();
        assert_eq!(room.shown()[2], DAY[1]);
        for desk in room.shell.0.borrow_mut().iter_mut() {
            desk.at = None;
        }
        room.change(12, |s| s.wallpaper = false).unwrap();
        assert_eq!(room.shown(), OWN);
    }

    #[test]
    fn a_desktop_that_was_deleted_is_not_waited_for() {
        let mut room = Room::new("deleted");
        room.change(12, |s| s.wallpaper = true).unwrap();
        room.shell.0.borrow_mut().remove(1);
        room.settle();
        assert!(room.settings.wallpaper_before.get("desktop-7").is_some());
        room.change(12, |s| s.wallpaper = false).unwrap();
        assert_eq!(room.shown(), [OWN[0], OWN[2]]);
        assert!(room.settings.wallpaper_before.0.is_empty());
    }

    #[test]
    fn it_refuses_what_it_could_not_put_back() {
        let mut room = Room::new("refuse");
        std::fs::remove_file(room.dir.join("mine.jpg")).unwrap();
        let refused = room.change(12, |s| s.wallpaper = true).unwrap_err();
        assert!(refused.contains("on this computer"), "{refused}");
        assert_eq!(room.shown(), OWN);
        assert!(room.settings.wallpaper_before.0.is_empty());

        room.choose(4, look(PICTURE, "Next"));
        room.change(12, |s| s.wallpaper = true).unwrap();
        let mut gone = room.settings.wallpaper_before.clone();
        gone.take("desktop-4");
        gone.push("desktop-4", &look(PICTURE, "file:///gone.png").text());
        room.settings.wallpaper_before = gone;
        room.change(12, |s| s.wallpaper = false).unwrap_err();
        assert_eq!(room.shown(), DAY);
        room.leave();
        assert_eq!(room.shown(), [DAY[0], "org.kde.slideshow", "Next"]);
    }

    #[test]
    fn a_start_leaves_alone_only_the_screen_whose_picture_is_gone() {
        let mut room = Room::new("gone");
        room.change(12, |s| s.wallpaper = true).unwrap();
        room.leave();
        std::fs::remove_file(room.dir.join("mine.jpg")).unwrap();
        room.settle();
        assert_eq!(room.shown(), [OWN[0], DAY[1], "Next"]);
        assert_eq!(room.settings.wallpaper_before.keys(), ["desktop-7"]);
    }

    #[test]
    fn a_folder_that_does_not_answer_has_not_lost_its_picture() {
        static BACK: AtomicBool = AtomicBool::new(false);
        fn nap() {
            std::thread::sleep(Duration::from_millis(5));
        }
        fn hangs(_: &Path) -> bool {
            while !BACK.load(Ordering::Relaxed) {
                nap();
            }
            false
        }
        let ask = |patience| answers("/net/mine.jpg".into(), patience, hangs);
        assert!(ask(Duration::from_millis(1)));
        let again = std::time::Instant::now();
        assert!(ask(Duration::from_secs(60)), "nobody waits twice");
        assert!(again.elapsed() < Duration::from_secs(30));
        BACK.store(true, Ordering::Relaxed);
        let answered = (0..6000).any(|_| {
            nap();
            !ask(Duration::from_secs(60))
        });
        assert!(answered, "it answers again");
    }

    #[test]
    fn a_scene_chosen_while_it_is_off_is_only_kept() {
        let mut room = Room::new("off");
        room.change(12, |s| s.wallpaper_scene = Some("pine-valley".into()))
            .unwrap();
        assert_eq!(room.settings.scene(), "pine-valley");
        assert_eq!(room.shown(), OWN);
        let missing = room.change(12, |s| s.wallpaper_scene = Some("lantern-bridge".into()));
        assert!(missing.is_err());
    }

    #[test]
    fn paths_and_names_go_to_plasma_and_back() {
        let path = Path::new("/home/çağrı/a b#1%.jpg");
        assert_eq!(decoded(&url(path)), format!("file://{}", path.display()));
        assert!(url(path).is_ascii());
        for (image, there) in [
            ("", true),
            ("Next", true),
            ("image://anything", true),
            ("/", true),
            ("file:///#day-night", true),
            ("file:///no/such.png", false),
            ("/no/such.png", false),
        ] {
            assert_eq!(look(PICTURE, image).is_there(), there, "{image}");
        }
        assert!(look("org.kde.slideshow", "/no/such.png").is_there());

        let script = dressing(7, &look(PICTURE, "it's \"here\""));
        assert!(
            script.contains(r#"writeConfig("Image", "it's \"here\"")"#),
            "{script}"
        );
        assert!(script.contains(r#"writeConfig("FillMode", 1)"#));
        let mut unset = look(PICTURE, "");
        unset.fill = String::new();
        assert!(dressing(7, &unset).contains(r#"writeConfig("FillMode", 2)"#));
        assert!(asking().contains(PICTURE));
        let answer = r#"[{"id":3,"plugin":"org.kde.image","image":"","fill":"","at":null}]"#;
        let desks: Vec<Desk> = serde_json::from_str(answer).unwrap();
        assert_eq!((desks[0].id, desks[0].at), (3, None));
    }
}
