#[path = "view/mod.rs"]
mod view;

use std::cell::Cell;
use std::path::Path;

use effects_core::ipc::Command;
use effects_core::panel::{Action, Context, Event, Panel, State};
use effects_core::{Language, Settings, tr};
use objc2::rc::{Retained, autoreleasepool};
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityButtonRole, NSAccessibilityCheckBoxRole,
    NSAccessibilityRadioButtonRole, NSAccessibilityRadioGroupRole, NSAccessibilityStaticTextRole,
    NSAccessibilitySwitchSubrole, NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace,
    NSEvent, NSEventModifierFlags as Flags, NSEventType, NSGraphicsContext, NSScrollerStyle,
    NSView,
};
use objc2_foundation::{NSDictionary, NSPoint, NSSize, NSString, ns_string};

use view::{Bar, Move, PanelView, WIDTH};

thread_local! {
    static CHOSEN: Cell<Option<Action>> = const { Cell::new(None) };
}

fn model(state: State, event: Event, density: usize, wind: usize) -> Panel {
    let mut settings = Settings::default();
    settings.set_density(density);
    settings.set_wind(wind);
    settings.paused = state == State::Paused;
    if state == State::Break {
        settings
            .apply(&Command::StartBreak { minutes: 30 })
            .unwrap();
    }
    settings.dock_support = event == Event::Plow;
    let mut tree = settings.tree();
    tree.enabled = event != Event::Plow;
    settings.tree = Some(tree);
    panel(&settings, state, event)
}

fn panel(settings: &Settings, state: State, event: Event) -> Panel {
    let context = Context {
        status: state.status(false, false).over(settings),
        event,
        event_available: state == State::Snowing,
        can_remove: true,
        has_home: true,
        can_undo_remove: false,
        can_hide_else: true,
        else_hidden: false,
    };
    Panel::new(settings, context, |_| 14 * 60 + 30)
}

fn picture(view: &NSView, name: &str, dark: bool, scale: isize) -> Retained<NSBitmapImageRep> {
    let look = unsafe {
        if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        }
    };
    view.setAppearance(Some(&NSAppearance::appearanceNamed(look).unwrap()));
    let bounds = view.bounds();
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), bounds.size.width as isize * scale,
            bounds.size.height as isize * scale, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0
        ).unwrap()
    };
    bitmap.setSize(bounds.size);
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap).unwrap();
    view.displayRectIgnoringOpacity_inContext(bounds, &context);
    let data = unsafe {
        bitmap
            .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
            .unwrap()
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stills");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("panel_{name}@{scale}x.png")),
        data.to_vec(),
    )
    .unwrap();
    assert!(bitmap.colorAtX_y(0, 0).unwrap().alphaComponent() < 0.01);
    bitmap
}

fn save(view: &PanelView, name: &str, dark: bool, scale: isize) {
    let bitmap = picture(view, name, dark, scale);
    let pixel = |x, y| bitmap.colorAtX_y(x * scale, y * scale).unwrap();
    let check = |x, y, rgb: [u8; 3]| {
        let c = pixel(x, y);
        assert!(c.alphaComponent() > 0.99);
        let actual = [c.redComponent(), c.greenComponent(), c.blueComponent()]
            .map(|v| (v * 255.).round() as u8);
        assert!(
            actual.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 2),
            "{name} at {x},{y}: {actual:?}"
        );
    };
    let accent = if dark {
        [143, 168, 252]
    } else {
        [67, 100, 205]
    };
    check(5, 100, if dark { [18, 33, 53] } else { [241, 244, 249] });
    check(126, if name.ends_with("break") { 96 } else { 74 }, accent);
    if name.ends_with("plow") {
        check(8, 576, accent);
    }
    let separator = if name.ends_with("break") { 372 } else { 428 };
    assert!(pixel(100, separator).alphaComponent() > 0.99);
}

/// Both optional rows above Settings.
fn with_rows(mut model: Panel) -> Panel {
    model.undo_remove = Some(effects_core::panel::Button {
        action: Action::UndoRemove,
        label: tr("Undo Remove Snowballs"),
        checked: false,
        availability: effects_core::panel::Availability::Enabled,
    });
    model.with_update(true)
}

