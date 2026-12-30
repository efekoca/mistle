pub(super) mod art;
mod bar;
mod layout;
mod paint;

use std::cell::{Cell, RefCell};

use effects_core::panel::{Action, BREAK_TITLE, Button, GAUGE_TITLES, Panel};
use effects_core::tr;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityButtonRole, NSAccessibilityCheckBoxRole,
    NSAccessibilityRadioButtonRole, NSAccessibilityRadioGroupRole, NSAccessibilityStaticTextRole,
    NSAccessibilitySwitchSubrole, NSAppearanceCustomization, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSButton, NSEvent, NSEventModifierFlags as Flags, NSFocusRingType,
    NSScrollView, NSScrollerStyle, NSView,
};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect, NSSize, NSString, ns_string};

use art::Art;
pub use bar::Bar;
use layout::{Group, Layout, RADIUS, inset, rect};
pub use layout::{Move, WIDTH};

thread_local! {
    static ART: Art = Art::new();
}

define_class!(
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistlePanelButton"]
    struct PanelButton;

    impl PanelButton {
        #[unsafe(method(needsPanelToBecomeKey))]
        fn needs_panel_to_become_key(&self) -> bool { true }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool { self.isEnabled() }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool { true }

        #[unsafe(method(accessibilityPerformPress))]
        fn press(&self) -> bool {
            self.isEnabled() && unsafe { self.sendAction_to(self.action(), self.target().as_deref()) }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if self.isHighlighted() {
                paint::pressed(self.bounds());
            }
        }
    }
);

define_class!(
    #[unsafe(super(NSScrollView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistlePanelScroll"]
    struct PanelScroll;

    impl PanelScroll {
        // With a mouse connected, AppKit sets the wide scroller here, which cuts into the panel.
        #[unsafe(method(setScrollerStyle:))]
        fn set_scroller_style(&self, _style: NSScrollerStyle) {
            unsafe {
                let _: () = msg_send![super(self), setScrollerStyle: NSScrollerStyle::Overlay];
            }
        }
    }
);

impl PanelButton {
    /// Lays the button numbered `i` of `view` on its `parent`. A click sends `choose:`.
    fn lay(
        view: &NSView,
        parent: &NSView,
        frame: NSRect,
        button: Button,
        i: usize,
    ) -> Retained<Self> {
        let this: Retained<Self> =
            unsafe { msg_send![Self::alloc(view.mtm()), initWithFrame: frame] };
        this.setBordered(false);
        this.setTitle(ns_string!(""));
        this.setFocusRingType(NSFocusRingType::None);
        this.setTag(i as isize);
        this.sync(button);
        unsafe {
            this.setTarget(Some(view));
            this.setAction(Some(sel!(choose:)));
        }
        parent.addSubview(&this);
        this
    }

    fn sync(&self, button: Button) {
        self.setEnabled(button.enabled());
        self.setAccessibilityElement(true);
        self.setAccessibilityEnabled(button.enabled());
        self.setAccessibilityLabel(Some(&NSString::from_str(button.label)));
        let hint = match button.action {
            Action::Snowfall => Some(tr(
                "Stop the falling snow and keep everything else on the desktop.",
            )),
            Action::Automatic => Some(tr(
                "Snow and wind come and go by themselves. Choosing a density or a wind turns this off.",
            )),
            Action::Dock => Some(tr(
                "Uses Accessibility to find the Dock exactly, on any side and when it hides, and to let snow fall from minimized windows.",
            )),
            Action::Tree => Some(tr("Resize and decorate the tree in Settings.")),
            Action::Plow => Some(tr("Push settled snow to the right on each active display.")),
            Action::Invite => Some(tr(
                "Watch Hesper walk across the snow and raise a lantern on one active display.",
            )),
            Action::EndVisit => Some(tr("End Hesper’s visit and leave the snow in place.")),
            Action::HideElse => Some(tr(
                "Hide windows, desktop icons, the Dock and the menu bar until you press Esc.",
            )),
            _ => None,
        };
        let hint = hint.map(NSString::from_str);
        self.setToolTip(hint.as_deref());
        self.setAccessibilityHelp(hint.as_deref());
        unsafe {
            match button.action {
                Action::Density(_) | Action::Wind(_) => {
                    self.setAccessibilityRole(Some(NSAccessibilityRadioButtonRole));
                    self.setAccessibilitySelected(button.checked);
                }
                Action::Snowfall | Action::Automatic | Action::Dock | Action::Tree => {
                    self.setAccessibilityRole(Some(NSAccessibilityCheckBoxRole));
                    self.setAccessibilitySubrole(Some(NSAccessibilitySwitchSubrole));
                }
                _ => {
                    self.setAccessibilityRole(Some(NSAccessibilityButtonRole));
                    return;
                }
            }
            self.setState(button.checked.into());
            self.setAccessibilityValue(Some(&NSNumber::new_bool(button.checked)));
        }
    }
}

