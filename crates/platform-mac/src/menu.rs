//! The menu bar item and its nonactivating control panel.

mod view;
mod window;

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use dispatch2::DispatchQueue;
use effects_core::Settings;
use effects_core::ipc::Snowballs;
use effects_core::objects::SnowballScope;
use effects_core::panel::{Action, Context, Event, Panel, Status};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAlert, NSAlertSecondButtonReturn, NSAlertThirdButtonReturn, NSEvent,
    NSEventMask, NSImage, NSPanel, NSScreen, NSStatusBar, NSStatusBarButton, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGWindowLevelForKey, CGWindowLevelKey};
use objc2_foundation::{NSObjectProtocol, NSPointInRect, NSString, ns_string};

use crate::{control, hide, hit, overlay, pause, render};
use window::OpenPanel;

pub(crate) fn panel_level() -> isize {
    CGWindowLevelForKey(CGWindowLevelKey::OverlayWindowLevelKey) as isize + 1
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistleStatusTarget"]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(togglePanel:))]
        fn toggle(&self, button: &NSStatusBarButton) {
            let screen = hit::under_pointer(self.mtm()).map(|s| crate::screen_key(&s));
            close();
            if let Some((at, on)) = CLOSED.take()
                && at.elapsed() < SAME_CLICK
                && on == screen
            {
                return;
            }
            let Some(panel) = OpenPanel::new(button, screen) else { return };
            OPEN.with_borrow_mut(|open| *open = Some(panel.clone()));
            panel.show();
        }
    }
);

struct Items {
    button: Retained<NSStatusBarButton>,
    awake: Retained<NSImage>,
    sleeping: Retained<NSImage>,
    paused: Cell<bool>,
    status: Cell<Status>,
}

