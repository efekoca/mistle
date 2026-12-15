//! The status item and its menu. Choices go through `control`, which ticks them here.

use std::cell::{Cell, OnceCell, RefCell};
use std::time::{Duration, UNIX_EPOCH};

use effects_core::ipc::{Command, Snowballs};
use effects_core::objects::SnowballScope;
use effects_core::{DENSITIES, Settings, WINDS};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject, Sel};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAlert, NSAlertSecondButtonReturn, NSAlertThirdButtonReturn,
    NSBitmapImageRep, NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu,
    NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusBarButton, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSData, NSObjectProtocol, NSSize, NSString, ns_string};

use crate::{control, hit};

const GLYPH_SIZE: NSSize = NSSize::new(18.0, 18.0);
const BREAKS: [(&str, u32); 3] = [("10 Minutes", 10), ("30 Minutes", 30), ("1 Hour", 60)];

const GLYPH_AWAKE: [&[u8]; 3] = [
    include_bytes!("../../../assets/art/brand/menubar/glyph@1x.png"),
    include_bytes!("../../../assets/art/brand/menubar/glyph@2x.png"),
    include_bytes!("../../../assets/art/brand/menubar/glyph@3x.png"),
];

const GLYPH_SLEEPING: [&[u8]; 3] = [
    include_bytes!("../../../assets/art/brand/menubar/glyph-paused@1x.png"),
    include_bytes!("../../../assets/art/brand/menubar/glyph-paused@2x.png"),
    include_bytes!("../../../assets/art/brand/menubar/glyph-paused@3x.png"),
];

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DWMenuTarget"]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    unsafe impl NSMenuDelegate for MenuTarget {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, _menu: &NSMenu) {
            // The pointer can move to another screen before the user confirms.
            let key = hit::pointer_screen(self.mtm())
                .map(|(key, _)| key)
                .filter(|key| hit::removal_counts(key).is_some());
            ITEMS.with(|items| {
                let Some(items) = items.get() else { return };
                items.remove.setEnabled(key.is_some());
                items.removal_screen.replace(key);
            });
        }
    }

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
            let paused = !control::settings().effects_paused();
            let _ = control::apply(Command::SetPaused { paused }, None);
        }

        #[unsafe(method(startBreak:))]
        fn start_break(&self, item: &NSMenuItem) {
            let minutes = BREAKS[item.tag() as usize].1;
            let _ = control::apply(Command::StartBreak { minutes }, None);
        }

        #[unsafe(method(endBreak:))]
        fn end_break(&self, _item: &NSMenuItem) {
            let _ = control::apply(Command::EndBreak, None);
        }

        #[unsafe(method(makeSnowball:))]
        fn make_snowball(&self, _item: &NSMenuItem) {
            if let Err(reason) = control::apply(Command::MakeSnowball { screen: None }, None) {
                hit::placement_failed(&reason);
            }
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
            let key = ITEMS.with(|items| items.get()?.removal_screen.take());
            if let Some(key) = key {
                confirm_removal(self.mtm(), &key);
            }
        }

        #[unsafe(method(openHome:))]
        fn open_home(&self, _item: &NSMenuItem) {
            control::open_home(false);
        }
    }
);

/// The items that show the settings.
struct Items {
    button: Option<Retained<NSStatusBarButton>>,
    awake: Retained<NSImage>,
    sleeping: Retained<NSImage>,
    paused: Cell<bool>,
    status: RefCell<String>,
    state: Retained<NSMenuItem>,
    toggle: Retained<NSMenuItem>,
    take_break: Retained<NSMenuItem>,
    break_time: Retained<NSMenuItem>,
    end_break: Retained<NSMenuItem>,
    tree: Retained<NSMenuItem>,
    remove: Retained<NSMenuItem>,
    removal_screen: RefCell<Option<String>>,
    plow: Retained<NSMenuItem>,
    hesper: Retained<NSMenuItem>,
    densities: Retained<NSMenu>,
    winds: Retained<NSMenu>,
    dock: Retained<NSMenuItem>,
}

thread_local! {
    static ITEMS: OnceCell<Items> = const { OnceCell::new() };
}

fn glyph_image(reps: &[&[u8]]) -> Retained<NSImage> {
    let image = NSImage::initWithSize(NSImage::alloc(), GLYPH_SIZE);
    for bytes in reps {
        let data = NSData::with_bytes(bytes);
        let rep =
            NSBitmapImageRep::imageRepWithData(&data).expect("bundled menu bar glyph must decode");
        rep.setSize(GLYPH_SIZE);
        image.addRepresentation(&rep);
    }
    image.setTemplate(true);
    image.setAccessibilityDescription(Some(ns_string!("Mistle")));
    image
}

/// Sleeping eyes and dimmed tint when effects are paused or inactive on every display.
fn is_sleeping(status: &str, user_paused: bool) -> bool {
    if user_paused {
        return true;
    }
    let base = status.split(" · ").next().unwrap_or(status);
    base == "Off on every screen" || base.starts_with("Paused")
}

fn update_button(items: &Items) {
    let Some(button) = items.button.as_deref() else {
        return;
    };
    let status = items.status.borrow();
    let sleeping = is_sleeping(&status, items.paused.get());
    button.setImage(Some(if sleeping {
        &items.sleeping
    } else {
        &items.awake
    }));
    button.setAppearsDisabled(sleeping);
    button.setAccessibilityLabel(Some(ns_string!("Mistle")));
    button.setAccessibilityValueDescription(Some(&NSString::from_str(&status)));
}

