//! Windows, the Dock, the pointer, snowballs and settings change at random while the snow runs, and
//! a few rules have to hold after every frame. Runs are seeded, so a failure can be repeated.
use std::collections::VecDeque;

use effects_core::objects::{
    BALLS, Desk, MAX_RADIUS, NEW_RADIUS, SNOWBALL_AREA, ball_snow_area, shelf,
};
use effects_core::{DENSITIES, FRAME_RATES, ObjectLayer, Rect, SnowmanStyle, WINDS, Window};
use effects_render::{DOCK, MAX_PARTICLES, SLOTS, Snow, object_windows, scooped_area};

const SEEDS: u64 = 24;
const FRAMES: usize = 1_000;
/// More than there are slots for.
const WINDOWS: usize = 18;
/// Snow is counted in whole units, so a hand-over may round a little. In square points, of which a
/// new snowball has 287.
const ROUNDING: f64 = 0.5;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.below(1_001) as f64 / 1_000.0
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Open,
    Close,
    Move,
    Fling,
    Resize,
    Restack,
    Float,
    Minimise,
    Restore,
    Dock,
    Point,
    Sweep,
    MakeSnowball,
    Grab,
    Snowman,
    Clear,
    Settings,
    Sleep,
    Nothing,
}

const ACTIONS: [Action; 19] = [
    Action::Open,
    Action::Close,
    Action::Move,
    Action::Fling,
    Action::Resize,
    Action::Restack,
    Action::Float,
    Action::Minimise,
    Action::Restore,
    Action::Dock,
    Action::Point,
    Action::Sweep,
    Action::MakeSnowball,
    Action::Grab,
    Action::Snowman,
    Action::Clear,
    Action::Settings,
    Action::Sleep,
    Action::Nothing,
];

/// The pointer on its way through the snow, or carrying a ball.
struct Gesture {
    carries: bool,
    at: [f64; 2],
    velocity: [f64; 2],
    frames: u32,
}

/// How often the things worth testing really happened.
#[derive(Debug, Default)]
struct Tally {
    gathered: usize,
    crumbled: usize,
    rolled: usize,
    shattered: usize,
    evicted: usize,
}

struct World {
    rng: Rng,
    now: f64,
    fps: u32,
    size: [f64; 2],
    snow: Snow,
    desk: Desk,
    layer: ObjectLayer,
    windows: Vec<Window>,
    panels: Vec<u32>,
    minimised: Vec<u32>,
    opened: u32,
    gesture: Option<Gesture>,
    /// Snow the shader has counted that nobody has read yet, and the width of a column if the
    /// pointer cut it.
    counter: u32,
    cut_width: Option<f64>,
    /// Snow that left the piles or came from the menu, and snow given back to the piles.
    taken: f64,
    returned: f64,
    tally: Tally,
}