thread_local! {
    static ITEMS: OnceCell<Items> = const { OnceCell::new() };
    static OPEN: RefCell<Option<Rc<OpenPanel>>> = const { RefCell::new(None) };
    static CLOSED: RefCell<Option<(Instant, Option<String>)>> = const { RefCell::new(None) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// On macOS 27 a click on the icon reaches the menu bar's own process first, so it closes the panel
/// as a click elsewhere would. When it then arrives here, it must not open the panel again.
const SAME_CLICK: Duration = Duration::from_millis(300);

/// What still works while everything else is hidden, and how to bring that back.
pub(crate) struct Bar {
    window: Retained<NSPanel>,
    view: Retained<view::Bar>,
    screen: RefCell<Option<String>>,
}

impl Bar {
    pub(crate) fn new(mtm: MainThreadMarker, activate: fn(Action)) -> Self {
        let view = view::Bar::new(mtm, model(None).stage(), activate);
        let level = CGWindowLevelKey::OverlayWindowLevelKey;
        let window = overlay::bare(mtm, view.frame(), level, 1);
        window.setTitle(ns_string!("Mistle"));
        window.setHasShadow(true);
        window.setAlphaValue(0.0);
        window.setContentView(Some(&view));
        Self {
            window,
            view,
            screen: RefCell::default(),
        }
    }

    /// Low on the screen the pointer is on.
    pub(crate) fn show(&self) {
        let mtm = self.window.mtm();
        let under = hit::under_pointer(mtm).or_else(|| NSScreen::mainScreen(mtm));
        let Some(screen) = under else { return };
        self.screen.replace(Some(crate::screen_key(&screen)));
        self.update();
        let (frame, size) = (screen.frame(), self.window.frame().size);
        self.window.setFrameOrigin(CGPoint::new(
            (frame.mid().x - size.width / 2.).round(),
            (frame.min().y + 0.1 * frame.size.height).round(),
        ));
        self.window.orderFrontRegardless();
        self.window.setIgnoresMouseEvents(false);
        pause::set_alpha(&self.window, 1.0, 0.4, None);
    }

    pub(crate) fn fade(&self) {
        self.window.setIgnoresMouseEvents(true);
        pause::set_alpha(&self.window, 0.0, 0.6, None);
    }

    pub(crate) fn close(&self) {
        self.window.orderOut(None);
    }

    pub(crate) fn update(&self) {
        self.view
            .update(model(self.screen.borrow().as_deref()).stage());
    }

    pub(crate) fn has_pointer(&self) -> bool {
        NSPointInRect(NSEvent::mouseLocation(), self.window.frame())
    }
}

fn update_button(items: &Items) {
    let status = items.status.get();
    let sleeping = status.state.sleeping(items.paused.get());
    items.button.setImage(Some(if sleeping {
        &items.sleeping
    } else {
        &items.awake
    }));
    items.button.setAppearsDisabled(sleeping);
    items
        .button
        .setAccessibilityLabel(Some(ns_string!("Mistle")));
    items
        .button
        .setAccessibilityValueDescription(Some(&NSString::from_str(&status.line())));
}

pub(crate) fn show_status(status: Status) {
    ITEMS.with(|items| {
        if let Some(items) = items.get()
            && items.status.replace(status) != status
        {
            update_button(items);
            refresh_panel();
        }
    });
}

pub(crate) fn refresh(settings: &Settings) {
    ITEMS.with(|items| {
        if let Some(items) = items.get() {
            let paused = settings.effects_paused();
            if items.paused.replace(paused) != paused {
                update_button(items);
            }
            refresh_panel();
        }
    });
}

fn model(screen: Option<&str>) -> Panel {
    let settings = control::settings();
    let undo = hit::undo_counts();
    let context = Context {
        status: control::status(),
        event: render::event(),
        event_available: pause::event_available_on(screen),
        can_remove: screen.and_then(hit::removal_counts).is_some(),
        has_home: control::has_home(),
        can_hide_else: pause::on_desktop(screen),
        else_hidden: hide::active(),
        can_undo_remove: !undo.is_empty()
            && hit::enabled_screens(
                MainThreadMarker::new().expect("main thread"),
                &settings.screens_off,
            )
            .iter()
            .any(|(key, _)| undo.contains_key(key)),
    };
    Panel::new(&settings, context, |ms| {
        let end = UNIX_EPOCH + Duration::from_millis(ms);
        render::local_minutes(end).floor() as u64
    })
    .with_update(crate::updates::available())
}

pub(crate) fn refresh_panel() {
    if !OPEN.with_borrow(Option::is_some) && !hide::active() || PENDING.replace(true) {
        return;
    }
    // Save callbacks can still hold the settings borrow. Read once after the whole change.
    DispatchQueue::main().exec_async(|| {
        PENDING.set(false);
        if let Some(panel) = OPEN.with_borrow(Clone::clone) {
            panel.update();
        }
        hide::refresh();
    });
}

fn close() -> Option<Rc<OpenPanel>> {
    let panel = OPEN.with_borrow_mut(Option::take)?;
    CLOSED.set(Some((Instant::now(), panel.screen.clone())));
    panel.hide();
    hide::focus();
    Some(panel)
}

fn perform(action: Action) {
    let mtm = MainThreadMarker::new().expect("main thread");
    let panel = if action.stays_open() {
        OPEN.with_borrow(Clone::clone)
    } else {
        close()
    };
    let Some(panel) = panel else { return };
    match action {
        Action::Settings => {
            control::open_home(false);
        }
        Action::HideElse => hide::start(mtm),
        Action::ShowElse => hide::end(),
        Action::Quit => control::quit(mtm),
        Action::Remove => {
            if let Some(key) = &panel.screen {
                confirm_removal(mtm, key);
            }
        }
        _ => run(mtm, action),
    }
}

/// Sends the command of an action, or says why it can't be done.
pub(crate) fn run(mtm: MainThreadMarker, action: Action) {
    let Some(command) = action.command(&control::settings()) else {
        return;
    };
    let Err(reason) = control::apply(command, None) else {
        return;
    };
    match action {
        Action::Make => hit::placement_failed(&reason),
        Action::UndoRemove => {
            let alert = NSAlert::new(mtm);
            alert.setMessageText(ns_string!("No Snowballs Were Restored"));
            alert.setInformativeText(&NSString::from_str(&reason));
            crate::run_alert(&alert);
        }
        Action::Plow => event_failed(Event::Plow, &reason),
        Action::Invite => event_failed(Event::Hesper, &reason),
        _ => {}
    }
}

pub(crate) fn install(mtm: MainThreadMarker) -> (Retained<NSStatusItem>, Retained<AnyObject>) {
    let target: Retained<MenuTarget> = unsafe { msg_send![MenuTarget::alloc(mtm), init] };
    let status = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status.button(mtm) {
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(togglePanel:)));
        }
        button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
        let [awake, sleeping] = view::art::glyphs();
        let items = Items {
            button,
            awake,
            sleeping,
            paused: Cell::new(control::settings().effects_paused()),
            status: Cell::new(control::status()),
        };
        update_button(&items);
        ITEMS.with(|cell| {
            let _ = cell.set(items);
        });
    }
    (status, target.into_super().into())
}