fn stills(mtm: MainThreadMarker, language: Language) {
    language.speak();
    let save = |view: &PanelView, name: &str, dark, scale| {
        let english = language == Language::English;
        let name = if english {
            name.into()
        } else {
            format!("{}_{name}", language.code())
        };
        save(view, &name, dark, scale);
    };
    let cases = [
        ("snowing", false, State::Snowing, Event::Idle, 2, 1),
        ("paused", false, State::Paused, Event::Idle, 1, 0),
        ("plow", false, State::Snowing, Event::Plow, 4, 3),
        ("visit", true, State::Snowing, Event::Hesper, 2, 1),
        ("break", true, State::Break, Event::Idle, 3, 2),
        ("fullscreen", true, State::FullScreen, Event::Idle, 0, 0),
    ];
    for (name, dark, state, event, density, wind) in cases {
        let view = PanelView::new(mtm, model(state, event, density, wind), |a| {
            CHOSEN.set(Some(a))
        });
        assert!(view.window().is_none());
        let height = if state == State::Break { 672. } else { 728. };
        assert_eq!(view.bounds().size, NSSize::new(WIDTH, height));
        if event == Event::Plow {
            view.focus(Action::Make);
        }
        for scale in [1, 2] {
            save(&view, name, dark, scale);
        }
        if name == "visit" {
            assert!(view.update(with_rows(model(state, event, density, wind))));
            save(&view, "rows", dark, 2);
        }
    }
    for (name, dark, command) in [
        ("automatic", true, Command::SetAutomaticWeather { on: true }),
        ("clear", false, Command::SetSnowfall { on: false }),
    ] {
        let mut settings = Settings::default();
        settings.apply(&command).unwrap();
        let panel = panel(&settings, State::Snowing, Event::Idle);
        save(&PanelView::new(mtm, panel, |_| {}), name, dark, 2);
    }
    for dark in [false, true] {
        let mut hidden = model(State::Snowing, Event::Idle, 2, 1);
        hidden.hide_else.action = Action::ShowElse;
        hidden.hide_else.label = tr("Show Everything");
        let name = if dark { "alone_dark" } else { "alone" };
        save(&PanelView::new(mtm, hidden, |_| {}), name, dark, 2);
    }
}

fn bar(mtm: MainThreadMarker) {
    let tiles = |event| model(State::Snowing, event, 2, 1).stage();
    let bar = Bar::new(mtm, tiles(Event::Idle), |action| CHOSEN.set(Some(action)));
    let press = |i| bar.subviews().objectAtIndex(i).accessibilityPerformPress();
    for (event, chosen) in [
        (
            Event::Idle,
            [Action::Make, Action::Plow, Action::Invite].map(Some),
        ),
        (Event::Plow, [Some(Action::Make), None, None]),
        (
            Event::Hesper,
            [Some(Action::Make), None, Some(Action::EndVisit)],
        ),
    ] {
        bar.update(tiles(event));
        let name = format!("bar_{event:?}").to_lowercase();
        let picture = picture(&bar, &name, false, 2);
        let [wide, high] = [picture.pixelsWide(), picture.pixelsHigh()];
        let middle = picture.colorAtX_y(wide / 2, high / 2).unwrap();
        assert!(middle.alphaComponent() > 0.9);
        for (i, chosen) in chosen.into_iter().enumerate() {
            assert_eq!(press(i), chosen.is_some(), "{event:?} {i}");
            assert_eq!(CHOSEN.take(), chosen);
        }
    }
}

fn glyphs() {
    let [awake, sleeping] = view::art::glyphs();
    let size = NSSize::new(18., 18.);
    for image in [&awake, &sleeping] {
        assert!(image.isTemplate());
        assert_eq!(image.size(), size);
        assert_eq!(
            image.accessibilityDescription().as_deref(),
            Some(ns_string!("Mistle"))
        );
        let reps = image.representations();
        assert_eq!(reps.count(), 3);
        let pixels: Vec<(isize, isize)> = reps
            .iter()
            .map(|rep| {
                assert_eq!(rep.size(), size);
                (rep.pixelsWide(), rep.pixelsHigh())
            })
            .collect();
        assert_eq!(pixels, [(18, 18), (36, 36), (54, 54)]);
    }
    assert_ne!(awake.TIFFRepresentation(), sleeping.TIFFRepresentation());
}

