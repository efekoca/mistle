//! Serves the script's reports on the session bus and loads the script into KWin.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

use zbus::{Connection, connection, interface};

use super::{PATH, PLUGIN, Report, Reported, SCRIPT, SERVICE};

pub enum Event {
    Windows(Report),
    Moved(Reported),
}

/// Reports as they arrive, each with its arrival time in milliseconds since the Unix epoch.
pub struct Feed {
    pub events: Receiver<(f64, Event)>,
    connection: Connection,
}

impl Feed {
    /// Claims the service name, then loads the script. Fails when another Mistle holds the name or
    /// KWin isn't on the bus.
    pub fn start() -> Result<Self, String> {
        let (sender, events) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("kwin".into())
            .spawn(move || {
                // The connection's tasks run on this thread's runtime, so it waits here for good.
                zbus::block_on(async move {
                    let served = serve(sender).await;
                    let ok = served.is_ok();
                    let _ = ready.send(served);
                    if ok {
                        std::future::pending::<()>().await;
                    }
                });
            })
            .map_err(|e| e.to_string())?;
        let connection = started
            .recv()
            .map_err(|_| "the KWin thread ended".to_owned())??;
        Ok(Self { events, connection })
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

struct Listener(Sender<(f64, Event)>);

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
            Ok(event) => {
                let _ = self.0.send((now_ms(), event));
            }
            Err(e) => eprintln!("a KWin report didn't parse: {e}"),
        }
    }
}

async fn serve(sender: Sender<(f64, Event)>) -> Result<Connection, String> {
    let connection = connection::Builder::session()
        .name(SERVICE)
        .serve_at(PATH, Listener(sender))
        .build()
        .await
        .map_err(|e| format!("claim {SERVICE} on the session bus: {e}"))?;
    let file = script_file();
    fs::write(&file, SCRIPT).map_err(|e| format!("write {}: {e}", file.display()))?;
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
        .map_err(|e: zbus::Error| format!("load the window script into KWin: {e}"))?;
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

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}
