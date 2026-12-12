//! Desktop objects: snowballs rolled along the floor and stacked into snowmen, kept between launches.
//! Coordinates are a screen's points, origin top-left, y down; the floor is the screen's bottom edge.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Balls on one screen at most; mirrors `BALLS` in snow.wgsl.
pub const BALLS: usize = 24;
/// Balls in a snowman at most.
pub const STACK: usize = 3;
/// A new snowball's radius, and the largest rolling makes, in points.
pub const NEW_RADIUS: f64 = 8.0;
pub const MAX_RADIUS: f64 = 60.0;
/// Share of the scooped snow's area a rolling ball gains: loose snow packs down.
const PACK: f64 = 0.7;
/// A rolling ball picks up the snow this far either side of where it touches the floor, as a share
/// of its radius.
const CONTACT: f64 = 0.3;
/// Points per second squared, as for thrown clumps of snow.
const GRAVITY: f64 = 1800.0;
/// A throw's speed is measured over this many seconds of the pointer's path, and is at most
/// `THROW_MAX`; a pointer still for `THROW_STILL` throws nothing.
const THROW_SPAN: f64 = 0.06;
const THROW_STILL: f64 = 0.05;
const THROW_MAX: f64 = 1500.0;
/// Share of its speed a ball keeps bouncing off a screen edge.
const BOUNCE: f64 = 0.3;
/// How far the balls of a snowman sink into each other, as a share of the smaller radius.
const NESTLE: f64 = 0.15;
/// The pointer takes hold of a ball within this many points of its edge; held no higher than
/// `LIFT` above the floor, it stays on it.
const GRIP: f64 = 2.0;
const LIFT: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ball {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    /// Radians rolled, so that the snow's texture turns with it.
    pub spin: f64,
}

/// Balls, bottom first; more than one make a snowman.
#[derive(Clone, Debug)]
struct Object {
    id: u64,
    balls: Vec<Ball>,
    /// Some while it flies.
    vel: Option<[f64; 2]>,
}

impl Object {
    /// Stacks the balls above the bottom one onto it.
    fn stack(&mut self) {
        for i in 1..self.balls.len() {
            let below = self.balls[i - 1];
            let ball = &mut self.balls[i];
            ball.x = below.x;
            ball.y = below.y - below.r - ball.r + NESTLE * ball.r.min(below.r);
        }
    }

    fn widest(&self) -> f64 {
        self.balls.iter().map(|b| b.r).fold(0.0, f64::max)
    }

    fn bottom(&self) -> Ball {
        self.balls[0]
    }

    fn top(&self) -> Ball {
        self.balls[self.balls.len() - 1]
    }
}

struct Hold {
    id: u64,
    /// From the pointer to the bottom ball's centre.
    offset: [f64; 2],
    /// The pointer's recent readings: when, and where.
    trail: VecDeque<(f64, [f64; 2])>,
}

/// An object as it is kept: where it stands on the floor, and its balls' radii bottom first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub x: f64,
    pub radii: Vec<f64>,
}

/// Every screen's objects as kept between launches, by screen key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Objects {
    pub screens: BTreeMap<String, Vec<Saved>>,
}

impl Objects {
    /// Missing or unreadable, there are none.
    pub fn load(path: &Path) -> Self {
        crate::load_json(path).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::save_json(path, self)
    }
}

/// One screen's objects.
pub struct Desk {
    objects: Vec<Object>,
    width: f64,
    floor: f64,
    next_id: u64,
    hold: Option<Hold>,
    /// Where a ball rolled along the floor since the last frame, and which.
    scoop: Option<[f64; 2]>,
    roller: Option<u64>,
    /// Something changed that is kept and has come to rest since `saved` was last taken.
    unsaved: bool,
}