fn navigation(mtm: MainThreadMarker) {
    let view = PanelView::new(mtm, model(State::Snowing, Event::Idle, 2, 1), |a| {
        CHOSEN.set(Some(a))
    });
    assert_eq!(view.primary(), Action::Pause);
    for (movement, expected) in [
        (Move::Tab(false), Action::Pause),
        (Move::Tab(true), Action::Quit),
        (Move::Tab(true), Action::Settings),
        (Move::Tab(true), Action::HideElse),
        (Move::Tab(true), Action::Make),
        (Move::Right, Action::Remove),
        (Move::Down, Action::Plow),
        (Move::Right, Action::Invite),
        (Move::Up, Action::Plow),
        (Move::Right, Action::Invite),
        (Move::Right, Action::Make),
        (Move::Tab(true), Action::Tree),
        (Move::Tab(true), Action::Dock),
        (Move::Tab(true), Action::Automatic),
        (Move::Tab(true), Action::Snowfall),
        (Move::Tab(true), Action::Wind(1)),
        (Move::Tab(true), Action::Density(2)),
        (Move::Right, Action::Density(3)),
        (Move::Tab(false), Action::Wind(1)),
    ] {
        view.navigate(movement);
        view.activate(None);
        assert_eq!(CHOSEN.take(), Some(expected));
    }
    assert!(!view.update(model(State::Snowing, Event::Hesper, 1, 0)));
    view.activate(Some(Action::Plow));
    assert_eq!(CHOSEN.take(), None);
    assert!(view.update(model(State::Break, Event::Idle, 1, 0)));
    assert_eq!(view.primary(), Action::EndBreak);
    assert_eq!(view.bounds().size.height, 672.);
    // With Make disabled on a break, Tab and Shift-Tab land on Remove when it is enabled.
    view.focus(Action::Tree);
    view.navigate(Move::Tab(false));
    view.activate(None);
    assert_eq!(CHOSEN.take(), Some(Action::Remove));
    view.focus(Action::HideElse);
    view.navigate(Move::Tab(true));
    view.activate(None);
    assert_eq!(CHOSEN.take(), Some(Action::Remove));
    // When every tile is disabled, Tab skips the tile group in both directions.
    let mut no_tiles = model(State::Break, Event::Idle, 1, 0);
    no_tiles.tiles[1].availability = effects_core::panel::Availability::Disabled;
    view.update(no_tiles);
    view.focus(Action::Tree);
    view.navigate(Move::Tab(false));
    view.activate(None);
    assert_eq!(CHOSEN.take(), Some(Action::HideElse));
    view.navigate(Move::Tab(true));
    view.activate(None);
    assert_eq!(CHOSEN.take(), Some(Action::Tree));
    // Automatic weather checks no preset, yet both groups stay within reach of the keyboard.
    let mut settings = Settings::default();
    settings
        .apply(&Command::SetAutomaticWeather { on: true })
        .unwrap();
    view.update(panel(&settings, State::Snowing, Event::Idle));
    view.focus(Action::Snowfall);
    for (movement, expected) in [
        (Move::Tab(true), Action::Wind(0)),
        (Move::Tab(true), Action::Density(0)),
        (Move::Right, Action::Density(1)),
        (Move::Tab(false), Action::Wind(0)),
        (Move::Tab(false), Action::Snowfall),
        (Move::Tab(false), Action::Automatic),
    ] {
        view.navigate(movement);
        view.activate(None);
        assert_eq!(CHOSEN.take(), Some(expected));
    }
}

fn shortcuts(mtm: MainThreadMarker) {
    let view = PanelView::new(mtm, model(State::Break, Event::Idle, 3, 2), |a| {
        CHOSEN.set(Some(a))
    });
    let dismissed = Cell::new(false);
    let key = |code, label, flags| {
        let text = NSString::from_str(label);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::default(), flags, 0., 0, None, &text, &text, false, code,
        ).unwrap();
        assert!(view.key(&event, || dismissed.set(true)));
        CHOSEN.take()
    };
    assert_eq!(key(35, "p", Flags::Command), Some(Action::EndBreak));
    assert_eq!(key(43, ",", Flags::Command), Some(Action::Settings));
    assert_eq!(key(12, "q", Flags::Command), Some(Action::Quit));
    let option = Flags::Command | Flags::Option;
    assert_eq!(key(4, "h", option), Some(Action::HideElse));
    assert_eq!(key(48, "\t", Flags::empty()), None);
    assert_eq!(key(36, "\r", Flags::empty()), Some(Action::EndBreak));
    assert_eq!(key(49, " ", Flags::empty()), Some(Action::EndBreak));
    assert!(!dismissed.get());
    assert_eq!(key(53, "\x1b", Flags::empty()), None);
    assert!(dismissed.get());
    let mut standalone = model(State::Paused, Event::Idle, 3, 2);
    standalone.settings.availability = effects_core::panel::Availability::Disabled;
    view.update(standalone);
    assert_eq!(key(35, "p", Flags::Command), Some(Action::Resume));
    assert_eq!(key(43, ",", Flags::Command), None);
}

