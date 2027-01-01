//! What lies on the desktop: snowballs, snowmen and the Christmas tree, and the file they are
//! kept in.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use effects_core::ipc::Snowballs;
use effects_core::objects::{
    CatTarget, Desk, Desks, Objects, PlacementError, SnowballScope, SnowballState,
};
use effects_core::tree::{Tree, TreeGifts};
use effects_core::{ObjectLayer, Rect, Settings, Window, tr, tr_with, word};

const NO_ROOM: &str = word("Make some space along the bottom of the screen and try again.");

/// What the left button does, in the points of the screen where it went down. A drag may leave
/// that screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down([f64; 2]),
    Drag([f64; 2]),
    Up([f64; 2]),
    /// The button or the finger is lost, and with it where it was let go.
    Lost,
}

type Saved = Result<(), String>;
/// What to write, and who waits for that.
type Job = ((PathBuf, Objects), Option<Sender<Saved>>);

/// Writes the objects in order, away from the loop: every write waits for the disk.
struct Saver {
    queue: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    fn start(told: impl Fn(Saved) + Send + 'static) -> io::Result<Self> {
        let (queue, asked) = mpsc::channel::<Job>();
        let thread = thread::Builder::new()
            .name("objects".into())
            .spawn(move || {
                while let Ok(((path, objects), waits)) = asked.recv() {
                    let saved = objects.save(&path);
                    let saved =
                        saved.map_err(|e| tr_with("Couldn’t save desktop positions. {0}", &[&e]));
                    if let Err(e) = &saved {
                        eprintln!("{e}");
                    }
                    if let Some(waits) = waits {
                        let _ = waits.send(saved.clone());
                    }
                    told(saved);
                }
            })?;
        Ok(Self {
            queue: Some(queue),
            thread: Some(thread),
        })
    }

    fn save(&self, objects: (PathBuf, Objects)) {
        if let Some(queue) = &self.queue {
            let _ = queue.send((objects, None));
        }
    }

    /// Waits until `objects` are on the disk, for what may only happen then.
    fn save_first(&self, objects: (PathBuf, Objects)) -> Saved {
        let (tell, told) = mpsc::channel();
        if let Some(queue) = &self.queue {
            let _ = queue.send((objects, Some(tell)));
        }
        let gone = |_| Err(tr("Desktop positions can’t be saved right now.").into());
        told.recv().unwrap_or_else(gone)
    }

    /// Waits for what is still to be written, and takes nothing more.
    fn finish(&mut self) {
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

/// What can be asked for on one screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// A snowball near this place along the floor.
    Snowball(f64),
    Stack,
    Separate,
}

/// Where a press takes hold of what lies on `desk`: every ball, the whole tree, the Cozy Box, and
/// Kiri where `cat` says. Known before the pointer gets there, as a quick hand presses at once and a finger
/// is seen nowhere before it does.
pub fn grips(desk: &Desk, cat: Option<&CatTarget>, layer: ObjectLayer) -> Vec<Rect> {
    let hit = |at| Some(desk.hit_area(at, &[], None, layer, false)?.rect);
    let mut grips: Vec<Rect> = desk
        .balls()
        .filter(|b| !desk.holding() && desk.ball_at([b.x, b.center_y()]) == Some(*b))
        .flat_map(|b| b.grip_bands(layer == ObjectLayer::Front))
        .collect();
    if let Some([x, base]) = desk.tree_base() {
        // Its shape is known in bands, here from the ground up.
        let next = |band: &Rect| hit([x, band.y - 0.5]);
        grips.extend(std::iter::successors(hit([x, base - 0.5]), next));
    }
    grips.extend(desk.cozy_box_bands());
    grips.extend(cat.into_iter().flat_map(CatTarget::bands));
    grips
}

pub struct Desktop {
    /// By the screen's key.
    desks: Desks,
    tree: Tree,
    gifts: TreeGifts,
    tree_scale: f64,
    layer: ObjectLayer,
    /// The screen whose object the user holds.
    held: Option<(String, Room)>,
    /// Where the hand was last.
    last: Option<[f64; 2]>,
    saver: Saver,
}

impl Desktop {
    /// Reads what is kept beside the settings at `path`. `told` hears how every write went.
    pub fn load(
        path: Option<PathBuf>,
        settings: &Settings,
        told: impl Fn(Saved) + Send + 'static,
    ) -> io::Result<Self> {
        let mut desktop = Self {
            desks: Desks::load(path),
            tree: Tree::default(),
            gifts: TreeGifts::default(),
            tree_scale: 1.0,
            layer: ObjectLayer::default(),
            held: None,
            last: None,
            saver: Saver::start(told)?,
        };
        desktop.set(settings);
        Ok(desktop)
    }

