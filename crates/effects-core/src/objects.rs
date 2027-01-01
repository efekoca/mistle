//! Desktop objects: snowballs, snowmen, tree and Cozy Box.
//! Coordinates are a screen's points, origin top-left, y down; the floor is the screen's bottom edge.

mod cat;
mod cozy_box;
mod drop;
mod packing;
mod pickup;
mod placement;
pub mod play;
mod plow;
mod rock;
mod roll;
mod shove;
#[cfg(test)]
mod soft_tests;
mod tree;
mod undo;

pub use cat::{CAT_DRAG_THRESHOLD, CatCarry, CatCommand, CatTarget, Outline, PICTURE, SNOW_BINS};
pub(crate) use cozy_box::LEAP;
use packing::{Joint, Packing};
use play::CatBody;
pub use play::Splat;
pub use plow::{BITE, Blade};
pub use roll::Groove;
use roll::ROLL_MIN;
pub use shove::Body;
pub use tree::Flank;

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{ObjectLayer, Rect, Window, ipc::Snowballs, tr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitKind {
    Object { front: bool },
    Cat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitArea {
    pub rect: Rect,
    pub kind: HitKind,
}

/// What stands here but could not be drawn, as when memory is short. It takes no clicks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unseen {
    pub cat: bool,
    pub tree: bool,
    pub cozy_box: bool,
    pub balls: bool,
}

/// Where all but the cat stands. Settings and menus can change it while a frame is on its way.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    balls: Vec<Ball>,
    tree: Option<([f64; 2], f64)>,
    cozy_box: Option<[f64; 2]>,
}

/// Balls on one screen at most; mirrors `BALLS` in snow.wgsl.
pub const BALLS: usize = 24;
/// Balls in a snowman at most.
pub const STACK: usize = 3;
/// A new snowball's radius, and the largest rolling makes, in points.
pub const NEW_RADIUS: f64 = 8.0;
pub const MAX_RADIUS: f64 = 60.0;
/// Share of the scooped snow's area a rolling ball gains: loose snow packs down.
pub const PACK: f64 = 0.7;
/// Loose area needed for one hand-packed ball, in square points.
pub const SNOWBALL_AREA: f64 = std::f64::consts::PI * NEW_RADIUS * NEW_RADIUS / PACK;
/// Impact speed (points/second) at which a user-dropped or thrown snowman shatters into snow.
/// Equals a ~200.7 pt vertical drop from rest under `GRAVITY = 1800 pt/s²`.
pub const SHATTER_SPEED: f64 = 850.0;
/// Falling speed that breaks a single snowball, which is packed tighter: a ~277.8 pt drop.
pub const BALL_SHATTER_SPEED: f64 = 1000.0;

/// Loose heightfield snow area represented by a snowball of `radius`, in square points.
pub fn ball_snow_area(radius: f64) -> f64 {
    std::f64::consts::PI * radius * radius / PACK
}

fn packed_radius(radius: f64, area: f64) -> f64 {
    (radius * radius + PACK * area / std::f64::consts::PI)
        .sqrt()
        .min(MAX_RADIUS)
}

/// How far the pointer reaches into the ball it pushes, in points.
pub const TOUCH: f64 = 1.0;
/// A rolling ball picks up the snow this far either side of where it touches the floor, as a share
/// of its radius.
const CONTACT: f64 = 0.3;
/// Points per second squared, as for thrown clumps of snow.
pub const GRAVITY: f64 = 1800.0;
/// Share of horizontal throw speed kept as a brief snow roll on landing, capped below impact speed.
const LAND_ROLL: f64 = 0.35;
const LAND_ROLL_MAX: f64 = 235.0;
/// A throw's speed is measured over this many seconds of the pointer's path, and is at most
/// `THROW_MAX`; a pointer still for `THROW_STILL` throws nothing.
const THROW_SPAN: f64 = 0.06;
const THROW_STILL: f64 = 0.05;
const THROW_MAX: f64 = 1500.0;
/// The pointer takes hold of a ball within this many points of its edge; held no higher than
/// `LIFT` above the floor, it stays on it.
const GRIP: f64 = 2.0;
const LIFT: f64 = 4.0;

/// Why a menu request could not place a visible snowball.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementError {
    Full,
    NoRoom,
}

/// Why a keyboard stack request could not build onto a snowball.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackError {
    NeedSnowballs,
    NeedLoose,
    NeedSecond,
    TooBig,
    Full,
}

impl StackError {
    pub fn message(self) -> &'static str {
        match self {
            Self::NeedSnowballs => tr("Make two snowballs on this display first."),
            Self::NeedLoose => tr("Make a snowball on this display first."),
            Self::NeedSecond => tr("Make a second snowball on this display first."),
            Self::TooBig => tr("Only a smaller snowball can go on top."),
            Self::Full => tr("Snowmen can hold three snowballs at most."),
        }
    }
}

/// Why a keyboard separate request could not take a snowman apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeparateError {
    NoSnowman,
    NoRoom,
}

impl SeparateError {
    pub fn message(self) -> &'static str {
        match self {
            Self::NoSnowman => tr("There isn’t a snowman on this display."),
            Self::NoRoom => tr("Make some space along the bottom of the screen and try again."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ball {
    pub x: f64,
    /// Centre of the uncompressed ball. Its lower support stays fixed under load.
    pub y: f64,
    pub r: f64,
    /// Radians rolled, so that the snow's texture turns with it.
    pub spin: f64,
    packing: Packing,
    joint: Joint,
    /// Total height lost by the balls underneath this one.
    settlement: f64,
    spread: f64,
    grounded: bool,
    seed: f64,
}

impl Ball {
    fn new(x: f64, r: f64) -> Self {
        Self {
            x,
            y: 0.,
            r,
            spin: 0.,
            packing: Packing::default(),
            joint: Joint::default(),
            settlement: 0.,
            spread: 0.,
            grounded: false,
            seed: 0.,
        }
    }

    fn pack(&mut self, dt: f64, width: f64, above: f64, supported: bool, reduced: bool) {
        self.packing.step(dt, self.r, above, supported, reduced);
        // Only part of the lost height spreads sideways.
        let room = (self.x.min(width - self.x) - self.r).max(0.);
        self.spread = (0.42 * self.r * self.packing.strain()).min(room);
    }

    fn material(id: u64, index: usize) -> f64 {
        let key = (id as u32)
            .wrapping_mul(STACK as u32)
            .wrapping_add(index as u32 + 1);
        f64::from(key.wrapping_mul(0x9e3779b9)) / 4294967296.
    }

    /// Rolls the ball to touch a pointer at `x` that pushes it in `direction`.
    pub fn push(&mut self, x: f64, direction: f64) {
        let x = x + direction * (self.r - TOUCH).max(0.);
        self.spin += (x - self.x) / self.r.max(0.5 * NEW_RADIUS);
        self.x = x;
    }

    pub fn center_y(self) -> f64 {
        self.y + self.settlement + self.r * self.packing.strain()
    }

    /// Half extents under load. The nominal radius still measures packed snow.
    pub fn axes(self) -> [f64; 2] {
        [self.r + self.spread, self.r * (1. - self.packing.strain())]
    }

    pub fn contact(self) -> f64 {
        if self.grounded {
            (self.packing.strain() * 18.).min(1.)
        } else {
            0.
        }
    }

    pub fn seed(self) -> f64 {
        self.seed
    }

    /// Distance from each centre to the joint, then the common half-width.
    pub fn seam_below(self, lower: Self) -> Option<[f64; 3]> {
        if self.joint.depth == 0. {
            return None;
        }
        // Equate the squared widths of the two deformed ellipses. The near
        // root in this form stays well-conditioned for equal aspect ratios.
        let [rx, ry] = self.axes();
        let [bx, by] = lower.axes();
        let d = lower.center_y() - self.center_y();
        let k = (rx * by / (ry * bx)).powi(2);
        let c = (d - by) * (d + by) + k * ry * ry;
        let y = c / (d + (d * d + (k - 1.) * c).max(0.).sqrt());
        let width = rx * (1. - (y / ry).powi(2)).max(0.).sqrt();
        Some([y, d - y, width])
    }

    fn contains(self, at: [f64; 2]) -> bool {
        let [rx, ry] = self.axes();
        let dx = (at[0] - self.x) / (rx + GRIP);
        let dy = (at[1] - self.center_y()) / (ry + GRIP);
        dx * dx + dy * dy <= 1.
    }
}

/// First contact along a falling ball's path with the upper half of a resting ball.
/// A single frame can span several ball diameters at low frame rates.
fn landing(start: Ball, end: Ball, top: Ball) -> Option<f64> {
    // Sweep against the combined semi-axes in circular coordinates.
    let [sx, sy] = start.axes();
    let [tx, ty] = top.axes();
    let reach = sy + ty;
    let scale = reach / (sx + tx);
    let (dx, dy) = ((end.x - start.x) * scale, end.y - start.y);
    let (x, y) = ((start.x - top.x) * scale, start.center_y() - top.center_y());
    if dy <= 0.0 || y >= 0.0 || y + dy < -reach {
        return None;
    }
    let gap = x * x + y * y - reach * reach;
    if gap <= 0.0 {
        return Some(0.0);
    }
    let approach = -(x * dx + y * dy);
    let travel = dx * dx + dy * dy;
    let discriminant = approach * approach - travel * gap;
    if approach <= 0.0 || discriminant < 0.0 {
        return None;
    }
    let t = (approach - discriminant.sqrt()) / travel;
    (t <= 1.0 && y + dy * t < 0.0).then_some(t)
}

/// Only a horizontal Dock at the bottom of this screen supports a ball.
pub fn shelf(dock: Option<Rect>, floor: f64) -> Option<Rect> {
    dock.filter(|d| d.width > d.height && d.y > 0.0 && d.y + d.height >= floor - 1.0)
}

/// Adding or removing a Dock item can shift its top by four points.
/// Compare with the original height so a retracting Dock cannot drift away.
pub fn support_moved(on_dock: bool, delta_y: f64) -> bool {
    delta_y.abs() > if on_dock { 4.0 } else { 2.0 }
}

/// Where something at `y` is `dt` later: its support lifts it at once, but it falls to one that
/// left. `falling` is its speed.
pub(crate) fn settle(y: f64, falling: &mut f64, support: f64, dt: f64) -> f64 {
    *falling += GRAVITY * dt;
    let y = y + *falling * dt;
    if y < support {
        return y;
    }
    *falling = 0.;
    support
}

fn surface_at(ledge: Option<Rect>, floor: f64, x: f64) -> f64 {
    ledge
        .filter(|d| x >= d.x && x < d.x + d.width)
        .map_or(floor, |d| d.y)
}

/// Surface where a falling snowball or snowman shattered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShatterSurface {
    Floor,
    Dock,
    Window(u32),
}

/// Exact ball geometry at the moment of impact.
#[derive(Clone, Debug, PartialEq)]
pub struct ShatterBall {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub axes: [f64; 2],
    pub spin: f64,
    pub seed: f64,
    /// Distance from this ball's centre to the seam below it and that seam's half-width.
    pub seam_below: Option<[f64; 2]>,
}

/// Emitted when a user-dropped or thrown snowman or snowball hits a surface hard enough to break,
/// at `SHATTER_SPEED` or `BALL_SHATTER_SPEED` for a single ball, or stands in the snowplow's way.
#[derive(Clone, Debug, PartialEq)]
pub struct ShatterEvent {
    pub id: u64,
    pub surface: ShatterSurface,
    pub surface_y: f64,
    pub impact_x: f64,
    pub velocity: [f64; 2],
    pub impact_speed: f64,
    /// Time left in the current step after exact surface contact.
    pub remaining_dt: f64,
    /// Bottom-first balls at contact.
    pub balls: Vec<ShatterBall>,
    /// Broken by the snowplow, whose blade moves on at `velocity`.
    pub plowed: bool,
    pub reduce_motion: bool,
}

#[derive(Clone, Debug)]
pub(super) struct ShatterUndo {
    pub shatter_id: u64,
    pub saved: Saved,
    pub material: Vec<(f64, f64)>,
    pub plowed: bool,
}

struct ShatterImpact {
    t: f64,
    x: f64,
    vx: f64,
    vy: f64,
    speed: f64,
    surface: ShatterSurface,
    surface_y: f64,
    rank: u8,
    plowed: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Flight {
    vel: [f64; 2],
    /// True while sliding/rolling horizontally along the floor or Dock under snow friction.
    rolling: bool,
    /// A sweep still drives this ball, so it picks up snow instead of pressing a groove.
    pushed: bool,
    /// Set on pointer release, even for a drop from rest.
    released: bool,
    /// Only a real user release (not `cancel_drag` or Dock retraction) can shatter.
    user_released: bool,
    /// Resting x before the drag started, used by Undo after a shatter.
    origin_x: f64,
    /// A dragged head returned to its own base is still the same snowman.
    dragged_from: Option<u64>,
    aim: Option<u64>,
    touching_cat: bool,
    /// Rolling only to make way.
    nudged: bool,
}

impl Flight {
    // Stop accelerating at contact. A release already touching the support has no drop energy.
    fn down_speed(self, drop: f64) -> f64 {
        (self.vel[1].max(0.).powi(2) + 2. * GRAVITY * drop.max(0.)).sqrt()
    }
}

/// A roller can join a stack before the frame consumes its path.
#[derive(Clone, Copy)]
struct Scoop {
    path: [f64; 2],
    radius: f64,
    id: u64,
    ball: usize,
}

/// Balls, bottom first; more than one make a snowman.
#[derive(Clone, Debug)]
struct Object {
    id: u64,
    balls: Vec<Ball>,
    flight: Option<Flight>,
    /// Where the user left it, and where a narrower screen has put it since.
    displaced: Option<[f64; 2]>,
    /// Drawn in front of the cat.
    near: bool,
}

impl Object {
    /// The place to keep. A displaced object goes back once there is room, unless it has moved.
    fn kept_x(&self) -> f64 {
        let x = self.balls[0].x;
        self.displaced
            .filter(|&[_, put]| put == x)
            .map_or(x, |[left, _]| left)
    }

    fn displace(&mut self, left: f64) {
        let x = self.balls[0].x;
        self.displaced = (x != left).then_some([left, x]);
    }

    /// Stacks the balls above the bottom one onto it.
    fn stack(&mut self) {
        self.balls[0].settlement = 0.;
        for i in 1..self.balls.len() {
            let below = self.balls[i - 1];
            let ball = &mut self.balls[i];
            ball.x = below.x;
            ball.y = below.y - below.r - ball.r + ball.joint.depth;
            ball.settlement = below.settlement + 2. * below.r * below.packing.strain();
        }
    }

    fn pack(&mut self, dt: f64, width: f64, supported: bool, reduced: bool) {
        let mut above = 0.;
        for i in (0..self.balls.len()).rev() {
            let (below, from_here) = self.balls.split_at_mut(i);
            let b = &mut from_here[0];
            if supported && let Some(lower) = below.last() {
                b.joint.press(b.r.min(lower.r), above, dt, reduced);
            }
            b.pack(dt, width, above, supported, reduced);
            b.grounded = i == 0 && supported;
            above += b.r * b.r;
        }
        self.stack();
    }

    fn widest(&self) -> f64 {
        self.balls.iter().map(|b| b.r).fold(0.0, f64::max)
    }

    fn bottom(&self) -> Ball {
        self.balls[0]
    }

    fn meets(&self, r: &Rect) -> bool {
        self.balls.iter().any(|b| {
            let [rx, ry] = b.axes();
            r.intersects(&Rect::new(b.x - rx, b.center_y() - ry, 2. * rx, 2. * ry))
        })
    }

    /// Whether `other` can come to rest on top.
    fn carries(&self, other: &Object) -> bool {
        self.balls.len() + other.balls.len() <= STACK && other.bottom().r <= self.top().r
    }

    fn top(&self) -> Ball {
        self.balls[self.balls.len() - 1]
    }

    fn covered(&self, windows: &[Window]) -> bool {
        let base = self.bottom();
        windows.iter().any(|w| {
            let r = w.frame;
            r.contains([base.x, base.y])
                || self.balls[1..].iter().any(|b| {
                    let dx = b.x - b.x.clamp(r.x, r.x + r.width);
                    // Leave room for the head to rise again as the impact subsides.
                    let free = b.y - b.y.clamp(r.y, r.y + r.height);
                    let y = b.center_y();
                    let dy = y - y.clamp(r.y, r.y + r.height);
                    let [rx, ry] = b.axes();
                    dx * dx + free * free < b.r * b.r || (dx / rx).powi(2) + (dy / ry).powi(2) < 1.
                })
        })
    }
}

enum Hold {
    Balls {
        id: u64,
        source: u64,
        origin_x: f64,
        /// From the pointer to the bottom ball's centre.
        offset: [f64; 2],
        /// The pointer's recent readings: when, and where.
        trail: VecDeque<(f64, [f64; 2])>,
        crossing: Option<[f64; 2]>,
    },
    Tree(tree::Drag),
    CozyBox(cozy_box::Drag),
    Cat(cat::Drag),
}

/// The support height is derived from the current screen and Dock each time we load.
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
    #[serde(
        deserialize_with = "tree::saved_x",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub tree_x: BTreeMap<String, f64>,
    /// Only floating trees have a fixed bottom. An x alone follows the floor or Dock.
    #[serde(
        deserialize_with = "tree::saved_y",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub tree_y: BTreeMap<String, f64>,
    #[serde(
        deserialize_with = "cozy_box::saved_x",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub cozy_box_x: BTreeMap<String, f64>,
}

impl Objects {
    /// Return an empty desktop only when neither copy is usable.
    pub fn load(path: &Path) -> Self {
        crate::persistence::load(path, false).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::persistence::save(path, self)
    }

    pub fn reset_tree_positions(&mut self) {
        self.tree_x.clear();
        self.tree_y.clear();
    }
}

/// One screen's objects.
pub struct Desk {
    objects: Vec<Object>,
    tree: tree::Placement,
    cozy_box: cozy_box::Placement,
    cat: cat::Placement,
    /// How many times as large as in her rig the cat is drawn, and the Cozy Box with her.
    cat_size: f64,
    unseen: Unseen,
    width: f64,
    floor: f64,
    next_id: u64,
    hold: Option<Hold>,
    /// Another display can save while a stack is split or still in flight.
    before_drag: Option<Vec<Saved>>,
    grasp: Option<play::Grasp>,
    rocking: Option<rock::Rock>,
    /// A drag can cross from one surface to the other between frames.
    scoop: Option<Scoop>,
    dock_scoop: Option<Scoop>,
    roller: Option<Scoop>,
    grooves: Vec<Groove>,
    splats: Vec<Splat>,
    /// Something changed that is kept and has come to rest since `saved` was last taken.
    unsaved: bool,
    /// A frame requested a write, but the writer may still be waiting on the main thread.
    save_requested: bool,
    snowballs_edited: bool,
    /// Balls in a snowman the user has just built or grown, or zero.
    new_snowman: usize,
    /// Recheck resting objects when the Dock moves, including the first frame after loading.
    last_dock: Option<Rect>,
    check_support: bool,
    reduced_motion: bool,
    clean_windows: bool,
    panels: Vec<u32>,
    next_shatter_id: u64,
    shatter_windows: Option<Vec<Window>>,
    pending_shatters: Vec<ShatterEvent>,
    pending_shatter_undo: Vec<ShatterUndo>,
    undone_shatters: Vec<u64>,
    cleared_shatters: bool,
}

impl Desk {
    /// A screen of `width` by `height` points, with the objects kept for it.
    pub fn new(width: f64, height: f64, saved: &[Saved]) -> Self {
        let mut desk = Self {
            objects: Vec::new(),
            tree: tree::Placement::default(),
            cozy_box: cozy_box::Placement::default(),
            cat: cat::Placement::default(),
            cat_size: 1.,
            unseen: Unseen::default(),
            width,
            floor: height,
            next_id: 0,
            hold: None,
            before_drag: None,
            grasp: None,
            rocking: None,
            scoop: None,
            dock_scoop: None,
            roller: None,
            grooves: Vec::new(),
            splats: Vec::new(),
            unsaved: false,
            save_requested: false,
            snowballs_edited: false,
            new_snowman: 0,
            last_dock: None,
            check_support: true,
            reduced_motion: false,
            clean_windows: false,
            panels: Vec::new(),
            next_shatter_id: 1,
            shatter_windows: None,
            pending_shatters: Vec::new(),
            pending_shatter_undo: Vec::new(),
            undone_shatters: Vec::new(),
            cleared_shatters: false,
        };
        for (x, radii) in kept_objects(saved) {
            let balls = radii.into_iter().map(|r| Ball::new(x, r)).collect();
            desk.place(balls);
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
            flight: None,
            displaced: None,
            near: false,
        };
        for (i, ball) in object.balls.iter_mut().enumerate() {
            // Attached to the material through reordering, splitting and joining.
            ball.seed = Ball::material(id, i);
        }
        self.rest(&mut object);
        self.objects.push(object);
        self.unsaved = true;
    }

    /// Puts an object on the floor, inside the screen.
    fn rest(&self, object: &mut Object) {
        let r = object.widest();
        let left = object.kept_x();
        let b = &mut object.balls[0];
        b.x = left.clamp(r, (self.width - r).max(r));
        b.y = self.floor - b.r;
        object.displace(left);
        object.flight = None;
        object.pack(0., self.width, true, true);
    }

    pub fn set_reduce_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    pub fn set_clean_windows(&mut self, clean: bool) {
        self.clean_windows = clean;
    }

    /// The windows that float over the others: nothing breaks on them, or on what they hide.
    pub fn set_panels(&mut self, panels: &[u32]) {
        panels.clone_into(&mut self.panels);
    }

    /// Whether anything in the air could shatter where it lands.
    pub fn has_thrown(&self) -> bool {
        self.objects
            .iter()
            .any(|o| o.flight.is_some_and(|f| f.user_released && !f.rolling))
    }

    /// Supplies full desktop windows for window-top shatter checks when the caller passes an
    /// empty occlusion slice (e.g. `ObjectLayer::Front`).
    pub fn set_shatter_windows(&mut self, windows: Option<&[Window]>) {
        self.shatter_windows = windows.map(|w| w.to_vec());
    }

    pub fn shatters(&self) -> &[ShatterEvent] {
        &self.pending_shatters
    }

    pub fn take_shatters(&mut self) -> Vec<ShatterEvent> {
        std::mem::take(&mut self.pending_shatters)
    }

    pub fn take_undone_shatters(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.undone_shatters)
    }

    pub fn take_clear_shatters(&mut self) -> bool {
        std::mem::take(&mut self.cleared_shatters)
    }

    /// The screen changed size: objects move inside it and onto its floor.
    pub fn fit(&mut self, width: f64, height: f64) {
        if (width, height) == (self.width, self.floor) {
            return;
        }
        (self.width, self.floor) = (width, height);
        let interrupted = self.before_drag.take().is_some()
            || matches!(self.hold, Some(Hold::Balls { .. }))
            || self.grasp.is_some()
            || self.objects.iter().any(|o| o.flight.is_some());
        self.grasp = None;
        self.last_dock = None;
        self.check_support = true;
        self.tree_after_dock(None, None);
        self.cleared_shatters = true;
        let mut objects = std::mem::take(&mut self.objects);
        for o in &mut objects {
            self.rest(o);
        }
        self.objects = objects;
        self.unsaved |= interrupted;
        self.cancel_cat();
        self.hold = None;
        self.box_after_dock(None);
        self.scoop = None;
        self.dock_scoop = None;
        self.roller = None;
        self.grooves.clear();
        self.splats.clear();
    }

    pub fn count(&self) -> usize {
        self.objects.iter().map(|o| o.balls.len()).sum()
    }

    /// A new snowball on the floor at `x`; none if the screen has all the balls it may.
    pub fn add(&mut self, x: f64) -> bool {
        if self.count() >= BALLS {
            return false;
        }
        self.place(vec![Ball::new(x, NEW_RADIUS)]);
        self.snowballs_edited = true;
        true
    }

    /// The snow gathered ahead of a pointer at `tip`, or the `last` one grown to `area`. This
    /// preview has no object id, hit target or saved state.
    pub fn clump(&self, tip: [f64; 2], direction: f64, area: f64, last: Option<Ball>) -> Ball {
        let r = packed_radius(0., area);
        let mut ball = last.unwrap_or_else(|| {
            let mut ball = Ball::new(tip[0], r);
            ball.seed = Ball::material(self.next_id, 0);
            ball
        });
        ball.r = r;
        ball.y = tip[1] - r;
        ball.push(tip[0], direction);
        ball.grounded = true;
        ball.pack(0., self.width, 0., true, true);
        ball
    }

    /// Lets the finished ball go; it rolls on at the speed `vx` it was pushed with.
    pub fn finish_clump(&mut self, ball: Ball, vx: f64) -> bool {
        if self.holding() || self.count() >= BALLS || ball.r < NEW_RADIUS {
            return false;
        }
        if vx != 0. {
            // The lip the pointer left behind the ball goes down with it.
            let lip = ball.x - vx.signum() * (ball.r + 3.);
            let on_dock = ball.y + ball.r < self.floor;
            self.press(self.next_id, [lip, ball.x], ball.r, on_dock);
        }
        self.objects.push(Object {
            id: self.next_id,
            balls: vec![ball],
            // Even a stationary clump needs the landing check to clear other balls.
            flight: Some(Flight {
                vel: [if vx.abs() >= ROLL_MIN { vx } else { 0. }, 0.],
                rolling: true,
                ..Flight::default()
            }),
            displaced: None,
            near: false,
        });
        self.next_id += 1;
        self.snowballs_edited = true;
        self.unsaved = true;
        true
    }

    /// Search the preferred surface first. A maximised window may leave room only at the sides.
    /// What is new keeps clear of the box if either surface has room.
    fn spot(
        &self,
        preferred: f64,
        radius: f64,
        height: f64,
        skip: Option<u64>,
        dock: Option<Rect>,
        windows: &[Window],
    ) -> Option<[f64; 2]> {
        let ledge = shelf(dock, self.floor);
        let find = |clear: bool, left: f64, right: f64, y: f64| {
            if height > y {
                return None;
            }
            let mut blocked = self.blocked(y, height, skip, dock, windows);
            blocked.extend(self.box_span(y).filter(|_| clear));
            placement::free_x(preferred, [left, right], [radius; 2], blocked).map(|x| [x, y])
        };
        let either = |clear: bool| {
            let on_dock = || {
                let d = ledge?;
                find(clear, d.x, d.x + d.width, d.y)
            };
            let floor = || find(clear, 0.0, self.width, self.floor);
            if surface_at(ledge, self.floor, preferred) < self.floor {
                on_dock().or_else(floor)
            } else {
                floor().or_else(on_dock)
            }
        };
        skip.is_none()
            .then(|| either(true))
            .flatten()
            .or_else(|| either(false))
    }

    /// Start a little above the chosen spot so the user can see the new ball fall into place.
    pub fn make_snowball(
        &mut self,
        preferred: f64,
        dock: Option<Rect>,
        windows: &[Window],
        reduce_motion: bool,
    ) -> Result<(), PlacementError> {
        if self.count() >= BALLS {
            return Err(PlacementError::Full);
        }
        let [x, y] = self
            .spot(preferred, NEW_RADIUS, 2.0 * NEW_RADIUS, None, dock, windows)
            .ok_or(PlacementError::NoRoom)?;
        let top = y - 2.0 * NEW_RADIUS;
        let approach = Rect::new(x - NEW_RADIUS, top - 64.0, 2.0 * NEW_RADIUS, 64.0);
        let drop = !reduce_motion
            && approach.y >= 0.0
            && !windows.iter().any(|w| w.frame.intersects(&approach))
            && !dock.is_some_and(|r| r.intersects(&approach))
            && self
                .objects
                .iter()
                .all(|o| (x - o.bottom().x).abs() > NEW_RADIUS + o.widest());
        self.add(x);
        let o = self.objects.last_mut().unwrap();
        o.balls[0].y = y - NEW_RADIUS;
        if drop {
            o.balls[0].y -= approach.height;
            o.flight = Some(Flight::default());
            o.pack(0., self.width, false, true);
        }
        Ok(())
    }

    /// Resting objects follow the Dock until they lose its support and fall. Window movement
    /// alone never moves a resting object. A held object stays under the user's control.
    pub fn step_on_desktop(&mut self, dt: f64, dock: Option<Rect>, windows: &[Window]) -> bool {
        self.release_grasp();
        self.step_with_cat(dt, dock, windows, None);
        self.take_saved()
    }

    /// One part of a frame. Check for a save only after all clip markers have run.
    pub fn step_with_cat(
        &mut self,
        dt: f64,
        dock: Option<Rect>,
        windows: &[Window],
        cat: Option<&mut CatBody>,
    ) {
        let was = self.last_dock;
        if was != dock {
            self.check_support = true;
            let tree = self.tree_base();
            let cozy_box = self.cozy_box_base();
            self.last_dock = dock;
            self.tree_after_dock(tree, was);
            self.box_after_dock(cozy_box);
        }
        if std::mem::take(&mut self.check_support) {
            if let Some(d) = shelf(dock, self.floor) {
                self.yield_to(d, shelf(was, self.floor), windows);
            }
            // Neighbours make room for what a narrower screen moved, and get their place back too.
            let squeezed = self.objects.iter().any(|o| o.kept_x() != o.bottom().x);
            for i in 0..self.objects.len() {
                let o = &self.objects[i];
                if o.flight.is_some() || self.holding_balls(o.id) {
                    continue;
                }
                let b = o.bottom();
                let y = surface_at(shelf(dock, self.floor), self.floor, b.x);
                let gap = y - (b.y + b.r);
                let free = || {
                    let radius = o.widest();
                    self.objects.iter().all(|other| {
                        other.id == o.id
                            || (other.bottom().x - b.x).abs() >= radius + other.widest()
                    })
                };
                if gap > 0.01 && y == self.floor {
                    self.objects[i].flight = Some(Flight::default());
                } else if gap.abs() > 0.01
                    || dock.is_some_and(|d| d.contains([b.x, b.y]))
                    || o.kept_x() != b.x && !free()
                    || self.roller.is_some_and(|r| r.id == o.id && r.ball == 0)
                        && self.overlaps_resting(i)
                {
                    // A window covering a saved spot must not move the stack sideways
                    // when the Dock moves up or down.
                    if y < self.floor && free() {
                        let o = &mut self.objects[i];
                        o.balls[0].y = y - b.r;
                        o.stack();
                    } else {
                        let left = o.kept_x();
                        self.reposition(i, windows, true);
                        if squeezed {
                            self.objects[i].displace(left);
                        }
                    }
                }
            }
        }
        let Some(cat) = cat else {
            return self.advance(dt, windows, None);
        };
        self.advance(dt, windows, Some(cat));
        self.splats.extend(cat.splat.take());
    }

    /// A ball can grow after landing, when the last scoop arrives.
    fn overlaps_resting(&self, i: usize) -> bool {
        let b = self.objects[i].bottom();
        self.objects.iter().enumerate().any(|(k, o)| {
            let other = o.bottom();
            k != i
                && !self.holding_balls(o.id)
                && o.flight.is_none()
                && (other.x - b.x).hypot(other.y - b.y) + 0.01 < other.r + b.r
        })
    }

    /// A window alone is no reason to move a stack if there is no clear spot for it.
    fn reposition(&mut self, i: usize, windows: &[Window], required: bool) {
        self.reposition_on(i, self.last_dock, windows, required);
    }

    fn reposition_on(&mut self, i: usize, dock: Option<Rect>, windows: &[Window], required: bool) {
        let o = &self.objects[i];
        let b = o.bottom();
        let height = b.y + b.r - (o.top().y - o.top().r);
        let spot =
            |windows: &[Window]| self.spot(b.x, o.widest(), height, Some(o.id), dock, windows);
        let [x, base] = match spot(windows) {
            Some(at) => at,
            None if !required => return,
            None => {
                spot(&[]).unwrap_or([b.x, surface_at(shelf(dock, self.floor), self.floor, b.x)])
            }
        };
        let o = &mut self.objects[i];
        o.balls[0].x = x;
        o.balls[0].y = base - b.r;
        o.stack();
        self.unsaved |= x != b.x;
    }

    /// Drops a loose snowball onto another (or onto a two-ball snowman), putting the smaller ball
    /// on top under the same size, layer and window rules as a drag-and-drop stack.
    pub fn stack_snowballs(
        &mut self,
        dock: Option<Rect>,
        windows: &[Window],
    ) -> Result<(), StackError> {
        let eligible = |o: &Object| {
            !self.holding_balls(o.id) && !o.flight.is_some_and(|flight| flight.released)
        };
        let loose: Vec<usize> = self
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.balls.len() == 1 && eligible(o))
            .map(|(i, _)| i)
            .collect();
        let snowmen: Vec<usize> = self
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.balls.len() >= 2 && eligible(o))
            .map(|(i, _)| i)
            .collect();