impl World {
    fn new(seed: u64) -> Self {
        let sizes = [
            [1280.0, 800.0],
            [1440.0, 900.0],
            [1512.0, 982.0],
            [2560.0, 1440.0],
        ];
        let size @ [width, height] = sizes[seed as usize % sizes.len()];
        Self {
            rng: Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)),
            now: 0.0,
            fps: 30,
            size,
            snow: Snow::new(width as f32, height as f32, DENSITIES[1].1, 30.0),
            desk: Desk::new(width, height, &[]),
            layer: ObjectLayer::Moving,
            windows: Vec::new(),
            panels: Vec::new(),
            minimised: Vec::new(),
            opened: 0,
            gesture: None,
            counter: 0,
            cut_width: None,
            taken: 0.0,
            returned: 0.0,
            tally: Tally::default(),
        }
    }

    fn frame(&mut self) -> Action {
        self.now += 1.0 / f64::from(self.fps);
        let mut action = Action::Nothing;
        if !self.continue_gesture() || self.rng.one_in(4) {
            action = self.rng.pick(&ACTIONS);
            self.act(action);
        }
        let (reading, cut) = self.read_counter();
        let (count, packed) = (self.desk.count(), self.packed());
        self.snow
            .step_objects(&mut self.desk, self.layer, &self.windows, self.now, reading);
        let by_pointer = reading.is_some() && self.cut_width.take().is_some();
        self.taken += if by_pointer || self.desk.count() != count {
            cut
        } else {
            // A ball at full size, or one just let go, leaves what it rolled over behind.
            cut.min((self.packed() - packed).max(0.0))
        };
        self.tally.gathered += usize::from(self.desk.count() > count);
        self.tally.shattered += usize::from(self.desk.count() < count);
        self.snow.step(&self.windows, &self.minimised);
        self.run_shader();
        self.tally.evicted += usize::from(self.windows.len() > self.snow.piles().count());
        action
    }

    /// The app reads the counter a frame late, and later still when the GPU is busy. Returns the
    /// snow it stands for as well.
    fn read_counter(&mut self) -> (Option<u32>, f64) {
        if self.rng.one_in(8) {
            return (None, 0.0);
        }
        let units = std::mem::take(&mut self.counter);
        let cut = match self.cut_width {
            Some(width) => area(units.saturating_sub(1), width),
            None => scooped_area(units),
        };
        (Some(units), cut)
    }

    /// What the shader would do with this frame's parameters, for piles of any depth.
    fn run_shader(&mut self) {
        let p = self.snow.params();
        let slot = p.gather_slot as usize;
        let rolls = p.scoop[0] < p.scoop[1] || p.dock_scoop[0] < p.dock_scoop[1];
        if slot < SLOTS {
            let width = column_width(p.surface[slot].width);
            if p.return_units > 0 {
                self.returned += area(p.return_units, width);
                self.tally.crumbled += 1;
            } else {
                assert!(
                    self.counter == 0 && !rolls,
                    "two things use the counter at once"
                );
                self.cut_width = Some(width);
                let limit = p.gather_limit as usize;
                self.counter = match self.rng.below(16) {
                    0 => 0,
                    1..=5 => 1 + self.rng.below(limit + 1) as u32,
                    _ => 1 + p.gather_limit,
                };
            }
        }
        if rolls {
            self.counter += self.rng.below(1_800) as u32;
            self.tally.rolled += 1;
        }
        if let Some(fell) = self.snow.shatter_frame().deposits {
            for d in &fell.items[..fell.count as usize] {
                let width = column_width(p.surface[d.slot as usize].width);
                self.returned += area(d.units, width);
            }
        }
    }

    fn continue_gesture(&mut self) -> bool {
        let Some(mut g) = self.gesture.take() else {
            return false;
        };
        if g.carries && !self.desk.holding() {
            return false;
        }
        for (at, velocity) in g.at.iter_mut().zip(g.velocity) {
            *at += velocity / f64::from(self.fps);
        }
        if g.carries {
            self.desk.drag(g.at, self.now);
        } else {
            self.snow.set_pointer(self.now, g.at);
        }
        g.frames -= 1;
        if g.frames > 0 {
            self.gesture = Some(g);
        } else if g.carries && self.rng.one_in(8) {
            self.desk.cancel_drag(self.now);
        } else if g.carries {
            self.desk.release(self.now);
        }
        true
    }

    fn act(&mut self, action: Action) {
        let [width, height] = self.size;
        let window = (!self.windows.is_empty()).then(|| self.rng.below(self.windows.len()));
        match (action, window) {
            (Action::Open, _) => {
                if self.windows.len() + self.minimised.len() < WINDOWS {
                    self.opened += 1;
                    self.show(self.opened);
                }
            }
            (Action::Close, Some(i)) => _ = self.windows.remove(i),
            (Action::Move, Some(i)) => {
                let by = [
                    self.rng.between(-120.0, 120.0),
                    self.rng.between(-80.0, 80.0),
                ];
                self.move_window(i, by);
            }
            (Action::Fling, Some(i)) => self.fling(i),
            (Action::Resize, Some(i)) => {
                let by = [
                    self.rng.between(-240.0, 260.0),
                    self.rng.between(-120.0, 120.0),
                ];
                let from_left = self.rng.one_in(2);
                let w = &mut self.windows[i];
                let right = w.frame.x + w.frame.width;
                w.frame.width = (w.frame.width + by[0]).max(60.0);
                w.frame.height = (w.frame.height + by[1]).max(30.0);
                if from_left {
                    w.frame.x = right - w.frame.width;
                }
                w.seen = self.now;
            }
            (Action::Restack, Some(i)) => self.windows.swap(0, i),
            (Action::Float, Some(i)) => {
                let id = self.windows[i].id;
                match self.panels.iter().position(|&p| p == id) {
                    Some(at) => _ = self.panels.remove(at),
                    None => self.panels.push(id),
                }
                self.snow.set_panels(&self.panels);
            }
            (Action::Minimise, Some(i)) => self.minimised.push(self.windows.remove(i).id),
            (Action::Restore, _) => {
                if let Some(id) = self.minimised.pop() {
                    if self.rng.one_in(2) {
                        self.show(id);
                    } else {
                        self.snow.spill(id);
                    }
                }
            }
            (Action::Dock, _) => {
                let (long, thick) = (self.rng.between(360.0, 1_100.0), 70.0);
                let dock = match self.rng.below(4) {
                    0 => None,
                    1 => Some(Rect::new(0.0, 60.0, thick, height - 120.0)),
                    _ => Some(Rect::new((width - long) / 2.0, height - thick, long, thick)),
                };
                self.snow.set_dock(dock);
            }
            (Action::Point, _) => {
                if self.rng.one_in(6) {
                    self.snow.hide_pointer();
                } else {
                    let at = [self.rng.between(0.0, width), self.rng.between(0.0, height)];
                    self.snow.set_pointer(self.now, at);
                }
            }
            (Action::Sweep, _) => self.sweep(),
            (Action::MakeSnowball, _) => {
                let x = self.rng.between(0.0, width);
                let visible = object_windows(self.layer, &self.windows);
                let made = self.desk.make_snowball(x, self.snow.dock(), visible, false);
                if made.is_ok() {
                    self.taken += SNOWBALL_AREA;
                }
            }
            (Action::Grab, _) => self.grab(),
            (Action::Snowman, _) => {
                let visible = object_windows(self.layer, &self.windows);
                if self.rng.one_in(4) {
                    _ = self.desk.separate_snowman(self.snow.dock(), visible);
                } else {
                    _ = self.desk.stack_snowballs(self.snow.dock(), visible);
                }
            }
            (Action::Clear, _) => {
                if self.desk.count() > BALLS / 2 {
                    self.taken = self.snow_out() - self.packed();
                    self.desk.clear();
                }
            }
            (Action::Settings, _) => self.change_settings(),
            (Action::Sleep, _) => self.now += self.rng.pick(&[5.0, 600.0, 86_400.0]),
            _ => {}
        }
    }

    fn show(&mut self, id: u32) {
        let [width, height] = self.size;
        let frame = Rect::new(
            self.rng.between(-200.0, width - 80.0),
            self.rng.between(24.0, height - 120.0),
            self.rng.pick(&[90.0, 240.0, 480.0, 2_240.0]),
            self.rng.pick(&[45.0, 160.0, 320.0]),
        );
        let seen = self.now;
        self.windows.insert(0, Window { id, frame, seen });
    }

    fn move_window(&mut self, i: usize, by: [f64; 2]) {
        let w = &mut self.windows[i];
        w.frame.x += by[0];
        w.frame.y = (w.frame.y + by[1]).max(0.0);
        w.seen = self.now;
    }

    /// A fast drag, read several times between two frames.
    fn fling(&mut self, i: usize) {
        let by = [self.rng.between(-40.0, 40.0), self.rng.between(-28.0, 8.0)];
        let mut readings = Vec::new();
        for _ in 0..10 {
            self.now += 0.017;
            self.move_window(i, by);
            readings.push(self.windows[i]);
        }
        self.snow.track(&readings);
    }

    fn sweep(&mut self) {
        let [width, height] = self.size;
        let floor = Rect::new(0.0, height, width, 0.0);
        let pile = match shelf(self.snow.dock(), height) {
            Some(dock) if self.rng.one_in(3) => dock,
            _ => floor,
        };
        let at = [
            pile.x + self.rng.between(0.2, 0.8) * pile.width,
            pile.y - 2.0,
        ];
        let speed = self.rng.between(200.0, 480.0) * self.rng.pick(&[-1.0, 1.0]);
        self.snow.set_pointer(self.now, at);
        self.gesture = Some(Gesture {
            carries: false,
            at,
            velocity: [speed, 0.0],
            frames: self.rng.below(self.fps as usize) as u32 + 1,
        });
    }

    fn grab(&mut self) {
        let balls: Vec<_> = self.desk.balls().collect();
        if balls.is_empty() || self.desk.holding() {
            return;
        }
        let heads = self.desk.snowman_heads();
        let ball = if heads != 0 && self.rng.one_in(2) {
            // The head comes off on its own. The ball below brings it along.
            balls[heads.trailing_zeros() as usize - 1]
        } else {
            self.rng.pick(&balls)
        };
        let at = [ball.x, ball.center_y()];
        if self.desk.grab(at, self.now) {
            let up = self.rng.pick(&[0.0, -1_500.0]);
            self.gesture = Some(Gesture {
                carries: true,
                at,
                velocity: [self.rng.between(-900.0, 900.0), up],
                frames: self.rng.below(12) as u32 + 2,
            });
        }
    }

    fn change_settings(&mut self) {
        let (rng, snow) = (&mut self.rng, &mut self.snow);
        self.fps = rng.pick(&FRAME_RATES);
        self.layer = rng.pick(&[ObjectLayer::Behind, ObjectLayer::Moving, ObjectLayer::Front]);
        snow.set_fps(self.fps as f32);
        snow.set_density(rng.pick(&DENSITIES).1);
        snow.set_wind(rng.pick(&WINDS).1);
        snow.set_power_scale(rng.pick(&[0.0, 0.25, 0.5, 1.0]));
        snow.set_reduce_motion(rng.one_in(3));
        snow.set_clean_windows(rng.one_in(4));
        snow.set_snowman_style(rng.pick(&[
            SnowmanStyle::Plain,
            SnowmanStyle::TopHat,
            SnowmanStyle::Beanie,
        ]));
    }

    fn check(&self) -> Result<(), &'static str> {
        let p = self.snow.params();
        let rule = |holds: bool, broken| if holds { Ok(()) } else { Err(broken) };

        rule(all_finite(p), "a parameter is not a number")?;
        rule(
            all_finite(&self.snow.shatter_frame().deposits),
            "a deposit is not a number",
        )?;
        rule(p.count as usize <= MAX_PARTICLES, "too many flakes")?;
        rule(p.ball_count as usize <= BALLS, "too many balls")?;

        let mut piles: Vec<_> = self.snow.piles().map(|(id, slot, _)| (id, slot)).collect();
        rule(
            piles.iter().all(|&(_, slot)| (1..DOCK).contains(&slot)),
            "a window owns the floor or the Dock",
        )?;
        rule(
            piles.iter().all(|(id, _)| !self.panels.contains(id)),
            "a panel has a pile",
        )?;
        piles.sort_unstable();
        rule(
            piles.windows(2).all(|w| w[0].0 != w[1].0),
            "a window has two piles",
        )?;

        let [width, height] = self.size;
        for b in self.desk.balls() {
            rule(all_finite(&b), "a ball is not a number")?;
            rule(
                (NEW_RADIUS..=MAX_RADIUS).contains(&b.r),
                "a ball has an impossible size",
            )?;
            let slack = 1e-3;
            rule(
                b.x >= b.r - slack && b.x <= width - b.r + slack && b.y + b.r <= height + slack,
                "a ball left the screen",
            )?;
        }

        let extra = self.snow_out() - self.taken;
        rule(extra < ROUNDING, "snow came from nowhere")?;
        // With every ball in use, a clump in the making can't be drawn.
        let unseen = if self.snow.has_active_shatter() {
            f64::INFINITY
        } else if self.desk.count() == BALLS {
            SNOWBALL_AREA
        } else {
            0.0
        };
        rule(extra > -ROUNDING - unseen, "snow disappeared")
    }

    /// Snow in balls and in the clump being gathered, and all that went back to the piles.
    fn snow_out(&self) -> f64 {
        let p = self.snow.params();
        let clump = p.balls[..p.ball_count as usize]
            .get(self.desk.count())
            .map_or(0.0, |ball| ball_snow_area(ball[2].into()));
        self.packed() + clump + self.returned
    }

    fn packed(&self) -> f64 {
        self.desk.balls().map(|b| ball_snow_area(b.r)).sum()
    }

    /// Everything that can be seen from outside. Floats print exactly.
    fn state(&self) -> String {
        let piles: Vec<_> = self.snow.piles().collect();
        let balls: Vec<_> = self.desk.balls().collect();
        format!("{:?} {piles:?} {balls:?}", self.snow.params())
    }
}

