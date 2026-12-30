//! `StatusNotifierItem` for the icon and `com.canonical.dbusmenu` for the menu: what Plasma's tray
//! speaks, and other desktops' with it. GNOME has no tray, and our extension shows both there.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use serde_json::json;
use zbus::export::ordered_stream::OrderedStreamExt;
use zbus::message::Type;
use zbus::object_server::{InterfaceRef, SignalEmitter};
use zbus::{
    Connection, MatchRule, MessageStream, ObjectPath, OwnedVariant, Variant, connection, fdo,
    interface,
};

use super::{Choice, Entry, Mark, Shown};
use crate::gnome;

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/MenuBar";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// What the desktop looks up in the icon folder. The style lets Plasma draw it in its text colour.
const ICONS: [(&str, &str, &str); 3] = [
    (
        "mistle-tray",
        include_str!("../../../../assets/art/brand/menubar/glyph.svg"),
        "1",
    ),
    (
        "mistle-tray-paused",
        include_str!("../../../../assets/art/brand/menubar/glyph-paused.svg"),
        "0.45",
    ),
    // By this name GNOME knows that it is to colour it.
    (
        "mistle-symbolic",
        include_str!("../../../../assets/art/brand/menubar/glyph.svg"),
        "1",
    ),
];

type Bits = HashMap<&'static str, OwnedVariant>;
/// A menu entry the way it is sent, with what is under it.
type Layout = (i32, Bits, Vec<OwnedVariant>);

struct Node {
    id: i32,
    bits: Bits,
    under: Vec<Node>,
}

impl Node {
    /// The node numbered `id`, here or below.
    fn find(self, id: i32) -> Option<Self> {
        if self.id == id {
            return Some(self);
        }
        self.under.into_iter().find_map(|node| node.find(id))
    }

    /// This one and all below it.
    fn flat(self) -> Vec<(i32, Bits)> {
        let under = self.under.into_iter().flat_map(Self::flat);
        std::iter::once((self.id, self.bits)).chain(under).collect()
    }

    fn layout(self) -> Layout {
        let under = self.under.into_iter().map(|n| owned(n.layout()));
        (self.id, self.bits, under.collect())
    }
}

fn owned(value: impl Into<Variant<'static>>) -> OwnedVariant {
    let value: Variant<'static> = value.into();
    value.try_into().expect("no file descriptor")
}

struct State {
    shown: Shown,
    /// The desktop's leave to open a window, from the last click.
    token: Option<String>,
    revision: u32,
    /// Every entry the menu has had; its place here plus one is its number. Plasma takes a number
    /// it knows for the same kind of entry as before, and a late click must still mean what it said.
    keys: Vec<Key>,
}

/// What stays the same about an entry when the menu changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Choice(Choice),
    Submenu(&'static str),
    /// Counted from the top; only the menu itself has these, not the submenus.
    Text(usize),
    Separator(usize),
}

#[derive(Default)]
struct Count {
    texts: usize,
    separators: usize,
}

impl Count {
    fn key(&mut self, entry: &Entry) -> Key {
        let next = |count: &mut usize| {
            *count += 1;
            *count
        };
        match entry {
            Entry::Separator => Key::Separator(next(&mut self.separators)),
            Entry::Item { action, .. } => {
                action.map_or_else(|| Key::Text(next(&mut self.texts)), Key::Choice)
            }
            Entry::Submenu { name, .. } => Key::Submenu(name),
        }
    }
}

type Shared = Arc<Mutex<State>>;

pub struct Tray {
    state: Shared,
    connection: Connection,
    /// Where the menu goes in GNOME, and its icon.
    gnome: Option<(gnome::Shell, String)>,
    /// The number and title of the last notification: the next one takes its place.
    note: Arc<Mutex<(u32, String)>>,
}

