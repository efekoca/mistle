//! The status item and its menu. Choices go through `control`, which ticks them here.

use std::cell::OnceCell;

use effects_core::ipc::Command;
use effects_core::{DENSITIES, Settings, WINDS};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSString, ns_string};

use crate::control;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DWMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(chooseDensity:))]
        fn choose_density(&self, item: &NSMenuItem) {
            let name = DENSITIES[item.tag() as usize].0.into();
            let _ = control::apply(Command::SetDensity { name }, None);
        }

        #[unsafe(method(chooseWind:))]
        fn choose_wind(&self, item: &NSMenuItem) {
            let name = WINDS[item.tag() as usize].0.into();
            let _ = control::apply(Command::SetWind { name }, None);
        }

        #[unsafe(method(toggleDockSupport:))]
        fn toggle_dock_support(&self, _item: &NSMenuItem) {
            let on = !control::settings().dock_support;
            let _ = control::apply(Command::SetDockSupport { on }, None);
        }

        #[unsafe(method(togglePause:))]
        fn toggle_pause(&self, _item: &NSMenuItem) {
            let paused = !control::settings().paused;
            let _ = control::apply(Command::SetPaused { paused }, None);
        }

        #[unsafe(method(makeSnowball:))]
        fn make_snowball(&self, _item: &NSMenuItem) {
            crate::hit::add_snowball(self.mtm());
        }

        #[unsafe(method(runSnowplow:))]
        fn run_snowplow(&self, _item: &NSMenuItem) {
            if let Err(reason) = control::apply(Command::RunSnowplow, None) {
                event_failed(crate::render::Event::Plow, &reason);
            }
        }

        #[unsafe(method(inviteHesper:))]
        fn invite_hesper(&self, _item: &NSMenuItem) {
            if let Err(reason) = control::apply(Command::InviteHesper, None) {
                event_failed(crate::render::Event::Hesper, &reason);
            }
        }

        #[unsafe(method(endHesperVisit:))]
        fn end_hesper_visit(&self, _item: &NSMenuItem) {
            let _ = control::apply(Command::EndHesperVisit, None);
        }

        #[unsafe(method(toggleTree:))]
        fn toggle_tree(&self, _item: &NSMenuItem) {
            let mut tree = control::settings().tree();
            tree.enabled = !tree.enabled;
            let _ = control::apply(Command::SetTree { tree }, None);
        }

        #[unsafe(method(removeObjects:))]
        fn remove_objects(&self, _item: &NSMenuItem) {
            crate::hit::clear();
        }

        #[unsafe(method(openHome:))]
        fn open_home(&self, _item: &NSMenuItem) {
            control::open_home(false);
        }
    }
);

/// The items that show the settings.
struct Items {
    state: Retained<NSMenuItem>,
    toggle: Retained<NSMenuItem>,
    tree: Retained<NSMenuItem>,
    plow: Retained<NSMenuItem>,
    hesper: Retained<NSMenuItem>,
    densities: Retained<NSMenu>,
    winds: Retained<NSMenu>,
    dock: Retained<NSMenuItem>,
}

thread_local! {
    static ITEMS: OnceCell<Items> = const { OnceCell::new() };
}

/// Shows the snow's state.
pub(crate) fn show_status(status: &str) {
    ITEMS.with(|items| {
        if let Some(items) = items.get() {
            items.state.setTitle(&NSString::from_str(status));
        }
    })
}

/// Ticks the chosen presets and Dock support, and offers to pause or resume.
pub(crate) fn refresh(settings: &Settings) {
    ITEMS.with(|items| {
        let Some(items) = items.get() else { return };
        check(&items.densities, settings.density() as isize);
        check(&items.winds, settings.wind() as isize);
        items.dock.setState(state(settings.dock_support));
        items.tree.setState(state(settings.tree().enabled));
        items.toggle.setTitle(if settings.paused {
            ns_string!("Resume Snow")
        } else {
            ns_string!("Pause Snow")
        });
    })
}

pub(crate) fn event_failed(request: crate::render::Event, reason: &str) {
    let alert = NSAlert::new(MainThreadMarker::new().expect("main queue"));
    alert.setMessageText(if request == crate::render::Event::Hesper {
        ns_string!("Can’t Invite Hesper")
    } else {
        ns_string!("Can’t Run the Snowplow")
    });
    alert.setInformativeText(&NSString::from_str(reason));
    alert.runModal();
}

pub(crate) fn refresh_events() {
    use crate::render::Event;
    ITEMS.with(|items| {
        let Some(items) = items.get() else { return };
        let event = crate::render::event();
        items.plow.setTitle(if event == Event::Plow {
            ns_string!("Snowplow Running…")
        } else {
            ns_string!("Run Snowplow")
        });
        let visiting = event == Event::Hesper;
        let (title, action, hint) = if visiting {
            (
                ns_string!("End Visit"),
                sel!(endHesperVisit:),
                ns_string!("End Hesper’s visit and leave the snow in place."),
            )
        } else {
            (
                ns_string!("Invite Hesper"),
                sel!(inviteHesper:),
                ns_string!(
                    "Watch Hesper walk across the snow and raise a lantern on one active display."
                ),
            )
        };
        items.hesper.setTitle(title);
        unsafe { items.hesper.setAction(Some(action)) };
        items.hesper.setToolTip(Some(hint));
        let enabled = event == Event::Idle && crate::pause::event_available();
        items.plow.setEnabled(enabled);
        items.hesper.setEnabled(enabled || visiting);
    });
}

