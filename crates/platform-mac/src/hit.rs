//! One small non-activating panel follows the object under the pointer. It stays
//! below apps unless the user explicitly brings desktop objects to the front.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchRetained, DispatchTime};
use effects_core::ipc::Snowballs;
pub(crate) use effects_core::objects::HitKind;
use effects_core::objects::{Desk, Desks, Objects, SnowballScope, SnowballState};
use effects_core::tree::{Tree, TreeGifts};
use effects_core::{ObjectLayer, Rect, SnowmanStyle};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityImageRole, NSAlert, NSColor, NSEvent, NSPanel, NSScreen, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGEvent, CGWindowLevelForKey, CGWindowLevelKey};
use objc2_foundation::{NSString, ns_string};
use objc2_quartz_core::CACurrentMediaTime;

use crate::overlay;

/// Cat hits have no layer in the shared desk. Keep the presented layer with
/// the area so changing it also refreshes a stationary pointer's panel.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub rect: Rect,
    pub kind: HitKind,
    pub front: bool,
}

#[derive(Default)]
struct Desktop {
    desks: Desks,
    error: Option<String>,
    tree: Tree,
    gifts: TreeGifts,
    layer: ObjectLayer,
    style: SnowmanStyle,
    tree_scale: f64,
    top_insets: Vec<(String, f64)>,
}

// Copy the design under the existing lock so the hit shape matches the frame.
static DESKTOP: LazyLock<Mutex<Desktop>> = LazyLock::new(Mutex::default);

pub(crate) fn set_objects(tree: Tree, percent: u16, layer: ObjectLayer, style: SnowmanStyle) {
    let mut desktop = DESKTOP.lock().unwrap();
    desktop.tree = Tree {
        star: tree.visible_star(),
        ..tree
    };
    desktop.layer = layer;
    desktop.style = style;
    desktop.tree_scale = f64::from(percent) / 100.0;
}

pub(crate) fn set_tree_gifts(gifts: TreeGifts) {
    DESKTOP.lock().unwrap().gifts = gifts;
}

/// Refresh on AppKit screen changes, including changes to menu bar visibility.
pub(crate) fn set_top_insets(insets: Vec<(String, f64)>) {
    DESKTOP.lock().unwrap().top_insets = insets;
}

pub(crate) fn load(path: Option<PathBuf>) {
    let desks = Desks::load(path);
    let mut desktop = DESKTOP.lock().unwrap();
    desktop.error = desks.load_error().map(read_error);
    desktop.desks = desks;
    drop(desktop);
    report_error();
}

fn read_error(error: &std::io::Error) -> String {
    format!("Couldn’t read desktop positions. Check objects.json and restart Mistle. {error}")
}

pub(crate) fn holding() -> bool {
    DESKTOP.lock().unwrap().desks.holding()
}

pub(crate) fn snowballs(keys: Vec<String>) -> SnowballState {
    DESKTOP.lock().unwrap().desks.snowball_state(keys)
}

pub(crate) fn undo_counts() -> BTreeMap<String, Snowballs> {
    DESKTOP.lock().unwrap().desks.undo_counts()
}

pub(crate) fn finish_plow() {
    DESKTOP.lock().unwrap().desks.finish_plow();
}

pub(crate) fn forget_removal() {
    DESKTOP.lock().unwrap().desks.forget_removal();
}

pub(crate) fn desk<T>(
    key: &str,
    size: [f64; 2],
    f: impl FnOnce(&mut Desk, Tree, ObjectLayer, SnowmanStyle) -> T,
) -> T {
    let mut desktop = DESKTOP.lock().unwrap();
    let tree = desktop.tree;
    let gifts = desktop.gifts;
    let layer = desktop.layer;
    let style = desktop.style;
    let scale = desktop.tree_scale;
    let top = desktop
        .top_insets
        .iter()
        .find(|(k, _)| k == key)
        .map_or(0., |(_, top)| *top);
    desktop.desks.desk(key, size, |desk| {
        desk.set_tree(tree.enabled, tree.star);
        desk.set_tree_layout(scale, top);
        desk.set_tree_gifts(tree.visible_gifts(&gifts));
        f(desk, tree, layer, style)
    })
}

/// Each write flushes the disk, so keep it off the main thread and in order.
pub(crate) static WRITES: LazyLock<DispatchRetained<DispatchQueue>> =
    LazyLock::new(|| DispatchQueue::new("app.getmistle.mistle.objects", None));

