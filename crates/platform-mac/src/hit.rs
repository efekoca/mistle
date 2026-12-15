//! One small non-activating panel follows the object under the pointer. It stays
//! below apps unless the user explicitly brings desktop objects to the front.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use dispatch2::{DispatchQueue, DispatchRetained};
use effects_core::ipc::Snowballs;
use effects_core::objects::{Desk, Desks, Objects, SnowballScope};
use effects_core::tree::Tree;
use effects_core::{ObjectLayer, Rect, SnowmanStyle};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAlert, NSColor, NSEvent, NSPanel, NSScreen, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGWindowLevelForKey, CGWindowLevelKey};
use objc2_foundation::{NSString, ns_string};
use objc2_quartz_core::CACurrentMediaTime;

use crate::overlay;

#[derive(Default)]
struct Desktop {
    desks: Desks,
    error: Option<String>,
    tree: Tree,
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

pub(crate) fn snowballs(keys: &[String]) -> effects_core::ipc::Snowballs {
    DESKTOP
        .lock()
        .unwrap()
        .desks
        .snowballs_on(keys.iter().map(String::as_str))
}

pub(crate) fn snowman(keys: &[String]) -> Option<Vec<f32>> {
    let desktop = DESKTOP.lock().unwrap();
    let radii = desktop.desks.snowman_on(keys.iter().map(String::as_str))?;
    Some(radii.into_iter().map(|r| r as f32).collect())
}

pub(crate) fn desk<T>(
    key: &str,
    size: [f64; 2],
    f: impl FnOnce(&mut Desk, Tree, ObjectLayer, SnowmanStyle) -> T,
) -> T {
    let mut desktop = DESKTOP.lock().unwrap();
    let tree = desktop.tree;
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
    WRITES.exec_async(|| {
        let pending = DESKTOP.lock().unwrap().desks.to_save();
        let Some(snapshot) = pending else { return };
        if let Err(message) = write_objects(snapshot) {
            eprintln!("{message}");
        }
    });
}

/// Waits for every queued write.
pub(crate) fn flush() {
    WRITES.exec_sync(|| {});
}

/// Waits for earlier writes, so an edit the caller depends on lands last.
fn save_objects(
    prepare: impl FnOnce(&Desks) -> Result<(PathBuf, Objects), &'static str> + Send,
    apply: impl FnOnce(&mut Desks) + Send,
) -> Result<(), String> {
    let mut result = Ok(());
    WRITES.exec_sync(|| {
        let pending = {
            let desktop = DESKTOP.lock().unwrap();
            match desktop.desks.load_error() {
                Some(error) => Err(read_error(error)),
                None => prepare(&desktop.desks).map_err(str::to_owned),
            }
        };
        result = pending.and_then(write_objects);
        if result.is_ok() {
            apply(&mut DESKTOP.lock().unwrap().desks);
        }
    });
    result
}

fn write_objects((path, objects): (PathBuf, Objects)) -> Result<(), String> {
    let result = objects
        .save(&path)
        .map_err(|e| format!("Couldn’t save desktop positions. {e}"));
    let mut desktop = DESKTOP.lock().unwrap();
    if desktop.error.as_ref() != result.as_ref().err() {
        desktop.error = result.as_ref().err().cloned();
        DispatchQueue::main().exec_async(report_error);
    }
    result
}

pub(crate) fn reset_tree_positions() -> Result<(), String> {
    // A rejected reset must not be retried by a later snowball save.
    let result = save_objects(
        |desks| {
            let (path, mut objects) = desks
                .to_save()
                .ok_or("Desktop positions can’t be saved right now.")?;
            objects.reset_tree_positions();
            Ok((path, objects))
        },
        Desks::reset_tree_positions,
    );
    sync_error();
    result
}

pub(crate) fn pointer_screen(mtm: MainThreadMarker) -> Option<(String, f64)> {
    let at = NSEvent::mouseLocation();
    NSScreen::screens(mtm)
        .iter()
        .find(|s| contains(s.frame(), at))
        .map(|s| (crate::screen_key(&s), at.x - s.frame().origin.x))
}

/// A new snowball on the floor of the screen under the pointer.
pub(crate) fn add_snowball(
    mtm: MainThreadMarker,
    from: Option<effects_core::ipc::server::Client>,
) -> Result<(), String> {
    let (key, x) = match pointer_screen(mtm).ok_or("Try again on a connected display.") {
        Ok(target) => target,
        Err(reason) if from.is_some() => return Err(reason.into()),
        Err(reason) => {
            placement_failed(reason);
            return Ok(());
        }
    };
    crate::render::add_snowball(key, x, from);
    Ok(())
}

pub(crate) fn stack_snowballs(
    mtm: MainThreadMarker,
    from: Option<effects_core::ipc::server::Client>,
) -> Result<(), String> {
    let (key, _) = pointer_screen(mtm).ok_or("Try again on a connected display.")?;
    crate::render::stack_snowballs(key, from);
    Ok(())
}

pub(crate) fn separate_snowman(
    mtm: MainThreadMarker,
    from: Option<effects_core::ipc::server::Client>,
) -> Result<(), String> {
    let (key, _) = pointer_screen(mtm).ok_or("Try again on a connected display.")?;
    crate::render::separate_snowman(key, from);
    Ok(())
}

pub(crate) fn placement_failed(reason: &str) {
    let alert = NSAlert::new(MainThreadMarker::new().expect("main queue"));
    alert.setMessageText(ns_string!("Can’t Make a Snowball"));
    alert.setInformativeText(&NSString::from_str(reason));
    alert.runModal();
}

fn contains(frame: CGRect, at: CGPoint) -> bool {
    Rect::new(
        frame.origin.x,
        frame.origin.y,
        frame.size.width,
        frame.size.height,
    )
    .contains([at.x, at.y])
}

/// Read both counts from the same frame. An empty screen never offers a global removal.
pub(crate) fn removal_counts(key: &str) -> Option<(Snowballs, Snowballs)> {
    let desktop = DESKTOP.lock().unwrap();
    let here = SnowballScope::Screen(key).counts(&desktop.desks);
    (here != Snowballs::default()).then(|| (here, SnowballScope::All.counts(&desktop.desks)))
}

pub(crate) fn clear(scope: SnowballScope<'_>, confirmed: Option<Snowballs>) -> Result<(), String> {
    let result = save_objects(
        |desks| scope.prepare_removal(desks, confirmed),
        |desks| desks.clear(scope),
    );
    if sync_error() || result.is_ok() {
        crate::control::publish();
    }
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
        fn mouse_down(&self, _event: &NSEvent) {
            pointer(Phase::Down);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _event: &NSEvent) {
            pointer(Phase::Drag);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            pointer(Phase::Up);
        }
    }
);