impl Tray {
    /// Offers the icon to the desktop, now and whenever its tray starts anew. Choices go to `on`,
    /// on the bus thread; those made in `gnome` come through `chosen`.
    pub fn start(
        shown: Shown,
        gnome: Option<gnome::Shell>,
        on: impl Fn(Choice) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let icons = write_icons().map_err(|e| format!("write the tray icon: {e}"))?;
        let state = Arc::new(Mutex::new(State {
            shown,
            token: None,
            revision: 1,
            keys: Vec::new(),
        }));
        let trays = gnome.is_none();
        let icon = icons.join("mistle-symbolic.svg");
        let gnome = gnome.map(|gnome| (gnome, icon.to_string_lossy().into_owned()));
        let item = Item {
            state: state.clone(),
            icons: icons.to_string_lossy().into_owned(),
        };
        let menu = Menu {
            state: state.clone(),
            chosen: Box::new(on),
        };
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("tray".into())
            .spawn(move || {
                let served = zbus::block_on(async move {
                    let mut builder = connection::Builder::session();
                    // Ubuntu's own extension finds these on the bus and would show them beside ours.
                    if trays {
                        builder = builder.serve_at(ITEM, item).serve_at(MENU, menu);
                    }
                    let connection = builder.build().await?;
                    let _ = ready.send(connection.clone());
                    if trays {
                        register(&connection).await?;
                    }
                    zbus::Result::Ok(())
                });
                if let Err(e) = served {
                    eprintln!("no tray icon: {e}");
                }
            })
            .map_err(|e| e.to_string())?;
        let connection = started
            .recv()
            .map_err(|_| "the session bus can't be reached".to_owned())?;
        let tray = Self {
            state,
            connection,
            gnome,
            note: Arc::default(),
        };
        tray.show_in_gnome();
        Ok(tray)
    }

    fn show_in_gnome(&self) {
        if let Some((gnome, icon)) = &self.gnome {
            let mut state = self.state.lock().expect("no panic while held");
            let entries = state.shown.menu.clone();
            let sleeping = state.shown.sleeping;
            let entries = state.sheet(&entries);
            gnome.say(
                "menu",
                &json!({ "icon": icon, "sleeping": sleeping, "entries": entries }),
            );
        }
    }

    /// What the entry with this number of GNOME's menu does.
    pub fn chosen(&self, id: i32, token: String) -> Option<Choice> {
        let mut state = self.state.lock().expect("no panic while held");
        state.token = Some(token).filter(|token| !token.is_empty());
        state.choice(id)
    }

    /// Shows `text` as a notification, with its first sentence as the title.
    pub fn tell(&self, text: &str) {
        self.note(super::told(text));
    }

    /// Shows that what `title` names didn't happen, and `why`.
    pub fn refuse(&self, title: &str, why: &str) {
        self.note((title.to_owned(), super::plain(why)));
    }

    fn note(&self, (title, more): (String, String)) {
        let (connection, last) = (self.connection.clone(), self.note.clone());
        // The service that shows it may have to start first.
        thread::spawn(move || {
            let mut last = last.lock().expect("no panic while held");
            match zbus::block_on(notify(&connection, last.0, &title, &more, None)) {
                Ok(number) => *last = (number, title),
                Err(e) => eprintln!("{title}. {more} (no notification: {e})"),
            }
        });
    }

    /// Takes the last notification away if it has this title, which no longer holds.
    pub fn take_back(&self, title: &'static str) {
        let (connection, last) = (self.connection.clone(), self.note.clone());
        thread::spawn(move || {
            let last = last.lock().expect("no panic while held");
            if last.1 == title {
                let ((name, path), number) = (NOTES, (last.0,));
                let gone = connection.call_method(
                    Some(name),
                    path,
                    Some(name),
                    "CloseNotification",
                    &number,
                );
                // It may have gone by itself.
                let _ = zbus::block_on(gone);
            }
        });
    }

    /// The leave to open a window that came with the last click.
    pub fn token(&self) -> Option<String> {
        let mut state = self.state.lock().expect("no panic while held");
        state.token.take()
    }

    pub fn show(&self, shown: Shown) {
        let (icon, tip, menu) = {
            let mut state = self.state.lock().expect("no panic while held");
            if state.shown == shown {
                return;
            }
            let icon = state.shown.sleeping != shown.sleeping;
            let tip = state.shown.tip != shown.tip;
            (icon, tip, state.change(shown))
        };
        if self.gnome.is_some() {
            return self.show_in_gnome();
        }
        let told = zbus::block_on(async {
            let server = self.connection.object_server();
            let item: InterfaceRef<Item> = server.interface(ITEM).await?;
            if icon {
                Item::new_icon(item.signal_emitter()).await?;
            }
            if tip {
                Item::new_tool_tip(item.signal_emitter()).await?;
            }
            let to: InterfaceRef<Menu> = server.interface(MENU).await?;
            let to = to.signal_emitter();
            if !menu.changed.is_empty() {
                Menu::items_properties_updated(to, menu.changed, Vec::new()).await?;
            }
            if let Some(revision) = menu.rebuilt {
                Menu::layout_updated(to, revision, 0).await?;
            }
            zbus::Result::Ok(())
        });
        if let Err(e) = told {
            eprintln!("update the tray menu: {e}");
        }
    }
}