        let (base_idx, top_idx) = if loose.len() >= 2 {
            // Prefer an uncovered base, then the two largest balls (so a third smaller ball can
            // still stack on top next), breaking ties by horizontal proximity.
            let mut best: Option<(usize, usize, bool, f64, f64, f64)> = None;
            for (pos, &a) in loose.iter().enumerate() {
                for &b in &loose[pos + 1..] {
                    let ba = self.objects[a].bottom();
                    let bb = self.objects[b].bottom();
                    let (base, top) = if bb.r > ba.r
                        || (bb.r == ba.r
                            && self.objects[a].covered(windows)
                            && !self.objects[b].covered(windows))
                    {
                        (b, a)
                    } else {
                        (a, b)
                    };
                    let base_ball = self.objects[base].bottom();
                    let top_ball = self.objects[top].bottom();
                    let clear = !self.objects[base].covered(windows);
                    let dist = (base_ball.x - top_ball.x).abs();
                    let better = match best {
                        None => true,
                        Some((_, _, b_clear, b_base_r, b_top_r, b_dist)) => {
                            (clear && !b_clear)
                                || (clear == b_clear
                                    && (base_ball.r > b_base_r
                                        || (base_ball.r == b_base_r
                                            && (top_ball.r > b_top_r
                                                || (top_ball.r == b_top_r && dist < b_dist)))))
                        }
                    };
                    if better {
                        best = Some((base, top, clear, base_ball.r, top_ball.r, dist));
                    }
                }
            }
            let (base, top, ..) = best.unwrap();
            (base, top)
        } else if let Some(&top) = loose.first() {
            if snowmen.is_empty() {
                return Err(StackError::NeedSecond);
            }
            let loose_ball = self.objects[top].bottom();
            let mut has_room = false;
            let mut best: Option<(usize, bool, f64, f64)> = None;
            for &s in &snowmen {
                let obj = &self.objects[s];
                if obj.balls.len() >= STACK {
                    continue;
                }
                has_room = true;
                let head = obj.top();
                if loose_ball.r > head.r {
                    continue;
                }
                let clear = !obj.covered(windows);
                let dist = (obj.bottom().x - loose_ball.x).abs();
                let better = match best {
                    None => true,
                    Some((_, b_clear, b_dist, b_head_r)) => {
                        (clear && !b_clear)
                            || (clear == b_clear
                                && (dist < b_dist || (dist == b_dist && head.r >= b_head_r)))
                    }
                };
                if better {
                    best = Some((s, clear, dist, head.r));
                }
            }
            let Some((base, ..)) = best else {
                return Err(if has_room {
                    StackError::TooBig
                } else {
                    StackError::Full
                });
            };
            (base, top)
        } else {
            return Err(
                if snowmen.iter().any(|&i| self.objects[i].balls.len() < STACK) {
                    StackError::NeedLoose
                } else {
                    StackError::NeedSnowballs
                },
            );
        };

        let mut upper = self.objects.remove(top_idx);
        let base_idx = if base_idx > top_idx {
            base_idx - 1
        } else {
            base_idx
        };
        let mut lower = self.objects.remove(base_idx);
        let ledge = shelf(dock, self.floor);
        if lower.flight.is_some() {
            let x = lower.bottom().x;
            let base = surface_at(ledge, self.floor, x);
            lower.balls[0].y = base - lower.balls[0].r;
            lower.flight = None;
            lower.stack();
        }
        let upper_r = upper.balls[0].r;
        let top_r = lower.top().r;
        let speed = if self.reduced_motion {
            0.0
        } else {
            (2.0 * GRAVITY * 16.0).sqrt()
        };
        upper.balls[0].joint = Joint::touch(upper_r, 0.0, speed);
        upper.balls[0].packing.impact(speed);
        let load = upper_r * upper_r;
        let transfer = (2.0 * load / (load + top_r * top_r)).min(1.0);
        lower
            .balls
            .last_mut()
            .unwrap()
            .packing
            .impact(speed * transfer);
        self.transfer_scoops(upper.id, 0, lower.id, lower.balls.len());
        lower.balls.extend(upper.balls);
        self.new_snowman = self.new_snowman.max(lower.balls.len());
        lower.flight = None;
        lower.stack();
        lower.pack(0.0, self.width, true, self.reduced_motion);
        self.objects.push(lower);