// A synchronous edit may have overtaken an earlier write's main-queue callback.
fn sync_error() -> bool {
    let error = DESKTOP.lock().unwrap().error.clone();
    crate::control::set_objects_error(error)
}

fn report_error() {
    if sync_error() {
        crate::control::publish();
    }
}

/// Writes every screen's objects.
pub(crate) fn save() {
    WRITES.exec_async(write);
}

fn write() {
    let pending = DESKTOP.lock().unwrap().desks.take_write();
    let Some(snapshot) = pending else { return };
    let result = write_objects(snapshot);
    let mut desktop = DESKTOP.lock().unwrap();
    if desktop.error.as_ref() != result.as_ref().err() {
        desktop.error = result.as_ref().err().cloned();
        DispatchQueue::main().exec_async(report_error);
    }
    if let Err(message) = result {
        desktop.desks.write_failed();
        eprintln!("{message}");
    }
}

/// Waits for the queued writes, then saves what they left: the last release, or an edit whose
/// write failed.
pub(crate) fn flush() {
    WRITES.exec_sync(|| {
        if DESKTOP.lock().unwrap().desks.has_unsaved_changes() {
            write();
        }
    });
}

// Prepare and commit under DESKTOP, but release it during disk I/O so the render thread never
// stalls waiting on fsync.
fn save_objects<T, P>(
    prepare: impl FnOnce(&mut Desks) -> Result<((PathBuf, Objects), P), String> + Send,
    commit: impl FnOnce(&mut Desks, P) -> Result<T, String> + Send,
) -> Result<T, String>
where
    T: Send,
    P: Send,
{
    save_objects_with(prepare, write_objects, commit)
}

fn save_objects_with<T, P>(
    prepare: impl FnOnce(&mut Desks) -> Result<((PathBuf, Objects), P), String> + Send,
    write: impl FnOnce((PathBuf, Objects)) -> Result<(), String> + Send,
    commit: impl FnOnce(&mut Desks, P) -> Result<T, String> + Send,
) -> Result<T, String>
where
    T: Send,
    P: Send,
{
    let mut result = Err(String::new());
    let mut resync = false;
    WRITES.exec_sync(|| {
        let prepared = {
            let mut desktop = DESKTOP.lock().unwrap();
            match desktop.desks.load_error() {
                Some(e) => Err(read_error(e)),
                None => prepare(&mut desktop.desks),
            }
        };
        let (snapshot, token) = match prepared {
            Ok(pair) => pair,
            Err(err) => {
                result = Err(err);
                return;
            }
        };
        let write_result = write(snapshot);
        let mut desktop = DESKTOP.lock().unwrap();
        desktop.error = write_result.as_ref().err().cloned();
        result = match write_result {
            Ok(()) => commit(&mut desktop.desks, token).inspect_err(|_| resync = true),
            Err(err) => Err(err),
        };
    });
    if resync {
        save();
    }
    if sync_error() || result.is_ok() {
        crate::menu::refresh_panel();
    }
    result
}

fn write_objects((path, objects): (PathBuf, Objects)) -> Result<(), String> {
    objects
        .save(&path)
        .map_err(|e| format!("Couldn’t save desktop positions. {e}"))
}

pub(crate) fn reset_tree_positions() -> Result<(), String> {
    save_objects(
        |desks| {
            let (path, mut objects) = desks
                .to_save()
                .ok_or("Desktop positions can’t be saved right now.")?;
            objects.reset_tree_positions();
            Ok(((path, objects), ()))
        },
        |desks, ()| {
            desks.reset_tree_positions();
            Ok(())
        },
    )
}

pub(crate) fn under_pointer(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let at = NSEvent::mouseLocation();
    NSScreen::screens(mtm)
        .iter()
        .find(|s| screen_frame(s.frame()).contains([at.x, -at.y]))
}

pub(crate) fn snowball_screen(
    mtm: MainThreadMarker,
    screen: Option<&str>,
    off: &[String],
) -> Result<(String, f64), &'static str> {
    let at = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let frames = screens
        .iter()
        .map(|s| (crate::screen_key(&s), screen_frame(s.frame())));
    effects_core::objects::snowball_screen(screen, off, [at.x, -at.y], frames)
}