fn state(on: bool) -> isize {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

/// Ticks the item whose tag is `tag`.
fn check(menu: &NSMenu, tag: isize) {
    for item in menu.itemArray().iter() {
        item.setState(state(item.tag() == tag));
    }
}

fn item(
    mtm: MainThreadMarker,
    title: &NSString,
    action: Option<Sel>,
    key: &NSString,
    target: Option<&AnyObject>,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), title, action, key)
    };
    unsafe { item.setTarget(target) };
    item
}

/// The status item, and the menu target that must live as long as it.
pub(crate) fn install(mtm: MainThreadMarker) -> (Retained<NSStatusItem>, Retained<AnyObject>) {
    let target: Retained<MenuTarget> = unsafe { msg_send![MenuTarget::alloc(mtm), init] };
    let status = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status.button(mtm) {
        button.setTitle(ns_string!("❄"));
    }
    let presets = |title: &NSString, names: &mut dyn Iterator<Item = &str>, action| {
        let menu = NSMenu::new(mtm);
        for (i, name) in names.enumerate() {
            let preset = item(
                mtm,
                &NSString::from_str(name),
                Some(action),
                ns_string!(""),
                Some(&target),
            );
            preset.setTag(i as isize);
            menu.addItem(&preset);
        }
        let parent = item(mtm, title, None, ns_string!(""), None);
        parent.setSubmenu(Some(&menu));
        (parent, menu)
    };
    let (density, densities) = presets(
        ns_string!("Density"),
        &mut DENSITIES.iter().map(|p| p.0),
        sel!(chooseDensity:),
    );
    let (wind, winds) = presets(
        ns_string!("Wind"),
        &mut WINDS.iter().map(|p| p.0),
        sel!(chooseWind:),
    );

    let state = item(mtm, ns_string!("Starting"), None, ns_string!(""), None);
    state.setEnabled(false);
    let toggle = item(
        mtm,
        ns_string!("Pause Snow"),
        Some(sel!(togglePause:)),
        ns_string!("p"),
        Some(&target),
    );
    let menu = NSMenu::new(mtm);
    // Otherwise the menu re-enables the status line.
    menu.setAutoenablesItems(false);
    menu.addItem(&state);
    menu.addItem(&toggle);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&density);
    menu.addItem(&wind);
    let dock = item(
        mtm,
        ns_string!("Dock Support"),
        Some(sel!(toggleDockSupport:)),
        ns_string!(""),
        Some(&target),
    );
    dock.setToolTip(Some(ns_string!(
        "Uses Accessibility to find the Dock exactly, on any side and when it hides, and to let \
         snow fall from minimised windows."
    )));
    menu.addItem(&dock);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let tree = item(
        mtm,
        ns_string!("Christmas Tree"),
        Some(sel!(toggleTree:)),
        ns_string!(""),
        Some(&target),
    );
    tree.setToolTip(Some(ns_string!(
        "Resize and decorate in Settings. Resume Snow to see the tree."
    )));
    menu.addItem(&tree);
    for (title, action) in [
        (ns_string!("Make a Snowball"), sel!(makeSnowball:)),
        (ns_string!("Remove Snowballs"), sel!(removeObjects:)),
    ] {
        menu.addItem(&item(
            mtm,
            title,
            Some(action),
            ns_string!(""),
            Some(&target),
        ));
    }
    let plow = item(
        mtm,
        ns_string!("Run Snowplow"),
        Some(sel!(runSnowplow:)),
        ns_string!(""),
        Some(&target),
    );
    plow.setToolTip(Some(ns_string!(
        "Push settled snow to the right on each active display."
    )));
    menu.addItem(&plow);
    let hesper = item(
        mtm,
        ns_string!("Invite Hesper"),
        Some(sel!(inviteHesper:)),
        ns_string!(""),
        Some(&target),
    );
    menu.addItem(&hesper);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let settings = item(
        mtm,
        ns_string!("Settings…"),
        Some(sel!(openHome:)),
        ns_string!(","),
        Some(&target),
    );
    settings.setEnabled(control::has_home());
    menu.addItem(&settings);
    menu.addItem(&item(
        mtm,
        ns_string!("Quit"),
        Some(sel!(terminate:)),
        ns_string!("q"),
        None,
    ));
    status.setMenu(Some(&menu));
    ITEMS.with(|items| {
        let _ = items.set(Items {
            state,
            toggle,
            tree,
            plow,
            hesper,
            densities,
            winds,
            dock,
        });
    });
    refresh(&control::settings());
    refresh_events();
    (status, target.into_super().into())
}
