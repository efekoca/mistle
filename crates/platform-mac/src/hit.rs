//! Desktop objects take the pointer through one shared panel just above the desktop icons. It sits
//! below every app window, so the window server itself gives a window's clicks to the window even
//! when the snapshot is stale. It covers the ball under the pointer, and is out of the way
//! otherwise; the render thread says when that changes.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Mutex;

use effects_core::Rect;
use effects_core::objects::{Desk, Desks};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSColor, NSEvent, NSPanel, NSScreen, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGWindowLevelKey;
use objc2_quartz_core::CACurrentMediaTime;

use crate::overlay;

static DESKS: Mutex<Option<Desks>> = Mutex::new(None);

/// Loads the objects kept in `objects.json` beside the settings at `path`; without a path there
/// are none and nothing is saved.
pub(crate) fn load(path: Option<PathBuf>) {
    *DESKS.lock().unwrap() = Some(Desks::load(path));
}

/// Runs `f` on the desk of screen `key`, which is `size` points.
pub(crate) fn desk<T>(key: &str, size: [f64; 2], f: impl FnOnce(&mut Desk) -> T) -> T {
    DESKS
        .lock()
        .unwrap()
        .get_or_insert_with(Desks::default)
        .desk(key, size, f)
}

/// Writes every screen's objects.
pub(crate) fn save() {
    let pending = {
        let guard = DESKS.lock().unwrap();
        guard.as_ref().and_then(Desks::to_save)
    };
    let Some((path, objects)) = pending else {
        return;
    };
    if let Err(e) = objects.save(&path) {
        eprintln!("saving objects to {}: {e}", path.display());
    }
}

/// A new snowball on the floor of the screen under the pointer.
pub(crate) fn add_snowball(mtm: MainThreadMarker) {
    let at = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let Some(screen) = screens.iter().find(|s| {
        let f = s.frame();
        at.x >= f.origin.x && at.x < f.origin.x + f.size.width
    }) else {
        return;
    };
    let f = screen.frame();
    let size = [f.size.width, f.size.height];
    if desk(&crate::screen_key(&screen), size, |d| {
        d.add(at.x - f.origin.x)
    }) {
        save();
    }
}

/// Takes every object off every screen.
pub(crate) fn clear() {
    if let Some(desks) = DESKS.lock().unwrap().as_mut() {
        desks.clear();
    }
    save();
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

/// The screen of the ball under the pointer: its key, and where it is in window list coordinates.
#[derive(Clone)]
struct Target {
    key: String,
    screen: Rect,
}

struct Hit {
    panel: Retained<NSPanel>,
    target: Option<Target>,
    /// Set from a press on a ball until the button comes up.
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

/// The render thread saw the pointer come onto a ball of screen `key`, at `screen`, or leave
/// them, with `ball` its square on that screen. Ignored while a ball is held.
pub(crate) fn hover(key: String, screen: Rect, ball: Option<Rect>) {
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        let Some(hit) = h.as_mut() else { return };
        if hit.pressed {
            return;
        }
        match ball {
            Some(ball) => {
                let main_height = main_height(hit.panel.mtm());
                let frame = CGRect::new(
                    CGPoint::new(
                        screen.x + ball.x,
                        main_height - (screen.y + ball.y + ball.height),
                    ),
                    CGSize::new(ball.width, ball.height),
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
            desk(key, [target.screen.width, target.screen.height], |d| {
                d.release(CACurrentMediaTime())
            });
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

/// Hands the pointer to the desk of the ball the panel is over.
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
        desk(&target.key, [s.width, s.height], |d| match phase {
            Phase::Down => hit.pressed = d.grab(local, now),
            Phase::Drag if hit.pressed => d.drag(local, now),
            Phase::Up if hit.pressed => {
                d.release(now);
                hit.pressed = false;
            }
            _ => {}
        });
        if !hit.pressed {
            hide(hit);
        }
    });
}
