//! Plasma's scripting interface on the session bus.

use std::thread;
use std::time::Duration;

use zbus::connection;

/// Plasma may be busy with a new screen; past this it hangs.
const PATIENCE: Duration = Duration::from_secs(3);
const NAME: &str = "org.kde.plasmashell";

/// Has Plasma run `script`. Gives back what it printed, or `None` when there is no Plasma.
pub fn evaluate(script: &str) -> Result<Option<String>, String> {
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
    answer.map_err(|e| e.to_string())
}

/// Calls `then` once Plasma has its desktops up, which after a login takes a while.
pub fn when_ready(then: impl FnOnce() + Send + 'static) {
    let wait = move || {
        // Two minutes, then this is no Plasma.
        for _ in 0..60 {
            let desks = evaluate("print(desktops().length)");
            let desks = desks.ok().flatten().and_then(|n| n.trim().parse().ok());
            if desks.is_some_and(|n: u32| n > 0) {
                return then();
            }
            thread::sleep(Duration::from_secs(2));
        }
    };
    if let Err(e) = thread::Builder::new().name("plasma".into()).spawn(wait) {
        eprintln!("can't wait for Plasma: {e}");
    }
}