pub(crate) fn placement_failed(reason: &str) {
    let alert = NSAlert::new(MainThreadMarker::new().expect("main queue"));
    alert.setMessageText(ns_string!("Can’t Make a Snowball"));
    alert.setInformativeText(&NSString::from_str(reason));
    crate::run_alert(&alert);
}

/// `frame` with y turned down. A pointer at the top edge of a screen has the y where AppKit's frame
/// ends, and is still on that screen.
fn screen_frame(frame: CGRect) -> Rect {
    let CGRect { origin, size } = frame;
    let top = -(origin.y + size.height);
    Rect::new(origin.x, top, size.width, size.height)
}

/// Read both counts from the same frame. An empty screen never offers a global removal.
pub(crate) fn removal_counts(key: &str) -> Option<(Snowballs, Snowballs)> {
    let desktop = DESKTOP.lock().unwrap();
    let here = SnowballScope::Screen(key).counts(&desktop.desks);
    (here != Snowballs::default()).then(|| (here, SnowballScope::All.counts(&desktop.desks)))
}

pub(crate) fn clear(scope: SnowballScope<'_>, confirmed: Option<Snowballs>) -> Result<(), String> {
    let result = save_objects(
        |desks| {
            let snapshot = scope.prepare_removal(desks, confirmed)?;
            Ok((snapshot, scope.counts(desks)))
        },
        |desks, expected| {
            if scope.counts(desks) != expected {
                return Err("The snowballs changed. Please try again.".into());
            }
            desks.clear(scope);
            Ok(())
        },
    );
    crate::control::publish();
    result
}

pub(crate) fn enabled_screens(mtm: MainThreadMarker, off: &[String]) -> Vec<(String, [f64; 2])> {
    NSScreen::screens(mtm)
        .iter()
        .filter_map(|screen| {
            let key = crate::screen_key(&screen);
            let size = screen.frame().size;
            (!off.contains(&key)).then_some((key, [size.width, size.height]))
        })
        .collect()
}

pub(crate) fn undo_on(enabled: &[(String, [f64; 2])]) -> Result<(), String> {
    let mut restored = None;
    let result = save_objects(
        |desks| {
            let mut snapshot = None;
            match desks.undo_removal(enabled, |pending| {
                snapshot = Some(pending);
                Err(String::new())
            }) {
                Ok(_) => unreachable!("probe closure always declines commit"),
                Err(err) => match snapshot {
                    Some(pending) => Ok((pending, ())),
                    None => Err(err),
                },
            }
        },
        |desks, ()| {
            restored = Some(desks.undo_removal(enabled, |_| Ok(()))?);
            Ok(())
        },
    );
    crate::control::publish_objects(restored);
    result
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DWHitView"]
    struct HitView;

    impl HitView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            pointer(Phase::Down, Some(event));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            pointer(Phase::Drag, Some(event));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            pointer(Phase::Up, Some(event));
        }
    }
);

/// The screen of the object under the pointer: its key, and where it is in window list coordinates.
#[derive(Clone)]
struct Target {
    key: Arc<str>,
    screen: Rect,
    kind: HitKind,
    front: bool,
}

impl Target {
    fn press(&self, desk: &mut Desk, at: [f64; 2], layer: ObjectLayer, now: f64) -> bool {
        // A new press may beat the check for a lost mouse-up.
        desk.cancel_drag(now);
        self.front == (layer == ObjectLayer::Front)
            && desk
                .hit_area(at, &[], None, layer, false)
                .is_some_and(|area| area.kind == self.kind)
            && desk.grab(at, now)
    }
}

struct Hit {
    panel: Retained<NSPanel>,
    view: Retained<HitView>,
    target: Option<Target>,
    /// Start of the press, so a delayed button check belongs to just that press.
    pressed: Option<f64>,
    /// Where the pointer was at the last event of the press.
    last: [f64; 2],
}

thread_local! {
    static HIT: RefCell<Option<Hit>> = const { RefCell::new(None) };
}