/// Shows why the agent ends before it has shown anything.
pub fn last_word(why: &str) {
    let (title, more) = super::told(why);
    // GNOME takes a notification away together with the program that sent it.
    let wait = Duration::from_secs(if gnome::here() { 60 } else { 0 });
    let shown = ask_for(&title, &more, None, wait);
    if let Err(e) = shown {
        eprintln!("{why} (no notification: {e})");
    }
}

/// Shows a notification with a `button`, and waits until it is pressed, or the notification gone.
pub fn ask(title: &str, more: &str, button: &str) -> bool {
    let answer = ask_for(title, more, Some(button), Duration::from_secs(15 * 60));
    answer.unwrap_or_else(|e| {
        eprintln!("{title}. {more} (no notification: {e})");
        false
    })
}

const NOTES: (&str, &str) = (
    "org.freedesktop.Notifications",
    "/org/freedesktop/Notifications",
);

/// Waits at most this long for the user to do something about the notification; whether that was
/// to press its button.
fn ask_for(title: &str, more: &str, button: Option<&str>, wait: Duration) -> zbus::Result<bool> {
    let (done, end) = mpsc::channel();
    let [title, more] = [title, more].map(str::to_owned);
    let button = button.map(str::to_owned);
    thread::spawn(move || {
        let answer = zbus::block_on(async {
            let bus = Connection::session().await?;
            let (name, path) = NOTES;
            let rule = MatchRule::builder()
                .msg_type(Type::Signal)
                .path(path)
                .interface(name)
                .build()?;
            fdo::DBusProxy::new(&bus)
                .await?
                .add_match_rule(rule)
                .await?;
            let mut news = MessageStream::from(&bus);
            let id = notify(&bus, 0, &title, &more, button.as_deref()).await?;
            if wait.is_zero() {
                return Ok(false);
            }
            while let Some(message) = news.next().await {
                let message = message?;
                let header = message.header();
                let pressed = match header.member().map(|m| m.as_str()) {
                    Some("ActionInvoked") => true,
                    Some("NotificationClosed") => false,
                    _ => continue,
                };
                // Both start with its number.
                let body = message.body();
                let about: Result<u32, _> = match pressed {
                    true => body.deserialize::<(u32, String)>().map(|(id, _)| id),
                    false => body.deserialize::<(u32, u32)>().map(|(id, _)| id),
                };
                if about.is_ok_and(|about| about == id) {
                    return Ok(pressed);
                }
            }
            Ok(false)
        });
        let _ = done.send(answer);
    });
    let until = Instant::now() + wait.max(Duration::from_secs(5));
    while Instant::now() < until && !crate::child::is_told_to_end() {
        match end.recv_timeout(Duration::from_millis(200)) {
            Ok(answer) => return answer,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(false)
}

/// Gives back the number of the notification, which takes the place of the one called `last`.
async fn notify(
    connection: &Connection,
    last: u32,
    title: &str,
    more: &str,
    button: Option<&str>,
) -> zbus::Result<u32> {
    const ID: &str = "app.getmistle.mistle";
    let (name, path) = NOTES;
    // An AppImage isn't in the desktop's icon theme.
    let own = env::current_exe().ok().and_then(|program| {
        let share = program.parent()?.parent()?.join("share/icons");
        let icon = share.join(format!("hicolor/256x256/apps/{ID}.png"));
        icon.is_file().then(|| icon.to_string_lossy().into_owned())
    });
    let icon = own.as_deref().unwrap_or(ID);
    let mut hints = HashMap::from([("desktop-entry", Variant::from(ID))]);
    // One that asks for something stays until it has an answer.
    hints.extend(button.map(|_| ("urgency", Variant::from(2u8))));
    let actions: Vec<_> = button.into_iter().flat_map(|b| ["button", b]).collect();
    let note = ("Mistle", last, icon, title, more, actions, hints, -1i32);
    let told = connection.call_method(Some(name), path, Some(name), "Notify", &note);
    told.await?.body().deserialize()
}

/// Tells the tray about the icon each time one appears, which may be long after the agent starts.
async fn register(connection: &Connection) -> zbus::Result<()> {
    let daemon = fdo::DBusProxy::new(connection).await?;
    let watcher = [(0, WATCHER)];
    let mut owners = daemon
        .receive_name_owner_changed_with_args(&watcher)
        .await?;
    loop {
        // Fails while there is no tray.
        let _ = connection
            .call_method(
                Some(WATCHER),
                "/StatusNotifierWatcher",
                Some(WATCHER),
                "RegisterStatusNotifierItem",
                &(ITEM,),
            )
            .await;
        loop {
            let Some(change) = owners.next().await else {
                return Ok(());
            };
            if change.args()?.new_owner().is_some() {
                break;
            }
        }
    }
}

/// A folder of our own that the desktop looks for the icon in.
fn write_icons() -> io::Result<PathBuf> {
    let dir = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(env::temp_dir)
        .join("mistle-icons");
    fs::create_dir_all(&dir)?;
    for (name, svg, opacity) in ICONS {
        let style = format!(
            "<style type=\"text/css\" id=\"current-color-scheme\">\
             .ColorScheme-Text {{ color: #232629; }}</style>\
             <path class=\"ColorScheme-Text\" opacity=\"{opacity}\""
        );
        fs::write(
            dir.join(format!("{name}.svg")),
            svg.replacen("<path", &style, 1),
        )?;
    }
    Ok(dir)
}

struct Item {
    state: Shared,
    icons: String,
}

type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "mistle"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Mistle"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> &str {
        &self.icons
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        let state = self.state.lock().expect("no panic while held");
        ICONS[usize::from(state.shown.sleeping)].0
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        let state = self.state.lock().expect("no panic while held");
        (
            String::new(),
            Vec::new(),
            state.shown.tip.clone(),
            String::new(),
        )
    }

    /// Everything is in the menu, so any click opens it.
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU)
    }

    fn provide_xdg_activation_token(&self, token: String) {
        let mut state = self.state.lock().expect("no panic while held");
        state.token = Some(token);
    }

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

