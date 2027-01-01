//! Puts the extension in its place and speaks to it on the session bus.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use effects_core::{profile, tr, tr_with, word};
use serde::Serialize;
use zbus::{Connection, OwnedVariant, Variant, connection};

use super::{ID, Standing, VERSION, files, listed, major, put, standing};
use crate::kwin::{INTERFACE, PATH};
use crate::login;

const NAME: &str = "org.gnome.Shell";
/// Its settings, whose name is written small.
const SETTINGS: &str = "org.gnome.shell";
const EXTENSIONS: (&str, &str) = ("/org/gnome/Shell", "org.gnome.Shell.Extensions");
const OURS: (&str, &str) = ("/app/getmistle/mistle/Gnome", "app.getmistle.mistle.Gnome");
/// GNOME reads its extensions while the first programs of a session start.
const PATIENCE: Duration = Duration::from_secs(8);
/// Once GNOME knows the extension, this is how long it may take to load it from a slow disk.
const LOADING: Duration = Duration::from_secs(30);
/// What the extension is to start, once: when it comes, and when Mistle asks.
const TO_START: &str = "to-start";

/// Whether the desktop is GNOME.
pub fn here() -> bool {
    static HERE: OnceLock<bool> = OnceLock::new();
    *HERE.get_or_init(|| {
        let there = async || {
            let bus = connect().await?;
            let daemon = Some("org.freedesktop.DBus");
            let path = "/org/freedesktop/DBus";
            let answer = bus.call_method(daemon, path, daemon, "NameHasOwner", &(NAME,));
            answer.await?.body().deserialize::<bool>()
        };
        zbus::block_on(there()).unwrap_or(false)
    })
}

async fn connect() -> zbus::Result<Connection> {
    let builder = connection::Builder::session().method_timeout(Duration::from_secs(3));
    builder.build().await
}

/// Why this Mistle can't go on.
pub enum Door {
    /// Only what the extension starts can have layers in this GNOME.
    Through(Connection),
    /// The user has to log in again, for GNOME to take the extension in.
    Later,
    /// Not at all, and why.
    Shut(String),
}

impl From<zbus::Error> for Door {
    fn from(e: zbus::Error) -> Self {
        eprintln!("GNOME: {e}");
        Self::Shut(tr(UNREACHED).into())
    }
}

const UNREACHED: &str =
    word("Mistle couldn’t reach GNOME. Log out and back in, then start Mistle again.");

impl Door {
    /// Does what is left to do.
    pub fn leave(self) -> Result<(), String> {
        match self {
            Self::Through(bus) => launch(&bus).map_err(|e| format!("GNOME didn't start it: {e}")),
            Self::Later => {
                log_in_again();
                Ok(())
            }
            Self::Shut(why) => {
                crate::tray::last_word(&why);
                Err(why)
            }
        }
    }
}

/// Has the extension start Mistle.
fn launch(bus: &Connection) -> Result<(), String> {
    // GNOME's own surroundings, which these are not part of.
    let text = |(name, value): (OsString, OsString)| {
        Some(format!(
            "{}={}",
            name.into_string().ok()?,
            value.into_string().ok()?
        ))
    };
    let ours = env::vars_os().filter_map(text);
    let mut words = vec!["env".to_owned()];
    words.extend(ours.filter(|pair| pair.starts_with("MISTLE_")));
    words.push(program().map_err(|e| e.to_string())?);
    words.extend(env::args().skip(1));
    let note = note(&words).map_err(|e| e.to_string())?;
    let (path, face) = OURS;
    let asked = bus.call_method(Some(NAME), path, Some(face), "Launch", &());
    zbus::block_on(asked).map(drop).map_err(|e| {
        // Otherwise it would start at the next login.
        let _ = fs::remove_file(note);
        e.to_string()
    })
}

fn program() -> io::Result<String> {
    let program = login::program().ok_or(io::ErrorKind::NotFound)?;
    let program = program.into_os_string().into_string();
    program.map_err(|_| io::ErrorKind::InvalidInput.into())
}