/// Makes the panel, out of the way.
pub(crate) fn install(mtm: MainThreadMarker) {
    let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0));
    let panel = overlay::bare(mtm, frame, CGWindowLevelKey::DesktopIconWindowLevelKey, 2);
    // Fully clear, the window server would pass clicks through.
    panel.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.0, 1.0 / 255.0)));
    let view: Retained<HitView> = unsafe { msg_send![HitView::alloc(mtm), initWithFrame: frame] };
    view.setAccessibilityElement(false);
    view.setAccessibilityRole(Some(unsafe { NSAccessibilityImageRole }));
    panel.setContentView(Some(&view));
    HIT.with(|h| {
        *h.borrow_mut() = Some(Hit {
            panel,
            view,
            target: None,
            pressed: None,
            last: [0.; 2],
        })
    });
}

pub(crate) fn update_cat_label(settings: &effects_core::Settings) {
    HIT.with(|hit| {
        if let Some(hit) = hit.borrow().as_ref()
            && hit.target.as_ref().is_some_and(|t| t.kind == HitKind::Cat)
        {
            hit.view
                .setAccessibilityLabel(Some(&NSString::from_str(&settings.cat_label())));
        }
    });
}

/// Only cover the interactive part of the object under the pointer. During a
/// drag the original panel keeps the gesture until mouse-up.
pub(crate) fn hover(key: Arc<str>, screen: Rect, area: Option<Area>) {
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        if hit.pressed.is_some() {
            return;
        }
        match area {
            Some(Area {
                rect: area,
                kind,
                front,
            }) => {
                // A queued hover may arrive after the user changed the layer.
                if front != (DESKTOP.lock().unwrap().layer == ObjectLayer::Front) {
                    return;
                }
                let level = if front {
                    CGWindowLevelForKey(CGWindowLevelKey::NormalWindowLevelKey) + 1
                } else {
                    CGWindowLevelForKey(CGWindowLevelKey::DesktopIconWindowLevelKey) + 2
                };
                hit.panel.setLevel(level as isize);
                let frame = cover(screen, area, main_height(hit.panel.mtm()));
                hit.panel.setFrame_display(frame, false);
                if hit.target.as_ref().map(|t| t.kind) != Some(kind) {
                    let cat = kind == HitKind::Cat;
                    let label =
                        cat.then(|| NSString::from_str(&crate::control::settings().cat_label()));
                    hit.view.setAccessibilityLabel(label.as_deref());
                    hit.view.setAccessibilityElement(cat);
                }
                if hit.target.is_none() {
                    hit.panel.setIgnoresMouseEvents(false);
                    hit.panel.orderFrontRegardless();
                }
                hit.target = Some(Target {
                    key,
                    screen,
                    kind,
                    front,
                });
            }
            None if hit.target.as_ref().is_some_and(|t| t.key == key) => hide(hit),
            None => {}
        }
    });
}

pub(crate) fn hide_cozy_box() {
    if DESKTOP.lock().unwrap().desks.hide_cozy_box() {
        HIT.with_borrow_mut(|slot| {
            if let Some(hit) = slot {
                hit.pressed = None;
                hide(hit);
            }
        });
    }
}

/// Cancels any active cat hold or hover on `key` (or every display when `None`).
pub(crate) fn cancel_cat(key: Option<&str>) {
    DESKTOP.lock().unwrap().desks.cancel_cat(key);
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        if hit
            .target
            .as_ref()
            .is_some_and(|t| t.kind == HitKind::Cat && key.is_none_or(|k| t.key.as_ref() == k))
        {
            hit.pressed = None;
            hide(hit);
        }
    });
}

/// Screen `key` stopped drawing: its objects can't be seen, so they can't be held either.
pub(crate) fn stopped(key: &str) {
    cancel_cat(Some(key));
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        let Some(target) = hit.target.as_ref().filter(|t| t.key.as_ref() == key) else {
            return;
        };
        if hit.pressed.is_some() {
            desk(
                key,
                [target.screen.width, target.screen.height],
                |d, _, _, _| {
                    d.cancel_drag(CACurrentMediaTime());
                },
            );
            hit.pressed = None;
        }
        hide(hit);
    });
}

static HIDDEN_AT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn hidden_at() -> f64 {
    f64::from_bits(HIDDEN_AT.load(Relaxed))
}

fn hide(hit: &mut Hit) {
    hit.target = None;
    hit.view.setAccessibilityElement(false);
    hit.view.setAccessibilityLabel(None);
    hit.panel.setIgnoresMouseEvents(true);
    hit.panel.orderOut(None);
    HIDDEN_AT.store(CACurrentMediaTime().to_bits(), Relaxed);
}