pub(crate) fn event_failed(request: crate::render::Event, reason: &str) {
    let alert = NSAlert::new(MainThreadMarker::new().expect("main queue"));
    alert.setMessageText(if request == crate::render::Event::Hesper {
        ns_string!("Can’t Invite Hesper")
    } else {
        ns_string!("Can’t Run the Snowplow")
    });
    alert.setInformativeText(&NSString::from_str(reason));
    crate::run_alert(&alert);
}

fn removal_description(Snowballs { loose, snowmen }: Snowballs) -> String {
    let balls = if loose == 1 {
        "1 snowball".into()
    } else {
        format!("{loose} snowballs")
    };
    let stacks = if snowmen == 1 {
        "1 snowman".into()
    } else {
        format!("{snowmen} snowmen")
    };
    match (loose, snowmen) {
        (_, 0) => balls,
        (0, _) => stacks,
        _ => format!("{balls} and {stacks}"),
    }
}

fn confirm_removal(mtm: MainThreadMarker, key: &str) {
    let Some((here, total)) = hit::removal_counts(key) else {
        return;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&format!(
        "Remove {} from this screen?",
        removal_description(here)
    )));
    alert
        .addButtonWithTitle(ns_string!("Cancel"))
        .setKeyEquivalent(ns_string!("\x1b"));
    alert
        .addButtonWithTitle(ns_string!("Remove from This Screen"))
        .setHasDestructiveAction(true);
    if total != here {
        alert.setInformativeText(&NSString::from_str(&format!(
            "All Screens removes {} in total, including any on disconnected screens. Trees stay in place.",
            removal_description(total)
        )));
        alert
            .addButtonWithTitle(ns_string!("Remove from All Screens"))
            .setHasDestructiveAction(true);
    } else {
        alert.setInformativeText(ns_string!("Your tree stays in place."));
    }
    let response = crate::run_alert(&alert);
    let (scope, expected) = if response == NSAlertSecondButtonReturn {
        (SnowballScope::Screen(key), here)
    } else if response == NSAlertThirdButtonReturn && total != here {
        (SnowballScope::All, total)
    } else {
        return;
    };
    if let Err(reason) = hit::clear(scope, Some(expected)) {
        let alert = NSAlert::new(mtm);
        alert.setMessageText(ns_string!("No Snowballs Were Removed"));
        alert.setInformativeText(&NSString::from_str(&reason));
        crate::run_alert(&alert);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirmation_counts_loose_balls_and_whole_snowmen() {
        let describe = |loose, snowmen| removal_description(Snowballs { loose, snowmen });
        assert_eq!(describe(3, 1), "3 snowballs and 1 snowman");
        assert_eq!(describe(1, 0), "1 snowball");
        assert_eq!(describe(0, 2), "2 snowmen");
    }
}
