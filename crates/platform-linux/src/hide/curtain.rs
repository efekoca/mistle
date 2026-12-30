//! Moves everything out of sight and back, one step after the other on threads of its own: KWin
//! and Plasma may take their time.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use effects_core::profile;
use serde_json::json;

use super::{Hidden, asking, hiding, marker, showing};
use crate::kwin::{Feed, Mover};
use crate::{gnome, plasma};

/// Drops only after what it hid is back, or left for the next run in the file.
pub struct Curtain {
    marker: PathBuf,
    mover: Mover,
    /// GNOME's extension does it all, and brings it back when Mistle goes.
    gnome: Option<gnome::Shell>,
    drawn: bool,
    last: Option<JoinHandle<()>>,
    /// Called when something stays hidden because Plasma isn't there.
    owing: Arc<dyn Fn() + Send + Sync>,
}

impl Curtain {
    pub fn new(settings: &Path, feed: &Feed, owing: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            marker: marker(settings),
            mover: feed.mover(),
            gnome: feed.gnome().cloned(),
            drawn: false,
            last: None,
            owing: Arc::new(owing),
        }
    }

    pub fn is_drawn(&self) -> bool {
        self.drawn
    }

    /// Whether an earlier run left something hidden.
    pub fn owes(&self) -> bool {
        !self.drawn && self.gnome.is_none() && self.marker.exists()
    }

    /// Hides `windows`, which come back to front, and the desktop's icons and panels.
    pub fn draw(&mut self, windows: Vec<String>) {
        self.drawn = true;
        if let Some(gnome) = &self.gnome {
            return gnome.say("away", &json!({ "windows": windows }));
        }
        let mover = self.mover.clone();
        self.then(move |marker| {
            // Without Plasma there are still the windows.
            let seen = ask().unwrap_or_else(|e| {
                eprintln!("can't tell what the desktop shows: {e}");
                Hidden::default()
            });
            let kept = Hidden::load(marker).unwrap_or_default();
            let hidden = Hidden { windows, ..seen }.and(kept);
            // What nothing remembers must not go.
            hidden
                .save(marker)
                .map_err(|e| format!("note what is hidden: {e}"))?;
            mover.stow(&hidden.windows)?;
            run(&hiding(&hidden)).map(drop)
        });
    }

    /// Brings everything back, and the keyboard to the window `front`.
    pub fn open(&mut self, front: Option<String>) {
        self.drawn = false;
        if let Some(gnome) = &self.gnome {
            return gnome.say("away", &json!({ "front": front }));
        }
        let (mover, owing) = (self.mover.clone(), self.owing.clone());
        self.then(move |marker| {
            let Some(mut hidden) = Hidden::load(marker) else {
                return Ok(());
            };
            // Where that fails the windows are still on the panel, which has to come back.
            if let Err(e) = mover.bring_back(&hidden.windows, front.as_deref()) {
                eprintln!("hiding everything else: {e}");
            }
            hidden.windows.clear();
            let shown = run(&showing(&hidden));
            if shown == Ok(true) {
                return fs::remove_file(marker).map_err(|e| format!("forget what was hidden: {e}"));
            }
            hidden
                .save(marker)
                .map_err(|e| format!("note what is still hidden: {e}"))?;
            // One that answered and couldn't won't the next time either.
            if !shown.as_ref().is_err_and(|e| e.starts_with(ANSWERED)) {
                owing();
            }
            shown?;
            Err("Plasma isn’t there to show its panels and icons".into())
        });
    }

    fn then(&mut self, step: impl FnOnce(&Path) -> Result<(), String> + Send + 'static) {
        let before = self.last.take();
        let marker = self.marker.clone();
        let work = move || {
            if let Some(before) = before {
                let _ = before.join();
            }
            if let Err(e) = step(&marker) {
                eprintln!("hiding everything else: {e}");
            }
        };
        self.last = thread::Builder::new()
            .name("curtain".into())
            .spawn(work)
            .inspect_err(|e| eprintln!("hiding everything else: {e}"))
            .ok();
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        if self.drawn {
            self.open(None);
        }
        if let Some(last) = self.last.take() {
            let _ = last.join();
        }
    }
}

fn ask() -> Result<Hidden, String> {
    let answer = plasma::evaluate(&asking())?.ok_or("Plasma isn’t there")?;
    let rc = fs::read_to_string(profile::config().join("plasmashellrc"));
    Hidden::parse(&answer, &rc.unwrap_or_default())
}

/// How the error starts that says what went wrong inside Plasma.
const ANSWERED: &str = "Plasma answered: ";

/// False without Plasma.
fn run(script: &str) -> Result<bool, String> {
    match plasma::evaluate(script)?.as_deref().map(str::trim) {
        Some("") => Ok(true),
        Some(said) => Err(format!("{ANSWERED}{said}")),
        None => Ok(false),
    }
}