/// The panel's frame over `area` of `screen`. The window server lets a click through a row that is
/// only partly covered, so it ends on whole points.
fn cover(screen: Rect, area: Rect, main_height: f64) -> CGRect {
    let [left, top] = [screen.x + area.x, screen.y + area.y];
    let [right, bottom] = [left + area.width, top + area.height].map(f64::ceil);
    let [left, top] = [left, top].map(f64::floor);
    CGRect::new(
        CGPoint::new(left, main_height - bottom),
        CGSize::new(right - left, bottom - top),
    )
}

fn main_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .firstObject()
        .map_or(0.0, |s| s.frame().size.height)
}

enum Phase {
    Down,
    Drag,
    Up,
    /// The button is up, but its release never came.
    Lost,
}

/// Only a release ends a drag, and the system can lose one. Then nothing could be picked up again
/// on any screen, so look at the button itself: twice, as a release may just be late.
fn watch_button(start: f64, was_up: bool) {
    let when = DispatchTime::try_from(Duration::from_millis(500)).expect("short delay");
    let _ = DispatchQueue::main().after(when, move || {
        if !HIT.with(|h| {
            h.borrow()
                .as_ref()
                .is_some_and(|hit| hit.pressed == Some(start))
        }) {
            return;
        }
        let up = NSEvent::pressedMouseButtons() & 1 == 0;
        if up && was_up {
            pointer(Phase::Lost, None);
        } else {
            watch_button(start, up);
        }
    });
}

/// Where the pointer was at the event, in window list coordinates, and when. A busy main thread
/// handles events late, when the pointer has gone on.
fn moment(event: &NSEvent, mtm: MainThreadMarker) -> ([f64; 2], f64) {
    let at = match event.CGEvent() {
        Some(event) => CGEvent::location(Some(&event)),
        None => {
            let at = NSEvent::mouseLocation();
            CGPoint::new(at.x, main_height(mtm) - at.y)
        }
    };
    let seen = happened(event.timestamp(), CACurrentMediaTime());
    ([at.x, at.y], seen)
}

/// The time of an event by the clock of the drags, which events made by programs may lack.
fn happened(event: f64, now: f64) -> f64 {
    if (0.0..1.0).contains(&(now - event)) {
        event
    } else {
        now
    }
}

/// Hands the pointer to the desk of the object the panel is over.
fn pointer(phase: Phase, event: Option<&NSEvent>) {
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        let Some(target) = hit.target.clone() else {
            return;
        };
        let s = target.screen;
        let mtm = hit.panel.mtm();
        // After a lost release the pointer may be anywhere.
        let (local, now) = event.map_or((hit.last, CACurrentMediaTime()), |event| {
            let ([x, y], now) = moment(event, mtm);
            ([x - s.x, y - s.y], now)
        });
        let moved = local != std::mem::replace(&mut hit.last, local);
        let mut toy = false;
        let mut check_undo = false;
        desk(
            &target.key,
            [s.width, s.height],
            |d, _, layer, _| match phase {
                Phase::Down => {
                    hit.pressed = target.press(d, local, layer, now).then_some(now);
                    check_undo = hit.pressed.is_some() && d.holding_ball();
                }
                Phase::Drag if hit.pressed.is_some() => {
                    check_undo = d.holding_ball() && !d.moved_balls();
                    d.drag(local, now);
                }
                Phase::Up | Phase::Lost if hit.pressed.is_some() => {
                    (toy, check_undo) = d.release_at(moved.then_some(local), now);
                    hit.pressed = None;
                }
                _ => {}
            },
        );
        if check_undo && DESKTOP.lock().unwrap().desks.discard_edited_removal() {
            crate::control::event_changed();
        }
        if toy {
            crate::render::hesper::toy(&target.key);
        }
        if hit.pressed.is_none() {
            hide(hit);
        } else if matches!(phase, Phase::Down) {
            watch_button(now, false);
        }
    });
}

