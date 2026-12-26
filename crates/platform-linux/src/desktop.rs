//! What lies on the desktop: snowballs, snowmen and the Christmas tree, and the file they are
//! kept in.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use effects_core::ipc::Snowballs;
use effects_core::objects::{
    CatPart, CatTarget, Desk, Desks, Objects, PlacementError, SnowballScope,
};
use effects_core::tree::{Tree, TreeGifts};
use effects_core::{ObjectLayer, Rect, Settings, Window};

const NO_ROOM: &str = "Make some space along the bottom of the screen and try again.";

/// What the left button does, in the points of the screen where it went down. A drag may leave
/// that screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down([f64; 2]),
    Drag([f64; 2]),
    Up([f64; 2]),
}

/// Writes the objects in order, away from the loop: every write waits for the disk.
struct Saver {
    queue: Option<Sender<(PathBuf, Objects)>>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    fn start(told: impl Fn(Result<(), String>) + Send + 'static) -> io::Result<Self> {
        let (queue, asked) = mpsc::channel::<(PathBuf, Objects)>();
        let thread = thread::Builder::new()
            .name("objects".into())
            .spawn(move || {
                while let Ok((path, objects)) = asked.recv() {
                    let saved = objects.save(&path);
                    told(saved.map_err(|e| format!("Couldn't save desktop positions. {e}")));
                }
            })?;
        Ok(Self {
            queue: Some(queue),
            thread: Some(thread),
        })
    }

    fn save(&self, objects: (PathBuf, Objects)) {
        if let Some(queue) = &self.queue {
            let _ = queue.send(objects);
        }
    }
}

impl Drop for Saver {
    /// Waits for what is still to be written.
    fn drop(&mut self) {
        self.queue = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The room a screen has for what lies on it, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub size: [f64; 2],
    /// Taken at the top by a panel.
    pub top: f64,
}

/// How many snowballs and snowmen there are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub all: Snowballs,
    /// What an undo would bring back.
    pub undo: Option<Snowballs>,
    /// The same by screen.
    pub screens: Vec<(String, Snowballs, Option<Snowballs>)>,
    /// The balls' radii of the tallest snowman, bottom first.
    pub tallest: Option<Vec<f32>>,
}

/// What can be asked for on one screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// A snowball near this place along the floor.
    Snowball(f64),
    Stack,
    Separate,
}

/// Where a press takes hold of what lies on `desk`: every ball, the whole tree, and Kiri where
/// `cat` says. Known before the pointer gets there, as a quick hand presses at once and a finger
/// is seen nowhere before it does.
pub fn grips(desk: &Desk, cat: Option<&CatTarget>, layer: ObjectLayer) -> Vec<Rect> {
    let hit = |at| Some(desk.hit_area(at, &[], None, layer, false)?.rect);
    let mut grips: Vec<Rect> = desk
        .balls()
        .filter_map(|b| hit([b.x, b.center_y()]))
        .collect();
    if let Some([x, base]) = desk.tree_base() {
        // Its shape is known in bands, here from the ground up.
        let next = |band: &Rect| hit([x, band.y - 0.5]);
        grips.extend(std::iter::successors(hit([x, base - 0.5]), next));
    }
    let parts = cat.map_or(&[][..], CatTarget::parts);
    grips.extend(parts.iter().flat_map(|&part| bands(part)));
    // Curled up, she has a gap between chest and hips that belongs to her too.
    if let [_, chest, hips] = *parts {
        grips.extend(bands(chest.joined(hips)));
    }
    grips
}

/// Lying bands that together make up the ellipse of `part`, to within a point.
fn bands(part: CatPart) -> impl Iterator<Item = Rect> {
    const BANDS: u32 = 8;
    let ([rx, ry], [cos, sin]) = (part.axes, part.rotation);
    let high = (sin * rx).hypot(cos * ry);
    // The ellipse is `a x² + 2 b x y + c y² = 1` around its middle.
    let a = (cos / rx).powi(2) + (sin / ry).powi(2);
    let b = cos * sin * (rx.powi(-2) - ry.powi(-2));
    let c = (sin / rx).powi(2) + (cos / ry).powi(2);
    let tall = 2.0 * high / f64::from(BANDS);
    (0..BANDS).map(move |i| {
        let y = (f64::from(i) + 0.5) * tall - high;
        let half = ((b * y).powi(2) - a * (c * y * y - 1.0)).max(0.0).sqrt() / a;
        let x = part.center[0] - b * y / a;
        let top = part.center[1] + y - 0.5 * tall;
        Rect::new(x - half, top, 2.0 * half, tall)
    })
}

