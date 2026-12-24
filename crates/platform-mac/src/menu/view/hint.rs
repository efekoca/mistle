use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::NSView;
use objc2_foundation::NSRect;

use super::paint;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistleHint"]
    pub struct Hint;

    impl Hint {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool { true }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            paint::hint(self.bounds());
        }
    }
);

impl Hint {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let frame = paint::hint_frame();
        unsafe { msg_send![Self::alloc(mtm), initWithFrame: frame] }
    }
}
