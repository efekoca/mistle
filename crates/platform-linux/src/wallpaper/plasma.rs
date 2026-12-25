//! Plasma's desktops, over its scripting interface on the session bus.

use std::thread;
use std::time::Duration;

use zbus::connection;

use super::{Desk, Look, Shell, asking, dressing};

/// Plasma may be busy with a new screen; past this it hangs.
const PATIENCE: Duration = Duration::from_secs(3);
const NAME: &str = "org.kde.plasmashell";

pub struct Plasma;

fn evaluate(script: &str) -> Result<String, String> {
    let answer: zbus::Result<Option<String>> = zbus::block_on(async {
        let builder = connection::Builder::session().method_timeout(PATIENCE);
        let bus = builder.build().await?;
        let there = bus
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "NameHasOwner",
                &(NAME,),
            )
            .await?;
        if !there.body().deserialize::<bool>()? {
            return Ok(None);
        }
        let answer = bus
            .call_method(
                Some(NAME),
                "/PlasmaShell",
                Some("org.kde.PlasmaShell"),
                "evaluateScript",
                &(script,),
            )
            .await?;
        Ok(Some(answer.body().deserialize()?))
    });
    match answer {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err("Winter Wallpaper needs the Plasma desktop.".into()),
        Err(e) => Err(format!("Plasma couldn’t change the wallpaper. {e}")),
    }
}

impl Shell for Plasma {
    fn desks(&self) -> Result<Vec<Desk>, String> {
        let answer = evaluate(&asking())?;
        serde_json::from_str(answer.trim())
            .map_err(|e| format!("Plasma’s answer about its desktops makes no sense. {e}"))
    }

    fn dress(&self, id: u32, look: &Look) -> Result<(), String> {
        match evaluate(&dressing(id, look))?.trim() {
            "" => Ok(()),
            said => Err(format!("Plasma couldn’t change the wallpaper. {said}")),
        }
    }
}

/// Calls `then` once Plasma has its desktops up, which after a login takes a while.
pub fn when_ready(then: impl FnOnce() + Send + 'static) {
    let wait = move || {
        // Two minutes, then this is no Plasma.
        for _ in 0..60 {
            if Plasma.desks().is_ok_and(|desks| !desks.is_empty()) {
                return then();
            }
            thread::sleep(Duration::from_secs(2));
        }
    };
    if let Err(e) = thread::Builder::new().name("plasma".into()).spawn(wait) {
        eprintln!("can't wait for Plasma: {e}");
    }
}