/// Writes down what the extension is to start.
fn note(words: &[String]) -> io::Result<PathBuf> {
    let path = profile::folder().join(TO_START);
    fs::create_dir_all(profile::folder())?;
    effects_core::replace_file(&path, &serde_json::to_vec(words)?)?;
    Ok(path)
}

/// Sees to it that the extension is there and running.
pub fn enter() -> Result<(), Door> {
    // The extension's own children have a line of their own to the compositor.
    let started = env::var_os("WAYLAND_SOCKET").is_some();
    if !started && env::var_os("WAYLAND_DISPLAY").is_none() {
        let why =
            tr("Mistle needs a Wayland session. Choose GNOME where you log in, not GNOME on Xorg.");
        return Err(Door::Shut(why.into()));
    }
    zbus::block_on(find(started))
}

async fn find(started: bool) -> Result<(), Door> {
    let bus = connect().await?;
    let start = Instant::now();
    let version = loop {
        match property(&bus, NAME, "ShellVersion").await {
            // GNOME starts the extension, and this with it, before it can answer.
            Err(_) if start.elapsed() < PATIENCE => thread::sleep(Duration::from_millis(200)),
            version => break version?,
        }
    };
    let major = match &*version {
        Variant::Str(version) => major(version),
        _ => None,
    };
    let Some(major) = major.filter(|&major| major >= super::FIRST) else {
        return Err(Door::Shut(tr("Mistle needs GNOME 43 or later.").into()));
    };
    let new = put(&folder(), &files(major)).map_err(zbus::Error::from)?;
    let start = Instant::now();
    let mut asked = false;
    loop {
        match state(&bus).await? {
            Standing::Active => match hello(&bus).await {
                Ok((VERSION, launches)) if !launches || started => return Ok(()),
                Ok((VERSION, _)) => return Err(Door::Through(bus)),
                Ok(_) => break,
                // It answers a moment after GNOME calls it active.
                Err(e) if start.elapsed() > PATIENCE => return Err(e.into()),
                Err(_) => {}
            },
            // The one that came before the files at hand.
            Standing::Broken if new => break,
            Standing::Broken => {
                return Err(Door::Shut(tr_with(
                    "Mistle can’t run in GNOME {0} yet.",
                    &[&major],
                )));
            }
            Standing::Unknown if new || start.elapsed() > PATIENCE => break,
            Standing::Unknown => {}
            Standing::Coming if !asked => {
                asked = true;
                let (_, face) = EXTENSIONS;
                let on = property(&bus, face, "UserExtensionsEnabled").await?;
                if matches!(*on, Variant::Bool(false)) {
                    return Err(Door::Shut(
                        tr("GNOME’s extensions are turned off. Turn them on in the Extensions app, then start Mistle again.").into(),
                    ));
                }
                extension::<bool>(&bus, "EnableExtension").await?;
            }
            Standing::Coming if start.elapsed() > LOADING => {
                return Err(Door::Shut(tr(UNREACHED).into()));
            }
            Standing::Coming => {}
        }
        thread::sleep(Duration::from_millis(200));
    }
    turn_on().map_err(zbus::Error::Failure)?;
    Err(Door::Later)
}

async fn property(bus: &Connection, face: &str, name: &str) -> zbus::Result<OwnedVariant> {
    let get = (face, name);
    let (path, _) = EXTENSIONS;
    let properties = Some("org.freedesktop.DBus.Properties");
    let answer = bus.call_method(Some(NAME), path, properties, "Get", &get);
    answer.await?.body().deserialize()
}

fn folder() -> PathBuf {
    let data = profile::data();
    data.with_file_name("gnome-shell")
        .join("extensions")
        .join(ID)
}

async fn extension<T>(bus: &Connection, method: &str) -> zbus::Result<T>
where
    T: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    let (path, face) = EXTENSIONS;
    let answer = bus.call_method(Some(NAME), path, Some(face), method, &(ID,));
    answer.await?.body().deserialize()
}

