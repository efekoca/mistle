//! Kiri, on one screen: the frames of the coat and the cat that wears it.

mod map;

use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use effects_core::cat::{CatTiming, IdleSample};
use effects_core::{CatCoat, Rect, Window, objects::CatTarget};
use effects_core::{plow::Plow, star_path::Stage, visit::Visit};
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
        }
    }

    /// Dresses her in `coat`; true when the frames are new, and with them their numbers.
    pub fn wear(&mut self, coat: CatCoat) -> bool {
        self.loader.update(&mut self.cat, coat, &CAPTURES) == Load::Installed
    }

    /// `idle` is how long the user has touched nothing, if the desktop tells.
    pub fn play<'a>(
        &'a mut self,
        idle: Option<Duration>,
        visit: &'a Visit,
        plow: &'a Plow,
    ) -> Play<'a> {
        Play {
            cat: &mut self.cat,
            idle: idle.map(|idle| IdleSample {
                idle_ms: idle.as_millis() as u64,
                stale: false,
            }),
            visit,
            plow,
        }
    }

    /// Where she can be taken hold of.
    pub fn target(
        &self,
        snow: &Snow,
        windows: &[Window],
        visit: &Visit,
        plow: &Plow,
        stage: Option<Stage>,
    ) -> Option<CatTarget> {
        self.cat.hit_target(snow, windows, visit, plow, stage)
    }

    pub fn middle(&self) -> [f64; 2] {
        let space = self.cat.space();
        [space.x + space.width / 2.0, space.y + space.height / 2.0]
    }

    /// The room for sitting on windows: `open` is the screen without its panels.
    pub fn keep_within(&mut self, open: Rect, panels: &[u32]) {
        self.cat.limit_window_perches(open, panels);
    }
}