impl Desk {
    /// A screen of `width` by `height` points, with the objects kept for it.
    pub fn new(width: f64, height: f64, saved: &[Saved]) -> Self {
        let mut desk = Self {
            objects: Vec::new(),
            width,
            floor: height,
            next_id: 0,
            hold: None,
            scoop: None,
            roller: None,
            unsaved: false,
        };
        for s in saved.iter().filter(|s| !s.radii.is_empty()) {
            let balls = s.radii.iter().take(STACK).map(|&r| Ball {
                x: s.x,
                y: 0.0,
                r: r.clamp(1.0, MAX_RADIUS),
                spin: 0.0,
            });
            if desk.count() + s.radii.len().min(STACK) > BALLS {
                break;
            }
            desk.place(balls.collect());
        }
        desk.unsaved = false;
        desk
    }

    fn place(&mut self, balls: Vec<Ball>) {
        let id = self.next_id;
        self.next_id += 1;
        let mut object = Object {
            id,
            balls,
            vel: None,
        };
        self.rest(&mut object);
        self.objects.push(object);
        self.unsaved = true;
    }

    /// Puts an object on the floor, inside the screen.
    fn rest(&self, object: &mut Object) {
        let r = object.widest();
        let b = &mut object.balls[0];
        b.x = b.x.clamp(r, (self.width - r).max(r));
        b.y = self.floor - b.r;
        object.vel = None;
        object.stack();
    }

    /// The screen changed size: objects move inside it and onto its floor.
    pub fn fit(&mut self, width: f64, height: f64) {
        if (width, height) == (self.width, self.floor) {
            return;
        }
        (self.width, self.floor) = (width, height);
        let mut objects = std::mem::take(&mut self.objects);
        for o in &mut objects {
            self.rest(o);
        }
        self.objects = objects;
        self.hold = None;
    }

    fn count(&self) -> usize {
        self.objects.iter().map(|o| o.balls.len()).sum()
    }

    /// A new snowball on the floor at `x`; none if the screen has all the balls it may.
    pub fn add(&mut self, x: f64) -> bool {
        if self.count() >= BALLS {
            return false;
        }
        self.place(vec![Ball {
            x,
            y: 0.0,
            r: NEW_RADIUS,
            spin: 0.0,
        }]);
        true
    }

    pub fn clear(&mut self) {
        self.objects.clear();
        self.hold = None;
        self.unsaved = true;
    }