async fn state(bus: &Connection) -> zbus::Result<Standing> {
    let about: HashMap<String, OwnedVariant> = extension(bus, "GetExtensionInfo").await?;
    let state = about.get("state").and_then(|state| match **state {
        Variant::F64(state) => Some(state),
        _ => None,
    });
    let error = about.get("error").and_then(|error| match &**error {
        Variant::Str(error) => Some(error.as_str()),
        _ => None,
    });
    Ok(standing(state, error.unwrap_or_default()))
}

async fn hello(bus: &Connection) -> zbus::Result<(u32, bool)> {
    let (path, face) = OURS;
    let answer = bus.call_method(Some(NAME), path, Some(face), "Hello", &());
    answer.await?.body().deserialize()
}

/// GNOME's own tool, which comes with it.
pub fn gsettings(words: &[&str]) -> Result<String, String> {
    let mut command = Command::new("gsettings");
    command.args(words).stdin(Stdio::null());
    let done = crate::child::heeding(&mut command).output();
    let done = done.map_err(|e| format!("gsettings: {e}"))?;
    if !done.status.success() {
        let said = String::from_utf8_lossy(&done.stderr);
        return Err(format!("gsettings {}: {}", words.join(" "), said.trim()));
    }
    Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
}

/// Has GNOME start the extension once it knows it: `EnableExtension` takes only names it knows.
fn turn_on() -> Result<(), String> {
    for (key, on) in [("enabled-extensions", true), ("disabled-extensions", false)] {
        let now = gsettings(&["get", SETTINGS, key])?;
        if let Some(next) = listed(&now, on) {
            gsettings(&["set", SETTINGS, key, &next])?;
        }
    }
    Ok(())
}

/// Asks the user to log out, and has Mistle start after the next login. Waits for the answer.
fn log_in_again() {
    // The desktop may start it then anyway.
    if login::starts_mistle() != Some(true)
        && let Err(e) = program().and_then(|program| note(&[program]))
    {
        eprintln!("Mistle won't start by itself after the next login: {e}");
    }
    let out = crate::tray::ask(
        tr("Log out once to let it snow"),
        tr(
            "Mistle has added its extension to GNOME, which loads it when you log in. Mistle then starts by itself.",
        ),
        tr("Log Out…"),
    );
    if out {
        let session = "org.gnome.SessionManager";
        let left = zbus::block_on(async {
            let bus = Connection::session().await?;
            let asked = bus.call_method(
                Some(session),
                "/org/gnome/SessionManager",
                Some(session),
                "Logout",
                &0u32,
            );
            asked.await
        });
        if let Err(e) = left {
            eprintln!("can't log out: {e}");
        }
    }
}

/// Speaks to the extension. What it is told holds until it is told otherwise, and it hears all of
/// it anew when it comes back, as after the lock screen.
#[derive(Clone)]
pub struct Shell {
    bus: Connection,
    said: Arc<Mutex<BTreeMap<&'static str, String>>>,
}

impl Shell {
    pub fn new(bus: Connection) -> Self {
        Self {
            bus,
            said: Arc::default(),
        }
    }

    pub fn say(&self, topic: &'static str, value: &impl Serialize) {
        let value = serde_json::to_string(value).expect("it has string keys only");
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        if said.get(topic) != Some(&value) {
            self.send(topic, &value);
            said.insert(topic, value);
        }
    }

    /// Has GNOME look again for what is under the pointer.
    pub fn look(&self) {
        self.send("look", "null");
    }

    pub fn repeat(&self) {
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        for (topic, value) in &*said {
            self.send(topic, value);
        }
    }

    fn send(&self, topic: &str, value: &str) {
        let to = None::<&str>;
        let words = (topic, value);
        let sent = self.bus.emit_signal(to, PATH, INTERFACE, "Say", &words);
        if let Err(e) = zbus::block_on(sent) {
            eprintln!("GNOME won't hear about the {topic}: {e}");
        }
    }
}
