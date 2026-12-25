//! Kiri, on one screen: the frames of the coat and the cat that wears it.

mod map;

use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use effects_core::cat::{CatTiming, IdleSample};
use effects_core::{CatCoat, Rect, Window, objects::CatTarget, plow::Plow, visit::Visit};
use effects_render::Snow;
use effects_render::cat::{Captures, Cat, Load, Loader, Play, captures_dir};

static CAPTURES: LazyLock<Captures> = LazyLock::new(|| {
    Captures::new(captures_dir(packaged()), |reason| {
        eprintln!("Kiri stays away: {reason}");
    })
    .mapped(map::map)
});

/// Where a package puts the frames: `share/mistle/cat-3d` beside the `bin` the program is in.
fn packaged() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let prefix = exe.parent().and_then(|bin| bin.parent());
    prefix
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("share/mistle/cat-3d")
}

/// Whether there are frames to draw her from.
pub fn available() -> bool {
    CAPTURES.available()
}

/// How long the user has to have touched nothing before she takes that for quiet.
pub fn quiet() -> Duration {
    Duration::from_millis(CatTiming::default().quiet_ms)
}

pub struct Resident {
    /// The output she lives on.
    pub output: u32,
    pub cat: Cat,
    loader: Loader,
    // Neither comes to Linux yet, and she would heed both.
    visit: Visit,
    plow: Plow,
}

impl Resident {
    /// Lets her in on `output`, where `snow` lies.
    pub fn new(output: u32, seed: u64, snow: &Snow) -> Self {
        let mut cat = Cat::new(seed, snow, CatTiming::default()).arriving(snow);
        cat.enable_window_perches();
        Self {
            output,
            cat,
            loader: Loader::default(),
            visit: Visit::default(),
            plow: Plow::default(),
        }
    }

    /// Dresses her in `coat`; true when the frames are new, and with them their numbers.
    pub fn wear(&mut self, coat: CatCoat) -> bool {
        self.loader.update(&mut self.cat, coat, &CAPTURES) == Load::Installed
    }

    /// `idle` is how long the user has touched nothing, if the desktop tells.
    pub fn play(&mut self, idle: Option<Duration>) -> Play<'_> {
        Play {
            cat: &mut self.cat,
            idle: idle.map(|idle| IdleSample {
                idle_ms: idle.as_millis() as u64,
                stale: false,
            }),
            visit: &self.visit,
            plow: &self.plow,
        }
    }

    /// Where the pointer can take hold of her, if it is near.
    pub fn target(&self, snow: &Snow, windows: &[Window]) -> Option<CatTarget> {
        let near = self.cat.pointer_near(snow);
        near.then(|| {
            self.cat
                .hit_target(snow, windows, &self.visit, &self.plow, None)
        })?
    }

    /// The room for sitting on windows: `open` is the screen without its panels.
    pub fn keep_within(&mut self, open: Rect, panels: &[u32]) {
        self.cat.limit_window_perches(open, panels);
    }
}
