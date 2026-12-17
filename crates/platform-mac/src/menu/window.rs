use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSBackingStoreType, NSColor, NSEvent,
    NSEventMask, NSEventType, NSPanel, NSScreen, NSScrollView, NSStatusBarButton, NSWindow,
    NSWindowAnimationBehavior, NSWindowCollectionBehavior as Behavior, NSWindowStyleMask,
    NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_foundation::{NSNotificationCenter, NSPoint, NSPointInRect, NSRect, NSSize, ns_string};

use super::view::{PanelView, WIDTH};
use super::{ITEMS, OPEN, close, model, perform};

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistleControlPanel"]
    struct ControlPanel;

    impl ControlPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool { true }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool { false }

        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            unsafe { let _: () = msg_send![super(self), resignKeyWindow]; }
            if !OPEN.with_borrow(Option::is_some) {
                return;
            }
            // A second press on the status item must finish toggling before dismissal.
            DispatchQueue::main().exec_async(|| {
                if OPEN.with_borrow(|open| open.as_ref().is_some_and(|p| !p.window.isKeyWindow())) {
                    close();
                }
            });
        }
    }
);

struct Anchor {
    visible: NSRect,
    x: f64,
    top: f64,
}

impl Anchor {
    fn at(button: &NSStatusBarButton, window: &NSWindow) -> Option<Self> {
        let icon = window.convertRectToScreen(button.convertRect_toView(button.bounds(), None));
        let at = NSEvent::mouseLocation();
        let screen = NSScreen::screens(button.mtm())
            .iter()
            .find(|s| NSPointInRect(at, s.frame()))
            .or_else(|| window.screen())?;
        let visible = screen.visibleFrame();
        let (x, top) = if NSPointInRect(icon.mid(), screen.frame()) {
            (icon.mid().x, icon.min().y)
        } else {
            // macOS may mirror the status item into another screen's menu bar.
            (at.x, screen.frame().max().y - icon.size.height)
        };
        Some(Self {
            visible,
            x,
            top: top.min(visible.max().y),
        })
    }

    fn frame(&self, height: f64) -> NSRect {
        let width = WIDTH.min(self.visible.size.width);
        let x = (self.x - width / 2.)
            .round()
            .clamp(self.visible.min().x, self.visible.max().x - width);
        let top = self.top - 8.;
        let height = height.min((top - self.visible.min().y - 8.).max(1.));
        NSRect::new(NSPoint::new(x, top - height), NSSize::new(width, height))
    }
}

pub struct OpenPanel {
    window: Retained<ControlPanel>,
    scroll: Retained<NSScrollView>,
    view: Retained<PanelView>,
    anchor: Anchor,
    pub screen: Option<String>,
    monitors: Vec<Retained<AnyObject>>,
    _screens: crate::Observers,
    _spaces: crate::Observers,
}

fn dismiss() {
    close();
}

impl OpenPanel {
    pub fn new(button: &NSStatusBarButton, screen: Option<String>) -> Option<Rc<Self>> {
        let mtm = button.mtm();
        let status_window = button.window()?;
        let anchor = Anchor::at(button, &status_window)?;
        let view = PanelView::new(mtm, model(screen.as_deref()), perform);
        let frame = anchor.frame(view.bounds().size.height);
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let window: Retained<ControlPanel> = unsafe {
            msg_send![ControlPanel::alloc(mtm),
                initWithContentRect: frame, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false
            ]
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Mistle"));
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        window.setHidesOnDeactivate(false);
        window.setBecomesKeyOnlyIfNeeded(false);
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        window.setLevel(super::panel_level());
        window.setCollectionBehavior(
            Behavior::CanJoinAllSpaces
                | Behavior::FullScreenAuxiliary
                | Behavior::Transient
                | Behavior::IgnoresCycle,
        );

        let scroll = view.scroll_view(frame.size);
        window.setContentView(Some(&scroll));
        window.setInitialFirstResponder(Some(&view));

        let _screens = crate::observe(
            NSNotificationCenter::defaultCenter(),
            &[unsafe { NSApplicationDidChangeScreenParametersNotification }],
            dismiss,
        );
        let _spaces = crate::observe(
            NSWorkspace::sharedWorkspace().notificationCenter(),
            &[unsafe { NSWorkspaceActiveSpaceDidChangeNotification }],
            dismiss,
        );
        let monitors = monitors(status_window.windowNumber());
        Some(Rc::new(Self {
            window,
            scroll,
            view,
            anchor,
            screen,
            monitors,
            _screens,
            _spaces,
        }))
    }

    pub fn show(&self) {
        self.window.makeKeyAndOrderFront(None);
        self.window.makeFirstResponder(Some(&self.view));
        ITEMS.with(|items| {
            if let Some(items) = items.get() {
                items.button.highlight(true);
            }
        });
    }

    pub fn hide(&self) {
        for monitor in &self.monitors {
            unsafe { NSEvent::removeMonitor(monitor) };
        }
        self.window.orderOut(None);
        ITEMS.with(|items| {
            if let Some(items) = items.get() {
                items.button.highlight(false);
            }
        });
    }

    pub fn update(&self) {
        if self.view.update(model(self.screen.as_deref())) {
            let height = self.view.bounds().size.height;
            let frame = self.anchor.frame(height);
            self.scroll
                .setHasVerticalScroller(frame.size.height < height);
            self.window.setFrame_display(frame, true);
            self.window.invalidateShadow();
        }
    }
}

fn monitors(status_window: isize) -> Vec<Retained<AnyObject>> {
    let clicks =
        NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
    let outside = RcBlock::new(|_: NonNull<NSEvent>| dismiss());
    let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(clicks, &outside);
    let inside = RcBlock::new(move |ptr: NonNull<NSEvent>| {
        if let Some(panel) = OPEN.with_borrow(Clone::clone) {
            let event = unsafe { ptr.as_ref() };
            if event.r#type() == NSEventType::KeyDown {
                if panel.window.isKeyWindow() && panel.view.key(event, dismiss) {
                    return std::ptr::null_mut();
                }
            } else if event.windowNumber() != panel.window.windowNumber()
                && event.windowNumber() != status_window
            {
                dismiss();
            }
        }
        ptr.as_ptr()
    });
    let local = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            clicks | NSEventMask::KeyDown,
            &inside,
        )
    };
    global.into_iter().chain(local).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_stays_on_the_clicked_screen_and_scrolls_below_the_menu() {
        let mut anchor = Anchor {
            visible: NSRect::new(NSPoint::new(-1440., -100.), NSSize::new(1380., 680.)),
            top: 580.,
            x: -70.,
        };
        let short = anchor.frame(732.);
        assert_eq!(short.max(), NSPoint::new(-60., 572.));
        assert_eq!(short.min().y, -92.);
        anchor.x = -1430.;
        assert_eq!(anchor.frame(676.).min().x, -1440.);
        anchor.x = -1000.;
        anchor.visible.origin.y = -500.;
        anchor.visible.size.height = 1080.;
        let full = anchor.frame(732.);
        assert_eq!(full.mid().x, -1000.);
        assert_eq!(full.size, NSSize::new(356., 732.));
    }
}
