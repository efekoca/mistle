//! Serves the reports about the windows on the session bus. They come from scripts, which this
//! loads into KWin, or from the extension in GNOME.

use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{env, fmt, fs};

use zbus::export::ordered_stream::OrderedStreamExt;
use zbus::{Connection, Proxy, connection, interface};

use super::{PATH, POINTER, Report, Reported, SERVICE, Script, WINDOWS, numbers, stowing};
use crate::gnome;

pub enum Event {
    Windows(Report),
    Moved(Reported),
    /// KWin hides every window to show the desktop, or no longer does.
    ShowingDesktop(bool),
    /// GNOME's extension has come, or it goes, as before the lock screen.
    Here(bool),
    /// Esc was pressed in GNOME while everything else is hidden.
    Escaped,
    /// The entry of the menu in GNOME's top bar, with the leave to open a window.
    Chosen(i32, String),
}

#[derive(Debug)]
pub enum Error {
    /// Another Mistle holds the service name.
    Taken,
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Taken => write!(f, "another Mistle is already running"),
            Self::Other(e) => f.write_str(e),
        }
    }
}

/// Held while a script is on its way into KWin.
static LOADING: Mutex<()> = Mutex::new(());

/// In the compositor's points; `None` until it moves.
type Pointer = Arc<Mutex<Option<[f64; 2]>>>;

/// How long nobody has to touch anything to count, and since when nobody has.
type Rest = Arc<Mutex<(Duration, Option<Instant>)>>;

/// Keeps the scripts in KWin until it is dropped.
pub struct Feed {
    connection: Connection,
    gnome: Option<gnome::Shell>,
    pointer: Pointer,
    rest: Rest,
    /// Whether to follow the pointer, as last asked for, and who sees to it: KWin may take its time.
    follows: bool,
    follow: Option<(Sender<bool>, JoinHandle<()>)>,
}

impl Feed {
    /// Claims the service name, then loads the script. Reports go to `on`, on the bus thread.
    pub fn start(on: impl Fn(Event) + Send + Sync + 'static) -> Result<Self, Error> {
        let (ready, started) = mpsc::channel();
        let pointer = Pointer::default();
        let on: Heard = Arc::new(on);
        let rest = Rest::default();
        let listener = Listener {
            on: on.clone(),
            pointer: pointer.clone(),
            rest: rest.clone(),
        };
        thread::Builder::new()
            .name("kwin".into())
            .spawn(move || {
                // The connection's tasks run on this thread's runtime, so it waits here for good.
                zbus::block_on(async move {
                    let served = serve(listener).await;
                    let bus = served.as_ref().ok().cloned();
                    let _ = ready.send(served);
                    if let Some(bus) = bus {
                        if !gnome::here()
                            && let Err(e) = watch_desktop(&bus, &on).await
                        {
                            eprintln!("can't tell when the desktop is shown: {e}");
                        }
                        std::future::pending::<()>().await;
                    }
                });
            })
            .map_err(|e| Error::Other(e.to_string()))?;
        let connection = started
            .recv()
            .map_err(|_| Error::Other("the KWin thread ended".into()))??;
        let (follow, asked) = mpsc::channel();
        let bus = connection.clone();
        let follower = thread::Builder::new()
            .name("pointer".into())
            .spawn(move || {
                while let Ok(mut on) = asked.recv() {
                    while let Ok(later) = asked.try_recv() {
                        on = later;
                    }
                    let _alone = LOADING.lock().unwrap_or_else(PoisonError::into_inner);
                    let done = zbus::block_on(async {
                        if on {
                            load(&bus, &POINTER).await
                        } else {
                            unload(&bus, POINTER.name).await
                        }
                    });
                    if let Err(e) = done {
                        eprintln!("the pointer won't sweep snow: {e}");
                    }
                }
            })
            .map_err(|e| Error::Other(e.to_string()))?;
        Ok(Self {
            gnome: gnome::here().then(|| gnome::Shell::new(connection.clone())),
            connection,
            pointer,
            rest,
            follows: false,
            follow: Some((follow, follower)),
        })
    }

    /// Where the pointer is, once it has moved while being followed.
    pub fn pointer(&self) -> Option<[f64; 2]> {
        *self.pointer.lock().expect("no panic while held")
    }