/// A new field is covered as soon as it exists.
fn all_finite(value: &impl std::fmt::Debug) -> bool {
    let text = format!("{value:?}");
    !text
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| matches!(word, "NaN" | "inf"))
}

/// As `Surface` has it.
fn column_width(surface: f32) -> f64 {
    f64::from((surface / effects_render::COLS as f32).max(2.0))
}

fn area(units: u32, column_width: f64) -> f64 {
    f64::from(units) / 256.0 * column_width
}

fn run(seed: u64) -> World {
    let mut world = World::new(seed);
    let mut recent = VecDeque::from([Action::Nothing; 12]);
    for frame in 0..FRAMES {
        recent.pop_front();
        recent.push_back(world.frame());
        if let Err(broken) = world.check() {
            panic!("seed {seed}, frame {frame}: {broken}, after {recent:?}");
        }
    }
    world
}

#[test]
fn a_random_desktop_keeps_the_rules() {
    let mut total = Tally::default();
    for seed in 1..=SEEDS {
        let Tally {
            gathered,
            crumbled,
            rolled,
            shattered,
            evicted,
        } = run(seed).tally;
        total.gathered += gathered;
        total.crumbled += crumbled;
        total.rolled += rolled;
        total.shattered += shattered;
        total.evicted += evicted;
    }
    // Rules that were never put to the test would hold as well.
    assert!(total.gathered > 20, "{total:?}");
    assert!(total.crumbled > 200, "{total:?}");
    assert!(total.rolled > 100, "{total:?}");
    assert!(total.shattered > 10, "{total:?}");
    assert!(total.evicted > 1_000, "{total:?}");
}

#[test]
fn the_same_seed_gives_the_same_desktop() {
    for seed in 1..=4 {
        assert!(run(seed).state() == run(seed).state(), "seed {seed}");
    }
}