/// Shows the effects' state.
pub(crate) fn show_status(status: &str) {
    ITEMS.with(|items| {
        if let Some(items) = items.get() {
            items.state.setTitle(&NSString::from_str(status));
            items.status.borrow_mut().replace_range(.., status);
            update_button(items);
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
        items.paused.set(settings.effects_paused());
        let on_break = settings.effects_break.is_some();
        items.take_break.setHidden(on_break);
        items.break_time.setHidden(!on_break);
        if let Some(current) = settings.effects_break {
            let end = UNIX_EPOCH + Duration::from_millis(current.until_ms);
            let minute = crate::render::local_minutes(end).floor() as u64 % 1440;
            let time = format!("{:02}:{:02}", minute / 60, minute % 60);
            let label = if settings.paused {
                format!("Break ends at {time} · Effects stay paused")
            } else {
                format!("Effects resume at {time}")
            };
            items.break_time.setTitle(&NSString::from_str(&label));
        }
        // Only offer both actions when ending the break would leave a manual pause.
        let break_only = on_break && !settings.paused;
        items.end_break.setHidden(!on_break);
        items.end_break.setKeyEquivalent(if break_only {
            ns_string!("p")
        } else {
            ns_string!("")
        });
        items.toggle.setHidden(break_only);
        items.toggle.setTitle(if settings.paused {
            ns_string!("Resume Effects")
        } else {
            ns_string!("Pause Effects")
        });
        update_button(items);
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
    let response = alert.runModal();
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
        alert.runModal();
    }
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
    let button = status.button(mtm);
    let awake = glyph_image(&GLYPH_AWAKE);
    let sleeping = glyph_image(&GLYPH_SLEEPING);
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
    let (take_break, _) = presets(
        ns_string!("Take a Break"),
        &mut BREAKS.iter().map(|p| p.0),
        sel!(startBreak:),
    );
    let break_time = item(mtm, ns_string!(""), None, ns_string!(""), None);
    break_time.setEnabled(false);
    let end_break = item(
        mtm,
        ns_string!("End Break"),
        Some(sel!(endBreak:)),
        ns_string!(""),
        Some(&target),
    );

    let status_line = control::status_line();
    let state = item(
        mtm,
        &NSString::from_str(&status_line),
        None,
        ns_string!(""),
        None,
    );
    state.setEnabled(false);
    let toggle = item(
        mtm,
        ns_string!("Pause Effects"),
        Some(sel!(togglePause:)),
        ns_string!("p"),
        Some(&target),
    );
    let menu = NSMenu::new(mtm);
    // Otherwise the menu re-enables the status line.
    menu.setAutoenablesItems(false);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    menu.addItem(&state);
    menu.addItem(&break_time);
    menu.addItem(&toggle);
    menu.addItem(&take_break);
    menu.addItem(&end_break);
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
         snow fall from minimized windows."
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
        "Resize and decorate in Settings. Resume Effects to see the tree."
    )));
    menu.addItem(&tree);
    menu.addItem(&item(
        mtm,
        ns_string!("Make a Snowball"),
        Some(sel!(makeSnowball:)),
        ns_string!(""),
        Some(&target),
    ));
    let remove = item(
        mtm,
        ns_string!("Remove Snowballs…"),
        Some(sel!(removeObjects:)),
        ns_string!(""),
        Some(&target),
    );
    remove.setEnabled(false);
    menu.addItem(&remove);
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
            button,
            awake,
            sleeping,
            paused: Cell::new(false),
            status: RefCell::new(status_line),
            state,
            toggle,
            take_break,
            break_time,
            end_break,
            tree,
            remove,
            removal_screen: RefCell::default(),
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

    #[test]
    fn eolin_glyphs_load_as_multi_scale_templates_with_accessibility() {
        let awake = glyph_image(&GLYPH_AWAKE);
        let sleeping = glyph_image(&GLYPH_SLEEPING);
        for image in [&awake, &sleeping] {
            assert!(image.isTemplate());
            assert_eq!(image.size(), GLYPH_SIZE);
            assert_eq!(
                image.accessibilityDescription().as_deref(),
                Some(ns_string!("Mistle"))
            );
            let reps = image.representations();
            assert_eq!(reps.count(), 3);
            let pixels: Vec<(isize, isize)> = reps
                .iter()
                .map(|rep| {
                    assert_eq!(rep.size(), GLYPH_SIZE);
                    (rep.pixelsWide(), rep.pixelsHigh())
                })
                .collect();
            assert_eq!(pixels, [(18, 18), (36, 36), (54, 54)]);
        }
        assert_ne!(GLYPH_AWAKE[0], GLYPH_SLEEPING[0]);
    }

    #[test]
    fn sleeping_glyph_tracks_paused_and_inactive_states() {
        assert!(!is_sleeping("Starting", false));
        assert!(!is_sleeping("Snowing", false));
        assert!(!is_sleeping("Snowing (power saver)", false));
        assert!(!is_sleeping("Snowing · Settings not saved", false));

        assert!(is_sleeping("Starting", true));
        assert!(is_sleeping("Snowing", true));
        assert!(is_sleeping("Paused", false));
        assert!(is_sleeping("Paused · Settings not saved", false));
        assert!(is_sleeping("Paused for game", false));
        assert!(is_sleeping("Paused for full screen", false));
        assert!(is_sleeping("Paused for thermal limit", false));
        assert!(is_sleeping("Paused for Mission Control", false));
        assert!(is_sleeping("Off on every screen", false));
    }
}