pub struct Desktop {
    /// By the screen's key.
    desks: Desks,
    tree: Tree,
    gifts: TreeGifts,
    tree_scale: f64,
    layer: ObjectLayer,
    /// The screen whose object the user holds.
    held: Option<String>,
    saver: Saver,
}

impl Desktop {
    /// Reads what is kept beside the settings at `path`. `told` hears how every write went.
    pub fn load(
        path: Option<PathBuf>,
        settings: &Settings,
        told: impl Fn(Result<(), String>) + Send + 'static,
    ) -> io::Result<Self> {
        let mut desktop = Self {
            desks: Desks::load(path),
            tree: Tree::default(),
            gifts: TreeGifts::default(),
            tree_scale: 1.0,
            layer: ObjectLayer::default(),
            held: None,
            saver: Saver::start(told)?,
        };
        desktop.set(settings);
        Ok(desktop)
    }

    pub fn load_error(&self) -> Option<String> {
        self.desks.load_error().map(|e| {
            format!("Couldn't read desktop positions. Check objects.json and restart Mistle. {e}")
        })
    }

    pub fn set(&mut self, settings: &Settings) {
        self.tree = settings.tree();
        self.gifts = settings.tree_gifts();
        self.tree_scale = f64::from(settings.tree_size()) / 100.0;
        self.layer = settings.object_layer();
    }

    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// Runs `f` on what lies on the screen `key`.
    pub fn on<T>(&mut self, key: &str, room: Room, f: impl FnOnce(&mut Desk) -> T) -> T {
        self.desks.desk(key, room.size, |desk| {
            desk.set_tree(self.tree.enabled, self.tree.visible_star());
            desk.set_tree_layout(self.tree_scale, room.top);
            desk.set_tree_gifts(self.tree.visible_gifts(&self.gifts));
            f(desk)
        })
    }

    pub fn save(&self) {
        if let Some(objects) = self.desks.to_save() {
            self.saver.save(objects);
        }
    }

    /// The user's hand on the screen `key`.
    /// True once a ball the user moved is let go.
    pub fn touch(&mut self, key: &str, room: Room, touch: Touch, now: f64) -> bool {
        let mut played = false;
        let layer = self.layer;
        let held = self.held.as_deref() == Some(key);
        let holds = self.on(key, room, |desk| match touch {
            Touch::Down(at) => {
                desk.hit_area(at, &[], None, layer, false).is_some() && desk.grab(at, now)
            }
            Touch::Drag(at) => {
                if held {
                    desk.drag(at, now);
                }
                held
            }
            Touch::Up(at) => {
                if held {
                    if desk.holding_cat() {
                        desk.drag(at, now);
                    }
                    played = desk.moved_balls();
                    desk.release(now);
                }
                false
            }
        });
        if holds {
            self.held = Some(key.to_owned());
        } else if held {
            self.held = None;
        }
        played
    }

    /// The cat has left, wherever she was.
    pub fn cancel_cat(&mut self) {
        if self.desks.cancel_cat(None) {
            self.held = None;
        }
    }

    /// The user holds nothing on a screen that is gone.
    pub fn keep_screens(&mut self, there: impl Fn(&str) -> bool) {
        self.held.take_if(|key| !there(key));
    }

    pub fn grant(
        &mut self,
        wish: Wish,
        key: &str,
        room: Room,
        panel: Option<Rect>,
        windows: &[Window],
        still: bool,
    ) -> Result<(), String> {
        let failed = self.on(key, room, |desk| match wish {
            Wish::Snowball(x) => {
                desk.make_snowball(x, panel, windows, still)
                    .map_err(|e| match e {
                        PlacementError::Full => "This display has reached its snowball limit.",
                        PlacementError::NoRoom => NO_ROOM,
                    })
            }
            Wish::Stack => desk
                .stack_snowballs(panel, windows)
                .map_err(|e| e.message()),
            Wish::Separate => desk
                .separate_snowman(panel, windows)
                .map_err(|e| e.message()),
        });
        failed.map(drop).map_err(str::to_owned)
    }

    pub fn remove_snowballs(&mut self, scope: SnowballScope<'_>) -> Result<(), String> {
        self.saver.save(scope.prepare_removal(&self.desks, None)?);
        self.desks.clear(scope);
        Ok(())
    }

    /// Brings back what was removed from the screens that are on, given with their sizes.
    pub fn undo_removal(&mut self, on: &[(String, [f64; 2])]) -> Result<Snowballs, String> {
        let saver = &self.saver;
        self.desks.undo_removal(on, |objects| {
            saver.save(objects);
            Ok(())
        })
    }

    pub fn forget_removal(&mut self) {
        self.desks.forget_removal();
    }

    pub fn reset_tree_positions(&mut self) {
        self.desks.reset_tree_positions();
        self.save();
    }