    /// Every ball, in drawing order.
    pub fn balls(&self) -> impl Iterator<Item = Ball> + '_ {
        self.objects.iter().flat_map(|o| o.balls.iter().copied())
    }

    /// The object and ball under `at`, the one drawn last first.
    fn under(&self, at: [f64; 2]) -> Option<(usize, usize)> {
        self.objects.iter().enumerate().rev().find_map(|(i, o)| {
            o.balls
                .iter()
                .rposition(|b| (at[0] - b.x).hypot(at[1] - b.y) <= b.r + GRIP)
                .map(|j| (i, j))
        })
    }

    /// The ball under `at`.
    pub fn ball_at(&self, at: [f64; 2]) -> Option<Ball> {
        self.under(at).map(|(i, j)| self.objects[i].balls[j])
    }

    pub fn holding(&self) -> bool {
        self.hold.is_some()
    }

    /// Takes hold of the ball under `at`, read at `seen` seconds, with the balls stacked on it.
    pub fn grab(&mut self, at: [f64; 2], seen: f64) -> bool {
        let Some((i, j)) = self.under(at) else {
            return false;
        };
        let mut object = self.objects.remove(i);
        let rest = Object {
            id: object.id,
            balls: object.balls.drain(..j).collect(),
            vel: object.vel,
        };
        if !rest.balls.is_empty() {
            object.id = self.next_id;
            self.next_id += 1;
            self.objects.push(rest);
        }
        object.vel = None;
        let b = object.bottom();
        self.hold = Some(Hold {
            id: object.id,
            offset: [b.x - at[0], b.y - at[1]],
            trail: VecDeque::from([(seen, at)]),
        });
        self.objects.push(object);
        true
    }

    /// Moves what is held with the pointer, which is at `at` at `seen` seconds. A lone ball pressed
    /// to the floor rolls, picking up the snow it passes.
    pub fn drag(&mut self, at: [f64; 2], seen: f64) {
        let Some(hold) = &mut self.hold else {
            return;
        };
        hold.trail.push_back((seen, at));
        while hold.trail.len() > 2 && seen - hold.trail[1].0 > THROW_SPAN {
            hold.trail.pop_front();
        }
        let (id, offset) = (hold.id, hold.offset);
        let (width, floor) = (self.width, self.floor);
        let Some(object) = self.objects.iter_mut().find(|o| o.id == id) else {
            return;
        };
        let r = object.widest();
        let before = object.bottom();
        let lone = object.balls.len() == 1;
        let b = &mut object.balls[0];
        b.x = (at[0] + offset[0]).clamp(r, (width - r).max(r));
        let pressed = at[1] + offset[1] >= floor - b.r - LIFT;
        b.y = if pressed {
            floor - b.r
        } else {
            at[1] + offset[1]
        };
        if pressed && lone && b.x != before.x {
            b.spin += (b.x - before.x) / b.r;
            let reach = CONTACT * b.r;
            let path = [before.x.min(b.x) - reach, before.x.max(b.x) + reach];
            self.scoop = Some(match self.scoop {
                Some(s) => [s[0].min(path[0]), s[1].max(path[1])],
                None => path,
            });
            self.roller = Some(id);
        }
        object.stack();
    }

    /// Lets go at `seen` seconds: what was held flies on at the pointer's speed and falls.
    pub fn release(&mut self, seen: f64) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        let (t0, a) = hold.trail[0];
        let (t1, b) = hold.trail[hold.trail.len() - 1];
        let vel = if seen - t1 > THROW_STILL || t1 <= t0 {
            [0.0; 2]
        } else {
            let v = [(b[0] - a[0]) / (t1 - t0), (b[1] - a[1]) / (t1 - t0)];
            let speed = v[0].hypot(v[1]);
            let scale = if speed > THROW_MAX {
                THROW_MAX / speed
            } else {
                1.0
            };
            [v[0] * scale, v[1] * scale]
        };
        let floor = self.floor;
        if let Some(object) = self.objects.iter_mut().find(|o| o.id == hold.id) {
            let b = object.bottom();
            let grounded = b.y >= floor - b.r && vel[1] >= 0.0;
            object.vel = Some(if grounded { [0.0; 2] } else { vel });
        }
    }

    /// Where a ball rolled along the floor since the last call: from x to x.
    pub fn take_scoop(&mut self) -> Option<[f64; 2]> {
        self.scoop.take()
    }

    /// The rolling ball grows by the snow it scooped, `area` square points.
    pub fn gain(&mut self, area: f64) {
        if area <= 0.0 {
            return;
        }
        let Some(object) = self.objects.iter_mut().find(|o| Some(o.id) == self.roller) else {
            return;
        };
        let b = &mut object.balls[0];
        let r = (b.r * b.r + PACK * area / std::f64::consts::PI)
            .sqrt()
            .min(MAX_RADIUS);
        b.y -= r - b.r;
        b.r = r;
        object.stack();
        self.unsaved = true;
    }

    /// Advances what flies by `dt` seconds. Returns whether there is a change to keep: everything
    /// that changed has come to rest.
    pub fn step(&mut self, dt: f64) -> bool {
        let flying: Vec<u64> = self
            .objects
            .iter()
            .filter(|o| o.vel.is_some())
            .map(|o| o.id)
            .collect();
        for id in flying {
            if let Some(i) = self.objects.iter().position(|o| o.id == id) {
                self.unsaved |= self.fly(i, dt);
            }
        }
        let settled = self.hold.is_none() && self.objects.iter().all(|o| o.vel.is_none());
        let save = self.unsaved && settled;
        if save {
            self.unsaved = false;
        }
        save
    }

    /// Moves object `i` if it flies; returns whether it landed. Landing on a ball at least as large,
    /// with room in the stack, it joins that snowman; otherwise it falls past.
    fn fly(&mut self, i: usize, dt: f64) -> bool {
        let Some(mut vel) = self.objects[i].vel else {
            return false;
        };
        let (width, floor) = (self.width, self.floor);
        let object = &mut self.objects[i];
        let r = object.widest();
        vel[1] += GRAVITY * dt;
        let b = &mut object.balls[0];
        b.x += vel[0] * dt;
        b.y += vel[1] * dt;
        if b.x < r || b.x > width - r {
            b.x = b.x.clamp(r, (width - r).max(r));
            vel[0] = -vel[0] * BOUNCE;
        }
        object.vel = Some(vel);
        object.stack();
        let falling = object.bottom();
        let size = object.balls.len();
        if falling.y >= floor - falling.r {
            let mut object = self.objects[i].clone();
            self.rest(&mut object);
            self.objects[i] = object;
            return true;
        }
        if vel[1] <= 0.0 {
            return false;
        }
        let landing = self.objects.iter().enumerate().find_map(|(k, o)| {
            let top = o.top();
            let touching = (falling.x - top.x).hypot(falling.y - top.y) < falling.r + top.r;
            (k != i && o.vel.is_none() && touching && falling.y < top.y).then_some((k, top))
        });
        let Some((k, top)) = landing else {
            return false;
        };
        if self.objects[k].balls.len() + size <= STACK && falling.r <= top.r {
            let object = self.objects.remove(i);
            let k = if k > i { k - 1 } else { k };
            let lower = &mut self.objects[k];
            lower.balls.extend(object.balls);
            lower.stack();
            let snowman = self.objects.remove(k);
            self.objects.push(snowman);
            return true;
        }
        let side = if falling.x >= top.x { 1.0 } else { -1.0 };
        let object = &mut self.objects[i];
        object.balls[0].x = top.x + side * (falling.r + top.r);
        object.stack();
        false
    }

    /// The objects as kept: each standing on the floor where it is.
    pub fn saved(&self) -> Vec<Saved> {
        self.objects
            .iter()
            .map(|o| Saved {
                x: o.bottom().x,
                radii: o.balls.iter().map(|b| b.r).collect(),
            })
            .collect()
    }
}