        let landed = self.objects.len() - 1;
        let stack = &self.objects[landed];
        let b = stack.bottom();
        let occupied = self.objects.iter().enumerate().any(|(k, o)| {
            let other = o.bottom();
            k != landed
                && o.flight.is_none()
                && (other.x - b.x).hypot(other.y - b.y) + 0.01 < other.r + b.r
        });
        let required = occupied || dock.is_some_and(|d| d.contains([b.x, b.y]));
        if required || stack.covered(windows) {
            self.reposition_on(landed, dock, windows, required);
            self.objects[landed].pack(0.0, self.width, true, self.reduced_motion);
        }
        self.snowballs_edited = true;
        self.unsaved = true;
        Ok(())
    }

    /// Lifts the top ball off a snowman and sets it down beside it on a free spot.
    pub fn separate_snowman(
        &mut self,
        dock: Option<Rect>,
        windows: &[Window],
    ) -> Result<(), SeparateError> {
        let candidates: Vec<usize> = self
            .objects
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, o)| o.balls.len() >= 2 && o.flight.is_none() && !self.holding_balls(o.id))
            .map(|(i, _)| i)
            .collect();
        if candidates.is_empty() {
            return Err(SeparateError::NoSnowman);
        }
        let chosen = candidates.into_iter().find_map(|i| {
            let o = &self.objects[i];
            let bx = o.bottom().x;
            let r = o.top().r;
            let spot = self
                .spot(bx, r, 2.0 * r, None, dock, windows)
                .or_else(|| self.spot(bx, r, 2.0 * r, None, dock, &[]))?;
            Some((i, spot))
        });
        let Some((i, [x, base])) = chosen else {
            return Err(SeparateError::NoRoom);
        };
        let snowman_id = self.objects[i].id;
        let popped_idx = self.objects[i].balls.len() - 1;
        let mut head = self.objects[i].balls.pop().unwrap();
        let id = self.next_id;
        self.next_id += 1;
        self.transfer_scoops(snowman_id, popped_idx, id, 0);
        self.objects[i].stack();
        self.objects[i].pack(0.0, self.width, true, self.reduced_motion);

        head.x = x;
        head.y = base - head.r;
        head.joint = Joint::default();
        head.settlement = 0.0;
        let mut separated = Object {
            id,
            balls: vec![head],
            flight: None,
            displaced: None,
            near: false,
        };
        separated.pack(0.0, self.width, true, self.reduced_motion);
        self.objects.push(separated);
        self.snowballs_edited = true;
        self.unsaved = true;
        Ok(())
    }

    /// Loose snowballs and snowmen currently on this screen.
    pub fn snowballs(&self) -> crate::ipc::Snowballs {
        let mut counts = crate::ipc::Snowballs::default();
        for o in &self.objects {
            if o.balls.len() >= 2 {
                counts.snowmen += 1;
            } else if !o.balls.is_empty() {
                counts.loose += 1;
            }
        }
        counts
    }

    /// Clears the pending save flag when everything is at rest.
    pub fn take_saved(&mut self) -> bool {
        let settled = self.grasp.is_none()
            && self.hold.is_none()
            && self.objects.iter().all(|o| o.flight.is_none());
        let save = self.unsaved && settled;
        if save {
            self.unsaved = false;
            self.save_requested = true;
            self.before_drag = None;
        }
        save
    }

    /// Clears snowballs and snowmen, leaving the tree alone.
    pub fn clear(&mut self) {
        self.snowballs_edited |= !self.objects.is_empty();
        self.unsaved |= !self.objects.is_empty();
        self.objects.clear();
        self.grasp = None;
        self.new_snowman = 0;
        self.before_drag = None;
        if matches!(self.hold, Some(Hold::Balls { .. })) {
            self.hold = None;
        }
        self.scoop = None;
        self.dock_scoop = None;
        self.roller = None;
        self.grooves.clear();
        self.splats.clear();
        self.pending_shatters.clear();
        self.pending_shatter_undo.clear();
        self.cleared_shatters = true;
    }

    pub(crate) fn settled_stacks(
        &self,
        windows: &[Window],
    ) -> impl Iterator<Item = (Ball, f64, bool)> {
        self.objects.iter().filter_map(|o| {
            if o.flight.is_some() || self.holding_balls(o.id) || o.covered(windows) {
                return None;
            }
            let radius = o.balls.iter().map(|b| b.axes()[0]).fold(0., f64::max);
            Some((o.bottom(), radius, o.balls.len() >= 2))
        })
    }

    /// Every ball, in drawing order.
    pub fn balls(&self) -> impl Iterator<Item = Ball> + '_ {
        self.objects.iter().flat_map(|o| o.balls.iter().copied())
    }

    /// Head indices follow `balls()`. Nearby unconnected balls must stay bare.
    pub fn snowman_heads(&self) -> u32 {
        const { assert!(BALLS <= u32::BITS as usize) };
        let mut end = 0;
        let mut heads = 0;
        for object in &self.objects {
            end += object.balls.len();
            if object.balls.len() >= 2 {
                heads |= 1 << (end - 1);
            }
        }
        heads
    }

    /// Bit i selects ball i in `balls()`. Read before taking either scoop for this frame.
    pub fn foreground_balls(&self) -> u32 {
        let mut mask = 0;
        let mut first = 0;
        for o in &self.objects {
            let count = o.balls.len();
            if self.in_hand(o) {
                mask |= ((1 << count) - 1) << first;
            }
            for scoop in self.scoop.iter().chain(&self.dock_scoop) {
                if scoop.id == o.id {
                    mask |= 1 << (first + scoop.ball);
                }
            }
            first += count;
        }
        mask
    }

    /// Held by the user, or on its way from the hand.
    fn in_hand(&self, o: &Object) -> bool {
        self.grasp_id() != Some(o.id)
            && (self.holding_balls(o.id) || o.flight.is_some_and(|f| f.released))
    }

    /// Puts what is in the hand before the cat, who is drawn inside `cat`, and the rest behind
    /// her. Nothing changes sides while it overlaps her.
    pub fn sort_around(&mut self, cat: Option<Rect>) {
        for i in 0..self.objects.len() {
            let near = self.in_hand(&self.objects[i]);
            let o = &mut self.objects[i];
            if o.near != near && !cat.is_some_and(|cat| o.meets(&cat)) {
                o.near = near;
            }
        }
    }

    /// The balls before the cat, as in `foreground_balls`.
    pub fn near_balls(&self) -> u32 {
        let mut first = 0;
        self.objects.iter().fold(0, |mask, o| {
            let balls = ((1 << o.balls.len()) - 1) << first;
            first += o.balls.len();
            if o.near { mask | balls } else { mask }
        })
    }

    pub fn places(&self) -> Places {
        Places {
            balls: self.balls().collect(),
            tree: self.tree_base().map(|base| (base, self.tree_scale())),
            cozy_box: self.cozy_box_base(),
        }
    }

    /// Whether the tree and the Cozy Box stand on the Dock, or would if they came down.
    pub fn over_dock(&self) -> [bool; 2] {
        let dock = shelf(self.last_dock, self.floor);
        [self.tree_base(), self.cozy_box_base()].map(|base| {
            dock.zip(base)
                .is_some_and(|(d, [x, _])| (d.x..d.x + d.width).contains(&x))
        })
    }

    /// The object and ball under `at`, the one drawn last first.
    fn under(&self, at: [f64; 2]) -> Option<(usize, usize)> {
        if self.unseen.balls {
            return None;
        }
        let found = |near: bool| {
            self.objects
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, o)| o.near == near && self.grasp_id() != Some(o.id))
                .find_map(|(i, o)| o.balls.iter().rposition(|b| b.contains(at)).map(|j| (i, j)))
        };
        found(true).or_else(|| found(false))
    }

    /// The ball under `at`.
    pub fn ball_at(&self, at: [f64; 2]) -> Option<Ball> {
        self.under(at).map(|(i, j)| self.objects[i].balls[j])
    }

    pub fn holding(&self) -> bool {
        self.hold.is_some()
    }

    /// Only motion caused by a hand warrants faster frames. Ambient play and Dock changes do not.
    pub fn following_hand(&self) -> bool {
        self.holding()
            || self.tree.motion.following_hand()
            || self.cozy_box.motion.following_hand()
            || self.cat.dropped
            || self.before_drag.is_some()
                && self
                    .objects
                    .iter()
                    .any(|o| o.flight.is_some_and(|f| f.user_released))
    }

    pub fn holding_ball(&self) -> bool {
        matches!(self.hold, Some(Hold::Balls { .. }))
    }

    pub fn dragging_tree(&self) -> bool {
        matches!(self.hold, Some(Hold::Tree(_)))
    }

    pub fn set_unseen(&mut self, unseen: Unseen) {
        self.unseen = unseen;
    }

    /// Small interactive hit panel region under `at`, what is drawn last first.
    pub fn hit_area(
        &self,
        at: [f64; 2],
        windows: &[Window],
        dock: Option<Rect>,
        layer: ObjectLayer,
        faded: bool,
    ) -> Option<HitArea> {
        let front = layer == ObjectLayer::Front;
        if self.holding() || dock.is_some_and(|r| r.contains(at)) {
            return None;
        }
        // Keep this in front-to-back order, the reverse of the drawing pass.
        let area = if let Some(rect) = self.cat_hit(at).filter(|_| !self.before_cat(at)) {
            HitArea {
                rect,
                kind: HitKind::Cat,
            }
        } else if let Some(b) = self.ball_at(at) {
            HitArea {
                rect: b.panel(at, front)?,
                kind: HitKind::Object { front },
            }
        } else {
            HitArea {
                rect: self.cozy_box_hit(at).or_else(|| self.tree_hit(at))?,
                kind: HitKind::Object { front },
            }
        };
        if area.kind != (HitKind::Object { front: true })
            && (faded || windows.iter().any(|w| w.frame.contains(at)))
        {
            return None;
        }
        Some(area)
    }

    pub fn moved_balls(&self) -> bool {
        matches!(&self.hold, Some(Hold::Balls { trail, .. }) if trail.len() > 1)
    }

    fn holding_balls(&self, id: u64) -> bool {
        self.grasp_id() == Some(id)
            || matches!(self.hold, Some(Hold::Balls { id: held, .. }) if held == id)
    }

    fn transfer_scoops(&mut self, from: u64, start: usize, to: u64, offset: usize) {
        for scoop in self
            .scoop
            .iter_mut()
            .chain(&mut self.dock_scoop)
            .chain(&mut self.roller)
        {
            if scoop.id == from && scoop.ball >= start {
                scoop.id = to;
                scoop.ball = scoop.ball - start + offset;
            }
        }
    }

    /// The cat takes priority over the balls behind her, and those over the box and the tree.
    pub fn grab(&mut self, at: [f64; 2], seen: f64) -> bool {
        if !self.before_cat(at) && self.grab_cat(at, seen) {
            return true;
        }
        let Some((i, j)) = self.under(at) else {
            return self.grab_box(at) || self.grab_tree(at);
        };
        if self.before_drag.is_none() {
            self.before_drag = Some(self.saved());
        }
        let mut object = self.objects.remove(i);
        let source = object.id;
        let rest = Object {
            id: object.id,
            balls: object.balls.drain(..j).collect(),
            flight: object.flight.take(),
            displaced: object.displaced,
            near: object.near,
        };
        if !rest.balls.is_empty() {
            object.displaced = None;
            self.snowballs_edited = true;
            object.id = self.next_id;
            self.next_id += 1;
            self.transfer_scoops(rest.id, j, object.id, 0);
            // Preserve the picked-up part's world position as its support changes.
            object.balls[0].y += object.balls[0].settlement;
            object.balls[0].joint = Joint::default();
            object.stack();
            self.objects.push(rest);
        }
        let b = object.bottom();
        self.hold = Some(Hold::Balls {
            source,
            id: object.id,
            origin_x: b.x,
            offset: [b.x - at[0], b.y - at[1]],
            trail: VecDeque::from([(seen, at)]),
            crossing: None,
        });
        self.objects.push(object);
        true
    }

    /// Moves what is held with the pointer, which is at `at` at `seen` seconds. A lone ball pressed
    /// to the floor rolls, picking up the snow it passes.
    pub fn drag(&mut self, at: [f64; 2], seen: f64) {
        let (id, offset, trail, crossing) = match &mut self.hold {
            Some(Hold::Balls {
                id,
                offset,
                trail,
                crossing,
                ..
            }) => (*id, *offset, trail, crossing),
            Some(Hold::Tree(_)) => return self.drag_tree(at),
            Some(Hold::CozyBox(_)) => return self.drag_box(at),
            Some(Hold::Cat(_)) => return self.drag_cat(at, seen),
            None => return,
        };
        self.snowballs_edited = true;
        let (last, previous) = trail[trail.len() - 1];
        trail.push_back((seen, at));
        while trail.len() > 2 && seen - trail[1].0 > THROW_SPAN {
            trail.pop_front();
        }
        let (width, floor) = (self.width, self.floor);
        let Some(object) = self.objects.iter_mut().find(|o| o.id == id) else {
            return;
        };
        let r = object.widest();
        let before = object.bottom();
        let lone = object.balls.len() == 1;
        let b = &mut object.balls[0];
        b.x = (at[0] + offset[0]).clamp(r, (width - r).max(r));
        let ledge = shelf(self.last_dock, floor);
        let base = surface_at(ledge, floor, b.x);
        let pressed = at[1] + offset[1] >= base - b.r - LIFT;
        b.y = placement::near_surface(at[1] + offset[1], base - b.r, LIFT, 3. * LIFT);
        if let Some(d) = ledge {
            Self::carried_corner(d, b, r, width);
            let hand = (at[0] - previous[0]).hypot(at[1] - previous[1]);
            let travel = (b.x - before.x).hypot(b.y - before.y);
            let near = (b.x - d.x).abs().min((b.x - d.x - d.width).abs()) < r + d.height;
            if crossing.is_some() || near && travel > (hand * 2. + 1.).max(1100. * (seen - last)) {
                *crossing = Some([b.x, b.y + b.r]);
                *b = before;
                return;
            }
        }
        *crossing = None;
        let rolling =
            pressed && lone && b.x != before.x && (before.y + before.r - base).abs() <= LIFT;
        if rolling {
            b.spin += (b.x - before.x) / b.r;
        }
        object.stack();
        if rolling {
            let x = object.bottom().x;
            self.scoop(id, before.x, x, before.r, base < floor);
        }
    }

    fn scoop(&mut self, id: u64, from: f64, to: f64, radius: f64, on_dock: bool) {
        // Until the path of another ball is taken, this one rolls on without gathering.
        let another = |s: &Scoop| (s.id, s.ball) != (id, 0);
        let waits = self.scoop.iter().chain(&self.dock_scoop).any(another);
        if from == to || radius >= MAX_RADIUS || waits {
            return;
        }
        let reach = CONTACT * radius;
        let path = [from.min(to) - reach, from.max(to) + reach];
        let scoop = if on_dock {
            &mut self.dock_scoop
        } else {
            &mut self.scoop
        };
        let path = match scoop {
            Some(Scoop { path: s, .. }) => [s[0].min(path[0]), s[1].max(path[1])],
            None => path,
        };
        *scoop = Some(Scoop {
            path,
            radius,
            id,
            ball: 0,
        });
    }

    fn cross_corner(&mut self, dt: f64) {
        let Some(Hold::Balls { id, crossing, .. }) = &mut self.hold else {
            return;
        };
        let Some(to) = *crossing else {
            return;
        };
        let Some(object) = self.objects.iter_mut().find(|o| o.id == *id) else {
            return;
        };
        let r = object.widest();
        let b = &mut object.balls[0];
        let from = [b.x, b.y + b.r];
        let next = if let Some(d) = shelf(self.last_dock, self.floor) {
            let speed = (22. * (from[0] - to[0]).abs()).max(1000.);
            let next = placement::around(from, to, d, [r; 2], speed * dt);
            b.x = next[0];
            b.y = next[1] - b.r;
            Self::round_corner(d, b, r, self.width, &mut [0.; 2]);
            next
        } else {
            to
        };
        object.stack();
        if next == to {
            *crossing = None;
        }
    }

    /// Only balls fly on at the pointer's speed when released.
    pub fn release(&mut self, seen: f64) {
        self.finish_drag(seen, true);
    }

    /// Lets go at `at`, if the drag has not been there yet. Says whether balls were moved, and
    /// whether only with this last stretch.
    pub fn release_at(&mut self, at: Option<[f64; 2]>, seen: f64) -> (bool, bool) {
        let before = self.moved_balls();
        if let Some(at) = at {
            self.drag(at, seen);
        }
        let moved = self.moved_balls();
        self.release(seen);
        (moved, moved && !before)
    }

    pub fn cancel_drag(&mut self, seen: f64) {
        self.finish_drag(seen, false);
    }

    fn finish_drag(&mut self, seen: f64, user: bool) {
        // A ball on its way around a corner of the Dock is let go where the hand is.
        self.cross_corner(f64::INFINITY);
        let (id, trail, source, origin_x) = match self.hold.take() {
            Some(Hold::Balls {
                id,
                trail,
                source,
                origin_x,
                ..
            }) => (id, trail, source, origin_x),
            Some(Hold::Tree(drag)) => return self.release_tree(drag),
            Some(Hold::CozyBox(drag)) => return self.release_box(drag),
            Some(Hold::Cat(drag)) => return self.finish_cat(drag, user),
            None => return,
        };
        let (mut t0, mut a) = trail[0];
        let (t1, b) = trail[trail.len() - 1];
        if t1 - t0 > THROW_SPAN {
            // The first sample can precede a long pause. Cut that segment at the measuring window.
            let (next, p) = trail[1];
            let fraction = (t1 - THROW_SPAN - t0) / (next - t0);
            a = [0, 1].map(|i| a[i] + (p[i] - a[i]) * fraction);
            t0 = t1 - THROW_SPAN;
        }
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
        let aim = if user && trail.len() > 1 {
            self.drop_target(id, vel)
        } else {
            None
        };
        if let Some(object) = self.objects.iter_mut().find(|o| o.id == id) {
            let b = object.bottom();
            let base = surface_at(shelf(self.last_dock, floor), floor, b.x);
            let grounded = b.y >= base - b.r && vel[1] >= 0.0;
            let rolling = grounded && user && object.balls.len() == 1 && vel[0].abs() >= ROLL_MIN;
            object.flight = Some(Flight {
                vel: if rolling {
                    [vel[0], 0.0]
                } else if grounded {
                    [0.0; 2]
                } else {
                    vel
                },
                rolling,
                released: true,
                user_released: user,
                origin_x,
                dragged_from: (user && trail.len() > 1).then_some(source),
                aim,
                ..Flight::default()
            });
        }
    }

    /// The balls of a snowman the user has just built or grown. Consume only when the desktop
    /// reports a settled change.
    pub fn take_new_snowman(&mut self) -> Option<usize> {
        Some(std::mem::take(&mut self.new_snowman)).filter(|&balls| balls > 0)
    }

    /// The ball may already have been released or landed by the time the GPU sees its path.
    pub fn scoop_radii(&self) -> [f64; 2] {
        [&self.scoop, &self.dock_scoop].map(|s| s.as_ref().map_or(0., |s| s.radius))
    }

    /// Where a ball rolled along the floor since the last call: from x to x.
    pub fn take_scoop(&mut self) -> Option<[f64; 2]> {
        self.roller = self.scoop.or(self.roller);
        self.scoop.take().map(|s| s.path)
    }

    /// The corresponding path on the Dock, in screen coordinates.
    pub fn take_dock_scoop(&mut self) -> Option<[f64; 2]> {
        self.roller = self.dock_scoop.or(self.roller);
        self.dock_scoop.take().map(|s| s.path)
    }

    /// The rolling ball grows by the snow it scooped, `area` square points.
    pub fn gain(&mut self, area: f64) {
        if area <= 0.0 {
            return;
        }
        let Some(roller) = self.roller else { return };
        let Some(object) = self.objects.iter_mut().find(|o| o.id == roller.id) else {
            return;
        };
        if self.grasp.is_some_and(|g| g.id == object.id) {
            return;
        }
        let Some((below, [b, ..])) = object.balls.split_at_mut_checked(roller.ball) else {
            return;
        };
        let limit = below.last().map_or(MAX_RADIUS, |base| base.r);
        let r = packed_radius(b.r, area).min(limit);
        if r <= b.r {
            return;
        }
        b.y -= r - b.r;
        b.r = r;
        b.x = b.x.clamp(r, (self.width - r).max(r));
        object.stack();
        // A delayed readback can leave another path waiting for this ball.
        for path in [&mut self.scoop, &mut self.dock_scoop] {
            if let Some(s) = path
                && (s.id, s.ball) == (roller.id, roller.ball)
            {
                s.radius = r;
                if r == limit {
                    *path = None;
                }
            }
        }
        self.check_support |= roller.ball == 0 && !self.holding_balls(roller.id);
        self.unsaved = true;
    }

    /// Advances what flies by `dt` seconds. Returns whether there is a change to keep: everything
    /// that changed has come to rest.
    pub fn step(&mut self, dt: f64) -> bool {
        self.release_grasp();
        self.advance(dt, &[], None);
        self.take_saved()
    }

    fn advance(&mut self, dt: f64, windows: &[Window], mut cat: Option<&mut CatBody>) {
        self.rock(dt);
        self.cross_corner(dt);
        // Joining a stack can reorder the remaining flights.
        let mut flying = [0; BALLS];
        let mut len = 0;
        for o in &self.objects {
            if o.flight.is_some() {
                flying[len] = o.id;
                len += 1;
            }
        }
        for &id in &flying[..len] {
            let Some(i) = self.objects.iter().position(|o| o.id == id) else {
                continue;
            };
            let Some(flight) = self.objects[i].flight else {
                continue;
            };
            let count = self.objects.len();
            if self.fly(i, dt, flight, windows, cat.as_deref_mut()) {
                self.unsaved = true;
                // Joining a snowman moves the combined object to the end of the drawing order.
                let landed = if count == self.objects.len() {
                    i
                } else {
                    self.objects.len() - 1
                };
                let stack = &self.objects[landed];
                let b = stack.bottom();
                let occupied = self.overlaps_resting(landed);
                let required = occupied || self.last_dock.is_some_and(|d| d.contains([b.x, b.y]));
                if required || (flight.released && stack.covered(windows)) {
                    self.reposition(landed, windows, required);
                }
            }
        }
        let ledge = shelf(self.last_dock, self.floor);
        let grasp = self.grasp_id();
        for o in &mut self.objects {
            if Some(o.id) == grasp {
                continue;
            }
            let b = o.bottom();
            let base = surface_at(ledge, self.floor, b.x);
            let supported = o.flight.is_none() && (b.y + b.r - base).abs() < 0.01;
            o.pack(dt, self.width, supported, self.reduced_motion);
        }
        self.settle_tree(dt);
        self.place_tree(windows);
        self.step_box(dt, windows);
    }

    /// The earliest contact with a surface during `[0, dt]` that is hard enough to break `object`.
    fn shatter_impact(
        &self,
        object: &Object,
        flight: Flight,
        dt: f64,
        ledge: Option<Rect>,
        windows: &[Window],
    ) -> Option<ShatterImpact> {
        let single = object.balls.len() == 1;
        let start = object.bottom();
        let r = object.widest();
        let min_x = r;
        let max_x = (self.width - r).max(r);
        let start_bottom = start.y + start.r;
        let cross_y = |surface_y: f64, allow_below: bool| -> Option<(f64, f64, f64, f64, f64)> {
            let drop = surface_y - start_bottom;
            let (t, vy) = if drop < -1e-6 {
                if !allow_below {
                    return None;
                }
                (0.0, flight.vel[1].max(0.0))
            } else {
                let drop = drop.max(0.0);
                let disc = flight.vel[1] * flight.vel[1] + 2.0 * GRAVITY * drop;
                let vy = disc.sqrt();
                let t = (vy - flight.vel[1]) / GRAVITY;
                if t < 0.0 || t > dt + 1e-12 {
                    return None;
                }
                (t.min(dt), vy)
            };
            let raw_x = start.x + flight.vel[0] * t;
            let (x, vx) = if raw_x < min_x || raw_x > max_x {
                (raw_x.clamp(min_x, max_x), 0.0)
            } else {
                (raw_x, flight.vel[0])
            };
            let speed = vy.hypot(0.45 * vx);
            Some((t, x, vx, vy, speed))
        };
        // A ball thrown sideways is there to be played with, so only its fall counts.
        let breaks = |vy: f64, speed: f64| {
            if single {
                vy >= BALL_SHATTER_SPEED
            } else {
                speed >= SHATTER_SPEED
            }
        };

        let mut best: Option<ShatterImpact> = None;
        let mut consider = |candidate: ShatterImpact| {
            let better = match &best {
                None => true,
                Some(prev) => {
                    candidate.t < prev.t - 1e-9
                        || ((candidate.t - prev.t).abs() <= 1e-9 && candidate.rank < prev.rank)
                }
            };
            if better {
                best = Some(candidate);
            }
        };

        if let Some((t, x, vx, vy, speed)) = cross_y(self.floor, true) {
            consider(ShatterImpact {
                t,
                x,
                vx,
                vy,
                speed,
                surface: ShatterSurface::Floor,
                surface_y: self.floor,
                rank: 2,
                plowed: false,
            });
        }
        if let Some(d) = ledge
            && let Some((t, x, vx, vy, speed)) = cross_y(d.y, false)
            && x >= d.x
            && x < d.x + d.width
        {
            consider(ShatterImpact {
                t,
                x,
                vx,
                vy,
                speed,
                surface: ShatterSurface::Dock,
                surface_y: d.y,
                rank: 1,
                plowed: false,
            });
        }
        if !self.clean_windows {
            let source = self.shatter_windows.as_deref().unwrap_or(windows);
            let catching = source
                .iter()
                .enumerate()
                .filter(|(_, w)| crate::catches_snow(&w.frame) && !self.panels.contains(&w.id))
                .take(crate::MAX_SNOW_WINDOWS);
            for (i, w) in catching {
                let f = w.frame;
                if f.y <= 0.0 || f.y >= self.floor {
                    continue;
                }
                let Some((t, x, vx, vy, speed)) = cross_y(f.y, false) else {
                    continue;
                };
                if x < f.x || x >= f.x + f.width || !breaks(vy, speed) {
                    continue;
                }
                let hit_pt = [x, f.y];
                if self.last_dock.is_some_and(|d| d.contains(hit_pt)) {
                    continue;
                }
                if source[..i].iter().any(|front| front.frame.contains(hit_pt)) {
                    continue;
                }
                consider(ShatterImpact {
                    t,
                    x,
                    vx,
                    vy,
                    speed,
                    surface: ShatterSurface::Window(w.id),
                    surface_y: f.y,
                    rank: 0,
                    plowed: false,
                });
            }
        }
        // A soft landing on the Dock still stops the fall before the floor.
        best.filter(|hit| breaks(hit.vy, hit.speed))
    }

    /// The impact that breaks object `i` in this step, unless a ball that can carry it is in the way.
    fn breaking_impact(
        &self,
        i: usize,
        dt: f64,
        flight: Flight,
        ledge: Option<Rect>,
        windows: &[Window],
    ) -> Option<ShatterImpact> {
        let object = &self.objects[i];
        let impact = self.shatter_impact(object, flight, dt, ledge, windows)?;
        let start = object.bottom();
        let end = Ball {
            x: impact.x,
            y: impact.surface_y - start.r,
            ..start
        };
        let caught = self.objects.iter().any(|o| {
            o.flight.is_none()
                && !self.holding_balls(o.id)
                && o.carries(object)
                && landing(start, end, o.top()).is_some()
        });
        (!caught).then_some(impact)
    }

    fn shatter(&mut self, i: usize, impact: ShatterImpact, dt: f64, flight: Flight) {
        let mut object = self.objects.remove(i);
        object.balls[0].x = impact.x;
        object.balls[0].y = impact.surface_y - object.balls[0].r;
        object.flight = None;
        // Finish unloading up to the exact contact time, including
        // the fraction of the last airborne frame.
        object.pack(impact.t, self.width, false, self.reduced_motion);
        let shatter_id = self.next_shatter_id;
        self.next_shatter_id += 1;
        let mut shatter_balls = Vec::with_capacity(object.balls.len());
        for idx in 0..object.balls.len() {
            let b = object.balls[idx];
            let seam_below = (idx > 0)
                .then(|| b.seam_below(object.balls[idx - 1]).map(|[y, _, w]| [y, w]))
                .flatten();
            shatter_balls.push(ShatterBall {
                x: b.x,
                y: b.center_y(),
                r: b.r,
                axes: b.axes(),
                spin: b.spin,
                seed: b.seed,
                seam_below,
            });
        }
        let radii: Vec<f64> = object.balls.iter().map(|b| b.r).collect();
        let material: Vec<(f64, f64)> = object.balls.iter().map(|b| (b.seed, b.spin)).collect();
        self.pending_shatters.push(ShatterEvent {
            id: shatter_id,
            surface: impact.surface,
            surface_y: impact.surface_y,
            impact_x: impact.x,
            velocity: [impact.vx, impact.vy],
            impact_speed: impact.speed,
            remaining_dt: (dt - impact.t).max(0.0),
            balls: shatter_balls,
            plowed: impact.plowed,
            reduce_motion: self.reduced_motion,
        });
        self.pending_shatter_undo.push(ShatterUndo {
            shatter_id,
            saved: Saved {
                x: flight.origin_x,
                radii,
            },
            material,
            plowed: impact.plowed,
        });
        self.unsaved = true;
        if !self.holding() && self.objects.iter().all(|o| o.flight.is_none()) {
            self.before_drag = None;
        }
    }

    /// Moves object `i` if it flies; returns whether it landed. Landing on a ball at least as large,
    /// with room in the stack, it joins that snowman; otherwise it falls past.
    fn fly(
        &mut self,
        i: usize,
        dt: f64,
        mut flight: Flight,
        windows: &[Window],
        mut cat: Option<&mut CatBody>,
    ) -> bool {
        let (width, floor) = (self.width, self.floor);
        let ledge = shelf(self.last_dock, floor);
        if flight.rolling {
            return self.roll(i, dt, flight, ledge, cat);
        }
        if flight.aim.is_some() {
            self.guide_drop(i, &mut flight, dt);
        }
        if flight.user_released
            && let Some(impact) = self.breaking_impact(i, dt, flight, ledge, windows)
        {
            // A ball that meets the cat first is the cat's.
            if self.objects[i].balls.len() == 1
                && let Some(cat) = cat.as_deref_mut()
            {
                let object = &mut self.objects[i];
                let start = object.bottom();
                if cat.sweep(object, start, flight, impact.t, width) {
                    return false;
                }
            }
            self.shatter(i, impact, dt, flight);
            return false;
        }
        let object = &mut self.objects[i];
        let r = object.widest();
        let start = object.bottom();
        let mut vel = flight.vel;
        vel[1] += GRAVITY * dt;
        let b = &mut object.balls[0];
        b.x += vel[0] * dt;
        b.y += (flight.vel[1] + vel[1]) * 0.5 * dt;
        if b.x < r || b.x > width - r {
            b.x = b.x.clamp(r, (width - r).max(r));
            vel[0] = 0.;
        }
        if let Some(d) = ledge {
            Self::round_corner(d, b, r, width, &mut vel);
        }
        object.flight = Some(Flight { vel, ..flight });
        object.stack();
        let falling = object.bottom();
        let size = object.balls.len();
        if vel[1] <= 0.0 {
            if size == 1
                && let Some(cat) = cat
            {
                cat.sweep(object, start, flight, dt, width);
            }
            return false;
        }
        // Test the swept path at the edge of the Dock, even on a long, low-fps frame.
        let contact = ledge.and_then(|d| {
            let dy = falling.y - start.y;
            if dy <= 0.0 {
                return None;
            }
            let t = (d.y - start.r - start.y) / dy;
            let x = start.x + t * (falling.x - start.x);
            ((0.0..=1.0).contains(&t) && x >= d.x && x < d.x + d.width).then_some((t, x))
        });
        let hit = self
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.flight.is_none() && !self.holding_balls(o.id))
            .filter_map(|(k, o)| {
                let top = o.top();
                let t = landing(start, falling, top)?;
                (contact.is_none_or(|(land, _)| t <= land)
                    && start.y + t * (falling.y - start.y) <= floor - falling.r)
                    .then_some((t, k, top))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if size == 1
            && let Some(cat) = cat.as_deref_mut()
        {
            let stop = hit
                .map(|h| h.0)
                .or_else(|| contact.map(|c| c.0))
                .unwrap_or(1.);
            let drop = floor - start.r - start.y;
            let floor_time = ((flight.vel[1].powi(2) + 2. * GRAVITY * drop.max(0.)).sqrt()
                - flight.vel[1])
                / GRAVITY;
            let object = &mut self.objects[i];
            if cat.sweep(
                object,
                start,
                flight,
                (dt * stop).min(floor_time.max(0.)),
                width,
            ) {
                return false;
            }
            // Use the swept landing time for the captured game as well.
            // Finishing the whole step at 15 Hz can push the centre several
            // points through the waiting paw before the swat even starts.
            if cat.rebound_speed.is_some() && hit.is_none() && contact.is_none() && floor_time < dt
            {
                let x = (start.x + flight.vel[0] * floor_time).clamp(r, (width - r).max(r));
                if surface_at(ledge, floor, x) == floor {
                    object.balls[0].x = x;
                }
            }
        }
        if let Some((t, k, top)) = hit {
            if self.objects[k].carries(&self.objects[i]) {
                let mut object = self.objects.remove(i);
                let k = if k > i { k - 1 } else { k };
                let mut lower = self.objects.remove(k);
                // Use the same ellipse normal as the swept landing test.
                let drop = t * (falling.y - start.y);
                let [sx, sy] = start.axes();
                let [tx, ty] = top.axes();
                let nx = (top.x - start.x - t * (falling.x - start.x)) / (sx + tx).powi(2);
                let ny = (top.center_y() - start.center_y() - drop) / (sy + ty).powi(2);
                let closing = nx * flight.vel[0] + ny * flight.down_speed(drop);
                let normal_speed = (closing / nx.hypot(ny).max(f64::EPSILON)).max(0.);
                let load: f64 = object.balls.iter().map(|b| b.r * b.r).sum();
                let overlap = start.y + start.r - (top.center_y() - ty);
                object.balls[0].joint = Joint::touch(start.r, overlap, normal_speed);
                object.balls[0].packing.impact(normal_speed);
                let transfer = (2. * load / (load + top.r * top.r)).min(1.);
                lower
                    .balls
                    .last_mut()
                    .unwrap()
                    .packing
                    .impact(normal_speed * transfer);
                self.transfer_scoops(object.id, 0, lower.id, lower.balls.len());
                lower.balls.extend(object.balls);
                if flight.dragged_from.is_some_and(|id| id != lower.id) {
                    self.new_snowman = self.new_snowman.max(lower.balls.len());
                }
                lower.stack();
                self.objects.push(lower);
                return true;
            }
            let side = if start.x + t * (falling.x - start.x) >= top.x {
                1.0
            } else {
                -1.0
            };
            let object = &mut self.objects[i];
            object.balls[0].x = (top.x + side * (falling.r + top.r)).clamp(r, (width - r).max(r));
            object.stack();
        }
        let object = &mut self.objects[i];
        if hit.is_none()
            && let Some((_, x)) = contact
        {
            object.balls[0].x = x;
        }
        let base = surface_at(ledge, floor, object.bottom().x);
        if falling.y < base - falling.r {
            return false;
        }
        let drop = (base - start.r - start.y).max(0.0);
        let land_t = (((flight.vel[1].powi(2) + 2.0 * GRAVITY * drop).sqrt() - flight.vel[1])
            / GRAVITY)
            .clamp(0.0, dt);
        if hit.is_none() && contact.is_none() && land_t < dt {
            let x = (start.x + flight.vel[0] * land_t).clamp(r, (width - r).max(r));
            if surface_at(ledge, floor, x) == base {
                object.balls[0].x = x;
            }
        }
        let speed = flight.down_speed(base - falling.r - start.y);
        object.balls[0].packing.impact(speed);
        object.balls[0].y = base - falling.r;
        let roll_vx = (vel[0] * LAND_ROLL).clamp(-LAND_ROLL_MAX, LAND_ROLL_MAX);
        if size == 1 && hit.is_none() && roll_vx.abs() >= ROLL_MIN {
            let roll_flight = Flight {
                vel: [roll_vx, 0.0],
                rolling: true,
                ..flight
            };
            object.flight = Some(roll_flight);
            object.stack();
            return self.roll(i, (dt - land_t).max(0.0), roll_flight, ledge, cat);
        }
        object.flight = None;
        object.stack();
        true
    }

    /// The objects as kept: each standing on the floor where it is.
    pub fn saved(&self) -> Vec<Saved> {
        self.objects
            .iter()
            .map(|o| Saved {
                x: self
                    .grasp
                    .filter(|g| g.id == o.id)
                    .map_or(o.kept_x(), |g| g.saved_x),
                radii: o.balls.iter().map(|b| b.r).collect(),
            })
            .collect()
    }
}