pub(super) struct Contents {
    layout: RefCell<Layout>,
    buttons: RefCell<Vec<Retained<PanelButton>>>,
    focus: Cell<Option<Action>>,
    keyboard: Cell<bool>,
    activate: fn(Action),
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistlePanelView"]
    #[ivars = Contents]
    pub(super) struct PanelView;

    impl PanelView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool { true }

        #[unsafe(method(needsPanelToBecomeKey))]
        fn needs_panel_to_become_key(&self) -> bool { true }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool { true }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let names = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
            let best = self.effectiveAppearance().bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names));
            let dark = best.as_deref() == Some(names[1]);
            let data = self.ivars();
            let focus = data.focus.get().filter(|_| data.keyboard.get());
            ART.with(|art| paint::draw(&data.layout.borrow(), art, dark, focus));
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            unsafe { let _: () = msg_send![super(self), viewDidChangeEffectiveAppearance]; }
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(choose:))]
        fn choose(&self, sender: &PanelButton) {
            self.clicked(sender);
        }
    }
);

impl PanelView {
    fn clicked(&self, sender: &PanelButton) -> bool {
        let i = sender.tag() as usize;
        let data = self.ivars();
        if !data
            .buttons
            .borrow()
            .get(i)
            .is_some_and(|b| std::ptr::eq(&**b, sender))
        {
            return false;
        }
        let button = data.layout.borrow().controls[i].button;
        if !button.enabled() {
            return false;
        }
        data.focus.set(Some(button.action));
        if data.keyboard.replace(false) {
            self.setNeedsDisplay(true);
        }
        (data.activate)(button.action);
        true
    }

    pub fn new(mtm: MainThreadMarker, model: Panel, activate: fn(Action)) -> Retained<Self> {
        let layout = Layout::new(model);
        let frame = layout.bounds;
        let this = Self::alloc(mtm).set_ivars(Contents {
            layout: RefCell::new(layout),
            buttons: RefCell::default(),
            focus: Cell::new(None),
            keyboard: Cell::new(false),
            activate,
        });
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setFocusRingType(NSFocusRingType::None);
        view.build_controls();
        view
    }

    pub fn scroll_view(&self, size: NSSize) -> Retained<NSScrollView> {
        let frame = NSRect::new(NSPoint::default(), size);
        let scroll: Retained<PanelScroll> =
            unsafe { msg_send![PanelScroll::alloc(self.mtm()), initWithFrame: frame] };
        scroll.setDrawsBackground(false);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setAutohidesScrollers(true);
        scroll.setHasVerticalScroller(size.height < self.bounds().size.height);
        scroll.setHasHorizontalScroller(size.width < WIDTH);
        scroll.setDocumentView(Some(self));
        scroll.setWantsLayer(true);
        if let Some(layer) = scroll.layer() {
            layer.setCornerRadius(RADIUS);
            layer.setMasksToBounds(true);
        }
        scroll.contentView().scrollToPoint(NSPoint::default());
        scroll.into_super()
    }