/// Every screen's objects, by screen key; screens not seen yet keep theirs in `kept`.
#[derive(Default)]
pub struct Desks {
    path: Option<PathBuf>,
    kept: Objects,
    desks: Vec<(String, Desk)>,
}

impl Desks {
    /// Loads the objects kept in `objects.json` beside the settings at `path`; without a path there
    /// are none and nothing is saved.
    pub fn load(path: Option<PathBuf>) -> Self {
        let path = path.map(|p| p.with_file_name("objects.json"));
        let kept = path.as_deref().map(Objects::load).unwrap_or_default();
        Self {
            path,
            kept,
            desks: Vec::new(),
        }
    }

    /// Runs `f` on the desk of screen `key`, which is `size` points.
    pub fn desk<T>(&mut self, key: &str, size: [f64; 2], f: impl FnOnce(&mut Desk) -> T) -> T {
        let i = match self.desks.iter().position(|(k, _)| k == key) {
            Some(i) => i,
            None => {
                let kept = self.kept.screens.remove(key).unwrap_or_default();
                let desk = Desk::new(size[0], size[1], &kept);
                self.desks.push((key.to_owned(), desk));
                self.desks.len() - 1
            }
        };
        let desk = &mut self.desks[i].1;
        desk.fit(size[0], size[1]);
        f(desk)
    }

    /// What to write: kept objects merged with every live desk's saved ones, empty screens dropped.
    pub fn to_save(&self) -> Option<(PathBuf, Objects)> {
        let path = self.path.clone()?;
        let mut objects = self.kept.clone();
        for (key, desk) in &self.desks {
            objects.screens.insert(key.clone(), desk.saved());
        }
        objects.screens.retain(|_, saved| !saved.is_empty());
        Some((path, objects))
    }

