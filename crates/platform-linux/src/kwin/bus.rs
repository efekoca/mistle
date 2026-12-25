//! Serves the script's reports on the session bus and loads the script into KWin.

use std::path::PathBuf;
use std::sync::mpsc;
use std::{env, fmt, fs, thread};

use zbus::{Connection, connection, interface};

use super::{PATH, PLUGIN, Report, Reported, SCRIPT, SERVICE};

pub enum Event {
    Windows(Report),
    Moved(Reported),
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

/// Keeps the script in KWin until it is dropped.
pub struct Feed {
    connection: Connection,
}

impl Feed {
    /// Claims the service name, then loads the script. Reports go to `on`, on the bus thread.
    pub fn start(on: impl Fn(Event) + Send + Sync + 'static) -> Result<Self, Error> {
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("kwin".into())
            .spawn(move || {
                // The connection's tasks run on this thread's runtime, so it waits here for good.
                zbus::block_on(async move {
                    let served = serve(Box::new(on)).await;
                    let ok = served.is_ok();
                    let _ = ready.send(served);
                    if ok {
                        std::future::pending::<()>().await;
                    }
                });
            })
            .map_err(|e| Error::Other(e.to_string()))?;
        let connection = started
            .recv()
            .map_err(|_| Error::Other("the KWin thread ended".into()))??;
        Ok(Self { connection })
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        if let Err(e) = zbus::block_on(scripting(&self.connection, "unloadScript", &(PLUGIN,)))
            .and_then(|reply| reply.body().deserialize::<bool>())
        {
            eprintln!("unload the KWin script: {e}");
        }
    }
}

type Heard = Box<dyn Fn(Event) + Send + Sync>;

struct Listener(Heard);

#[interface(name = "app.getmistle.mistle.Windows")]
impl Listener {
    fn windows(&self, report: &str) {
        self.forward(serde_json::from_str(report).map(Event::Windows));
    }

    fn frame(&self, window: &str) {
        self.forward(serde_json::from_str(window).map(Event::Moved));
    }
}

impl Listener {
    fn forward(&self, event: serde_json::Result<Event>) {
        match event {
            Ok(event) => (self.0)(event),
            Err(e) => eprintln!("a KWin report didn't parse: {e}"),
        }
    }
}

async fn serve(on: Heard) -> Result<Connection, Error> {
    // By default a second Mistle would take the name, and the reports, from the first.
    let connection = connection::Builder::session()
        .name(SERVICE)
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .serve_at(PATH, Listener(on))
        .build()
        .await
        .map_err(|e| match e {
            zbus::Error::NameTaken => Error::Taken,
            e => Error::Other(format!("claim {SERVICE} on the session bus: {e}")),
        })?;
    let file = script_file();
    fs::write(&file, SCRIPT).map_err(|e| Error::Other(format!("write {}: {e}", file.display())))?;
    let file = file.to_string_lossy().into_owned();
    let load = async {
        scripting(&connection, "unloadScript", &(PLUGIN,))
            .await?
            .body()
            .deserialize::<bool>()?;
        let id: i32 = scripting(&connection, "loadScript", &(file.as_str(), PLUGIN))
            .await?
            .body()
            .deserialize()?;
        if id < 0 {
            return Err(zbus::Error::Failure(format!("KWin refused it ({id})")));
        }
        let path = format!("/Scripting/Script{id}");
        connection
            .call_method(
                Some("org.kde.KWin"),
                path.as_str(),
                Some("org.kde.kwin.Script"),
                "run",
                &(),
            )
            .await?;
        Ok(())
    };
    load.await
        .map_err(|e: zbus::Error| Error::Other(format!("load the window script into KWin: {e}")))?;
    Ok(connection)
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

fn script_file() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(env::temp_dir)
        .join("mistle-windows.js")
}