// Serialise tests that mutate the process-global DESKTOP state.
#[cfg(test)]
pub(crate) static PROFILE: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::tree::TreeGift;

    fn saved() {
        save();
        flush();
    }

    #[test]
    fn the_panel_covers_every_point_of_its_area_whole() {
        let area = Rect::new(290.57, 690.14, 7., 6.);
        let frame = cover(Rect::new(0., 0., 1024., 768.), area, 768.);
        assert_eq!(frame, rect(290., 71., 8., 7.));
        let left = Rect::new(-1440., 100., 1440., 900.);
        let frame = cover(left, Rect::new(10., 20., 12., 12.), 768.);
        assert_eq!(frame, rect(-1430., 636., 12., 12.));
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
        CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
    }

    #[test]
    fn an_event_counts_from_when_it_happened_if_it_says_so() {
        for (event, seen) in [(99.7, 99.7), (100., 100.), (0., 100.), (100.2, 100.)] {
            assert_eq!(happened(event, 100.), seen);
        }
    }

    #[test]
    fn a_second_press_before_the_lost_release_check_can_let_go() {
        let mut desk = Desk::new(800., 500., &[]);
        assert!(desk.add(100.));
        let at = [100., 492.];
        let layer = ObjectLayer::Behind;
        let target = Target {
            key: "A".into(),
            screen: Rect::new(0., 0., 800., 500.),
            kind: HitKind::Object { front: false },
            front: false,
        };
        assert!(target.press(&mut desk, at, layer, 0.));
        if target.press(&mut desk, at, layer, 0.2) {
            desk.release(0.3);
        }
        assert!(!desk.holding());
        assert!(desk.hit_area(at, &[], None, layer, false).is_some());
    }

    #[test]
    fn the_tree_makes_room_on_the_dock_for_the_boxes_shown() {
        let _profile = PROFILE.lock().unwrap();
        load(None);
        let stands = |gifts, plain| {
            let tree = Tree {
                enabled: true,
                plain,
                ..Tree::default()
            };
            set_objects(tree, 100, ObjectLayer::default(), SnowmanStyle::default());
            set_tree_gifts(gifts);
            desk("A", [800., 500.], |desk, _, _, _| {
                let dock = Rect::new(20., 420., 760., 80.);
                desk.step_on_desktop(1., Some(dock), &[]);
                desk.tree_base()
            })
        };
        let far = TreeGifts::new(true, &[TreeGift { style: 3, x: -12. }]);
        assert_eq!(stands(TreeGifts::default(), false), Some([113., 420.]));
        assert_eq!(stands(far, false), Some([137., 420.]));
        assert_eq!(stands(far, true), Some([113., 420.]));
        set_objects(
            Tree::default(),
            100,
            ObjectLayer::default(),
            SnowmanStyle::default(),
        );
        set_tree_gifts(TreeGifts::default());
        load(None);
    }

    #[test]
    fn restoring_objects_keeps_offline_screens_through_the_next_save() {
        let _profile = PROFILE.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("mistle-desks-{}", std::process::id()));
        let path = dir.join("objects.json");
        let original = r#"{"tree_x":{"B":450},"screens":{"B":[{"x":260,"radii":[22,17]}]}}"#;
        let objects: Objects = serde_json::from_str(original).unwrap();
        objects.save(&path).unwrap();
        std::fs::write(&path, b"broken").unwrap();
        load(Some(dir.join("settings.json")));
        desk("A", [800., 500.], |desk, _, _, _| desk.add(300.));
        saved();
        let saved = Objects::load(&path);
        assert_eq!(saved.screens["B"], objects.screens["B"]);
        assert_eq!(saved.tree_x, objects.tree_x);
        assert_eq!(saved.screens["A"][0].x, 300.);
        assert_eq!(
            std::fs::read(dir.join("objects.corrupt-0")).unwrap(),
            b"broken"
        );
        load(None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quitting_retries_a_write_that_fails_while_it_waits() {
        let _profile = PROFILE.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("mistle-retry-{}", std::process::id()));
        load(Some(dir.join("settings.json")));
        desk("A", [800., 500.], |desk, _, _, _| {
            desk.add(300.);
            assert!(desk.step_on_desktop(1. / 30., None, &[]));
        });
        let (writing, started) = std::sync::mpsc::channel();
        WRITES.exec_async(move || {
            DESKTOP.lock().unwrap().desks.take_write().unwrap();
            writing.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            DESKTOP.lock().unwrap().desks.write_failed();
        });
        started.recv().unwrap();
        flush();
        let saved = Objects::load(&dir.join("objects.json"));
        assert_eq!(saved.screens["A"][0].x, 300.);
        load(None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_desktop_loaded_without_its_objects_cannot_overwrite_a_recovered_file() {
        let _profile = PROFILE.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("mistle-recovered-{}", std::process::id()));
        let path = dir.join("objects.json");
        let settings = dir.join("settings.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"screens":{"#).unwrap();
        load(Some(settings.clone()));
        let error = DESKTOP.lock().unwrap().error.clone().unwrap();
        assert!(error.contains("Couldn’t read"));
        let recovered = r#"{"tree_x":{"B":450},"screens":{"B":[{"x":260,"radii":[22,17]}]}}"#;
        std::fs::write(&path, recovered).unwrap();
        desk("A", [800., 500.], |desk, _, _, _| desk.add(300.));
        saved();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), recovered);
        assert_eq!(reset_tree_positions(), Err(error.clone()));
        assert_eq!(clear(SnowballScope::All, None), Err(error));
        assert_eq!(removal_counts("A").unwrap().0.loose, 1);

        load(Some(settings));
        assert!(DESKTOP.lock().unwrap().error.is_none());
        desk("A", [800., 500.], |desk, _, _, _| desk.add(300.));
        saved();
        let after = Objects::load(&path);
        assert_eq!(after.tree_x["B"], 450.);
        assert_eq!(after.screens["B"][0].radii, [22., 17.]);
        assert_eq!(after.screens["A"][0].x, 300.);
        load(None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_postcard_snowman_can_change_without_a_change_in_counts() {
        let _profile = PROFILE.lock().unwrap();
        load(None);
        let snapshot = |radii| {
            desk("A", [800., 500.], |desk, _, _, _| {
                let saved = effects_core::objects::Saved { x: 100., radii };
                *desk = Desk::new(800., 500., &[saved]);
            });
            snowballs(vec!["A".into()])
        };
        assert_ne!(snapshot(vec![24., 16.]), snapshot(vec![24., 16., 8.]));
        load(None);
    }

    #[test]
    fn removal_waits_for_a_successful_save_and_never_retries_a_rejected_edit() {
        let _profile = PROFILE.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("mistle-remove-{}", std::process::id()));
        let path = dir.join("objects.json");
        let original: Objects = serde_json::from_str(
            r#"{
            "screens":{"A":[{"x":123,"radii":[24,16]}],"B":[{"x":400,"radii":[10]}]},
            "tree_x":{"A":200,"B":450},"tree_y":{"B":240}
        }"#,
        )
        .unwrap();
        original.save(&path).unwrap();
        load(Some(dir.join("settings.json")));
        desk("A", [800., 500.], |_, _, _, _| {});
        let here = SnowballScope::Screen("A");
        let all = SnowballScope::All;
        let (local, total) = removal_counts("A").unwrap();
        assert_ne!(local, total);
        assert!(removal_counts("empty").is_none());
        let snapshot = snowballs(vec!["empty".into()]);
        assert_eq!(
            snapshot.per_screen,
            [("empty".into(), Snowballs::default())]
        );
        assert_eq!(snapshot.total, total);
        assert!(snapshot.snowman.is_none());
        let partial = path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        assert!(clear(SnowballScope::Screen("empty"), None).is_err());
        assert!(clear(here, Some(total)).is_err());
        assert!(DESKTOP.lock().unwrap().error.is_none());

        let error = clear(here, None).unwrap_err();
        assert_eq!(DESKTOP.lock().unwrap().error.as_ref(), Some(&error));
        assert_eq!(removal_counts("A"), Some((local, total)));
        assert_eq!(Objects::load(&path), original);
        std::fs::remove_dir(&partial).unwrap();
        saved();
        assert!(DESKTOP.lock().unwrap().error.is_none());
        assert_eq!(Objects::load(&path), original);

        std::fs::create_dir(&partial).unwrap();
        saved();
        assert!(DESKTOP.lock().unwrap().error.is_some());
        std::fs::remove_dir(&partial).unwrap();
        save();
        clear(here, Some(local)).unwrap();
        assert!(DESKTOP.lock().unwrap().error.is_none());
        let mut expected = original;
        expected.screens.remove("A");
        assert_eq!(Objects::load(&path), expected);
        assert!(removal_counts("A").is_none());
        let enabled = [("A".into(), [800., 500.])];
        std::fs::create_dir(&partial).unwrap();
        assert!(undo_on(&enabled).is_err());
        assert_eq!(undo_counts()["A"], local);
        assert_eq!(Objects::load(&path), expected);
        std::fs::remove_dir(&partial).unwrap();
        saved();
        assert_eq!(Objects::load(&path), expected);
        undo_on(&enabled).unwrap();
        assert_eq!(Objects::load(&path).screens["A"][0].radii, [24., 16.]);
        assert_eq!(removal_counts("A").unwrap().0, local);
        assert!(undo_counts().is_empty());
        clear(here, Some(local)).unwrap();
        let (remaining, total) = removal_counts("B").unwrap();
        assert_eq!(remaining, total);
        assert_eq!(remaining.loose, 1);
        clear(all, None).unwrap();
        expected.screens.clear();
        assert_eq!(Objects::load(&path), expected);
        assert!(clear(all, None).is_err());
        saved();
        assert_eq!(Objects::load(&path), expected);
        load(None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_tree_reset_cannot_leak_into_a_later_object_save() {
        let _profile = PROFILE.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("mistle-reset-{}", std::process::id()));
        let path = dir.join("objects.json");
        let original = r#"{"tree_x":{"A":200,"B":450},"tree_y":{"B":240},
            "screens":{"B":[{"x":123,"radii":[24,16]}]}}"#;
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, original).unwrap();
        let initial = Objects::load(&path);
        load(Some(dir.join("settings.json")));
        desk("A", [800., 500.], |_, _, _, _| {});

        let partial = path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        assert!(reset_tree_positions().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::remove_dir(&partial).unwrap();
        desk("A", [800., 500.], |desk, _, _, _| desk.add(300.));
        saved();
        let after = Objects::load(&path);
        assert_eq!(after.tree_x, initial.tree_x);
        assert_eq!(after.tree_y, initial.tree_y);
        assert_eq!(after.screens["B"], initial.screens["B"]);
        assert_eq!(after.screens["A"][0].x, 300.);

        reset_tree_positions().unwrap();
        let reset = Objects::load(&path);
        assert!(reset.tree_x.is_empty() && reset.tree_y.is_empty());
        assert_eq!(reset.screens, after.screens);
        saved();
        assert_eq!(Objects::load(&path), reset);
        load(None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_objects_releases_the_desktop_lock_during_disk_io_and_resyncs_on_concurrent_change() {
        let _profile = PROFILE.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("mistle-unlocked-{}", std::process::id()));
        let path = dir.join("objects.json");
        let original: Objects =
            serde_json::from_str(r#"{"screens":{"A":[{"x":120,"radii":[18]}]}}"#).unwrap();
        original.save(&path).unwrap();
        load(Some(dir.join("settings.json")));
        desk("A", [800., 500.], |_, _, _, _| {});

        let scope = SnowballScope::Screen("A");
        let err = save_objects_with(
            |desks| {
                let snapshot = scope.prepare_removal(desks, None)?;
                Ok((snapshot, scope.counts(desks)))
            },
            |snapshot| {
                // Render thread must be able to lock DESKTOP while disk I/O runs.
                assert!(DESKTOP.try_lock().is_ok());
                write_objects(snapshot)?;
                // Simulate a render-thread gather arriving mid-write.
                desk("A", [800., 500.], |d, _, _, _| d.add(420.));
                Ok(())
            },
            |desks, expected| {
                if scope.counts(desks) != expected {
                    return Err("The snowballs changed. Please try again.".into());
                }
                desks.clear(scope);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(err, "The snowballs changed. Please try again.");
        flush();
        assert_eq!(removal_counts("A").unwrap().0.loose, 2);
        assert_eq!(Objects::load(&path).screens["A"].len(), 2);

        load(None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_pointer_selects_one_of_two_vertically_stacked_displays() {
        let on = |bottom, [x, y]: [f64; 2]| {
            let size = CGSize::new(1280.0, 800.0);
            screen_frame(CGRect::new(CGPoint::new(-300.0, bottom), size)).contains([x, -y])
        };
        for (y, upper) in [(-799.9, false), (0.0, false), (0.1, true), (800.0, true)] {
            assert_eq!(on(-800.0, [105.0, y]), !upper, "{y}");
            assert_eq!(on(0.0, [105.0, y]), upper, "{y}");
        }
        assert!(!on(0.0, [980.0, 100.0]));
    }
}