    /// To speak to GNOME, if this is it.
    pub fn gnome(&self) -> Option<&gnome::Shell> {
        self.gnome.as_ref()
    }

    /// How long the user has done nothing, exact once it is `quiet` or longer and zero before.
    /// `None` where only the compositor tells.
    pub fn idle(&self, quiet: Duration) -> Option<Duration> {
        let gnome = self.gnome.as_ref()?;
        gnome.say("idle", &(quiet.as_millis() as u32));
        let mut rest = self.rest.lock().expect("no panic while held");
        if rest.0 != quiet {
            *rest = (quiet, None);
        }
        Some(rest.1.map_or(Duration::ZERO, |since| since.elapsed()))
    }

    /// Nobody asks any more.
    pub fn forget_idle(&self) {
        if let Some(gnome) = &self.gnome {
            gnome.say("idle", &0);
            self.rest.lock().expect("no panic while held").1 = None;
        }
    }

    pub fn mover(&self) -> Mover {
        Mover(self.connection.clone())
    }

    /// Following it costs KWin and Mistle a little whenever it moves.
    pub fn follow_pointer(&mut self, on: bool) {
        if std::mem::replace(&mut self.follows, on) == on {
            return;
        }
        *self.pointer.lock().expect("no panic while held") = None;
        if let Some(gnome) = &self.gnome {
            gnome.say("follow", &on);
        } else if let Some((follow, _)) = &self.follow {
            let _ = follow.send(on);
        }
    }
}

/// Minimises windows and brings them back.
#[derive(Clone)]
pub struct Mover(Connection);

impl Mover {
    pub fn stow(&self, windows: &[String]) -> Result<(), String> {
        self.run(&stowing(windows, true, None))
    }

    pub fn bring_back(&self, windows: &[String], front: Option<&str>) -> Result<(), String> {
        self.run(&stowing(windows, false, front))
    }

    fn run(&self, script: &Script) -> Result<(), String> {
        let _alone = LOADING.lock().unwrap_or_else(PoisonError::into_inner);
        // KWin answers once the script is through.
        let ran = zbus::block_on(async {
            load(&self.0, script).await?;
            unload(&self.0, script.name).await
        });
        let _ = fs::remove_file(script_file(script));
        ran.map_err(|e| format!("move the windows: {e}"))
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        if let Some((follow, follower)) = self.follow.take() {
            drop(follow);
            let _ = follower.join();
        }
        if self.gnome.is_some() {
            return;
        }
        let unloaded = zbus::block_on(async {
            unload(&self.connection, POINTER.name).await?;
            unload(&self.connection, WINDOWS.name).await
        });
        if let Err(e) = unloaded {
            eprintln!("unload the KWin scripts: {e}");
        }
    }
}

type Heard = Arc<dyn Fn(Event) + Send + Sync>;

struct Listener {
    on: Heard,
    pointer: Pointer,
    rest: Rest,
}

#[interface(name = "app.getmistle.mistle.Windows")]
impl Listener {
    fn windows(&self, report: &str) {
        self.forward(serde_json::from_str(report).map(Event::Windows));
    }

    fn frame(&self, window: &str) {
        self.forward(serde_json::from_str(window).map(Event::Moved));
    }

    /// Nothing waits for this: the next frame looks.
    fn pointer(&self, at: &str) {
        match serde_json::from_str(at) {
            Ok(at) => *self.pointer.lock().expect("no panic while held") = Some(at),
            Err(e) => eprintln!("a report about the pointer didn't parse: {e}"),
        }
    }

    /// Nor for this.
    fn idle(&self, on: &str) {
        let mut rest = self.rest.lock().expect("no panic while held");
        let now = Instant::now();
        rest.1 = (on == "true").then(|| now.checked_sub(rest.0).unwrap_or(now));
    }

    fn here(&self, on: &str) {
        (self.on)(Event::Here(on == "true"));
    }

    fn escaped(&self, _on: &str) {
        (self.on)(Event::Escaped);
    }

    fn chosen(&self, entry: &str) {
        self.forward(serde_json::from_str(entry).map(|(id, token)| Event::Chosen(id, token)));
    }
}

impl Listener {
    fn forward(&self, event: serde_json::Result<Event>) {
        match event {
            Ok(event) => (self.on)(event),
            Err(e) => eprintln!("a report about the windows didn't parse: {e}"),
        }
    }
}