/// Every screen's objects, by screen key; screens not seen yet keep theirs in `kept`.
#[derive(Default)]
pub struct Desks {
    path: Option<PathBuf>,
    load_error: Option<std::io::Error>,
    kept: Objects,
    desks: Vec<(String, Desk)>,
    removed: BTreeMap<String, undo::Removed>,
}

/// What Home shows about snowballs, all from the same frame.
#[derive(Debug, Default, PartialEq)]
pub struct SnowballState {
    pub per_screen: Vec<(String, Snowballs)>,
    pub total: Snowballs,
    pub undo: BTreeMap<String, Snowballs>,
    pub snowman: Option<Vec<f32>>,
}

/// Resolve one display and a preferred local x before queuing a desktop action.
pub fn snowball_screen(
    requested: Option<&str>,
    off: &[String],
    pointer: [f64; 2],
    screens: impl IntoIterator<Item = (String, Rect)>,
) -> Result<(String, f64), &'static str> {
    let mut screens = screens.into_iter();
    let Some(key) = requested else {
        return screens
            .find(|(_, frame)| frame.contains(pointer))
            .map(|(key, frame)| (key, pointer[0] - frame.x))
            .ok_or(tr("Try again on a connected display."));
    };
    let (key, frame) = screens
        .find(|(k, _)| k == key)
        .ok_or(tr("The selected display is no longer connected."))?;
    if off.contains(&key) {
        return Err(tr("Turn on the selected display in Snow first."));
    }
    // A pointer on another display gives no useful position. Search near the centre instead.
    let x = if frame.contains(pointer) {
        pointer[0] - frame.x
    } else {
        frame.width / 2.0
    };
    Ok((key, x))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnowballScope<'a> {
    Screen(&'a str),
    /// Includes saved layouts on disconnected screens.
    All,
}

impl SnowballScope<'_> {
    fn includes(self, key: &str) -> bool {
        match self {
            Self::Screen(screen) => screen == key,
            Self::All => true,
        }
    }

    pub fn counts(self, desks: &Desks) -> Snowballs {
        let mut counts = Snowballs::default();
        let mut count = |balls| match balls {
            0 => {}
            1 => counts.loose += 1,
            _ => counts.snowmen += 1,
        };
        for (key, saved) in &desks.kept.screens {
            if self.includes(key) {
                for object in saved {
                    count(object.radii.len());
                }
            }
        }
        for (key, desk) in &desks.desks {
            if self.includes(key) {
                for object in &desk.objects {
                    count(object.balls.len());
                }
            }
        }
        counts
    }

    pub fn prepare_removal(
        self,
        desks: &Desks,
        confirmed: Option<Snowballs>,
    ) -> Result<(PathBuf, Objects), &'static str> {
        let counts = self.counts(desks);
        if counts == Snowballs::default() {
            return Err(match self {
                Self::Screen(_) => tr("There are no snowballs or snowmen on this display."),
                Self::All => tr("There are no snowballs or snowmen to remove."),
            });
        }
        if confirmed.is_some_and(|expected| expected != counts) {
            return Err(tr("The snowballs changed. Please try again."));
        }
        let (path, mut objects) = desks
            .to_save()
            .ok_or(tr("Desktop positions can’t be saved right now."))?;
        self.remove_from(&mut objects);
        Ok((path, objects))
    }

    fn remove_from(self, objects: &mut Objects) {
        objects.screens.retain(|key, _| !self.includes(key));
    }
}

impl Desks {
    /// Loads the objects kept in `objects.json` beside the settings at `path`; without a path there
    /// are none and nothing is saved.
    pub fn load(path: Option<PathBuf>) -> Self {
        let Some(path) = path.map(|p| p.with_file_name("objects.json")) else {
            return Self::default();
        };
        match crate::persistence::load(&path, true) {
            Ok(kept) => Self {
                path: Some(path),
                kept,
                ..Self::default()
            },
            // A recovered file needs a fresh load before this desk can safely save.
            Err(error) => Self {
                kept: Objects::load(&path),
                load_error: Some(error),
                ..Self::default()
            },
        }
    }