    fn build_controls(&self) {
        let data = self.ivars();
        let layout = data.layout.borrow();
        let model = &layout.model;
        self.setSubviews(&NSArray::new());
        let mut buttons = Vec::with_capacity(layout.controls.len());
        let mut gauge = None;

        let text = |r, value: &str| {
            let label = NSView::initWithFrame(NSView::alloc(self.mtm()), r);
            label.setAccessibilityElement(true);
            unsafe {
                label.setAccessibilityRole(Some(NSAccessibilityStaticTextRole));
                label.setAccessibilityValue(Some(&NSString::from_str(value)));
            }
            self.addSubview(&label);
        };
        text(rect(116., 26., 216., 24.), tr(model.status.title()));
        if let Some(rest) = &model.break_line {
            text(
                rect(
                    116.,
                    52.,
                    216.,
                    if model.end_break.is_some() { 40. } else { 20. },
                ),
                &rest.text(),
            );
        }
        if let Some(warning) = model.status.warning {
            text(
                rect(116., layout.controls[0].frame.min().y - 28., 216., 20.),
                tr(warning),
            );
        }

        for (i, c) in layout.controls.iter().enumerate() {
            let mut frame = c.frame;
            let parent = match c.group {
                Group::Density | Group::Wind => {
                    let index = usize::from(c.group == Group::Wind);
                    let bounds = layout.gauges[index];
                    if i == 0 || layout.controls[i - 1].group != c.group {
                        let group = NSView::initWithFrame(NSView::alloc(self.mtm()), bounds);
                        group.setAccessibilityElement(true);
                        group.setAccessibilityRole(Some(unsafe { NSAccessibilityRadioGroupRole }));
                        group.setAccessibilityLabel(Some(&NSString::from_str(tr(
                            GAUGE_TITLES[index]
                        ))));
                        self.addSubview(&group);
                        gauge = Some(group);
                    }
                    frame.origin.x -= bounds.min().x;
                    frame.origin.y = 4.;
                    gauge.as_deref().unwrap()
                }
                _ => {
                    if i == 1 && model.break_line.is_none() {
                        text(rect(24., frame.min().y - 28., 308., 20.), tr(BREAK_TITLE));
                    }
                    &**self
                }
            };
            buttons.push(PanelButton::lay(self, parent, frame, c.button, i));
        }
        data.buttons.replace(buttons);
    }

    pub fn update(&self, model: Panel) -> bool {
        let data = self.ivars();
        if data.layout.borrow().model == model {
            return false;
        }
        let old = data.layout.replace(Layout::new(model));
        let new = data.layout.borrow();
        let resize = old.bounds != new.bounds;
        let rebuild = resize
            || old.model.status != new.model.status
            || old.model.break_line != new.model.break_line;
        if rebuild {
            self.setFrameSize(new.bounds.size);
            self.build_controls();
        } else {
            for ((old, new), button) in old
                .controls
                .iter()
                .zip(&new.controls)
                .zip(data.buttons.borrow().iter())
            {
                if old.button != new.button {
                    button.sync(new.button);
                }
            }
        }
        if let Some(action) = data.focus.get() {
            if new.index(action).is_none() {
                data.focus.set(None);
                data.keyboard.set(false);
            } else if rebuild && data.keyboard.get() {
                self.focus(action);
            }
        }
        self.setNeedsDisplay(true);
        resize
    }

    pub fn focus(&self, action: Action) {
        let data = self.ivars();
        let layout = data.layout.borrow();
        if let Some(i) = layout.index(action) {
            data.focus.set(Some(action));
            data.keyboard.set(true);
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(&data.buttons.borrow()[i]));
            }
            self.scrollRectToVisible(inset(layout.controls[i].frame, -6.));
            self.setNeedsDisplay(true);
        }
    }

    pub fn navigate(&self, movement: Move) {
        let data = self.ivars();
        let next = data.layout.borrow().next(data.focus.get(), movement);
        if let Some(action) = next
            && (next != data.focus.get() || !data.keyboard.get())
        {
            self.focus(action);
        }
    }

    pub fn activate(&self, action: Option<Action>) {
        let data = self.ivars();
        if let Some(action) = action.or(data.focus.get())
            && data.layout.borrow().index(action).is_some()
        {
            (data.activate)(action);
        }
    }

    pub fn key(&self, event: &NSEvent, dismiss: impl FnOnce()) -> bool {
        let flags = event.modifierFlags();
        let option = flags.contains(Flags::Option);
        if flags.contains(Flags::Control) || option && !flags.contains(Flags::Command) {
            return false;
        }
        if flags.contains(Flags::Command) {
            if flags.contains(Flags::Shift) {
                return false;
            }
            let key = event
                .charactersIgnoringModifiers()
                .map(|s| s.to_string().to_lowercase());
            let action = match (key.as_deref(), option) {
                (Some("p"), false) => self.primary(),
                (Some(","), false) => Action::Settings,
                (Some("q"), false) => Action::Quit,
                (Some("h"), true) => self.ivars().layout.borrow().model.hide_else.action,
                _ => return false,
            };
            self.activate(Some(action));
            return true;
        }
        match event.keyCode() {
            53 => dismiss(),
            48 => self.navigate(Move::Tab(flags.contains(Flags::Shift))),
            123 => self.navigate(Move::Left),
            124 => self.navigate(Move::Right),
            125 => self.navigate(Move::Down),
            126 => self.navigate(Move::Up),
            36 | 49 | 76 => {
                if !event.isARepeat() {
                    self.activate(None);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn primary(&self) -> Action {
        self.ivars().layout.borrow().model.primary.action
    }
}