struct Menu {
    state: Shared,
    chosen: Box<dyn Fn(Choice) + Send + Sync>,
}

/// What to tell about a menu that is different now.
struct News {
    /// Entries that say something else. Plasma looks again at the entries of a submenu it has
    /// already opened only for this.
    changed: Vec<(i32, Bits)>,
    /// The new revision, when entries came or went.
    rebuilt: Option<u32>,
}

impl State {
    fn change(&mut self, shown: Shown) -> News {
        let before = self.root().flat();
        self.shown = shown;
        let after = self.root().flat();
        let ids = |nodes: &[(i32, Bits)]| nodes.iter().map(|&(id, _)| id).collect::<Vec<_>>();
        let rebuilt = (ids(&before) != ids(&after)).then(|| {
            self.revision += 1;
            self.revision
        });
        let was = |(id, bits): &(i32, Bits)| before.iter().any(|(i, b)| i == id && b != bits);
        News {
            changed: after.into_iter().filter(was).collect(),
            rebuilt,
        }
    }

    fn number(&mut self, key: Key) -> i32 {
        let known = self.keys.iter().position(|&k| k == key);
        let i = known.unwrap_or_else(|| {
            self.keys.push(key);
            self.keys.len() - 1
        });
        i as i32 + 1
    }

    fn nodes(&mut self, entries: &[Entry]) -> Vec<Node> {
        let mut count = Count::default();
        let node = |entry: &Entry| {
            let mut bits = Bits::new();
            let mut set = |key, value: Variant<'static>| {
                bits.insert(key, owned(value));
            };
            let mut under = Vec::new();
            match entry {
                Entry::Separator => set("type", "separator".into()),
                Entry::Item {
                    text,
                    mark,
                    enabled,
                    ..
                } => {
                    set("label", label(text).into());
                    set("enabled", (*enabled).into());
                    let toggle = match mark {
                        Mark::None => None,
                        Mark::Check(on) => Some(("checkmark", on)),
                        Mark::Radio(on) => Some(("radio", on)),
                    };
                    if let Some((kind, &on)) = toggle {
                        set("toggle-type", kind.into());
                        set("toggle-state", i32::from(on).into());
                    }
                }
                Entry::Submenu { text, entries, .. } => {
                    set("label", label(text).into());
                    set("children-display", "submenu".into());
                    under = self.nodes(entries);
                }
            }
            Node {
                id: self.number(count.key(entry)),
                bits,
                under,
            }
        };
        entries.iter().map(node).collect()
    }

    /// The same for our extension in GNOME.
    fn sheet(&mut self, entries: &[Entry]) -> Vec<serde_json::Value> {
        let mut count = Count::default();
        let line = |entry: &Entry| {
            let id = self.number(count.key(entry));
            match entry {
                Entry::Separator => json!({ "id": id }),
                Entry::Item {
                    text,
                    mark,
                    enabled,
                    ..
                } => {
                    let (mark, on) = match mark {
                        Mark::None => (None, false),
                        Mark::Check(on) => (Some("check"), *on),
                        Mark::Radio(on) => (Some("radio"), *on),
                    };
                    json!({ "id": id, "text": text, "enabled": enabled, "mark": mark, "on": on })
                }
                Entry::Submenu { text, entries, .. } => {
                    json!({ "id": id, "text": text, "under": self.sheet(entries) })
                }
            }
        };
        entries.iter().map(line).collect()
    }

    fn choice(&self, id: i32) -> Option<Choice> {
        let place = usize::try_from(id - 1).ok()?;
        match self.keys.get(place)? {
            Key::Choice(choice) => Some(*choice),
            _ => None,
        }
    }

    fn root(&mut self) -> Node {
        let menu = self.shown.menu.clone();
        Node {
            id: 0,
            bits: Bits::from([("children-display", owned("submenu"))]),
            under: self.nodes(&menu),
        }
    }
}