    pub fn holding(&self) -> bool {
        self.desks.iter().any(|(_, desk)| desk.holding())
    }

    pub fn cancel_cat(&mut self, key: Option<&str>) -> bool {
        let mut cancelled = false;
        for (k, desk) in &mut self.desks {
            if key.is_none_or(|wanted| wanted == k) {
                cancelled |= desk.cancel_cat();
            }
        }
        cancelled
    }

    pub fn load_error(&self) -> Option<&std::io::Error> {
        self.load_error.as_ref()
    }

    /// Runs `f` on the desk of screen `key`, which is `size` points.
    pub fn desk<T>(&mut self, key: &str, size: [f64; 2], f: impl FnOnce(&mut Desk) -> T) -> T {
        let i = match self.desks.iter().position(|(k, _)| k == key) {
            Some(i) => i,
            None => {
                let kept = self.kept.screens.remove(key).unwrap_or_default();
                let mut desk = Desk::new(size[0], size[1], &kept);
                desk.cozy_box.saved_x = self.kept.cozy_box_x.remove(key);
                desk.tree.saved_x = self.kept.tree_x.remove(key);
                desk.tree.saved_y = desk.tree.saved_x.and(self.kept.tree_y.remove(key));
                self.desks.push((key.to_owned(), desk));
                self.desks.len() - 1
            }
        };
        let desk = &mut self.desks[i].1;
        desk.fit(size[0], size[1]);
        let out = f(desk);
        let shatters = std::mem::take(&mut desk.pending_shatter_undo);
        desk.snowballs_edited &= shatters.is_empty();
        for shatter in shatters {
            self.record_shatter_undo(key, shatter);
        }
        out
    }

    /// What to write: kept objects merged with every live desk's saved ones, empty screens dropped.
    pub fn to_save(&self) -> Option<(PathBuf, Objects)> {
        let path = self.path.clone()?;
        let mut objects = self.kept.clone();
        for (key, desk) in &self.desks {
            let balls = desk.before_drag.clone().unwrap_or_else(|| desk.saved());
            objects.screens.insert(key.clone(), balls);
            if let Some(x) = desk.cozy_box.saved_x {
                objects.cozy_box_x.insert(key.clone(), x);
            }
            if let Some(x) = desk.tree.saved_x {
                objects.tree_x.insert(key.clone(), x);
                if let Some(y) = desk.tree.saved_y {
                    objects.tree_y.insert(key.clone(), y);
                }
            }
        }
        objects.screens.retain(|_, saved| !saved.is_empty());
        Some((path, objects))
    }

    /// Only the writer taking a snapshot can retire a frame's request.
    pub fn take_write(&mut self) -> Option<(PathBuf, Objects)> {
        for (_, desk) in &mut self.desks {
            desk.save_requested = false;
        }
        self.to_save()
    }

    /// Keep a failed snapshot pending for shutdown without asking every frame to retry.
    pub fn write_failed(&mut self) {
        for (_, desk) in &mut self.desks {
            desk.save_requested = true;
        }
    }

    /// A release can happen either side of the last frame before quit.
    pub fn has_unsaved_changes(&self) -> bool {
        self.desks
            .iter()
            .any(|(_, desk)| desk.unsaved || desk.save_requested)
    }

    /// Let each screen choose a fresh spot on its next frame, including after reconnecting.
    pub fn reset_tree_positions(&mut self) {
        self.forget_removal();
        self.kept.reset_tree_positions();
        for (_, desk) in &mut self.desks {
            desk.reset_tree_position();
        }
    }

    /// Ball radii, bottom first, of the tallest snowman on the given screens.
    pub fn snowman_on<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> Option<Vec<f64>> {
        let mut tallest: Option<Vec<f64>> = None;
        let mut consider = |radii: Vec<f64>| {
            let height = |r: &[f64]| (r.len(), r.iter().sum::<f64>());
            if radii.len() >= 2
                && tallest
                    .as_deref()
                    .is_none_or(|t| height(&radii) > height(t))
            {
                tallest = Some(radii);
            }
        };
        let mut seen = Vec::new();
        for key in keys {
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            if let Some((_, desk)) = self.desks.iter().find(|(k, _)| k == key) {
                for o in &desk.objects {
                    consider(o.balls.iter().map(|b| b.r).collect());
                }
            } else if let Some(saved) = self.kept.screens.get(key) {
                for (_, radii) in kept_objects(saved) {
                    consider(radii);
                }
            }
        }
        tallest
    }

    pub fn snowball_state(&mut self, keys: Vec<String>) -> SnowballState {
        let snowman = self.snowman_on(keys.iter().map(String::as_str));
        SnowballState {
            per_screen: keys
                .into_iter()
                .map(|key| {
                    let counts = SnowballScope::Screen(&key).counts(self);
                    (key, counts)
                })
                .collect(),
            total: self.snowballs(),
            undo: self.undo_counts(),
            snowman: snowman.map(|radii| radii.into_iter().map(|r| r as f32).collect()),
        }
    }

    /// Loose snowballs and snowmen across every known screen, live and offline.
    pub fn snowballs(&self) -> crate::ipc::Snowballs {
        let mut counts = crate::ipc::Snowballs::default();
        for saved in self.kept.screens.values() {
            count_saved(saved, &mut counts);
        }
        for (_, desk) in &self.desks {
            let c = desk.snowballs();
            counts.loose += c.loose;
            counts.snowmen += c.snowmen;
        }
        counts
    }
}

/// Sanitises kept objects the same way a live desk loads them: up to `BALLS` total, at most
/// `STACK` finite clamped radii per object.
fn kept_objects(saved: &[Saved]) -> Vec<(f64, Vec<f64>)> {
    let mut out = Vec::new();
    let mut total = 0;
    for s in saved {
        let radii: Vec<f64> = s
            .radii
            .iter()
            .copied()
            .take(STACK)
            .filter(|r| r.is_finite())
            .map(|r| r.clamp(1.0, MAX_RADIUS))
            .collect();
        if radii.is_empty() {
            continue;
        }
        if total + radii.len() > BALLS {
            break;
        }
        total += radii.len();
        out.push((s.x, radii));
    }
    out
}