    /// Of all screens, those in `keys` one by one. Only what is on one of them can be undone.
    pub fn counts(&mut self, keys: &[String]) -> Counts {
        let mut undo = self.desks.undo_counts();
        let screens: Vec<_> = keys
            .iter()
            .map(|key| {
                let here = SnowballScope::Screen(key).counts(&self.desks);
                (key.clone(), here, undo.remove(key))
            })
            .collect();
        let sum = |a: Snowballs, b: &Snowballs| Snowballs {
            loose: a.loose + b.loose,
            snowmen: a.snowmen + b.snowmen,
        };
        let undone = screens.iter().filter_map(|(_, _, undo)| undo.as_ref());
        let undone = undone.fold(Snowballs::default(), sum);
        Counts {
            all: SnowballScope::All.counts(&self.desks),
            undo: (undone != Snowballs::default()).then_some(undone),
            screens,
            tallest: self
                .desks
                .snowman_on(keys.iter().map(String::as_str))
                .map(|radii| radii.into_iter().map(|r| r as f32).collect()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::ipc::Command;
    use effects_core::tree::TreeGift;

    const ROOM: Room = Room {
        size: [800.0, 500.0],
        top: 30.0,
    };

    fn in_folder(name: &str, test: impl FnOnce(PathBuf)) {
        let dir = std::env::temp_dir().join(format!("mistle-desk-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        test(dir.join("settings.json"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn load(path: &std::path::Path, settings: &Settings) -> Desktop {
        Desktop::load(Some(path.into()), settings, |saved| saved.unwrap()).unwrap()
    }

    fn step(desktop: &mut Desktop, times: usize) -> bool {
        let edited = |d: &mut Desktop| d.on("A", ROOM, |desk| desk.step(1.0 / 30.0));
        (0..times).filter(|_| edited(desktop)).count() > 0
    }

    #[test]
    fn a_tree_stands_where_it_was_dropped_also_after_a_restart() {
        in_folder("tree", |path| {
            let mut settings = Settings::default();
            let mut tree = settings.tree();
            tree.enabled = true;
            settings.apply(&Command::SetTree { tree }).unwrap();
            let mut desktop = load(&path, &settings);
            step(&mut desktop, 2);
            let base = |d: &mut Desktop| d.on("A", ROOM, |desk| desk.tree_base()).unwrap();
            let first = base(&mut desktop);
            assert_eq!(first[1], 500.0);
            let trunk = [first[0], 480.0];
            desktop.touch("A", ROOM, Touch::Down(trunk), 1.0);
            assert!(desktop.holding());
            for (i, dx) in [40.0, 90.0, 150.0].into_iter().enumerate() {
                let at = [trunk[0] + dx, trunk[1]];
                desktop.touch("A", ROOM, Touch::Drag(at), 1.1 + 0.1 * i as f64);
                step(&mut desktop, 1);
            }
            desktop.touch("A", ROOM, Touch::Up([trunk[0] + 150.0, trunk[1]]), 1.5);
            assert!(!desktop.holding());
            assert!(step(&mut desktop, 3), "there is something to save");
            desktop.save();
            assert_eq!(base(&mut desktop), [first[0] + 150.0, 500.0]);
            drop(desktop);
            let mut desktop = load(&path, &settings);
            step(&mut desktop, 2);
            assert_eq!(base(&mut desktop), [first[0] + 150.0, 500.0]);
            desktop.reset_tree_positions();
            step(&mut desktop, 2);
            assert_eq!(base(&mut desktop), first);
        });
    }

    #[test]
    fn the_tree_makes_room_on_the_panel_for_its_gifts() {
        in_folder("gifts", |path| {
            let mut settings = Settings::default();
            let tree = Tree {
                enabled: true,
                ..settings.tree()
            };
            settings.apply(&Command::SetTree { tree }).unwrap();
            let mut desktop = load(&path, &settings);
            let mut stands = |settings: &Settings| {
                desktop.set(settings);
                desktop.on("A", ROOM, |desk| {
                    let panel = Rect::new(20.0, 420.0, 760.0, 80.0);
                    desk.step_on_desktop(1.0, Some(panel), &[]);
                    desk.tree_base()
                })
            };
            assert_eq!(stands(&settings), Some([113.0, 420.0]));
            let gifts = TreeGifts::new(true, &[TreeGift { style: 3, x: -12.0 }]);
            settings.apply(&Command::SetTreeGifts { gifts }).unwrap();
            assert_eq!(stands(&settings), Some([137.0, 420.0]));
        });
    }

    #[test]
    fn removed_snowballs_come_back_when_asked() {
        in_folder("undo", |path| {
            let mut desktop = load(&path, &Settings::default());
            for x in [200.0, 400.0] {
                let wish = Wish::Snowball(x);
                desktop.grant(wish, "A", ROOM, None, &[], false).unwrap();
            }
            step(&mut desktop, 90);
            let keys = ["A".to_owned()];
            let two = Snowballs {
                loose: 2,
                snowmen: 0,
            };
            assert_eq!(desktop.counts(&keys).all, two);
            desktop.remove_snowballs(SnowballScope::All).unwrap();
            let none = desktop.counts(&keys);
            assert_eq!((none.all, none.undo), (Snowballs::default(), Some(two)));
            assert!(desktop.remove_snowballs(SnowballScope::All).is_err());
            desktop.undo_removal(&[("A".into(), ROOM.size)]).unwrap();
            assert_eq!(desktop.counts(&keys).all, two);
            assert_eq!(desktop.counts(&keys).undo, None);
            drop(desktop);
            assert_eq!(load(&path, &Settings::default()).counts(&keys).all, two);
        });
    }

    #[test]
    fn what_lies_there_can_be_taken_before_the_pointer_comes() {
        in_folder("grips", |path| {
            let mut settings = Settings::default();
            let tree = Tree {
                enabled: true,
                ..settings.tree()
            };
            settings.apply(&Command::SetTree { tree }).unwrap();
            let mut desktop = load(&path, &settings);
            for layer in [ObjectLayer::Behind, ObjectLayer::Front] {
                let wish = Wish::Snowball(500.0);
                desktop.grant(wish, "A", ROOM, None, &[], true).unwrap();
                step(&mut desktop, 60);
                desktop.on("A", ROOM, |desk| {
                    let grips = grips(desk, None, layer);
                    let takes = |at| grips.iter().any(|r| r.contains(at));
                    for ball in desk.balls() {
                        assert!(takes([ball.x, ball.center_y()]), "{layer:?}");
                    }
                    let [x, base] = desk.tree_base().unwrap();
                    let tip = desk.tree_scale() * 200.0;
                    for up in 1..tip as i32 {
                        assert!(takes([x, base - f64::from(up)]), "{up} of {tip}, {layer:?}");
                    }
                    assert!(!takes([x, base - tip - 2.0]) && !takes([650.0, 490.0]));
                });
            }
        });
    }

    #[test]
    fn kiri_can_be_taken_anywhere_before_the_pointer_comes() {
        in_folder("body", |path| {
            let mut desktop = load(&path, &Settings::default());
            desktop.on("A", ROOM, |desk| {
                let mut cat = CatTarget::new([400.0, 500.0], [1000.0, 700.0]);
                let part = |x, y, rx, ry, turned: f64| CatPart {
                    center: [x, y],
                    axes: [rx, ry],
                    rotation: [turned.cos(), turned.sin()],
                };
                cat.push_part(part(420.0, 470.0, 9.0, 7.0, -0.2));
                cat.push_part(part(408.0, 484.0, 8.0, 11.0, 0.5));
                cat.push_part(part(384.0, 486.0, 12.0, 6.0, 2.4));
                desk.set_cat(Some(cat));
                let grips = grips(desk, Some(&cat), ObjectLayer::Behind);
                let hit = |x, y| {
                    let area = desk.hit_area([x, y], &[], None, ObjectLayer::Behind, false);
                    area.is_some()
                };
                let (mut hers, mut taken) = (0, 0);
                for (x, y) in (350..450).flat_map(|x| (450..510).map(move |y| (x, y))) {
                    let [x, y] = [x, y].map(f64::from);
                    let takes = grips.iter().any(|r| r.contains([x, y]));
                    let around = [[0.0, 0.0], [1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
                    let near = around.iter().any(|d| hit(x + d[0], y + d[1]));
                    assert!(!takes || near, "{x} {y} is beside her");
                    hers += u32::from(hit(x, y));
                    taken += u32::from(takes && hit(x, y));
                }
                assert!(hers > 400 && taken * 100 > hers * 96, "{taken} of {hers}");
            });
        });
    }

    #[test]
    fn letting_go_is_forgotten_with_the_screen() {
        in_folder("gone", |path| {
            let mut desktop = load(&path, &Settings::default());
            let wish = Wish::Snowball(200.0);
            desktop.grant(wish, "A", ROOM, None, &[], true).unwrap();
            step(&mut desktop, 60);
            let ball = desktop.on("A", ROOM, |desk| desk.balls().next().unwrap());
            desktop.touch("A", ROOM, Touch::Down([ball.x, ball.y]), 3.0);
            assert!(desktop.holding());
            desktop.keep_screens(|key| key == "A");
            assert!(desktop.holding());
            desktop.keep_screens(|key| key == "B");
            assert!(!desktop.holding());
        });
    }
}