async fn serve(listener: Listener) -> Result<Connection, Error> {
    // By default a second Mistle would take the name, and the reports, from the first.
    let connection = connection::Builder::session()
        .name(SERVICE)
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .serve_at(PATH, listener)
        .build()
        .await
        .map_err(|e| match e {
            zbus::Error::NameTaken => Error::Taken,
            e => Error::Other(format!("claim {SERVICE} on the session bus: {e}")),
        })?;
    if !gnome::here() {
        load(&connection, &WINDOWS)
            .await
            .map_err(|e| Error::Other(format!("load the window script into KWin: {e}")))?;
    }
    Ok(connection)
}

/// Scripts have no way to tell that KWin hides the windows to show the desktop.
async fn watch_desktop(connection: &Connection, on: &Heard) -> zbus::Result<()> {
    let kwin = Proxy::new(connection, "org.kde.KWin", "/KWin", "org.kde.KWin").await?;
    let mut changes = kwin.receive_signal("showingDesktopChanged").await?;
    on(Event::ShowingDesktop(
        kwin.get_property("showingDesktop").await?,
    ));
    while let Some(change) = changes.next().await {
        on(Event::ShowingDesktop(change.body().deserialize()?));
    }
    Ok(())
}

/// Runs `script` in KWin, in place of one that an earlier run left behind. Only one at a time may
/// be on its way.
async fn load(connection: &Connection, script: &Script) -> zbus::Result<()> {
    let file = script_file(script);
    fs::write(&file, &*script.source)
        .map_err(|e| zbus::Error::Failure(format!("write {}: {e}", file.display())))?;
    let mut spares = Vec::new();
    let file = file.to_string_lossy();
    let ran = run_alone(connection, &file, script.name, &mut spares).await;
    for spare in spares {
        unload(connection, &spare).await?;
    }
    ran
}

/// KWin numbers a script by how many there are. After others have gone that can be the number of
/// one that is still there, and what is said to the new one goes to the other. Every one of the
/// `spares`, which are loaded but never run, leads to the next number.
async fn run_alone(
    connection: &Connection,
    file: &str,
    name: &str,
    spares: &mut Vec<String>,
) -> zbus::Result<()> {
    unload(connection, name).await?;
    let taken = numbers(&introspect(connection).await?);
    let id = loop {
        let id = add(connection, file, name).await?;
        if !taken.contains(&id) {
            break id;
        }
        unload(connection, name).await?;
        spares.push(format!("mistle-spare-{id}"));
        unload(connection, &spares[spares.len() - 1]).await?;
        add(connection, file, &spares[spares.len() - 1]).await?;
    };
    connection
        .call_method(
            Some("org.kde.KWin"),
            format!("/Scripting/Script{id}").as_str(),
            Some("org.kde.kwin.Script"),
            "run",
            &(),
        )
        .await
        .map(drop)
}

async fn add(connection: &Connection, file: &str, name: &str) -> zbus::Result<i32> {
    let answer = scripting(connection, "loadScript", &(file, name)).await?;
    match answer.body().deserialize()? {
        id @ 0.. => Ok(id),
        id => Err(zbus::Error::Failure(format!("KWin refused it ({id})"))),
    }
}

async fn introspect(connection: &Connection) -> zbus::Result<String> {
    let interface = Some("org.freedesktop.DBus.Introspectable");
    let kwin = Some("org.kde.KWin");
    let answer = connection.call_method(kwin, "/Scripting", interface, "Introspect", &());
    answer.await?.body().deserialize()
}

/// Returns once KWin has let go of it: until then it takes no other of that name.
async fn unload(connection: &Connection, name: &str) -> zbus::Result<()> {
    let ask = async |method| {
        let answer = scripting(connection, method, &(name,)).await?;
        answer.body().deserialize::<bool>()
    };
    if ask("unloadScript").await? {
        for _ in 0..100 {
            if !ask("isScriptLoaded").await? {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(())
}

async fn scripting<B>(
    connection: &Connection,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    connection
        .call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            method,
            body,
        )
        .await
}

fn script_file(script: &Script) -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(env::temp_dir)
        .join(format!("{}.js", script.name))
}