fn count_saved(saved: &[Saved], counts: &mut crate::ipc::Snowballs) {
    for s in saved {
        if s.radii.len() >= 2 {
            counts.snowmen += 1;
        } else if !s.radii.is_empty() {
            counts.loose += 1;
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

    #[test]
    fn a_clump_becomes_the_same_grabbable_saved_ball_at_scoop_mass() {
        let mut desk = desk();
        let small = desk.clump([140., 500.], 1., SNOWBALL_AREA / 4., None);
        assert_eq!(small.r, NEW_RADIUS / 2.);
        assert_eq!(small.x - small.r, 140. - TOUCH);
        assert!(!desk.finish_clump(small, 0.));
        assert!(!desk.grab([140., 496.], 0.));
        assert!(desk.saved().is_empty());
        let full = desk.clump([240., 500.], 1., SNOWBALL_AREA, Some(small));
        assert_eq!(full.x - full.r, 240. - TOUCH);
        assert_eq!(full.seed(), small.seed());
        assert!(full.spin > small.spin);
        assert!(desk.finish_clump(full, 200.));
        assert_eq!(desk.balls().next(), Some(full));
        assert!(
            settle(&mut desk),
            "it rolls on, then saves where it stopped"
        );
        let b = desk.balls().next().unwrap();
        assert!((15. ..40.).contains(&(b.x - full.x)), "{}", b.x - full.x);
        assert_eq!(desk.saved()[0].radii, [NEW_RADIUS]);
        assert!(desk.grab([b.x, 492.], 0.1));
    }

    fn with_snowman() -> Desk {
        Desk::new(
            800.0,
            500.0,
            &[Saved {
                x: 100.0,
                radii: vec![18.0, 12.0, 8.0],
            }],
        )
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
        assert_eq!(
            desk.make_snowball(300.0, None, &[], false),
            Err(PlacementError::Full)
        );
    }

    #[test]
    fn foreground_follows_split_stacks_and_throws_in_drawing_order() {
        let mut desk = with_snowman();
        desk.add(390.0);
        let dock = Some(Rect::new(200.0, 420.0, 400.0, 80.0));
        desk.step_on_desktop(DT, dock, &[]);
        assert_eq!(desk.foreground_balls(), 0);
        let middle = desk.balls().nth(1).unwrap();
        assert!(desk.grab([middle.x, middle.y], 0.0));
        assert!(!desk.dragging_tree());
        desk.drag([550.0, 200.0], 0.1);
        desk.step_on_desktop(DT, None, &[]);
        assert_eq!(desk.foreground_balls(), 0b1100);
        desk.release(0.5);
        desk.make_snowball(700.0, None, &[], false).unwrap();
        desk.step(DT);
        // Neither the falling Dock ball nor the newly created one is a user drop.
        assert_eq!(desk.foreground_balls(), 0b01100);
        assert!(desk.grab([100.0, 482.0], 0.6));
        assert_eq!(desk.foreground_balls(), 0b10110);
        desk.drag([120.0, 350.0], 0.8);
        desk.release(0.8);
        desk.step(DT);
        assert_eq!(desk.foreground_balls(), 0b10110);
        assert!(settle(&mut desk));
        assert_eq!(desk.foreground_balls(), 0);
    }

    #[test]
    fn a_released_roller_stays_in_front_only_until_its_scoop_is_taken() {
        let dock = Some(Rect::new(200.0, 420.0, 400.0, 80.0));
        for (x, y) in [(100.0, 492.0), (300.0, 412.0)] {
            let mut desk = desk();
            desk.add(x);
            desk.add(700.0);
            desk.step_on_desktop(DT, dock, &[]);
            assert!(desk.grab([x, y], 0.0));
            desk.drag([x + 92.0, y], 0.2);
            desk.release(0.3);
            assert!(desk.step_on_desktop(DT, dock, &[]));
            assert_eq!(desk.foreground_balls(), 0b10);
            assert_eq!(desk.take_scoop().is_some(), y == 492.0);
            assert_eq!(desk.take_dock_scoop().is_some(), y == 412.0);
            assert_eq!(desk.foreground_balls(), 0);
            desk.gain(100.0);
            assert!(desk.balls().last().unwrap().r > NEW_RADIUS);
            desk.step_on_desktop(DT, dock, &[]);
            let b = desk.balls().last().unwrap();
            if y == 492.0 {
                assert!(b.x + b.r <= 200., "{b:?}");
            }
        }
    }

    #[test]
    fn a_held_ball_cannot_shift_a_previous_roller_when_the_dock_moves() {
        let mut desk = desk();
        desk.add(100.);
        desk.add(300.);
        desk.step_on_desktop(DT, None, &[]);
        assert!(desk.grab([100., 492.], 0.));
        desk.drag([180., 492.], 0.2);
        desk.release(0.3);
        desk.step_on_desktop(DT, None, &[]);
        assert!(desk.take_scoop().is_some());
        assert!(desk.grab([300., 492.], 1.));
        desk.drag([180., 480.], 1.1);
        desk.step_on_desktop(DT, Some(Rect::new(500., 450., 200., 50.)), &[]);
        assert_eq!(desk.objects[0].bottom().x, 180.);
    }

    #[test]
    fn a_late_scoop_leaves_room_for_the_neighbour() {
        let mut desk = desk();
        desk.add(100.);
        desk.add(208.);
        desk.step_on_desktop(DT, None, &[]);
        assert!(desk.grab([100., 492.], 0.));
        desk.drag([192., 492.], 0.2);
        desk.release(0.3);
        assert!(desk.step_on_desktop(DT, None, &[]));
        assert!(desk.take_scoop().is_some());
        desk.gain(100.);
        desk.step_on_desktop(DT, None, &[]);
        let a = desk.objects[0].bottom();
        let b = desk.objects[1].bottom();
        assert_eq!(a.x, 208.);
        assert!(
            (a.x - b.x).hypot(a.y - b.y) + 0.01 >= a.r + b.r,
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn a_late_scoop_grows_the_roller_even_after_it_joins_a_stack() {
        let mut desk = Desk::new(
            800.,
            500.,
            &[(100., 8.), (150., 16.)].map(|(x, r)| Saved { x, radii: vec![r] }),
        );
        assert!(desk.grab([100., 492.], 0.));
        desk.drag([130., 492.], 0.1);
        assert!(desk.take_scoop().is_some());
        desk.drag([150., 463.], 0.2);
        desk.release(0.5);
        assert!(desk.step(DT));
        assert_eq!(desk.saved()[0].radii, [16., 8.]);
        desk.gain(100.);
        assert_eq!(desk.saved()[0].radii, [16., packed_radius(8., 100.)]);
        desk.gain(1e6);
        assert_eq!(desk.saved()[0].radii, [16., 16.]);
    }

    #[test]
    fn a_scoop_follows_its_own_ball_even_after_stacking() {
        let mut desk = desk();
        for x in [100.0, 150.0, 300.0] {
            desk.add(x);
        }
        let dock = Some(Rect::new(200.0, 420.0, 400.0, 80.0));
        desk.step_on_desktop(DT, dock, &[]);
        assert!(desk.grab([100.0, 492.0], 0.0));
        desk.drag([130.0, 492.0], 0.1);
        desk.drag([150.0, 476.0], 0.2);
        desk.release(0.5);
        assert!(desk.step_on_desktop(DT, dock, &[]));
        assert_eq!(desk.saved()[1].radii, [NEW_RADIUS; 2]);
        assert_eq!(desk.foreground_balls(), 0b100);
        assert!(desk.take_scoop().is_some());
        assert_eq!(desk.foreground_balls(), 0);
    }

    #[test]
    fn a_cut_feeds_the_ball_that_made_it_while_another_one_rolls() {
        let mut desk = Desk::new(
            800.,
            500.,
            &[100., 300.].map(|x| Saved { x, radii: vec![8.] }),
        );
        let radii = |desk: &Desk| [0, 1].map(|i| desk.saved()[i].radii[0]);
        assert!(desk.grab([100., 492.], 0.));
        desk.drag([130., 492.], 0.1);
        desk.release(0.5);
        assert!(desk.grab([300., 492.], 1.));
        // The first path has not been taken yet, so the two don't merge.
        desk.drag([330., 492.], 1.1);
        let first = desk.take_scoop().unwrap();
        assert!(first[1] < 140., "{first:?}");
        desk.drag([360., 492.], 1.2);
        desk.gain(100.);
        desk.release(1.5);
        let (packed, mut now) = (packed_radius(8., 100.), radii(&desk));
        now.sort_by(f64::total_cmp);
        assert_eq!(now, [8., packed]);
        let second = desk.take_scoop().unwrap();
        assert!(second[0] > 320., "{second:?}");
        desk.gain(100.);
        assert_eq!(radii(&desk), [packed; 2]);
    }

    #[test]
    fn only_a_held_tree_is_in_front() {
        let mut desk = desk();
        desk.set_tree(true, true);
        desk.step(DT);
        let [x, y] = desk.tree_base().unwrap();
        assert!(!desk.dragging_tree());
        assert!(desk.grab([x, y - 10.0], 0.0));
        assert!(desk.dragging_tree());
        desk.drag([400.0, 400.0], 0.1);
        assert!(desk.dragging_tree());
        assert_eq!(desk.foreground_balls(), 0);
        desk.release(0.2);
        assert!(!desk.dragging_tree());
        assert!(desk.grab([400.0, 400.0], 0.3));
        desk.set_tree(false, false);
        assert!(!desk.dragging_tree());
    }

    #[test]
    fn restoring_the_dock_behind_a_window_keeps_the_saved_positions() {
        let saved = [(51.0, 14.5), (429.5, 17.3), (1402.7, 26.1), (322.5, 29.0)]
            .map(|(x, r)| Saved { x, radii: vec![r] });
        let mut desk = Desk::new(1512.0, 982.0, &saved);
        let windows = [Window {
            id: 1,
            frame: Rect::new(0.0, 40.0, 1512.0, 857.0),
            seen: 0.0,
        }];
        for left in [205.0, 190.0] {
            let dock = Some(Rect::new(left, 897.0, 1512.0 - 2.0 * left, 85.0));
            assert!(!desk.step_on_desktop(DT, dock, &windows));
            assert_eq!(desk.saved(), saved);
            for (b, base) in desk.balls().zip([982.0, 897.0, 982.0, 897.0]) {
                assert_eq!(b.y + b.r, base);
            }
            assert!(!desk.step_on_desktop(DT, dock, &[]));
            assert_eq!(desk.saved(), saved);
        }
    }

    #[test]
    fn resting_balls_follow_the_dock_down_behind_a_window_without_saving() {
        let saved = [
            (517.0, vec![29.0, 14.5]),
            (579.0, vec![17.3]),
            (639.0, vec![26.8]),
        ]
        .map(|(x, radii)| Saved { x, radii });
        let mut desk = Desk::new(1512.0, 982.0, &saved);
        let windows = [Window {
            id: 1,
            frame: Rect::new(0.0, 40.0, 1512.0, 857.0),
            seen: 0.0,
        }];
        let dock = Some(Rect::new(50.0, 897.0, 1412.0, 85.0));
        assert!(!desk.step_on_desktop(DT, dock, &windows));
        let before: Vec<_> = desk.balls().collect();
        let lower = Some(Rect::new(48.0, 898.0, 1416.0, 84.0));
        let save = desk.step_on_desktop(DT, lower, &windows);
        assert_eq!(desk.saved(), saved, "save = {save}");
        assert!(!save);
        for (a, b) in before.iter().zip(desk.balls()) {
            assert_eq!((b.x, b.y), (a.x, a.y + 1.0));
        }

        assert!(!desk.step_on_desktop(DT, None, &windows));
        assert!((0..30).any(|_| desk.step_on_desktop(DT, None, &windows)));
        assert_eq!(desk.balls().next().unwrap().y, 982.0 - 29.0);
        assert_eq!(desk.saved(), saved);
    }

    #[test]
    fn old_balls_under_the_dock_reappear_separately_and_stay_put_across_launches() {
        let dock = Some(Rect::new(254.5, 897.0, 1003.0, 85.0));
        let saved = [1132.0, 1091.0, 1098.0, 1080.0].map(|x| Saved {
            x,
            radii: vec![8.0],
        });
        let mut desk = Desk::new(1512.0, 982.0, &saved);
        assert!(desk.step_on_desktop(DT, dock, &[]));
        let balls: Vec<_> = desk.balls().collect();
        assert_eq!(balls.len(), 4);
        for (i, b) in balls.iter().enumerate() {
            assert!(b.x - b.r >= 254.5 && b.x + b.r <= 1257.5);
            assert_eq!(b.y + b.r, 897.0);
            assert_eq!(desk.ball_at([b.x, b.y]), Some(*b));
            assert!(balls[..i].iter().all(|a| (a.x - b.x).abs() > a.r + b.r));
        }
        let mut again = Desk::new(1512.0, 982.0, &desk.saved());
        assert!(!again.step_on_desktop(DT, dock, &[]));
        assert_eq!(again.saved(), desk.saved());
    }

    #[test]
    fn repeated_clicks_clear_the_dock_the_window_and_each_other_even_mid_drop() {
        let mut desk = desk();
        let dock = Some(Rect::new(240.0, 410.0, 320.0, 90.0));
        let windows = [Window {
            id: 12,
            frame: Rect::new(560.0, 100.0, 240.0, 400.0),
            seen: 0.0,
        }];
        for _ in 0..3 {
            desk.make_snowball(510.0, dock, &windows, false).unwrap();
        }
        assert!(desk.balls().all(|b| b.y < 500.0 - b.r));
        assert!((0..30).any(|_| desk.step_on_desktop(DT, dock, &windows)));
        assert_eq!(desk.saved().len(), 3);
        let balls: Vec<_> = desk.balls().collect();
        for (i, b) in balls.iter().enumerate() {
            assert!(b.x - b.r >= 240.0 && b.x + b.r <= 560.0);
            assert_eq!(b.y, 410.0 - b.r);
            assert!(balls[..i].iter().all(|a| (a.x - b.x).abs() > a.r + b.r));
        }
    }

    #[test]
    fn a_tight_gap_can_fit_a_ball_but_a_blocked_floor_keeps_the_desk_unchanged() {
        let mut desk = desk();
        let dock = Some(Rect::new(0.0, 430.0, 784.0, 70.0));
        let windows = [Window {
            id: 1,
            frame: Rect::new(0.0, 10.0, 800.0, 420.0),
            seen: 0.0,
        }];
        desk.make_snowball(600.0, dock, &windows, true).unwrap();
        assert_eq!(desk.balls().next().unwrap().y, 492.0);
        let was = desk.saved();
        assert_eq!(
            desk.make_snowball(600.0, dock, &windows, false),
            Err(PlacementError::NoRoom)
        );
        assert_eq!(desk.saved(), was);
    }

    #[test]
    fn a_snowman_dragged_to_the_middle_stays_together_on_the_dock() {
        let mut desk = with_snowman();
        let dock = Some(Rect::new(200.0, 415.0, 400.0, 85.0));
        assert!(!desk.step_on_desktop(DT, dock, &[]));
        assert!(desk.grab([100.0, 482.0], 0.0));
        desk.drag([400.0, 482.0], 0.5);
        assert!(!desk.step_on_desktop(DT, dock, &[]));
        assert!(desk.balls().all(|b| b.x == 400.0));
        desk.release(1.0);
        assert!(desk.step_on_desktop(DT, dock, &[]));
        assert!(desk.balls().all(|b| b.x == 400.0));
        assert_eq!(desk.balls().next().unwrap().y, 415.0 - 18.0);
        assert_eq!(desk.saved()[0].radii, [18.0, 12.0, 8.0]);
    }

    #[test]
    fn a_drop_clears_even_a_partly_covered_head_but_dock_changes_keep_the_stack_in_place() {
        let mut desk = with_snowman();
        let dock = Some(Rect::new(200.0, 420.0, 400.0, 80.0));
        let mut window = Window {
            id: 1,
            frame: Rect::new(300.0, 0.0, 170.0, 350.0),
            seen: 0.0,
        };
        desk.step_on_desktop(DT, dock, &[window]);
        assert!(desk.grab([100.0, 482.0], 0.0));
        desk.drag([400.0, 402.0], 0.1);
        desk.step_on_desktop(DT, dock, &[window]);
        let head = desk.balls().last().unwrap();
        assert_eq!(head.x, 400.0);
        assert!(head.y - head.r < 350.0 && head.y > 350.0);
        desk.release(0.5);
        assert!(desk.step_on_desktop(DT, dock, &[window]));
        let base = desk.balls().next().unwrap();
        assert!(base.x - base.r >= 470.0 && base.x + base.r <= 600.0);
        assert_eq!(base.y + base.r, 420.0);
        assert!(desk.balls().all(|b| b.x == base.x));
        assert_eq!(desk.foreground_balls(), 0);
        let saved = desk.saved();
        window.frame = Rect::new(300.0, 0.0, 350.0, 500.0);
        assert!(!desk.step_on_desktop(DT, dock, &[window]));
        assert!(!desk.step_on_desktop(DT, None, &[window]));
        assert_eq!(desk.foreground_balls(), 0);
        assert!((0..30).any(|_| desk.step_on_desktop(DT, None, &[window])));
        assert_eq!(desk.saved(), saved);
    }

    #[test]
    fn a_newly_joined_stack_moves_only_if_the_whole_stack_can_fit() {
        for width in [80.0, 800.0] {
            let mut desk = desk();
            desk.add(NEW_RADIUS);
            desk.add(200.0);
            let windows = [Window {
                id: 1,
                frame: Rect::new(0.0, 0.0, width, 475.0),
                seen: 0.0,
            }];
            assert!(desk.grab([200.0, 492.0], 0.0));
            desk.drag([NEW_RADIUS, 300.0], 0.1);
            desk.release(0.5);
            assert!(!desk.step_on_desktop(DT, None, &windows));
            assert_eq!(desk.foreground_balls(), 0b10);
            assert!((0..30).any(|_| desk.step_on_desktop(DT, None, &windows)));
            assert_eq!(desk.foreground_balls(), 0);
            let stack = &desk.saved()[0];
            assert_eq!(stack.radii, [NEW_RADIUS; 2]);
            if width == 800.0 {
                assert_eq!(stack.x, NEW_RADIUS);
            } else {
                assert!(stack.x - NEW_RADIUS >= width);
            }
        }
    }

    #[test]
    fn a_wider_dock_pushes_what_stands_beside_it_along() {
        let short = Some(Rect::new(254.5, 897.0, 1003.0, 85.0));
        let wide = Rect::new(126.0, 897.0, 1260.0, 85.0);
        let saved = |x: f64, radii: &[f64]| Saved {
            x,
            radii: radii.to_vec(),
        };
        let mut desk = Desk::new(
            1512.0,
            982.0,
            &[
                saved(200.0, &[18.0, 12.0]),
                saved(1313.5, &[8.0]),
                saved(1345.5, &[8.0]),
                saved(1377.5, &[8.0]),
                saved(1435.85, &[18.12]),
            ],
        );
        desk.step_on_desktop(DT, short, &[]);
        let before = desk.saved();
        desk.step_on_desktop(DT, Some(wide), &[]);
        let after = desk.saved();
        // The snowman and the first ball touch the glass, and the rest touch one another.
        assert_eq!(after[0].x, 126.0 - 18.0);
        assert_eq!(after[1].x, 1386.0 + 8.0);
        assert_eq!(after[2].x, after[1].x + 16.0);
        assert_eq!(after[3].x, after[2].x + 16.0);
        assert!((after[4].x - after[3].x - 2.0 * (8.0f64 * 18.12).sqrt()).abs() < 1e-9);
        assert!(!desk.has_flights());
        // It leaves them there when it shrinks again.
        desk.step_on_desktop(DT, short, &[]);
        assert_eq!(desk.saved(), after);
        assert_ne!(before, after);
    }

    #[test]
    fn a_ball_rolls_across_the_middle_and_only_scoops_from_the_surface_it_touches() {
        let mut desk = desk();
        let dock = Some(Rect::new(180.0, 420.0, 440.0, 80.0));
        desk.add(85.0);
        desk.step_on_desktop(DT, dock, &[]);
        assert!(desk.grab([85.0, 492.0], 0.0));
        desk.drag([115.0, 492.0], 0.1);
        desk.drag([250.0, 492.0], 0.2);
        desk.drag([400.0, 412.0], 0.3);
        assert!(desk.take_scoop().unwrap()[1] < 180.0);
        let track = desk.take_dock_scoop().unwrap();
        assert!(track[0] < 250.0 && track[1] > 400.0);
        assert_eq!(desk.take_dock_scoop(), None);
        desk.gain(250.0);
        desk.release(0.6);
        assert!(desk.step_on_desktop(DT, dock, &[]));
        let b = desk.balls().next().unwrap();
        assert!(b.r > NEW_RADIUS);
        assert_eq!((b.x, b.y + b.r), (400.0, 420.0));
        assert!(desk.grab([400.0, b.y], 1.0));
        desk.drag([720.0, 350.0], 1.1);
        desk.release(1.5);
        assert!((0..40).any(|_| desk.step_on_desktop(DT, dock, &[])));
        assert_eq!(desk.balls().next().unwrap().y, 500.0 - b.r);
    }

    #[test]
    fn a_throw_lands_on_the_dock_and_another_ball_can_stack_on_it_at_every_frame_rate() {
        let dock = Some(Rect::new(180.0, 420.0, 440.0, 80.0));
        for fps in crate::FRAME_RATES {
            let mut desk = desk();
            let dt = 1.0 / f64::from(fps);
            desk.step_on_desktop(dt, dock, &[]);
            for x in [85.0, 710.0] {
                desk.add(x);
                assert!(desk.grab([x, 492.0], 0.0));
                desk.drag([400.0, 250.0], 0.15);
                desk.drag([400.0, 270.0], 0.2);
                desk.drag([400.0, 300.0], 0.23);
                desk.release(0.23);
                assert!((0..fps).any(|_| desk.step_on_desktop(dt, dock, &[])));
            }
            assert_eq!(
                desk.saved(),
                [Saved {
                    x: 400.0,
                    radii: vec![8.0, 8.0]
                }],
                "{fps} fps"
            );
            assert_eq!(desk.balls().next().unwrap().y, 412.0);
            assert_eq!(desk.take_new_snowman(), Some(2));
        }
    }

    #[test]
    fn a_drop_on_a_covered_part_of_the_dock_finds_free_space_without_moving_other_balls() {
        let mut desk = desk();
        let dock = Some(Rect::new(180.0, 420.0, 440.0, 80.0));
        let window = Window {
            id: 42,
            frame: Rect::new(260.0, 0.0, 270.0, 420.0),
            seen: 0.0,
        };
        desk.add(390.0);
        desk.add(50.0);
        desk.step_on_desktop(DT, dock, &[]);
        assert!(desk.grab([50.0, 492.0], 0.0));
        desk.drag([450.0, 410.0], 0.4);
        desk.release(0.6);
        assert!(desk.step_on_desktop(DT, dock, &[window]));
        let balls = desk.balls().collect::<Vec<_>>();
        assert_eq!(balls[0].x, 390.0);
        assert!(balls[1].x - balls[1].r >= 530.0);
        assert_eq!(balls[1].y, 412.0);
    }

    #[test]
    fn a_vertical_dock_still_clears_covered_balls_to_the_side() {
        let mut desk = desk();
        desk.add(30.0);
        desk.step_on_desktop(DT, Some(Rect::new(0.0, 20.0, 80.0, 480.0)), &[]);
        let b = desk.balls().next().unwrap();
        assert!(b.x - b.r >= 80.0);
        assert_eq!(b.y, 492.0);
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
        desk.step_on_desktop(DT, None, &[]);
        desk.gain(400.0);
        assert!(!desk.check_support);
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
        drag(&mut desk, [100.0, 492.0], [400.0, 320.0], 0.5);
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
        desk.drag([400.0, 260.0], 0.1);
        desk.release(0.5);
        settle(&mut desk);
        assert_eq!(desk.balls().next().unwrap().x, 400.0);
    }

    #[test]
    fn a_thrown_ball_stays_at_the_edge_instead_of_rebounding() {
        for (from, to, edge) in [(700., 780., 800. - NEW_RADIUS), (100., 20., NEW_RADIUS)] {
            let mut desk = desk();
            desk.add(from);
            drag(&mut desk, [from, 492.], [to, 440.], 0.1);
            assert!(settle(&mut desk));
            let ball = desk.balls().next().unwrap();
            assert_eq!(ball.x, edge);
            assert_eq!(ball.y + ball.r, 500.);
        }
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
        assert_eq!(desk.snowman_heads(), 0b10);
        assert_eq!(
            desk.saved(),
            [Saved {
                x: 200.0,
                radii: vec![30.0, 20.0]
            }]
        );
        let balls: Vec<Ball> = desk.balls().collect();
        assert_eq!(balls[1].x, 200.0);
        assert!(balls[1].seam_below(balls[0]).is_some());
        assert!((420.0..426.0).contains(&balls[1].y));
    }

    #[test]
    fn only_a_user_drop_that_builds_or_grows_a_snowman_reports_a_memory() {
        let mut desk = dropped_on_big(20.0);
        assert_eq!(desk.take_new_snowman(), Some(2));
        assert_eq!(desk.take_new_snowman(), None);
        let mut desk = Desk::new(800., 500., &desk.saved());
        desk.step(DT);
        assert_eq!(desk.take_new_snowman(), None);
        for y in [470., 422.] {
            assert!(desk.grab([200., y], 0.));
            desk.drag([200., 300.], 0.1);
            desk.release(0.5);
            assert!(settle(&mut desk));
            assert_eq!(desk.snowman_heads(), 0b10);
            assert_eq!(desk.take_new_snowman(), None);
        }
        desk.add(500.);
        assert!(desk.grab([500., 492.], 0.));
        desk.drag([200., 280.], 0.1);
        desk.release(0.5);
        assert!(settle(&mut desk));
        assert_eq!(desk.snowman_heads(), 0b100);
        assert_eq!(desk.take_new_snowman(), Some(3));
        desk.clear();
        desk.add(200.);
        desk.add(500.);
        assert!(desk.grab([500., 492.], 0.));
        desk.drag([200., 280.], 0.1);
        desk.cancel_drag(0.5);
        assert!(settle(&mut desk));
        assert_eq!(desk.snowman_heads(), 0b10);
        assert_eq!(desk.take_new_snowman(), None);
    }

    #[test]
    fn a_fast_drop_cannot_skip_a_small_ball_between_frames() {
        for fps in crate::FRAME_RATES {
            let mut desk = desk();
            desk.add(200.0);
            desk.add(500.0);
            assert!(desk.grab([500.0, 492.0], 0.0));
            desk.drag([200.0, 200.0], 0.1);
            desk.release(0.5);
            for _ in 0..fps {
                desk.step(1.0 / f64::from(fps));
            }
            assert_eq!(
                desk.saved(),
                [Saved {
                    x: 200.0,
                    radii: vec![NEW_RADIUS; 2],
                }],
                "{fps} fps"
            );
        }
    }

    #[test]
    fn rolling_up_to_the_edge_keeps_the_grown_ball_on_screen() {
        let mut desk = desk();
        desk.add(400.0);
        assert!(desk.grab([400.0, 492.0], 0.0));
        desk.drag([0.0, 492.0], 0.2);
        desk.gain(400.0);
        let b = desk.balls().next().unwrap();
        assert_eq!(b.x, b.r);
        desk.clear();
        assert_eq!(desk.take_scoop(), None);
    }

    #[test]
    fn a_larger_ball_falls_past_a_smaller_one() {
        let desk = dropped_on_big(40.0);
        let saved = desk.saved();
        assert_eq!(saved.len(), 2);
        assert!(saved[1].x >= 200.0 + 30.0 + 40.0 - 1e-9, "{saved:?}");
    }

    #[test]
    fn only_joined_heads_keep_their_accessories_when_balls_are_picked_up() {
        let mut desk = Desk::new(
            800.,
            500.,
            &[
                Saved {
                    x: 100.,
                    radii: vec![30., 20.],
                },
                Saved {
                    x: 300.,
                    radii: vec![16.],
                },
                Saved {
                    x: 500.,
                    radii: vec![24., 16., 8.],
                },
            ],
        );
        assert_eq!(desk.snowman_heads(), 0b100010);
        let top = desk.balls().last().unwrap();
        assert!(desk.grab([top.x, top.y], 0.));
        // With no pointer movement the balls still look stacked, but are now independent.
        assert_eq!(desk.snowman_heads(), 0b010010);
        desk.drag([top.x, top.y - 30.], 0.1);
        desk.release(0.5);
        assert!(settle(&mut desk));
        assert_eq!(desk.snowman_heads(), 0b100010);
        assert_eq!(
            Desk::new(800., 500., &desk.saved()).snowman_heads(),
            0b100010
        );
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
        desk.drag([200.0, 260.0], 0.1);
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
        assert_eq!(Objects::load(&path), objects);
        std::fs::remove_file(path.with_extension("bak")).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_click_without_movement_keeps_a_displaced_balls_place() {
        let mut desk = Desk::new(800., 500., &[]);
        desk.add(700.);
        desk.fit(400., 500.);
        assert!(desk.grab([392., 492.], 0.));
        desk.release(1.);
        desk.step_on_desktop(1. / 30., None, &[]);
        desk.fit(800., 500.);
        assert_eq!(desk.balls().next().unwrap().x, 700.);
    }

    #[test]
    fn a_narrower_floor_keeps_displaced_balls_separate() {
        let mut desk = Desk::new(800., 500., &[]);
        desk.add(700.);
        desk.add(750.);
        let saved = desk.saved();
        desk.fit(400., 500.);
        for mut narrow in [desk, Desk::new(400., 500., &saved)] {
            narrow.step_on_desktop(1. / 30., None, &[]);
            let mut balls = narrow.balls();
            let (a, b) = (balls.next().unwrap(), balls.next().unwrap());
            assert!((a.x - b.x).abs() >= a.r + b.r);
            assert_eq!(narrow.saved(), saved);
        }
    }

    #[test]
    fn a_narrower_screen_only_borrows_the_places_it_changes() {
        let taskbar = |w, h| Some(Rect::new(0., h - 40., w, 40.));
        let mut desk = Desk::new(1920., 1080., &[]);
        for x in [300., 1262., 1650., 1780.] {
            desk.add(x);
        }
        desk.step_on_desktop(1. / 30., taskbar(1920., 1080.), &[]);
        let left = desk.saved();
        let xs = |desk: &Desk| desk.balls().map(|b| b.x).collect::<Vec<_>>();
        desk.fit(1280., 720.);
        for _ in 0..60 {
            desk.step_on_desktop(1. / 30., taskbar(1280., 720.), &[]);
        }
        let narrow = xs(&desk);
        assert!(narrow.iter().all(|&x| x <= 1280. - NEW_RADIUS));
        assert_eq!(desk.saved(), left);
        // Quitting while the screen is narrow keeps them too.
        assert_eq!(Desk::new(1280., 720., &desk.saved()).saved(), left);

        // What the user moves meanwhile stays where it was put.
        let ball = desk.balls().next().unwrap();
        assert!(desk.grab([ball.x, ball.y], 0.));
        desk.drag([500., ball.y - 40.], 0.1);
        desk.release(1.);
        for _ in 0..60 {
            desk.step_on_desktop(1. / 30., taskbar(1280., 720.), &[]);
        }
        desk.fit(1920., 1080.);
        desk.step_on_desktop(1. / 30., taskbar(1920., 1080.), &[]);
        assert_eq!(xs(&desk), [1262., 1650., 1780., 500.]);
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
    fn saving_another_screen_during_a_drag_keeps_the_last_settled_stack() {
        let dir = std::env::temp_dir().join(format!("mistle-stack-{}", std::process::id()));
        let settings = dir.join("settings.json");
        let path = dir.join("objects.json");
        let size = [800., 500.];
        let initial: Objects = serde_json::from_str(
            r#"{"screens":{"A":[{"x":200,"radii":[30,20,12]}],"offline":[{"x":500,"radii":[10]}]},
                "tree_x":{"offline":440},"tree_y":{"offline":230}}"#,
        )
        .unwrap();
        initial.save(&path).unwrap();
        let mut desks = Desks::load(Some(settings));
        desks.desk("A", size, |d| {
            let top = d.balls().last().unwrap();
            assert!(d.grab([top.x, top.y], 0.));
            d.drag([420., 260.], 0.2);
        });
        desks.desk("B", size, |d| {
            d.add(100.);
            assert!(d.step(DT));
        });
        for held in [true, false] {
            if !held {
                desks.desk("A", size, |d| {
                    d.release(0.5);
                    assert!(!d.step(DT));
                });
            }
            let (file, snapshot) = desks.to_save().unwrap();
            snapshot.save(&file).unwrap();
            let saved = Objects::load(&path);
            assert_eq!(saved.screens["A"], initial.screens["A"], "held={held}");
            assert_eq!(saved.screens["B"][0].x, 100.);
            assert_eq!(saved.screens["offline"], initial.screens["offline"]);
            assert_eq!(saved.tree_x, initial.tree_x);
            assert_eq!(saved.tree_y, initial.tree_y);
        }
        assert!(desks.desk("A", size, settle));
        let saved = desks.to_save().unwrap().1;
        assert_eq!(saved.screens["A"][0].radii, [30., 20.]);
        assert_eq!(saved.screens["A"][1].x, 420.);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn resizing_during_a_drag_or_flight_keeps_the_grounded_balls_on_save() {
        for released in [false, true] {
            let mut desks = Desks {
                path: Some("objects.json".into()),
                kept: serde_json::from_str(r#"{"screens":{"A":[{"x":200,"radii":[30,20,12]}]}}"#)
                    .unwrap(),
                ..Desks::default()
            };
            let initial = [800., 500.];
            let resized = [900., 600.];
            desks.desk("A", initial, |d| {
                let top = d.balls().last().unwrap();
                assert!(d.grab([top.x, top.y], 0.));
                d.drag([420., 200.], 0.2);
                if released {
                    d.release(0.5);
                    assert!(!d.step(DT));
                }
            });

            let expected = vec![
                Saved {
                    x: 200.,
                    radii: vec![30., 20.],
                },
                Saved {
                    x: 420.,
                    radii: vec![12.],
                },
            ];
            desks.desk("A", resized, |_| {});
            assert_eq!(
                desks.to_save().unwrap().1.screens["A"],
                expected,
                "released={released} immediately after resize"
            );
            assert!(
                desks.desk("A", resized, |d| d.step(DT)),
                "released={released}: resize must mark the desk unsaved"
            );
            assert_eq!(
                desks.to_save().unwrap().1.screens["A"],
                expected,
                "released={released} after step"
            );

            // A later save triggered by another screen keeps the resized layout too.
            desks.desk("B", initial, |d| {
                d.add(100.);
                assert!(d.step(DT));
            });
            assert_eq!(
                desks.to_save().unwrap().1.screens["A"],
                expected,
                "released={released} after later save"
            );
        }
    }

    #[test]
    fn only_unkeyed_actions_follow_the_pointer_even_on_a_disabled_display() {
        let screens = || [("A".into(), Rect::new(0., 0., 800., 500.))];
        let off = ["A".into()];
        let at = [240., 10.];
        assert_eq!(
            snowball_screen(None, &off, at, screens()),
            Ok(("A".into(), 240.))
        );
        assert!(snowball_screen(Some("A"), &off, at, screens()).is_err());
        let outside = [240., 510.];
        assert!(snowball_screen(None, &[], outside, screens()).is_err());
        assert_eq!(
            snowball_screen(Some("A"), &[], outside, screens()),
            Ok(("A".into(), 400.))
        );
    }

    #[test]
    fn keyed_snowball_actions_only_change_the_selected_desk() {
        use crate::ipc::Command;

        let mut desks = Desks {
            path: Some("objects.json".into()),
            ..Desks::default()
        };
        let size = [800., 500.];
        let screens = || {
            [
                ("A".into(), Rect::new(-800., 0., 800., 500.)),
                ("B".into(), Rect::new(0., 0., 800., 500.)),
                ("off".into(), Rect::new(800., 0., 800., 500.)),
            ]
        };
        let target = |screen: Option<String>| {
            snowball_screen(screen.as_deref(), &["off".into()], [-700., 20.], screens())
        };
        for key in ["A", "B", "off", "unplugged"] {
            desks.desk(key, size, |d| d.add(400.));
        }
        let before = desks.to_save().unwrap().1;
        let make = |desks: &mut Desks, screen| -> Result<(), &'static str> {
            let (key, x) = target(screen)?;
            desks
                .desk(&key, size, |d| d.make_snowball(x, None, &[], true))
                .unwrap();
            Ok(())
        };
        for key in ["unknown", "unplugged", "off", ""] {
            assert!(make(&mut desks, Some(key.into())).is_err());
            assert_eq!(desks.to_save().unwrap().1, before);
        }

        assert_eq!(target(None), Ok(("A".into(), 100.)));
        assert_eq!(target(Some("A".into())), target(None));
        assert_eq!(target(Some("B".into())), Ok(("B".into(), 400.)));
        make(&mut desks, Some("B".into())).unwrap();
        let placed = desks.to_save().unwrap().1;
        assert_eq!(placed.screens["B"].len(), 2);
        assert_ne!(placed.screens["B"][1].x, 400.);
        let Command::StackSnowballs { screen } =
            Command::parse(r#"{"type":"stack_snowballs","screen":"B"}"#).unwrap()
        else {
            unreachable!()
        };
        let (key, _) = target(screen).unwrap();
        desks
            .desk(&key, size, |d| d.stack_snowballs(None, &[]))
            .unwrap();
        assert_eq!(
            SnowballScope::Screen("B").counts(&desks),
            Snowballs {
                loose: 0,
                snowmen: 1
            }
        );
        let (key, _) = target(Some("B".into())).unwrap();
        desks
            .desk(&key, size, |d| d.separate_snowman(None, &[]))
            .unwrap();
        let after = desks.to_save().unwrap().1;
        assert_eq!(after.screens["B"].len(), 2);
        for key in ["A", "off", "unplugged"] {
            assert_eq!(after.screens[key], before.screens[key]);
        }
    }

    #[test]
    fn removal_counts_and_edits_the_same_live_and_saved_screens() {
        let mut desks = Desks {
            path: Some("objects.json".into()),
            kept: serde_json::from_str(
                r#"{
                "screens":{
                    "A":[{"x":100,"radii":[20,15,10]},{"x":200,"radii":[8]}],
                    "B":[{"x":400,"radii":[18,10]}],
                    "offline":[{"x":210,"radii":[15]},{"x":330,"radii":[]}]
                },
                "tree_x":{"A":300,"offline":400},"tree_y":{"A":240}
            }"#,
            )
            .unwrap(),
            ..Desks::default()
        };
        let size = [800., 500.];
        desks.desk("A", size, |d| d.add(320.));
        desks.desk("B", size, |_| {});
        let here = SnowballScope::Screen("A");
        let offline = SnowballScope::Screen("offline");
        let all = SnowballScope::All;
        let counts = |loose, snowmen| Snowballs { loose, snowmen };
        assert_eq!(SnowballScope::Screen("empty").counts(&desks), counts(0, 0));
        assert_eq!(here.counts(&desks), counts(2, 1));
        assert_eq!(offline.counts(&desks), counts(1, 0));
        assert_eq!(all.counts(&desks), counts(3, 2));

        let initial = desks.to_save().unwrap().1;
        assert!(
            here.prepare_removal(&desks, Some(all.counts(&desks)))
                .is_err()
        );
        assert!(
            SnowballScope::Screen("empty")
                .prepare_removal(&desks, None)
                .is_err()
        );
        for scope in [here, offline, all] {
            let before = desks.to_save().unwrap().1;
            let (_, edited) = scope
                .prepare_removal(&desks, Some(scope.counts(&desks)))
                .unwrap();
            assert_eq!(desks.to_save().unwrap().1, before);
            assert_ne!(edited.screens, before.screens);
            desks.clear(scope);
            assert_eq!(scope.counts(&desks), Snowballs::default());
            assert_eq!(desks.to_save().unwrap().1, edited);
            assert_eq!(edited.tree_x, initial.tree_x);
            assert_eq!(edited.tree_y, initial.tree_y);
            if scope != all {
                assert_eq!(edited.screens["B"], initial.screens["B"]);
            }
        }
        assert!(!desks.desk("A", size, |d| d.step(DT)));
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
        desks.desk("live", [800.0, 500.0], |d| {
            d.add(100.0);
            assert!(d.grab([100., 500. - NEW_RADIUS], 0.));
            d.drag([350., 300.], 0.1);
        });
        desks.clear(SnowballScope::All);

        assert!(desks.to_save().unwrap().1.screens.is_empty());
        assert!(desks.desk("live", [800.0, 500.0], |d| d.saved()).is_empty());
        assert!(
            desks
                .desk("unseen", [800.0, 500.0], |d| d.saved())
                .is_empty()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stack_snowballs_puts_smaller_on_top_and_builds_up_to_three() {
        let mut desk = Desk::new(
            800.0,
            500.0,
            &[
                Saved {
                    x: 100.0,
                    radii: vec![12.0],
                },
                Saved {
                    x: 300.0,
                    radii: vec![28.0],
                },
                Saved {
                    x: 500.0,
                    radii: vec![18.0],
                },
            ],
        );
        let seeds: Vec<(f64, f64)> = desk.balls().map(|b| (b.r, b.seed())).collect();
        assert_eq!(
            desk.snowballs(),
            crate::ipc::Snowballs {
                loose: 3,
                snowmen: 0
            }
        );

        desk.stack_snowballs(None, &[]).unwrap();
        assert_eq!(
            desk.snowballs(),
            crate::ipc::Snowballs {
                loose: 1,
                snowmen: 1
            }
        );
        assert_eq!(
            desk.saved(),
            [
                Saved {
                    x: 100.0,
                    radii: vec![12.0]
                },
                Saved {
                    x: 300.0,
                    radii: vec![28.0, 18.0]
                },
            ]
        );
        assert_eq!(desk.snowman_heads(), 0b100);
        assert_eq!(desk.take_new_snowman(), Some(2));
        let balls: Vec<Ball> = desk.balls().collect();
        assert!(balls[2].seam_below(balls[1]).is_some());
        assert!(desk.step(DT));

        // Second stack adds the remaining smaller ball on top to form a three-ball snowman.
        desk.stack_snowballs(None, &[]).unwrap();
        assert_eq!(desk.take_new_snowman(), Some(3));
        assert_eq!(
            desk.snowballs(),
            crate::ipc::Snowballs {
                loose: 0,
                snowmen: 1
            }
        );
        assert_eq!(
            desk.saved(),
            [Saved {
                x: 300.0,
                radii: vec![28.0, 18.0, 12.0]
            }]
        );
        assert_eq!(desk.snowman_heads(), 0b100);
        for b in desk.balls() {
            let expected = seeds.iter().find(|(r, _)| *r == b.r).unwrap().1;
            assert_eq!(b.seed(), expected);
        }
        assert_eq!(
            desk.stack_snowballs(None, &[]),
            Err(StackError::NeedSnowballs)
        );
    }

    #[test]
    fn stack_snowballs_enforces_size_limit_and_reports_short_errors() {
        let mut empty = desk();
        assert_eq!(
            empty.stack_snowballs(None, &[]),
            Err(StackError::NeedSnowballs)
        );
        empty.add(200.0);
        assert_eq!(
            empty.stack_snowballs(None, &[]),
            Err(StackError::NeedSecond)
        );

        let mut two_ball = Desk::new(
            800.0,
            500.0,
            &[Saved {
                x: 200.0,
                radii: vec![20.0, 14.0],
            }],
        );
        assert_eq!(
            two_ball.stack_snowballs(None, &[]),
            Err(StackError::NeedLoose)
        );

        let mut too_big = Desk::new(
            800.0,
            500.0,
            &[
                Saved {
                    x: 200.0,
                    radii: vec![20.0, 14.0],
                },
                Saved {
                    x: 400.0,
                    radii: vec![24.0],
                },
            ],
        );
        assert_eq!(too_big.stack_snowballs(None, &[]), Err(StackError::TooBig));
        assert_eq!(too_big.saved().len(), 2);

        let mut full = Desk::new(
            800.0,
            500.0,
            &[
                Saved {
                    x: 200.0,
                    radii: vec![30.0, 20.0, 12.0],
                },
                Saved {
                    x: 400.0,
                    radii: vec![8.0],
                },
            ],
        );
        assert_eq!(full.stack_snowballs(None, &[]), Err(StackError::Full));
        assert_eq!(full.saved().len(), 2);
    }

    #[test]
    fn stack_snowballs_respects_window_layer_and_works_mid_drop() {
        let window = Window {
            id: 1,
            frame: Rect::new(0.0, 0.0, 120.0, 475.0),
            seen: 0.0,
        };
        // Behind/Moving passes windows: newly stacked head covered by window moves clear.
        let mut behind = Desk::new(
            800.0,
            500.0,
            &[
                Saved {
                    x: 50.0,
                    radii: vec![16.0],
                },
                Saved {
                    x: 400.0,
                    radii: vec![10.0],
                },
            ],
        );
        behind.stack_snowballs(None, &[window]).unwrap();
        assert!(behind.saved()[0].x - 16.0 >= 120.0);

        // Front passes no windows: snowman stays where the base stood.
        let mut front = Desk::new(
            800.0,
            500.0,
            &[
                Saved {
                    x: 50.0,
                    radii: vec![16.0],
                },
                Saved {
                    x: 400.0,
                    radii: vec![10.0],
                },
            ],
        );
        front.stack_snowballs(None, &[]).unwrap();
        assert_eq!(front.saved()[0].x, 50.0);

        // Stacking right after make_snowball (while balls are still dropping) still stacks cleanly.
        let mut fresh = desk();
        fresh.make_snowball(200.0, None, &[], false).unwrap();
        fresh.make_snowball(240.0, None, &[], false).unwrap();
        fresh.stack_snowballs(None, &[]).unwrap();
        assert_eq!(
            fresh.snowballs(),
            crate::ipc::Snowballs {
                loose: 0,
                snowmen: 1
            }
        );
        assert_eq!(fresh.balls().next().unwrap().y, 500.0 - NEW_RADIUS);
    }

    #[test]
    fn separate_snowman_lifts_top_ball_beside_it_and_handles_dock_and_windows() {
        let mut empty = desk();
        empty.add(200.0);
        assert_eq!(
            empty.separate_snowman(None, &[]),
            Err(SeparateError::NoSnowman)
        );

        let mut desk = with_snowman();
        let original_seeds: Vec<f64> = desk.balls().map(|b| b.seed()).collect();
        desk.separate_snowman(None, &[]).unwrap();
        assert_eq!(
            desk.snowballs(),
            crate::ipc::Snowballs {
                loose: 1,
                snowmen: 1
            }
        );
        assert_eq!(desk.snowman_heads(), 0b010);
        let saved = desk.saved();
        assert_eq!(saved[0].radii, [18.0, 12.0]);
        assert_eq!(saved[1].radii, [8.0]);
        assert!((saved[1].x - saved[0].x).abs() >= 18.0 + 8.0);
        let balls: Vec<Ball> = desk.balls().collect();
        assert_eq!(balls[2].seed(), original_seeds[2]);
        assert_eq!(balls[2].y, 500.0 - 8.0);
        assert!(balls[2].seam_below(balls[1]).is_none());

        // Separate again: remaining 2-ball snowman becomes two loose balls.
        desk.separate_snowman(None, &[]).unwrap();
        assert_eq!(
            desk.snowballs(),
            crate::ipc::Snowballs {
                loose: 3,
                snowmen: 0
            }
        );
        assert_eq!(desk.snowman_heads(), 0);
        assert_eq!(
            desk.separate_snowman(None, &[]),
            Err(SeparateError::NoSnowman)
        );

        // On the Dock, the lifted ball lands beside the snowman on the Dock, avoiding windows.
        let dock = Some(Rect::new(200.0, 420.0, 400.0, 80.0));
        let window = Window {
            id: 1,
            frame: Rect::new(200.0, 0.0, 180.0, 420.0),
            seen: 0.0,
        };
        let mut on_dock = Desk::new(
            800.0,
            500.0,
            &[Saved {
                x: 400.0,
                radii: vec![20.0, 12.0],
            }],
        );
        on_dock.step_on_desktop(DT, dock, &[]);
        on_dock.separate_snowman(dock, &[window]).unwrap();
        let lifted = on_dock.balls().last().unwrap();
        assert!(lifted.x > 400.0 + 20.0 + 12.0 - 1e-6);
        assert_eq!(lifted.y, 420.0 - 12.0);

        // No physical room left on a narrow desk leaves the snowman untouched.
        let mut tight = Desk::new(
            40.0,
            500.0,
            &[Saved {
                x: 20.0,
                radii: vec![20.0, 12.0],
            }],
        );
        assert_eq!(
            tight.separate_snowman(None, &[]),
            Err(SeparateError::NoRoom)
        );
        assert_eq!(tight.saved()[0].radii, [20.0, 12.0]);
    }

    #[test]
    fn desks_count_snowballs_across_live_and_kept_screens() {
        let dir = std::env::temp_dir().join(format!("dw-desks-counts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut objects = Objects::default();
        objects.screens.insert(
            "A".into(),
            vec![
                Saved {
                    x: 100.0,
                    radii: vec![20.0, 12.0],
                },
                Saved {
                    x: 300.0,
                    radii: vec![10.0],
                },
            ],
        );
        objects.screens.insert(
            "offline".into(),
            vec![Saved {
                x: 200.0,
                radii: vec![16.0, 10.0],
            }],
        );
        objects.save(&dir.join("objects.json")).unwrap();

        let mut desks = Desks::load(Some(dir.join("settings.json")));
        assert_eq!(desks.snowman_on(["A"]), Some(vec![20.0, 12.0]));
        assert_eq!(desks.snowman_on(["missing"]), None);
        // Before any frame renders, connected screen A is counted from `kept`.
        assert_eq!(
            SnowballScope::Screen("A").counts(&desks),
            crate::ipc::Snowballs {
                loose: 1,
                snowmen: 1
            }
        );
        assert_eq!(
            desks.snowballs(),
            crate::ipc::Snowballs {
                loose: 1,
                snowmen: 2
            }
        );
        // Once live, mutations update counts immediately.
        desks.desk("A", [800.0, 500.0], |d| {
            d.add(500.0);
        });
        desks.desk("B", [800.0, 500.0], |d| {
            d.add(100.0);
            d.add(200.0);
            d.stack_snowballs(None, &[]).unwrap();
        });
        assert_eq!(
            SnowballScope::Screen("A").counts(&desks),
            crate::ipc::Snowballs {
                loose: 2,
                snowmen: 1
            }
        );
        assert_eq!(
            SnowballScope::Screen("B").counts(&desks),
            crate::ipc::Snowballs {
                loose: 0,
                snowmen: 1
            }
        );
        // A three-ball snowman outranks a wider two-ball one, live or kept.
        desks.desk("B", [800.0, 500.0], |d| {
            d.add(300.0);
            d.stack_snowballs(None, &[]).unwrap();
        });
        let tallest = desks.snowman_on(["A", "B", "offline"]).unwrap();
        assert_eq!(tallest.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn snowman_on_sanitises_damaged_kept_radii_the_same_as_a_live_desk() {
        let mut desks = Desks {
            kept: Objects {
                screens: BTreeMap::from([
                    (
                        "extreme".into(),
                        vec![Saved {
                            x: 100.0,
                            radii: vec![1e40, -5.0],
                        }],
                    ),
                    (
                        "nonfinite".into(),
                        vec![Saved {
                            x: 100.0,
                            radii: vec![f64::NAN, 20.0],
                        }],
                    ),
                    (
                        "many_radii".into(),
                        vec![Saved {
                            x: 100.0,
                            radii: vec![1e40; 5_000],
                        }],
                    ),
                    (
                        "many_entries".into(),
                        std::iter::repeat_n(
                            Saved {
                                x: 100.0,
                                radii: vec![10.0],
                            },
                            BALLS,
                        )
                        .chain(std::iter::repeat_n(
                            Saved {
                                x: 200.0,
                                radii: vec![30.0, 20.0, 12.0],
                            },
                            5_000,
                        ))
                        .collect(),
                    ),
                ]),
                ..Objects::default()
            },
            ..Desks::default()
        };

        let extreme = desks.snowman_on(["extreme"]).unwrap();
        assert_eq!(extreme, vec![MAX_RADIUS, 1.0]);
        let as_f32: Vec<f32> = extreme.iter().map(|&r| r as f32).collect();
        let json = serde_json::to_string(&as_f32).unwrap();
        assert!(!json.contains("null"), "{json}");

        assert_eq!(desks.snowman_on(["nonfinite"]), None);
        assert_eq!(
            desks.snowman_on(["many_radii"]),
            Some(vec![MAX_RADIUS; STACK])
        );
        assert_eq!(desks.snowman_on(["many_entries"]), None);

        // Matches what loading each screen into a live Desk produces.
        for key in ["extreme", "nonfinite", "many_radii", "many_entries"] {
            let before = desks.snowman_on([key]);
            desks.desk(key, [800.0, 500.0], |_| {});
            assert_eq!(desks.snowman_on([key]), before, "{key}");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn drop_snowman(
        width: f64,
        height: f64,
        x: f64,
        radii: &[f64],
        lift: f64,
        vel: [f64; 2],
        user: bool,
        dock: Option<Rect>,
        windows: &[Window],
        fps: u32,
    ) -> (Desk, Vec<ShatterEvent>) {
        let mut desk = Desk::new(
            width,
            height,
            &[Saved {
                x,
                radii: radii.to_vec(),
            }],
        );
        let dt = 1.0 / f64::from(fps);
        desk.step_on_desktop(dt, dock, windows);
        let bottom = desk.balls().next().unwrap();
        assert!(desk.grab([bottom.x, bottom.y], 0.0));
        let target_y = bottom.y - lift;
        if vel == [0.0, 0.0] {
            desk.drag([x, target_y], 0.1);
            if user {
                desk.release(0.5);
            } else {
                desk.cancel_drag(0.5);
            }
        } else {
            let span = 0.08;
            for k in 0..=4 {
                let f = f64::from(k) / 4.0;
                let back = span * (1.0 - f);
                desk.drag(
                    [x - vel[0] * back, target_y - vel[1] * back],
                    0.1 + span * f,
                );
            }
            if user {
                desk.release(0.1 + span);
            } else {
                desk.cancel_drag(0.1 + span);
            }
        }
        let mut events = Vec::new();
        for _ in 0..(4 * fps) {
            desk.step_on_desktop(dt, dock, windows);
            events.extend(desk.take_shatters());
            if !events.is_empty() || desk.objects.iter().all(|o| o.flight.is_none()) {
                break;
            }
        }
        (desk, events)
    }

    #[test]
    fn low_snowman_drop_below_threshold_is_bit_for_bit_unchanged() {
        for lift in [60.0, 150.0, 198.0] {
            let (user_desk, user_events) = drop_snowman(
                800.0,
                500.0,
                320.0,
                &[26.0, 18.0, 12.0],
                lift,
                [0.0, 0.0],
                true,
                None,
                &[],
                60,
            );
            let (ref_desk, ref_events) = drop_snowman(
                800.0,
                500.0,
                320.0,
                &[26.0, 18.0, 12.0],
                lift,
                [0.0, 0.0],
                false,
                None,
                &[],
                60,
            );
            assert!(user_events.is_empty(), "lift={lift} should not shatter");
            assert!(ref_events.is_empty());
            assert_eq!(user_desk.saved(), ref_desk.saved(), "lift={lift}");
            let u_balls: Vec<Ball> = user_desk.balls().collect();
            let r_balls: Vec<Ball> = ref_desk.balls().collect();
            assert_eq!(
                u_balls, r_balls,
                "lift={lift} must be bit-for-bit identical"
            );
        }
    }

    #[test]
    fn the_last_stretch_of_a_drag_counts_even_without_a_move_of_its_own() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        desk.set_tree(true, true);
        desk.step_on_desktop(1.0, None, &[]);
        let [x, y] = desk.tree_base().unwrap();
        assert!(desk.grab([x, y - 10.0], 0.0));
        desk.drag([230.0, y - 10.0], 0.1);
        assert_eq!(
            desk.release_at(Some([260.0, y - 10.0]), 0.2),
            (false, false)
        );
        desk.step_on_desktop(1.0, None, &[]);
        assert_eq!(desk.tree_base(), Some([260.0, y]));

        desk.set_tree(false, true);
        assert!(desk.add(600.0));
        let ball = desk.balls().next().unwrap();
        let at = |x: f64| [x, ball.y];
        // A click, a flick that the release alone reports, and one that moved before.
        for (drag, up, says) in [
            (None, None, (false, false)),
            (None, Some(at(610.0)), (true, true)),
            (Some(at(620.0)), Some(at(630.0)), (true, false)),
        ] {
            let x = desk.balls().next().unwrap().x;
            assert!(desk.grab(at(x), 1.0));
            if let Some(drag) = drag {
                desk.drag(drag, 1.5);
            }
            assert_eq!(desk.release_at(up, 3.0), says);
            let x = up.map_or(x, |up| up[0]);
            assert_eq!(desk.balls().next().unwrap().x, x);
            desk.step(5.0);
        }
    }

    #[test]
    fn a_fast_flick_after_a_pause_uses_only_the_end_of_the_drag() {
        let mut desk = Desk::new(800., 500., &[]);
        assert!(desk.add(100.));
        assert!(desk.grab([100., 492.], 0.));
        desk.drag([100., 304.], 0.2);
        desk.drag([100., 305.], 1.2);
        desk.drag([100., 360.], 1.24);
        desk.release(1.24);
        for _ in 0..30 {
            desk.step_on_desktop(1. / 30., None, &[]);
        }
        assert_eq!(desk.take_shatters().len(), 1);
    }

    #[test]
    fn high_drop_and_hard_throw_shatter_while_non_user_falls_do_not() {
        // High vertical drop above ~200.7 pt threshold shatters.
        let (desk, events) = drop_snowman(
            800.0,
            500.0,
            320.0,
            &[26.0, 18.0, 12.0],
            220.0,
            [0.0, 0.0],
            true,
            None,
            &[],
            60,
        );
        assert!(desk.saved().is_empty());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].surface, ShatterSurface::Floor);
        assert_eq!(events[0].balls.len(), 3);
        assert!(events[0].impact_speed >= SHATTER_SPEED);

        // Hard downward flick from low height also shatters.
        let (flick_desk, flick_events) = drop_snowman(
            800.0,
            500.0,
            320.0,
            &[24.0, 16.0],
            60.0,
            [0.0, 900.0],
            true,
            None,
            &[],
            60,
        );
        assert!(flick_desk.saved().is_empty());
        assert_eq!(flick_events.len(), 1);
        assert_eq!(flick_events[0].balls.len(), 2);

        // Non-user release (`cancel_drag`) never shatters.
        let (cancel_desk, cancel_events) = drop_snowman(
            800.0,
            500.0,
            320.0,
            &[26.0, 18.0, 12.0],
            300.0,
            [0.0, 0.0],
            false,
            None,
            &[],
            60,
        );
        assert!(cancel_events.is_empty());
        assert_eq!(cancel_desk.saved().len(), 1);

        // Dock retraction (non-user Flight::default()) never shatters even from a tall ledge.
        let mut dock_desk = Desk::new(
            800.0,
            600.0,
            &[Saved {
                x: 400.0,
                radii: vec![24.0, 16.0, 10.0],
            }],
        );
        let tall_dock = Some(Rect::new(150.0, 340.0, 500.0, 260.0));
        dock_desk.step_on_desktop(DT, tall_dock, &[]);
        dock_desk.step_on_desktop(DT, None, &[]);
        for _ in 0..120 {
            dock_desk.step_on_desktop(DT, None, &[]);
            assert!(dock_desk.take_shatters().is_empty());
        }
        assert_eq!(dock_desk.saved().len(), 1);
    }

    fn drop_ball(lift: f64, user: bool, dock: Option<Rect>, fps: u32) -> (Desk, Vec<ShatterEvent>) {
        drop_snowman(
            800.0,
            700.0,
            320.0,
            &[26.0],
            lift,
            [0.0; 2],
            user,
            dock,
            &[],
            fps,
        )
    }

    #[test]
    fn a_snowball_breaks_only_when_the_user_lets_go_of_it_high_up() {
        for fps in [15, 30, 60] {
            let (desk, events) = drop_ball(270.0, true, None, fps);
            assert!(events.is_empty(), "{fps} fps");
            assert_eq!(desk.count(), 1);
            let (desk, events) = drop_ball(400.0, false, None, fps);
            assert!(events.is_empty(), "{fps} fps");
            assert_eq!(desk.count(), 1);

            let (desk, events) = drop_ball(285.0, true, None, fps);
            assert_eq!(desk.count(), 0, "{fps} fps");
            let [event] = &events[..] else {
                panic!("{fps} fps: {} events", events.len());
            };
            assert_eq!(event.surface, ShatterSurface::Floor);
            assert_eq!(event.balls.len(), 1);
            assert!((event.impact_speed - (2.0 * GRAVITY * 285.0).sqrt()).abs() < 0.1);

            // A single frame can cross both the Dock and the floor below it.
            let dock = Some(Rect::new(150., 660., 500., 40.));
            let (desk, events) = drop_ball(260., true, dock, fps);
            assert!(events.is_empty(), "{fps} fps");
            assert_eq!(desk.balls().next().unwrap().y, 660. - 26.);

            let dock = Some(Rect::new(150.0, 640.0, 500.0, 60.0));
            let (_, events) = drop_ball(330.0, true, dock, fps);
            assert_eq!(events[0].surface, ShatterSurface::Dock);
        }
    }

    #[test]
    fn a_snowball_thrown_sideways_stays_whole_however_hard() {
        for fps in [15, 30, 60] {
            for (lift, vel) in [
                (0.0, [1500.0, 0.0]),
                (100.0, [1500.0, 0.0]),
                (250.0, [1500.0, 0.0]),
                (60.0, [1000.0, -800.0]),
            ] {
                let (desk, events) = drop_snowman(
                    4000.0,
                    900.0,
                    400.0,
                    &[8.0],
                    lift,
                    vel,
                    true,
                    None,
                    &[],
                    fps,
                );
                assert!(events.is_empty(), "{fps} fps, {lift} pt, {vel:?}");
                assert_eq!(desk.count(), 1);
            }
        }
    }

    #[test]
    fn a_snowball_from_high_up_still_lands_on_a_larger_one() {
        for fps in [15, 30, 60] {
            for y in [400.0, 80.0] {
                let mut desk = Desk::new(
                    800.0,
                    900.0,
                    &[30.0, 16.0].map(|r| Saved {
                        x: r * 10.0,
                        radii: vec![r],
                    }),
                );
                let small = desk.balls().nth(1).unwrap();
                assert!(desk.grab([small.x, small.y], 0.0));
                desk.drag([300.0, y], 0.1);
                desk.release(0.5);
                for _ in 0..3 * fps {
                    desk.step(1.0 / f64::from(fps));
                }
                assert!(desk.take_shatters().is_empty(), "{fps} fps from {y}");
                assert_eq!(desk.saved()[0].radii, [30.0, 16.0], "{fps} fps from {y}");
            }
        }
    }

    #[test]
    fn a_smaller_ball_below_does_not_save_what_falls_on_it() {
        for fps in [15, 30, 60, 120] {
            for falling in [vec![26.0], vec![26.0, 16.0]] {
                for lift in 0..40 {
                    let y = 500.0 - f64::from(lift);
                    let mut desk = Desk::new(
                        800.0,
                        900.0,
                        &[(300.0, vec![10.0]), (600.0, falling.clone())]
                            .map(|(x, radii)| Saved { x, radii }),
                    );
                    let bottom = desk.objects[1].bottom();
                    assert!(desk.grab([bottom.x, bottom.y], 0.0));
                    desk.drag([302.0, y], 0.1);
                    desk.release(0.5);
                    for _ in 0..3 * fps {
                        desk.step(1.0 / f64::from(fps));
                    }
                    let broken = desk.take_shatters();
                    assert_eq!(broken.len(), 1, "{falling:?} at {fps} fps from {y}");
                    assert_eq!(desk.saved().len(), 1);
                }
            }
        }
    }

    #[test]
    fn high_snowman_drop_shatters_on_dock_and_uncovered_window_top_only() {
        let dock = Some(Rect::new(150.0, 440.0, 500.0, 60.0));
        let (dock_desk, dock_events) = drop_snowman(
            800.0,
            500.0,
            400.0,
            &[22.0, 15.0, 10.0],
            225.0,
            [0.0, 0.0],
            true,
            dock,
            &[],
            60,
        );
        assert!(dock_desk.saved().is_empty());
        assert_eq!(dock_events.len(), 1);
        assert_eq!(dock_events[0].surface, ShatterSurface::Dock);
        assert_eq!(dock_events[0].surface_y, 440.0);

        let window = Window {
            id: 42,
            frame: Rect::new(200.0, 320.0, 320.0, 140.0),
            seen: 0.0,
        };
        let (win_desk, win_events) = drop_snowman(
            800.0,
            500.0,
            360.0,
            &[22.0, 15.0, 10.0],
            420.0,
            [0.0, 0.0],
            true,
            None,
            &[window],
            60,
        );
        assert!(win_desk.saved().is_empty());
        assert_eq!(win_events.len(), 1);
        assert_eq!(win_events[0].surface, ShatterSurface::Window(42));
        assert_eq!(win_events[0].surface_y, 320.0);

        // Keep Windows Clean skips the window top and shatters on the floor instead.
        let mut clean_desk = Desk::new(
            800.0,
            500.0,
            &[Saved {
                x: 360.0,
                radii: vec![22.0, 15.0, 10.0],
            }],
        );
        clean_desk.set_clean_windows(true);
        let b = clean_desk.balls().next().unwrap();
        assert!(clean_desk.grab([b.x, b.y], 0.0));
        clean_desk.drag([360.0, 40.0], 0.1);
        clean_desk.release(0.5);
        let mut clean_events = Vec::new();
        for _ in 0..120 {
            clean_desk.step_on_desktop(1.0 / 60.0, None, &[window]);
            clean_events.extend(clean_desk.take_shatters());
        }
        assert_eq!(clean_events.len(), 1);
        assert_eq!(clean_events[0].surface, ShatterSurface::Floor);

        // Tooltip too small to catch snow is skipped; occluded rear window is skipped.
        let tooltip = Window {
            id: 99,
            frame: Rect::new(320.0, 300.0, 80.0, 40.0),
            seen: 0.0,
        };
        let (_, tip_events) = drop_snowman(
            800.0,
            500.0,
            360.0,
            &[22.0, 15.0],
            420.0,
            [0.0, 0.0],
            true,
            None,
            &[tooltip],
            60,
        );
        assert_eq!(tip_events.len(), 1);
        assert_eq!(tip_events[0].surface, ShatterSurface::Floor);

        let front = Window {
            id: 1,
            frame: Rect::new(260.0, 260.0, 220.0, 180.0),
            seen: 0.0,
        };
        let rear = Window {
            id: 2,
            frame: Rect::new(200.0, 320.0, 320.0, 140.0),
            seen: 0.0,
        };
        let (_, occ_events) = drop_snowman(
            800.0,
            500.0,
            360.0,
            &[22.0, 15.0],
            480.0,
            [0.0, 0.0],
            true,
            None,
            &[front, rear],
            60,
        );
        assert_eq!(occ_events.len(), 1);
        assert_eq!(occ_events[0].surface, ShatterSurface::Window(1));
    }

    #[test]
    fn a_snowman_breaks_neither_on_a_panel_nor_on_the_edge_it_hides() {
        let window = |id, y| Window {
            id,
            frame: Rect::new(200.0, y, 320.0, 140.0),
            seen: 0.0,
        };
        // A bar too small to catch snow hides the edge just as well.
        let bar = Window {
            id: 3,
            frame: Rect::new(320.0, 300.0, 80.0, 40.0),
            seen: 0.0,
        };
        for (front, panels, breaks_on) in [
            (window(3, 260.0), &[][..], ShatterSurface::Window(3)),
            (window(3, 260.0), &[3], ShatterSurface::Floor),
            (window(3, 340.0), &[3], ShatterSurface::Window(1)),
            (bar, &[], ShatterSurface::Floor),
        ] {
            let mut desk = Desk::new(
                800.0,
                500.0,
                &[Saved {
                    x: 360.0,
                    radii: vec![22.0, 15.0],
                }],
            );
            desk.set_panels(panels);
            let b = desk.balls().next().unwrap();
            assert!(desk.grab([b.x, b.y], 0.0));
            desk.drag([360.0, 0.0], 0.1);
            desk.release(0.5);
            let mut broken = Vec::new();
            for _ in 0..120 {
                desk.step_on_desktop(1.0 / 60.0, None, &[front, window(1, 320.0)]);
                broken.extend(desk.take_shatters().iter().map(|s| s.surface));
            }
            assert_eq!(broken, [breaks_on], "{:?} {panels:?}", front.frame);
        }
    }

    #[test]
    fn shatter_works_at_display_edges_and_from_upper_stacked_display() {
        // Hard diagonal throw toward right display edge stays clamped inside screen.
        let (right_desk, right_events) = drop_snowman(
            800.0,
            500.0,
            680.0,
            &[24.0, 16.0, 10.0],
            260.0,
            [900.0, 200.0],
            true,
            None,
            &[],
            60,
        );
        assert!(right_desk.saved().is_empty());
        assert_eq!(right_events.len(), 1);
        assert!((24.0..=800.0 - 24.0).contains(&right_events[0].impact_x));

        // Dragged up into a vertically stacked upper display (y < 0) and released falls and shatters.
        let (upper_desk, upper_events) = drop_snowman(
            800.0,
            500.0,
            400.0,
            &[24.0, 16.0, 10.0],
            660.0, // drags bottom ball to y = -184 on the upper display
            [0.0, 0.0],
            true,
            None,
            &[],
            60,
        );
        assert!(upper_desk.saved().is_empty());
        assert_eq!(upper_events.len(), 1);
        assert_eq!(upper_events[0].surface, ShatterSurface::Floor);
        assert!(upper_events[0].impact_speed > 1500.0);
    }

    #[test]
    fn shatter_threshold_and_contact_are_invariant_across_15_30_60_hz() {
        let mut speeds = Vec::new();
        let mut xs = Vec::new();
        for fps in [15, 30, 60] {
            let (low_desk, low_events) = drop_snowman(
                800.0,
                500.0,
                320.0,
                &[24.0, 16.0, 10.0],
                195.0,
                [0.0, 0.0],
                true,
                None,
                &[],
                fps,
            );
            assert!(low_events.is_empty(), "low drop shattered at {fps} Hz");
            assert_eq!(low_desk.saved().len(), 1, "{fps} Hz");

            let (high_desk, high_events) = drop_snowman(
                800.0,
                500.0,
                320.0,
                &[24.0, 16.0, 10.0],
                235.0,
                [180.0, 0.0],
                true,
                None,
                &[],
                fps,
            );
            assert!(high_desk.saved().is_empty(), "{fps} Hz");
            assert_eq!(high_events.len(), 1, "{fps} Hz");
            speeds.push(high_events[0].impact_speed);
            xs.push(high_events[0].impact_x);
        }
        for i in 1..speeds.len() {
            assert!(
                (speeds[i] - speeds[0]).abs() < 1e-6,
                "impact_speed diverged across fps: {speeds:?}"
            );
            assert!(
                (xs[i] - xs[0]).abs() < 1e-6,
                "impact_x diverged across fps: {xs:?}"
            );
        }
    }
}