/// An underscore would mark the next letter as the item's key.
fn label(text: &str) -> String {
    text.replace('_', "__")
}

#[interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    /// Always the whole depth: there are two levels.
    fn get_layout(
        &self,
        parent: i32,
        _depth: i32,
        _names: Vec<String>,
    ) -> fdo::Result<(u32, Layout)> {
        let mut state = self.state.lock().expect("no panic while held");
        let node = state
            .root()
            .find(parent)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no menu entry {parent}")))?;
        Ok((state.revision, node.layout()))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Bits)> {
        let mut state = self.state.lock().expect("no panic while held");
        ids.into_iter()
            .filter_map(|id| state.root().find(id))
            .map(|node| (node.id, node.bits))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        let mut state = self.state.lock().expect("no panic while held");
        state
            .root()
            .find(id)
            .and_then(|mut node| node.bits.remove(name))
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no {name} on menu entry {id}")))
    }

    fn event(&self, id: i32, kind: &str, _data: OwnedVariant, _time: u32) {
        if kind != "clicked" {
            return;
        }
        let choice = {
            let state = self.state.lock().expect("no panic while held");
            state.choice(id)
        };
        if let Some(choice) = choice {
            (self.chosen)(choice);
        }
    }

    /// Returns the entries it doesn't know.
    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, kind, data, time) in events {
            self.event(id, &kind, data, time);
        }
        Vec::new()
    }

    /// The menu is always up to date.
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    async fn items_properties_updated(
        emitter: &SignalEmitter<'_>,
        updated: Vec<(i32, Bits)>,
        removed: Vec<(i32, Vec<String>)>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::panel::Action;
    use zbus::zvariant::Type;

    fn item(text: &str, action: Option<Choice>) -> Entry {
        Entry::Item {
            text: text.into(),
            mark: Mark::None,
            enabled: action.is_some(),
            action,
        }
    }

    #[test]
    fn a_number_never_changes_its_meaning() {
        let shown = |menu| Shown {
            menu,
            tip: String::new(),
            sleeping: false,
        };
        let wind = |text: &str| Entry::Submenu {
            name: "Wind",
            text: text.into(),
            entries: vec![item("Calm", Some(Choice::Panel(Action::Wind(0))))],
        };
        let mut state = State {
            shown: shown(vec![
                item("Snowing", None),
                Entry::Separator,
                item("Pause", Some(Choice::Panel(Action::Pause))),
                wind("Wind — Calm"),
            ]),
            token: None,
            revision: 1,
            keys: Vec::new(),
        };
        let numbers = |state: &mut State| state.root().under.iter().map(|n| n.id).collect();
        let before: Vec<i32> = numbers(&mut state);
        state.shown = shown(vec![
            item("Paused for a break", None),
            item("Effects resume at 14:05", None),
            Entry::Separator,
            item("Resume", Some(Choice::Panel(Action::Resume))),
            wind("Wind"),
        ]);
        let after: Vec<i32> = numbers(&mut state);
        assert_eq!(
            [after[0], after[2], after[4]],
            [before[0], before[1], before[3]]
        );
        assert!([after[1], after[3]].iter().all(|n| !before.contains(n)));
        assert!(
            state.root().find(before[2]).is_none(),
            "nothing to pause now"
        );
        let wind = state.root().find(before[3]).unwrap();
        assert_eq!(wind.bits["label"], owned("Wind"));
        assert_eq!(wind.under.len(), 1);
    }

    #[test]
    fn a_choice_in_a_submenu_is_told_entry_by_entry() {
        let shown = |chosen: usize| Shown {
            menu: vec![Entry::Submenu {
                name: "Wind",
                text: format!("Wind — {chosen}"),
                entries: (0..3)
                    .map(|i| Entry::Item {
                        text: i.to_string(),
                        mark: Mark::Radio(i == chosen),
                        action: Some(Choice::Panel(Action::Wind(i))),
                        enabled: true,
                    })
                    .collect(),
            }],
            tip: String::new(),
            sleeping: false,
        };
        let mut state = State {
            shown: shown(0),
            token: None,
            revision: 1,
            keys: Vec::new(),
        };
        let news = state.change(shown(2));
        assert_eq!(news.rebuilt, None, "the same entries");
        let said = |key| {
            let of = |(_, bits): &(i32, Bits)| bits.get(key).cloned();
            news.changed.iter().filter_map(of).collect::<Vec<_>>()
        };
        assert_eq!(said("label"), [owned("Wind — 2"), owned("0"), owned("2")]);
        assert_eq!(said("toggle-state"), [owned(0), owned(1)]);
        let mut more = shown(2);
        more.menu.push(Entry::Separator);
        let news = state.change(more);
        assert_eq!((news.rebuilt, news.changed.len()), (Some(2), 0));
    }

    #[test]
    fn gnomes_menu_has_the_same_entries_under_the_same_numbers() {
        let choice = Choice::Panel(Action::Wind(1));
        let menu = vec![
            item("Snowing", None),
            Entry::Separator,
            Entry::Submenu {
                name: "Wind",
                text: "Wind".into(),
                entries: vec![Entry::Item {
                    text: "Breeze".into(),
                    mark: Mark::Radio(true),
                    action: Some(choice),
                    enabled: true,
                }],
            },
        ];
        let mut state = State {
            shown: Shown {
                menu: menu.clone(),
                tip: String::new(),
                sleeping: false,
            },
            token: None,
            revision: 1,
            keys: Vec::new(),
        };
        let sheet = state.sheet(&menu);
        let numbers = state.root().flat().into_iter().map(|(id, _)| id);
        let under = &sheet[2]["under"][0];
        assert_eq!(
            numbers.collect::<Vec<_>>()[1..],
            [&sheet[0], &sheet[1], &sheet[2], under].map(|e| e["id"].as_i64().unwrap() as i32)
        );
        assert_eq!(sheet[1].get("text"), None);
        assert_eq!(
            (&under["mark"], &under["on"]),
            (&json!("radio"), &json!(true))
        );
        let id = under["id"].as_i64().unwrap() as i32;
        assert_eq!(
            [state.choice(id), state.choice(0), state.choice(99)],
            [Some(choice), None, None]
        );
    }

    #[test]
    fn the_layout_has_the_type_that_menus_expect() {
        assert_eq!(<(u32, Layout)>::SIGNATURE.to_string(), "(u(ia{sv}av))");
    }
}