/// The screen of the object under the pointer: its key, and where it is in window list coordinates.
#[derive(Clone)]
struct Target {
    key: String,
    screen: Rect,
}

struct Hit {
    panel: Retained<NSPanel>,
    target: Option<Target>,
    /// Set from a press on an object until the button comes up.
    pressed: bool,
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
    panel.setContentView(Some(&view));
    HIT.with(|h| {
        *h.borrow_mut() = Some(Hit {
            panel,
            target: None,
            pressed: false,
        })
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub rect: Rect,
    pub front: bool,
}

/// Only cover the interactive part of the object under the pointer. During a
/// drag the original panel keeps the gesture until mouse-up.
pub(crate) fn hover(key: String, screen: Rect, area: Option<Area>) {
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        if hit.pressed {
            return;
        }
        match area {
            Some(Area { rect: area, front }) => {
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
                let main_height = main_height(hit.panel.mtm());
                let frame = CGRect::new(
                    CGPoint::new(
                        screen.x + area.x,
                        main_height - (screen.y + area.y + area.height),
                    ),
                    CGSize::new(area.width, area.height),
                );
                hit.panel.setFrame_display(frame, false);
                if hit.target.is_none() {
                    hit.panel.setIgnoresMouseEvents(false);
                    hit.panel.orderFrontRegardless();
                }
                hit.target = Some(Target { key, screen });
            }
            None if hit.target.as_ref().is_some_and(|t| t.key == key) => hide(hit),
            None => {}
        }
    });
}

/// Screen `key` stopped drawing: its objects can't be seen, so they can't be held either.
pub(crate) fn stopped(key: &str) {
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        let Some(target) = hit.target.clone().filter(|t| t.key == key) else {
            return;
        };
        if hit.pressed {
            desk(
                key,
                [target.screen.width, target.screen.height],
                |d, _, _, _| d.cancel_drag(CACurrentMediaTime()),
            );
            hit.pressed = false;
        }
        hide(hit);
    });
}

fn hide(hit: &mut Hit) {
    hit.target = None;
    hit.panel.setIgnoresMouseEvents(true);
    hit.panel.orderOut(None);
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
}

/// Hands the pointer to the desk of the object the panel is over.
fn pointer(phase: Phase) {
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        let Some(target) = hit.target.clone() else {
            return;
        };
        let at = NSEvent::mouseLocation();
        let s = target.screen;
        // AppKit's y is up from the main screen's bottom; the window list's is down from its top.
        let local = [at.x - s.x, main_height(hit.panel.mtm()) - at.y - s.y];
        let now = CACurrentMediaTime();
        let mut toy = false;
        desk(&target.key, [s.width, s.height], |d, _, _, _| match phase {
            Phase::Down => hit.pressed = d.grab(local, now),
            Phase::Drag if hit.pressed => d.drag(local, now),
            Phase::Up if hit.pressed => {
                toy = d.moved_balls();
                d.release(now);
                hit.pressed = false;
            }
            _ => {}
        });
        if toy {
            crate::render::hesper::toy(&target.key);
        }
        if !hit.pressed {
            hide(hit);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    static PROFILE: Mutex<()> = Mutex::new(());

    fn saved() {
        save();
        flush();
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
    fn the_pointer_selects_one_of_two_vertically_stacked_displays() {
        let frame = |y| CGRect::new(CGPoint::new(-300.0, y), CGSize::new(1280.0, 800.0));
        for (y, upper) in [(-800.0, false), (-0.1, false), (0.0, true), (799.0, true)] {
            let at = CGPoint::new(105.0, y);
            assert_eq!(contains(frame(-800.0), at), !upper);
            assert_eq!(contains(frame(0.0), at), upper);
        }
        assert!(!contains(frame(0.0), CGPoint::new(980.0, 100.0)));
    }
}
