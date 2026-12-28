//! What still works while everything else is hidden, over a reminder of the way back.

use std::cell::{Cell, OnceCell};

use effects_core::panel::{Action, Button};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect};

use super::layout::{self, BAR, BAR_SIZE};
use super::{ART, PanelButton, paint};

type Tiles = [Button; BAR];

pub struct Contents {
    tiles: Cell<Tiles>,
    buttons: OnceCell<[Retained<PanelButton>; BAR]>,
    activate: fn(Action),
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistleBar"]
    #[ivars = Contents]
    pub struct Bar;

    impl Bar {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool { true }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let tiles = layout::bar(self.ivars().tiles.get());
            ART.with(|art| paint::bar(self.bounds(), tiles, art));
        }

        #[unsafe(method(choose:))]
        fn choose(&self, sender: &PanelButton) {
            let data = self.ivars();
            let tile = data.tiles.get()[sender.tag() as usize];
            if tile.enabled() {
                (data.activate)(tile.action);
            }
        }
    }
);

impl Bar {
    pub fn new(mtm: MainThreadMarker, tiles: Tiles, activate: fn(Action)) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Contents {
            tiles: Cell::new(tiles),
            buttons: OnceCell::new(),
            activate,
        });
        let frame = NSRect::new(NSPoint::ZERO, BAR_SIZE);
        let bar: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let tiles = layout::bar(tiles);
        let button = |i: usize| PanelButton::lay(&bar, &bar, tiles[i].frame, tiles[i].button, i);
        let _ = bar.ivars().buttons.set(std::array::from_fn(button));
        bar
    }

    pub fn update(&self, tiles: Tiles) {
        let data = self.ivars();
        if data.tiles.replace(tiles) == tiles {
            return;
        }
        for (button, tile) in data.buttons.get().into_iter().flatten().zip(tiles) {
            button.sync(tile);
        }
        self.setNeedsDisplay(true);
    }
}