    /// Takes every object off every screen.
    pub fn clear(&mut self) {
        self.kept = Objects::default();
        for (_, desk) in &mut self.desks {
            desk.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 30.0;

    fn desk() -> Desk {
        Desk::new(800.0, 500.0, &[])
    }

    fn settle(desk: &mut Desk) -> bool {
        (0..300).any(|_| desk.step(DT))
    }

    /// Drags the ball under `from` to `to` over `secs`, at 120 readings a second, then lets go.
    fn drag(desk: &mut Desk, from: [f64; 2], to: [f64; 2], secs: f64) {
        assert!(desk.grab(from, 0.0));
        let n = (secs * 120.0) as usize;
        for k in 1..=n {
            let t = k as f64 / n as f64;
            let at = [
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            ];
            desk.drag(at, secs * t);
        }
        desk.release(secs);
    }

    #[test]
    fn a_new_snowball_stands_on_the_floor_inside_the_screen() {
        let mut desk = desk();
        assert!(desk.add(400.0));
        assert!(desk.add(2.0));
        let balls: Vec<Ball> = desk.balls().collect();
        assert_eq!(balls[0].y, 500.0 - NEW_RADIUS);
        assert_eq!(balls[1].x, NEW_RADIUS);
        for _ in 2..BALLS {
            assert!(desk.add(100.0));
        }
        assert!(!desk.add(100.0));
    }

    #[test]
    fn rolling_along_the_floor_scoops_and_grows() {
        let mut desk = desk();
        desk.add(100.0);
        let at = [100.0, 500.0 - NEW_RADIUS];
        assert!(desk.grab(at, 0.0));
        desk.drag([300.0, at[1] + 20.0], 0.5);
        let scoop = desk.take_scoop().expect("rolled");
        assert!(scoop[0] < 100.0 && scoop[1] > 300.0);
        assert_eq!(desk.take_scoop(), None);
        let ball = desk.balls().next().unwrap();
        assert_eq!(ball.y, 500.0 - NEW_RADIUS);
        assert!((ball.spin - 200.0 / NEW_RADIUS).abs() < 1e-9);
        // 200 pt of 2 pt deep snow.
        desk.gain(400.0);
        let grown = desk.balls().next().unwrap();
        let r = (NEW_RADIUS.powi(2) + PACK * 400.0 / std::f64::consts::PI).sqrt();
        assert!((grown.r - r).abs() < 1e-9);
        assert_eq!(grown.y, 500.0 - grown.r);
        desk.gain(1e9);
        assert_eq!(desk.balls().next().unwrap().r, MAX_RADIUS);
    }

    #[test]
    fn a_ball_carried_through_the_air_neither_rolls_nor_scoops() {
        let mut desk = desk();
        desk.add(100.0);
        assert!(desk.grab([100.0, 492.0], 0.0));
        desk.drag([100.0, 300.0], 0.2);
        desk.drag([300.0, 300.0], 0.4);
        assert_eq!(desk.take_scoop(), None);
        assert_eq!(desk.balls().next().unwrap().spin, 0.0);
    }

    #[test]
    fn a_ball_let_go_in_the_air_falls_to_the_floor_and_is_kept() {
        let mut desk = desk();
        desk.add(100.0);
        assert!(desk.step(DT));
        drag(&mut desk, [100.0, 492.0], [400.0, 200.0], 0.5);
        assert!(!desk.step(DT));
        assert!(settle(&mut desk));
        let ball = desk.balls().next().unwrap();
        assert_eq!(ball.y, 500.0 - NEW_RADIUS);
        assert!(
            ball.x > 400.0,
            "flies on at the pointer's speed: {}",
            ball.x
        );
        assert_eq!(
            desk.saved(),
            [Saved {
                x: ball.x,
                radii: vec![NEW_RADIUS]
            }]
        );
    }

    #[test]
    fn a_ball_held_still_before_letting_go_drops_straight_down() {
        let mut desk = desk();
        desk.add(100.0);
        assert!(desk.grab([100.0, 492.0], 0.0));
        desk.drag([400.0, 200.0], 0.1);
        desk.release(0.5);
        settle(&mut desk);
        assert_eq!(desk.balls().next().unwrap().x, 400.0);
    }

    #[test]
    fn a_thrown_ball_bounces_off_the_screen_edge() {
        let mut desk = desk();
        desk.add(700.0);
        drag(&mut desk, [700.0, 492.0], [780.0, 300.0], 0.05);
        settle(&mut desk);
        // Thrown right, it comes back off the edge.
        let ball = desk.balls().next().unwrap();
        assert!(ball.x < 780.0 && ball.x > NEW_RADIUS, "{}", ball.x);
    }

    /// A big ball at 200, and a smaller one dropped onto it from above.
    fn dropped_on_big(small: f64) -> Desk {
        let mut desk = Desk::new(
            800.0,
            500.0,
            &[
                Saved {
                    x: 200.0,
                    radii: vec![30.0],
                },
                Saved {
                    x: 500.0,
                    radii: vec![small],
                },
            ],
        );
        assert!(desk.grab([500.0, 500.0 - small], 0.0));
        desk.drag([205.0, 300.0], 0.1);
        desk.release(0.5);
        settle(&mut desk);
        desk
    }

    #[test]
    fn a_smaller_ball_dropped_on_a_larger_one_makes_a_snowman() {
        let desk = dropped_on_big(20.0);
        assert_eq!(
            desk.saved(),
            [Saved {
                x: 200.0,
                radii: vec![30.0, 20.0]
            }]
        );
        let balls: Vec<Ball> = desk.balls().collect();
        assert_eq!(balls[1].x, 200.0);
        assert_eq!(balls[1].y, 470.0 - 30.0 - 20.0 + NESTLE * 20.0);
    }

    #[test]
    fn a_larger_ball_falls_past_a_smaller_one() {
        let desk = dropped_on_big(40.0);
        let saved = desk.saved();
        assert_eq!(saved.len(), 2);
        assert!(saved[1].x >= 200.0 + 30.0 + 40.0 - 1e-9, "{saved:?}");
    }

    #[test]
    fn a_snowman_has_three_balls_at_most_and_comes_apart_where_grabbed() {
        let mut desk = Desk::new(
            800.0,
            500.0,
            &[
                Saved {
                    x: 200.0,
                    radii: vec![30.0, 20.0, 12.0],
                },
                Saved {
                    x: 500.0,
                    radii: vec![8.0],
                },
            ],
        );
        assert!(desk.grab([500.0, 492.0], 0.0));
        desk.drag([200.0, 200.0], 0.1);
        desk.release(0.5);
        settle(&mut desk);
        assert_eq!(desk.saved().len(), 2);
        // The middle ball, with the head on it.
        let middle = desk.balls().nth(1).unwrap();
        assert!(desk.grab([middle.x, middle.y], 0.0));
        desk.drag([600.0, 400.0], 0.1);
        desk.release(0.5);
        settle(&mut desk);
        let mut saved = desk.saved();
        saved.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(
            saved[0],
            Saved {
                x: 200.0,
                radii: vec![30.0]
            }
        );
        assert_eq!(
            saved.iter().find(|s| s.radii.len() == 2).unwrap().radii,
            [20.0, 12.0]
        );
    }

    #[test]
    fn grabbing_misses_off_the_balls() {
        let mut desk = desk();
        desk.add(100.0);
        assert!(!desk.grab([100.0, 470.0], 0.0));
        assert!(!desk.holding());
        assert!(desk.ball_at([100.0 + NEW_RADIUS + 1.0, 492.0]).is_some());
    }

    #[test]
    fn objects_are_kept_by_screen_and_fit_a_resized_screen() {
        let path = std::env::temp_dir().join(format!("dw-objects-{}.json", std::process::id()));
        let mut desk = desk();
        desk.add(780.0);
        let mut objects = Objects::default();
        objects.screens.insert("a-b-c".into(), desk.saved());
        objects.save(&path).unwrap();
        let loaded = Objects::load(&path);
        assert_eq!(loaded, objects);
        let mut desk = Desk::new(800.0, 500.0, &loaded.screens["a-b-c"]);
        desk.fit(400.0, 300.0);
        let ball = desk.balls().next().unwrap();
        assert_eq!((ball.x, ball.y), (400.0 - NEW_RADIUS, 300.0 - NEW_RADIUS));
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Objects::load(&path), Objects::default());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn kept_objects_beyond_the_limit_are_left_out() {
        let saved = vec![
            Saved {
                x: 100.0,
                radii: vec![10.0, 8.0, 6.0, 4.0]
            };
            BALLS
        ];
        let desk = Desk::new(800.0, 500.0, &saved);
        assert_eq!(desk.saved()[0].radii.len(), STACK);
        assert!(desk.balls().count() <= BALLS);
    }

    #[test]
    fn kept_objects_for_an_unseen_screen_are_restored_when_first_seen() {
        let dir = std::env::temp_dir().join(format!("dw-desks-restore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let kept_saved = vec![Saved {
            x: 200.0,
            radii: vec![20.0],
        }];
        let mut objects = Objects::default();
        objects.screens.insert("unseen".into(), kept_saved.clone());
        objects.save(&dir.join("objects.json")).unwrap();

        let mut desks = Desks::load(Some(dir.join("settings.json")));
        assert_eq!(
            desks.desk("unseen", [800.0, 500.0], |d| d.saved()),
            kept_saved
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn to_save_merges_kept_and_live_screens_and_drops_empty_ones() {
        let dir = std::env::temp_dir().join(format!("dw-desks-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ball = vec![Saved {
            x: 200.0,
            radii: vec![20.0],
        }];
        let mut objects = Objects::default();
        objects.screens.insert("unseen".into(), ball.clone());
        objects.screens.insert("emptied".into(), ball.clone());
        objects.save(&dir.join("objects.json")).unwrap();

        let mut desks = Desks::load(Some(dir.join("settings.json")));
        desks.desk("emptied", [800.0, 500.0], |d| d.clear());
        desks.desk("live", [800.0, 500.0], |d| d.add(150.0));
        desks.desk("never_had", [800.0, 500.0], |_| ());

        let (path, saved) = desks.to_save().unwrap();
        assert_eq!(path, dir.join("objects.json"));
        assert_eq!(saved.screens.get("unseen"), Some(&ball));
        assert_eq!(
            saved.screens.get("live"),
            Some(&vec![Saved {
                x: 150.0,
                radii: vec![NEW_RADIUS],
            }])
        );
        assert!(!saved.screens.contains_key("emptied"));
        assert!(!saved.screens.contains_key("never_had"));

        assert_eq!(Desks::default().to_save(), None);
        assert_eq!(Desks::load(None).to_save(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn clear_empties_kept_and_live_desks() {
        let dir = std::env::temp_dir().join(format!("dw-desks-clear-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut objects = Objects::default();
        objects.screens.insert(
            "unseen".into(),
            vec![Saved {
                x: 200.0,
                radii: vec![20.0],
            }],
        );
        objects.save(&dir.join("objects.json")).unwrap();

        let mut desks = Desks::load(Some(dir.join("settings.json")));
        desks.desk("live", [800.0, 500.0], |d| d.add(100.0));
        desks.clear();

        assert!(desks.to_save().unwrap().1.screens.is_empty());
        assert!(desks.desk("live", [800.0, 500.0], |d| d.saved()).is_empty());
        assert!(
            desks
                .desk("unseen", [800.0, 500.0], |d| d.saved())
                .is_empty()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