    pub fn load_error(&self) -> Option<String> {
        self.desks.load_error().map(|e| {
            tr_with(
                "Couldn’t read desktop positions. Check objects.json and restart Mistle. {0}",
                &[&e],
            )
        })
    }

    pub fn set(&mut self, settings: &Settings) {
        self.tree = settings.tree();
        self.gifts = settings.tree_gifts();
        self.tree_scale = f64::from(settings.tree_size()) / 100.0;
        self.layer = settings.object_layer();
    }

    pub fn holding(&self) -> bool {
        self.held.is_some() && self.desks.holding()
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

    pub fn save(&mut self) {
        if let Some(objects) = self.desks.take_write() {
            self.saver.save(objects);
        }
    }

    /// What was to be written is still to be, at the latest when Mistle ends.
    pub fn save_failed(&mut self) {
        self.desks.write_failed();
    }

    /// Writes what no frame has got to: the last thing let go, or what failed before.
    pub fn finish(&mut self) {
        if self.desks.has_unsaved_changes() {
            self.save();
        }
        self.saver.finish();
    }

    /// The user's hand on the screen `key`, `now` or when it did that.
    /// True once a ball the user moved is let go.
    pub fn touch(&mut self, key: &str, room: Room, touch: Touch, now: f64) -> bool {
        let mut played = false;
        let (layer, last) = (self.layer, self.last);
        let held = self.held.as_ref().is_some_and(|(held, _)| held == key);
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
                    let at = Some(at).filter(|at| last != Some(*at));
                    (played, _) = desk.release_at(at, now);
                }
                false
            }
            Touch::Lost => {
                if held {
                    desk.cancel_drag(now);
                }
                false
            }
        });
        self.last = match touch {
            Touch::Down(at) | Touch::Drag(at) => Some(at),
            Touch::Up(_) | Touch::Lost => None,
        };
        if holds {
            self.held = Some((key.to_owned(), room));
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

    /// The Cozy Box goes from every screen, and out of the user's hand.
    pub fn hide_cozy_box(&mut self) {
        if self.desks.hide_cozy_box() {
            self.held = None;
        }
    }

    /// The user holds nothing on a screen that is gone.
    pub fn keep_screens(&mut self, there: impl Fn(&str) -> bool, now: f64) {
        if let Some((key, room)) = self.held.take_if(|(key, _)| !there(key)) {
            self.on(&key, room, |desk| desk.cancel_drag(now));
        }
    }

    /// The snowplow has left, and what it broke since it came can be brought back together.
    pub fn finish_plow(&mut self) {
        self.desks.finish_plow();
    }

    /// What was removed can't come back where the user has played since; true when that is new.
    pub fn discard_edited_removal(&mut self) -> bool {
        self.desks.discard_edited_removal()
    }

    fn writable(&self) -> Result<(), String> {
        self.load_error().map_or(Ok(()), Err)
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
                        PlacementError::Full => tr("This display has reached its snowball limit."),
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

    /// `confirmed` is what the user was asked about, where that was done.
    pub fn remove_snowballs(
        &mut self,
        scope: SnowballScope<'_>,
        confirmed: Option<Snowballs>,
    ) -> Result<(), String> {
        self.writable()?;
        let objects = scope.prepare_removal(&self.desks, confirmed)?;
        self.saver.save_first(objects)?;
        self.desks.clear(scope);
        Ok(())
    }

    /// Brings back what was removed from the screens that are on, given with their sizes.
    pub fn undo_removal(&mut self, on: &[(String, [f64; 2])]) -> Result<Snowballs, String> {
        self.writable()?;
        let saver = &self.saver;
        self.desks
            .undo_removal(on, |objects| saver.save_first(objects))
    }

    pub fn forget_removal(&mut self) {
        self.desks.forget_removal();
    }

    pub fn reset_tree_positions(&mut self) -> Result<(), String> {
        self.writable()?;
        let objects = self.desks.to_save();
        let (path, mut objects) =
            objects.ok_or(tr("Desktop positions can’t be saved right now."))?;
        objects.reset_tree_positions();
        self.saver.save_first((path, objects))?;
        self.desks.reset_tree_positions();
        Ok(())
    }

    /// Of all screens, those in `keys` one by one.
    pub fn snowballs(&mut self, keys: Vec<String>) -> SnowballState {
        self.desks.snowball_state(keys)
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::ipc::Command;
    use effects_core::objects::{Outline, PICTURE};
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
            desktop.reset_tree_positions().unwrap();
            step(&mut desktop, 2);
            assert_eq!(base(&mut desktop), first);
        });
    }

    #[test]
    fn what_is_finished_is_on_the_disk() {
        in_folder("finish", |path| {
            let mut settings = Settings::default();
            let tree = Tree {
                enabled: true,
                ..settings.tree()
            };
            settings.apply(&Command::SetTree { tree }).unwrap();
            let mut desktop = load(&path, &settings);
            step(&mut desktop, 2);
            let base = |d: &mut Desktop| d.on("A", ROOM, |desk| desk.tree_base()).unwrap();
            let [x, _] = base(&mut desktop);
            desktop.touch("A", ROOM, Touch::Down([x, 480.0]), 1.0);
            desktop.touch("A", ROOM, Touch::Drag([x + 90.0, 480.0]), 1.1);
            step(&mut desktop, 1);
            desktop.touch("A", ROOM, Touch::Up([x + 90.0, 480.0]), 1.2);
            step(&mut desktop, 3);
            desktop.finish();
            let mut next = load(&path, &settings);
            step(&mut next, 2);
            assert_eq!(base(&mut next), [x + 90.0, 500.0]);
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
            let keys = || vec!["A".to_owned()];
            let two = Snowballs {
                loose: 2,
                snowmen: 0,
            };
            assert_eq!(desktop.snowballs(keys()).total, two);
            let other = Some(Snowballs::default());
            assert!(desktop.remove_snowballs(SnowballScope::All, other).is_err());
            desktop
                .remove_snowballs(SnowballScope::All, Some(two))
                .unwrap();
            let none = desktop.snowballs(keys());
            assert_eq!(none.total, Snowballs::default());
            assert_eq!(none.undo.get("A"), Some(&two));
            assert!(desktop.remove_snowballs(SnowballScope::All, None).is_err());
            desktop.undo_removal(&[("A".into(), ROOM.size)]).unwrap();
            assert_eq!(desktop.snowballs(keys()).total, two);
            assert!(desktop.snowballs(keys()).undo.is_empty());
            drop(desktop);
            let mut desktop = load(&path, &Settings::default());
            assert_eq!(desktop.snowballs(keys()).total, two);
        });
    }

    #[test]
    fn what_could_not_be_written_stays_and_is_written_at_the_end() {
        in_folder("failed", |path| {
            let mut desktop =
                Desktop::load(Some(path.clone()), &Settings::default(), |_| {}).unwrap();
            let wish = Wish::Snowball(200.0);
            desktop.grant(wish, "A", ROOM, None, &[], true).unwrap();
            assert!(step(&mut desktop, 60), "there is something to save");
            // A folder where the file should be.
            let file = path.with_file_name("objects.json");
            std::fs::create_dir_all(file.join("in the way")).unwrap();
            assert!(desktop.remove_snowballs(SnowballScope::All, None).is_err());
            assert!(desktop.reset_tree_positions().is_err());
            assert_eq!(desktop.snowballs(vec!["A".into()]).total.loose, 1);
            desktop.save();
            desktop.save_failed();
            std::fs::remove_dir_all(&file).unwrap();
            drop(desktop);
            let mut desktop = load(&path, &Settings::default());
            assert_eq!(desktop.snowballs(vec!["A".into()]).total.loose, 1);
        });
    }

    #[test]
    fn the_box_stays_where_it_is_put_and_leaves_the_hand_when_it_goes() {
        in_folder("box", |path| {
            let mut desktop = load(&path, &Settings::default());
            let base = |d: &mut Desktop| {
                d.on("A", ROOM, |desk| {
                    desk.set_cozy_box(true);
                    desk.step_on_desktop(1.0 / 30.0, None, &[]);
                    let grips = grips(desk, None, ObjectLayer::Behind);
                    let [x, y] = desk.cozy_box_base().unwrap();
                    assert!(grips.iter().any(|r| r.contains([x, y - 15.0])));
                    [x, y]
                })
            };
            let [x, y] = base(&mut desktop);
            desktop.touch("A", ROOM, Touch::Down([x, y - 15.0]), 1.0);
            assert!(desktop.holding());
            desktop.touch("A", ROOM, Touch::Drag([x - 80.0, y - 15.0]), 1.1);
            // The last stretch comes with the release only, right before the end.
            desktop.touch("A", ROOM, Touch::Up([x - 120.0, y - 15.0]), 1.2);
            assert!(!desktop.holding());
            drop(desktop);
            let mut desktop = load(&path, &Settings::default());
            assert_eq!(base(&mut desktop), [x - 120.0, y]);
            desktop.touch("A", ROOM, Touch::Down([x - 120.0, y - 15.0]), 2.0);
            desktop.hide_cozy_box();
            assert!(!desktop.holding());
        });
    }

    #[test]
    fn only_a_ball_let_go_by_the_user_counts_as_played_with() {
        in_folder("lost", |path| {
            let mut desktop = load(&path, &Settings::default());
            let wish = Wish::Snowball(400.0);
            desktop.grant(wish, "A", ROOM, None, &[], true).unwrap();
            let mut plays = |end: fn([f64; 2]) -> Touch, now: f64| {
                step(&mut desktop, 60);
                let ball = desktop.on("A", ROOM, |desk| desk.balls().next()).unwrap();
                desktop.touch("A", ROOM, Touch::Down([ball.x, ball.y]), now);
                desktop.touch("A", ROOM, Touch::Drag([ball.x, ball.y - 30.0]), now + 0.5);
                let end = end([ball.x, ball.y - 30.0]);
                let played = desktop.touch("A", ROOM, end, now + 1.0);
                assert!(!desktop.holding());
                played
            };
            assert!(!plays(|_| Touch::Lost, 10.0) && plays(Touch::Up, 20.0));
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
                        assert!(takes([ball.x + ball.r, ball.center_y()]), "{layer:?}");
                        assert!(!takes([ball.x + ball.r, ball.center_y() - ball.r]));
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
                // A body with a head and a tail that stands off it, leaning a little.
                let mut rows = [0; PICTURE[1]];
                let shape = |x: f64, y: f64| {
                    let within = |cx: f64, cy: f64, rx: f64, ry: f64| {
                        ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) < 1.0
                    };
                    within(76.0, 30.0, 12.0, 10.0)
                        || within(55.0, 52.0, 26.0, 14.0)
                        || (18.0..22.0).contains(&x) && (20.0..58.0).contains(&y)
                };
                for (y, row) in rows.iter_mut().enumerate() {
                    for x in (0..PICTURE[0]).filter(|&x| shape(x as f64, y as f64)) {
                        *row |= 1 << x;
                    }
                }
                let (cos, sin) = (0.2f64.cos(), 0.2f64.sin());
                let outline = Outline {
                    rows,
                    corner: [340.5, 430.25],
                    axes: [[cos, sin], [-sin, cos]],
                };
                let cat = CatTarget::new([400.0, 500.0], [1000.0, 700.0], outline);
                desk.set_cat(Some(cat));
                let grips = grips(desk, Some(&cat), ObjectLayer::Behind);
                let hit = |x, y| {
                    let area = desk.hit_area([x, y], &[], None, ObjectLayer::Behind, false);
                    area.is_some()
                };
                let (mut hers, mut taken) = (0, 0);
                for (x, y) in (320..470).flat_map(|x| (420..530).map(move |y| (x, y))) {
                    let [x, y] = [x, y].map(f64::from);
                    let takes = grips.iter().any(|r| r.contains([x, y]));
                    let around = [[0.0, 0.0], [1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
                    let near = around.iter().any(|d| hit(x + d[0], y + d[1]));
                    assert!(!takes || near, "{x} {y} is beside her");
                    hers += u32::from(hit(x, y));
                    taken += u32::from(takes && hit(x, y));
                }
                assert!(hers > 400 && taken * 100 > hers * 95, "{taken} of {hers}");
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
            desktop.keep_screens(|key| key == "A", 3.1);
            assert!(desktop.holding());
            desktop.keep_screens(|key| key == "B", 3.2);
            assert!(!desktop.holding());
            assert!(!desktop.on("A", ROOM, |desk| desk.holding()));
        });
    }
}