fn scrolling(mtm: MainThreadMarker) {
    let view = PanelView::new(mtm, model(State::Snowing, Event::Idle, 2, 1), |_| {});
    let scroll = view.scroll_view(NSSize::new(WIDTH, 480.));
    assert!(scroll.hasVerticalScroller());
    scroll.setScrollerStyle(NSScrollerStyle::Legacy);
    scroll.tile();
    assert_eq!(scroll.documentVisibleRect().size.width, WIDTH);
    assert_eq!(scroll.documentVisibleRect().min().y, 0.);
    view.focus(Action::Quit);
    assert!(scroll.documentVisibleRect().max().y >= 724.);
    view.focus(Action::Pause);
    assert!(scroll.documentVisibleRect().min().y <= 52.);
}

fn accessibility(mtm: MainThreadMarker) {
    let view = PanelView::new(mtm, model(State::Break, Event::Idle, 3, 2), |a| {
        CHOSEN.set(Some(a))
    });
    let children = view.subviews();
    let title = children.objectAtIndex(0);
    assert_eq!(
        title.accessibilityRole().as_deref(),
        Some(unsafe { NSAccessibilityStaticTextRole })
    );
    for (i, label) in ["Paused for a break", "Effects resume at 14:30"]
        .iter()
        .enumerate()
    {
        let value = children
            .objectAtIndex(i)
            .accessibilityValue()
            .unwrap()
            .downcast::<NSString>()
            .unwrap();
        assert_eq!(value.to_string(), *label);
    }
    let find = |label: &NSString| {
        children
            .iter()
            .find(|c| c.accessibilityLabel().as_deref() == Some(label))
            .unwrap()
    };
    let density = find(ns_string!("Density"));
    assert_eq!(
        density.accessibilityRole().as_deref(),
        Some(unsafe { NSAccessibilityRadioGroupRole })
    );
    assert_eq!(density.accessibilityChildren().unwrap().count(), 5);
    let heavy = density.subviews().objectAtIndex(3);
    assert_eq!(
        heavy.accessibilityRole().as_deref(),
        Some(unsafe { NSAccessibilityRadioButtonRole })
    );
    assert!(heavy.isAccessibilitySelected());
    assert!(heavy.accessibilityPerformPress());
    assert_eq!(CHOSEN.take(), Some(Action::Density(3)));
    view.navigate(Move::Right);
    view.activate(None);
    assert_eq!(CHOSEN.take(), Some(Action::Density(4)));
    let tree = find(ns_string!("Christmas Tree"));
    assert_eq!(
        tree.accessibilityRole().as_deref(),
        Some(unsafe { NSAccessibilityCheckBoxRole })
    );
    assert_eq!(
        tree.accessibilitySubrole().as_deref(),
        Some(unsafe { NSAccessibilitySwitchSubrole })
    );
    assert!(tree.accessibilityPerformPress());
    assert_eq!(CHOSEN.take(), Some(Action::Tree));
    let plow = find(ns_string!("Run Snowplow"));
    assert_eq!(
        plow.accessibilityRole().as_deref(),
        Some(unsafe { NSAccessibilityButtonRole })
    );
    assert!(!plow.isAccessibilityEnabled());
    assert!(!plow.accessibilityPerformPress());
    let end = find(ns_string!("End Break"));
    assert!(end.isAccessibilityElement() && end.isAccessibilityEnabled());
    assert!(end.accessibilityPerformPress());
    assert_eq!(CHOSEN.take(), Some(Action::EndBreak));

    assert!(view.update(with_rows(model(State::Break, Event::Idle, 3, 2))));
    let install = view
        .subviews()
        .iter()
        .find(|c| c.accessibilityLabel().as_deref() == Some(ns_string!("Install Update…")))
        .unwrap();
    assert!(install.accessibilityPerformPress());
    assert_eq!(CHOSEN.take(), Some(Action::InstallUpdate));
    let button = view
        .subviews()
        .iter()
        .find(|c| c.accessibilityLabel().as_deref() == Some(ns_string!("Undo Remove Snowballs")))
        .unwrap();
    assert!(button.accessibilityPerformPress());
    assert_eq!(CHOSEN.take(), Some(Action::UndoRemove));
    view.focus(Action::InstallUpdate);
    view.navigate(Move::Tab(true));
    view.activate(None);
    assert_eq!(CHOSEN.take(), Some(Action::UndoRemove));
}

pub(super) fn run() {
    if std::env::args()
        .skip(1)
        .any(|arg| !arg.starts_with('-') && !"panel_still".contains(&arg))
    {
        return;
    }
    autoreleasepool(|_| {
        let mtm = MainThreadMarker::new().unwrap();
        glyphs();
        navigation(mtm);
        shortcuts(mtm);
        scrolling(mtm);
        accessibility(mtm);
        stills(mtm, Language::English);
        bar(mtm);
        stills(mtm, Language::Turkish);
        println!("test panel_still ... ok");
    });
}
