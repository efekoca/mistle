//! While everything else is hidden.

use std::time::{Duration, Instant};

use effects_core::{tr, word};

use super::App;

/// The windows leave one after the other, and one of them may still be in front meanwhile.
const SETTLE: Duration = Duration::from_secs(2);

const HIDDEN: &str = word("Everything else is hidden");

pub struct Away {
    since: Instant,
    /// The window that had the keyboard.
    front: Option<String>,
    /// No app was in front since: the next one brings everything back.
    empty: bool,
}

impl App {
    pub fn hide_else(&mut self) {
        // The menu may have been open since before.
        if self.covered().iter().all(|&covered| covered) {
            return;
        }
        let windows = self.windows.on_show();
        let front = self.windows.front_id().map(str::to_owned);
        let Some(curtain) = self.curtain.as_mut().filter(|c| !c.is_drawn()) else {
            return;
        };
        curtain.draw(windows);
        self.away = Some(Away {
            since: Instant::now(),
            front,
            empty: false,
        });
        self.changed = true;
        // GNOME's extension takes the key for itself.
        let how = if crate::gnome::here() || self.overlay.has_keyboard() {
            tr("Press Esc to show it again.")
        } else {
            tr("Choose Show Everything from the Mistle icon to bring it back.")
        };
        self.tell(&format!("{}. {how}", tr(HIDDEN)));
    }

    pub fn show_else(&mut self) {
        let Some(away) = self.away.take() else {
            return;
        };
        // Whoever came to the front stays there.
        let front = away.front.filter(|_| self.windows.front_id().is_none());
        if let Some(curtain) = &mut self.curtain {
            curtain.open(front);
        }
        if let Some(tray) = &self.tray {
            tray.take_back(tr(HIDDEN));
        }
        self.changed = true;
    }

    /// Brings everything back when it is time; says when to look again.
    pub fn mind_away(&mut self) -> Option<Duration> {
        let escaped = self.overlay.escaped();
        let app = self.windows.front_id().is_some();
        let wait = self.away.as_mut().and_then(|away| {
            away.empty |= !app;
            SETTLE.checked_sub(away.since.elapsed())
        });
        let away = self.away.as_ref();
        if away.is_some_and(|away| escaped || (app && (away.empty || wait.is_none()))) {
            self.show_else();
        }
        self.overlay.listen(self.away.is_some());
        wait.filter(|_| self.away.is_some())
    }
}
